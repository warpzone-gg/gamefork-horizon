//! Warpzone fork: the part of hidapi the DualSense output uses ([`crate::device`]), on macOS
//! straight over IOKit's HID Manager. hidapi's C needs the macOS SDK's headers, which the
//! cross-build has not (it links against stub frameworks, scripts/macos-stubs.py; the symbols
//! are bound at run time). The pad is opened shared, as hidapi's `macos-shared-device`, so gilrs
//! keeps reading it. Input reports are not read: [`HidDevice::read_timeout`] reports none, so a
//! pad that went away shows up as a failed write.
#![allow(unsafe_code)]
use std::ffi::{c_char, c_void};
use std::fmt;

type CFTypeRef = *const c_void;
type CFIndex = isize;
type IOReturn = i32;

const UTF8: u32 = 0x0800_0100;
const SINT32: CFIndex = 3;
const OUTPUT: u32 = 1;
const FEATURE: u32 = 2;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: CFTypeRef);
    fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
    fn CFGetTypeID(cf: CFTypeRef) -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFNumberGetValue(number: CFTypeRef, kind: CFIndex, value: *mut c_void) -> u8;
    fn CFStringCreateWithBytes(
        alloc: CFTypeRef,
        bytes: *const u8,
        len: CFIndex,
        encoding: u32,
        external: u8,
    ) -> CFTypeRef;
    fn CFStringGetCString(s: CFTypeRef, buf: *mut c_char, size: CFIndex, encoding: u32) -> u8;
    fn CFSetGetCount(set: CFTypeRef) -> CFIndex;
    fn CFSetGetValues(set: CFTypeRef, values: *mut CFTypeRef);
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOHIDManagerCreate(alloc: CFTypeRef, options: u32) -> CFTypeRef;
    fn IOHIDManagerSetDeviceMatching(manager: CFTypeRef, matching: CFTypeRef);
    fn IOHIDManagerCopyDevices(manager: CFTypeRef) -> CFTypeRef;
    fn IOHIDDeviceGetProperty(device: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn IOHIDDeviceOpen(device: CFTypeRef, options: u32) -> IOReturn;
    fn IOHIDDeviceClose(device: CFTypeRef, options: u32) -> IOReturn;
    fn IOHIDDeviceSetReport(
        device: CFTypeRef,
        kind: u32,
        id: CFIndex,
        report: *const u8,
        len: CFIndex,
    ) -> IOReturn;
    fn IOHIDDeviceGetReport(
        device: CFTypeRef,
        kind: u32,
        id: CFIndex,
        report: *mut u8,
        len: *mut CFIndex,
    ) -> IOReturn;
}

#[derive(Debug)]
pub struct HidError(String);

impl fmt::Display for HidError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub type HidResult<T> = Result<T, HidError>;

fn check(what: &str, code: IOReturn) -> HidResult<()> {
    match code {
        0 => Ok(()),
        code => Err(HidError(format!("{what}: IOReturn {code:#x}"))),
    }
}

/// A CoreFoundation object this side owns (released on drop).
struct Owned(CFTypeRef);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: an object created or retained by this side, released once.
            unsafe { CFRelease(self.0) }
        }
    }
}

fn cf_string(s: &str) -> Owned {
    // SAFETY: the bytes outlive the call, which copies them.
    Owned(unsafe {
        CFStringCreateWithBytes(std::ptr::null(), s.as_ptr(), s.len() as CFIndex, UTF8, 0)
    })
}

fn property(device: CFTypeRef, key: &str) -> CFTypeRef {
    let key = cf_string(key);
    if key.0.is_null() {
        return std::ptr::null();
    }
    // SAFETY: a live device and key; the result is borrowed (Get rule).
    unsafe { IOHIDDeviceGetProperty(device, key.0) }
}

fn number(device: CFTypeRef, key: &str) -> Option<i32> {
    let value = property(device, key);
    // SAFETY: a borrowed, non-null CF object of the checked type.
    unsafe {
        if value.is_null() || CFGetTypeID(value) != CFNumberGetTypeID() {
            return None;
        }
        let mut out = 0i32;
        (CFNumberGetValue(value, SINT32, (&mut out as *mut i32).cast()) != 0).then_some(out)
    }
}

fn string(device: CFTypeRef, key: &str) -> Option<String> {
    let value = property(device, key);
    let mut buf = [0 as c_char; 64];
    // SAFETY: a borrowed, non-null CF string, written into a buffer of the size given.
    unsafe {
        if value.is_null() || CFGetTypeID(value) != CFStringGetTypeID() {
            return None;
        }
        if CFStringGetCString(value, buf.as_mut_ptr(), buf.len() as CFIndex, UTF8) == 0 {
            return None;
        }
        Some(
            std::ffi::CStr::from_ptr(buf.as_ptr())
                .to_string_lossy()
                .into_owned(),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusType {
    Usb,
    Bluetooth,
    Unknown,
}

pub struct HidApi {
    manager: Owned,
    devices: Vec<DeviceInfo>,
}

pub struct DeviceInfo {
    device: Owned,
    vendor: u16,
    product: u16,
    bus: BusType,
    usage_page: u16,
    usage: u16,
    serial: Option<String>,
    product_name: Option<String>,
    manufacturer: Option<String>,
}

impl HidApi {
    pub fn new() -> HidResult<Self> {
        // SAFETY: plain creation; NULL matching takes every HID device.
        let manager = Owned(unsafe { IOHIDManagerCreate(std::ptr::null(), 0) });
        if manager.0.is_null() {
            return Err(HidError("IOHIDManagerCreate failed".into()));
        }
        unsafe { IOHIDManagerSetDeviceMatching(manager.0, std::ptr::null()) };
        let mut api = HidApi {
            manager,
            devices: Vec::new(),
        };
        api.refresh_devices()?;
        Ok(api)
    }

    pub fn refresh_devices(&mut self) -> HidResult<()> {
        self.devices.clear();
        // SAFETY: a live manager; the set is ours (Copy rule), its members borrowed until
        // retained below.
        let set = Owned(unsafe { IOHIDManagerCopyDevices(self.manager.0) });
        if set.0.is_null() {
            return Ok(());
        }
        let count = unsafe { CFSetGetCount(set.0) }.max(0) as usize;
        let mut members: Vec<CFTypeRef> = vec![std::ptr::null(); count];
        unsafe { CFSetGetValues(set.0, members.as_mut_ptr()) };
        for device in members.into_iter().filter(|d| !d.is_null()) {
            let (Some(vendor), Some(product)) =
                (number(device, "VendorID"), number(device, "ProductID"))
            else {
                continue;
            };
            let bus = match string(device, "Transport").as_deref() {
                Some("USB") => BusType::Usb,
                Some("Bluetooth") | Some("Bluetooth Low Energy") => BusType::Bluetooth,
                _ => BusType::Unknown,
            };
            self.devices.push(DeviceInfo {
                // SAFETY: kept past the set's release.
                device: Owned(unsafe { CFRetain(device) }),
                vendor: vendor as u16,
                product: product as u16,
                bus,
                usage_page: number(device, "PrimaryUsagePage").unwrap_or(0) as u16,
                usage: number(device, "PrimaryUsage").unwrap_or(0) as u16,
                serial: string(device, "SerialNumber"),
                product_name: string(device, "Product"),
                manufacturer: string(device, "Manufacturer"),
            });
        }
        Ok(())
    }

    pub fn device_list(&self) -> impl Iterator<Item = &DeviceInfo> {
        self.devices.iter()
    }
}

impl DeviceInfo {
    pub fn vendor_id(&self) -> u16 {
        self.vendor
    }

    pub fn product_id(&self) -> u16 {
        self.product
    }

    pub fn bus_type(&self) -> BusType {
        self.bus
    }

    pub fn usage_page(&self) -> u16 {
        self.usage_page
    }

    pub fn usage(&self) -> u16 {
        self.usage
    }

    /// IOKit names no interface: hidapi's macOS backend answers -1 as well.
    pub fn interface_number(&self) -> i32 {
        -1
    }

    pub fn serial_number(&self) -> Option<&str> {
        self.serial.as_deref()
    }

    pub fn product_string(&self) -> Option<&str> {
        self.product_name.as_deref()
    }

    pub fn manufacturer_string(&self) -> Option<&str> {
        self.manufacturer.as_deref()
    }

    pub fn open_device(&self, _api: &HidApi) -> HidResult<HidDevice> {
        // SAFETY: a retained device; shared open (no seize), as hidapi's macos-shared-device.
        check("IOHIDDeviceOpen", unsafe {
            IOHIDDeviceOpen(self.device.0, 0)
        })?;
        Ok(HidDevice {
            device: Owned(unsafe { CFRetain(self.device.0) }),
        })
    }
}

pub struct HidDevice {
    device: Owned,
}

// SAFETY: IOHIDDevice calls are thread-safe for reports; the handle moves to the output thread
// and is used there only.
unsafe impl Send for HidDevice {}

impl HidDevice {
    /// hidapi's `hid_write`: the first byte is the report ID, sent along (non-zero IDs).
    pub fn write(&self, data: &[u8]) -> HidResult<usize> {
        let Some(&id) = data.first() else {
            return Ok(0);
        };
        let report = if id == 0 { &data[1..] } else { data };
        // SAFETY: a live, open device; the buffer outlives the synchronous call.
        check("IOHIDDeviceSetReport", unsafe {
            IOHIDDeviceSetReport(
                self.device.0,
                OUTPUT,
                id as CFIndex,
                report.as_ptr(),
                report.len() as CFIndex,
            )
        })?;
        Ok(data.len())
    }

    /// hidapi's `hid_send_output_report`: the same report as [`HidDevice::write`] sends.
    pub fn send_output_report(&self, data: &[u8]) -> HidResult<()> {
        self.write(data).map(drop)
    }

    /// hidapi's `hid_get_feature_report`: `buf[0]` names the report; it comes back whole.
    pub fn get_feature_report(&self, buf: &mut [u8]) -> HidResult<usize> {
        let Some(&id) = buf.first() else {
            return Ok(0);
        };
        let mut len = buf.len() as CFIndex;
        // SAFETY: a live, open device, writing at most `len` bytes into `buf`.
        check("IOHIDDeviceGetReport", unsafe {
            IOHIDDeviceGetReport(
                self.device.0,
                FEATURE,
                id as CFIndex,
                buf.as_mut_ptr(),
                &mut len,
            )
        })?;
        Ok(len.max(0) as usize)
    }

    /// No input reports are read on macOS: nothing waiting.
    pub fn read_timeout(&self, _buf: &mut [u8], _millis: i32) -> HidResult<usize> {
        Ok(0)
    }
}

impl Drop for HidDevice {
    fn drop(&mut self) {
        // SAFETY: opened in `open_device`, closed once.
        unsafe { IOHIDDeviceClose(self.device.0, 0) };
    }
}
