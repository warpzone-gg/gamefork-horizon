//! Warpzone fork: the screen shown before the game on Android: how to get the game files, and
//! the import's progress. Minecraft's own font is in the files being imported, so this draws
//! with Horizon's bundled Geist: the text is rasterised on the CPU into one texture (only when
//! it changes) and wgpu puts it on the activity's window.
//!
//! It polls the activity itself (winit's event loop can be built only once per process, and
//! the game builds it afterwards; the patched winit picks the window up from here). Input is
//! drained and left unhandled, so Back finishes the activity as in any app.
use std::{
    ffi::c_void,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use android_activity::{AndroidApp, InputStatus, MainEvent, PollEvent};
use raw_window_handle::{
    AndroidDisplayHandle, AndroidNdkWindowHandle, RawDisplayHandle, RawWindowHandle,
};

use crate::{import::Progress, say};

pub(crate) enum Mode {
    /// No game files: how to get them. Runs until the player leaves the app (the process
    /// then ends, so the zip opened from Files starts a fresh one).
    Missing,
    /// Unpacking; returns once done, or shows the error and the instructions.
    Import(Arc<Progress>),
}

/// The screen's words, in the system's language (English or German for now).
pub(crate) struct Text {
    de: bool,
    /// The game files here were made by an older preparer (a game update needs new ones).
    outdated: bool,
}

impl Text {
    pub(crate) fn new(lang: &str) -> Self {
        Self {
            de: lang == "de",
            outdated: false,
        }
    }
    /// The same words, saying that the files here are out of date.
    pub(crate) fn outdated(self) -> Self {
        Self {
            outdated: true,
            ..self
        }
    }
    fn missing_title(&self) -> &'static str {
        if self.outdated {
            return if self.de {
                "Neue Spieldateien vom PC holen (Update)"
            } else {
                "Get new game files from your PC (update)"
            };
        }
        if self.de {
            "Spieldateien vom PC holen"
        } else {
            "Get the game files from your PC"
        }
    }
    fn missing_body(&self) -> [&'static str; 3] {
        if self.de {
            [
                "Minecraft braucht dein eigenes Minecraft: Java Edition 26.3. Seine Dateien werden auf einem PC vorbereitet und hier einmal geöffnet.",
                "Am PC: Horizon einmal starten, dann „horizon-client --export-android“ ausführen. Das legt Horizon-26.3-android.zip in Downloads ab.",
                "Bring die ZIP-Datei auf dieses Gerät (Warpzone: „An meine anderen Geräte senden“, USB-Kabel oder Cloud), tippe sie in der Dateien-App an und öffne sie mit Minecraft, oder teile sie mit Minecraft.",
            ]
        } else {
            [
                "Minecraft needs your own Minecraft: Java Edition 26.3. Its files are prepared on a PC and opened here once.",
                "On the PC: start Horizon once, then run \"horizon-client --export-android\". It saves Horizon-26.3-android.zip in Downloads.",
                "Bring the zip to this device (Warpzone: \"Send to my other devices\", a USB cable or a cloud folder), tap it in the Files app and open it with Minecraft, or share it to Minecraft.",
            ]
        }
    }
    fn importing(&self) -> &'static str {
        if self.de {
            "Spieldateien werden importiert"
        } else {
            "Importing the game files"
        }
    }
    fn status(&self, files: usize, mib: u64) -> String {
        if self.de {
            format!("{files} Dateien, {mib} MB")
        } else {
            format!("{files} files, {mib} MB")
        }
    }
    fn failed(&self) -> &'static str {
        if self.de {
            "Der Import hat nicht geklappt"
        } else {
            "The import did not work"
        }
    }
}

struct Gpu {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

struct Target {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    texture: wgpu::Texture,
    bind: wgpu::BindGroup,
    /// Keeps the ANativeWindow referenced while the surface lives.
    _window: ndk::native_window::NativeWindow,
}

pub(crate) fn run(app: &AndroidApp, text: &Text, mode: Mode) {
    let fonts = (
        FontRef::try_from_slice(horizon_theme::fonts::GEIST_SEMIBOLD).expect("bundled font"),
        FontRef::try_from_slice(horizon_theme::fonts::GEIST_REGULAR).expect("bundled font"),
    );
    let mut gpu: Option<Gpu> = None;
    let mut target: Option<Target> = None;
    let mut window_changed = app.native_window().is_some();
    let mut last_key = String::new();
    let mut done_at: Option<Instant> = None;
    let mut leave = false;
    let started = Instant::now();
    // Warpzone fork: the screen could not draw (no GPU, no surface); the activity's own
    // overlay then says it in words instead of loading for ever.
    let mut broken = false;
    let mut told = String::new();
    loop {
        let missing = match &mode {
            Mode::Missing => true,
            Mode::Import(p) => {
                p.done.load(Ordering::Acquire) && p.failed.lock().ok().is_some_and(|f| f.is_some())
            }
        };
        app.poll_events(Some(Duration::from_millis(50)), |event| match event {
            PollEvent::Main(MainEvent::InitWindow { .. })
            | PollEvent::Main(MainEvent::WindowResized { .. }) => window_changed = true,
            PollEvent::Main(MainEvent::TerminateWindow { .. }) => {
                target = None;
            }
            PollEvent::Main(MainEvent::Pause) | PollEvent::Main(MainEvent::Stop) if missing => {
                leave = true
            }
            PollEvent::Main(MainEvent::Destroy) => leave = true,
            PollEvent::Main(MainEvent::InputAvailable) => drain_input(app),
            _ => {}
        });
        if leave {
            say("Horizon: the activity went away before the game started");
            std::process::exit(0);
        }
        if let Mode::Import(p) = &mode
            && p.done.load(Ordering::Acquire)
            && !missing
        {
            // The full bar for a moment, then the game.
            let at = *done_at.get_or_insert_with(Instant::now);
            if at.elapsed() > Duration::from_millis(300) {
                return;
            }
        }
        if window_changed {
            window_changed = false;
            target = None;
            if let Some(window) = app.native_window() {
                if gpu.is_none() {
                    gpu = make_gpu();
                }
                broken = gpu.is_none();
                if let Some(g) = &gpu {
                    match make_target(g, window) {
                        Ok(t) => target = Some(t),
                        Err(e) => {
                            say(&format!("Horizon: no screen: {e}"));
                            broken = true;
                        }
                    }
                }
                last_key.clear();
            }
        }
        if broken && missing {
            let (title, body) = match &mode {
                Mode::Import(p) => {
                    let error = p.failed.lock().ok().and_then(|f| f.clone());
                    (
                        text.failed(),
                        error
                            .into_iter()
                            .chain(text.missing_body().map(String::from))
                            .collect::<Vec<_>>(),
                    )
                }
                Mode::Missing => (
                    text.missing_title(),
                    text.missing_body().map(String::from).to_vec(),
                ),
            };
            let body = body.join("\n\n");
            if told != body {
                crate::intent::show_message(title, &body);
                told = body;
            }
        }
        let (Some(g), Some(t)) = (&gpu, &mut target) else {
            continue;
        };
        // What to show, and a key that changes only when it does (a few times a second).
        let (title, body, bar, key) = match &mode {
            Mode::Missing => (
                text.missing_title(),
                text.missing_body().map(String::from).to_vec(),
                None,
                "missing".to_string(),
            ),
            Mode::Import(p) if missing => {
                let error = p
                    .failed
                    .lock()
                    .ok()
                    .and_then(|f| f.clone())
                    .unwrap_or_default();
                let mut body = vec![error.clone()];
                body.extend(text.missing_body().map(String::from));
                (text.failed(), body, None, format!("failed {error}"))
            }
            Mode::Import(p) => {
                let bytes = p.bytes.load(Ordering::Relaxed);
                let total = p.total.load(Ordering::Relaxed);
                let files = p.files.load(Ordering::Relaxed);
                let fraction = if p.done.load(Ordering::Acquire) {
                    1.0
                } else if total > 0 {
                    (bytes as f32 / total as f32).min(1.0)
                } else {
                    // Size unknown (a content URI): a prepared folder is about 700 MB.
                    (bytes as f32 / 720e6).min(0.97)
                };
                let tick = (started.elapsed().as_millis() / 250) as u64;
                (
                    text.importing(),
                    vec![text.status(files, bytes >> 20)],
                    Some(fraction),
                    format!("import {tick} {files}"),
                )
            }
        };
        if key == last_key {
            continue;
        }
        last_key = key;
        let (w, h) = (t.config.width, t.config.height);
        let scale = app
            .config()
            .density()
            .map_or(2.0, |d| d as f32 / 160.0)
            .max(1.0);
        let pixels = raster(&fonts, w, h, scale, title, &body, bar);
        g.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        if let Err(e) = present(g, t) {
            say(&format!("Horizon: screen: {e}"));
            target = None;
            window_changed = true;
        }
    }
}

fn drain_input(app: &AndroidApp) {
    if let Ok(mut iter) = app.input_events_iter() {
        while iter.next(|_| InputStatus::Unhandled) {}
    }
}

fn make_gpu() -> Option<Gpu> {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::VULKAN | wgpu::Backends::GL;
    let instance = wgpu::Instance::new(descriptor);
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .map_err(|e| say(&format!("Horizon: no adapter: {e}")))
            .ok()?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("Horizon start"),
        required_limits:
            wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
        ..Default::default()
    }))
    .map_err(|e| say(&format!("Horizon: no device: {e}")))
    .ok()?;
    Some(Gpu {
        instance,
        adapter,
        device,
        queue,
    })
}

fn make_target(g: &Gpu, window: ndk::native_window::NativeWindow) -> Result<Target, String> {
    let (width, height) = (window.width().max(1) as u32, window.height().max(1) as u32);
    // Safety: `window` is kept in the Target, so the ANativeWindow outlives the surface
    // (fields drop in order: the surface first).
    let surface = unsafe {
        g.instance
            .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                // Warpzone fork: wgpu 30 refuses a surface without a display handle (the
                // screen then never drew and the loading overlay stayed up for good).
                raw_display_handle: Some(RawDisplayHandle::Android(AndroidDisplayHandle::new())),
                raw_window_handle: RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(
                    std::ptr::NonNull::new(window.ptr().as_ptr().cast::<c_void>())
                        .ok_or("null window")?,
                )),
            })
    }
    .map_err(|e| format!("no surface: {e}"))?;
    let caps = surface.get_capabilities(&g.adapter);
    let format = caps
        .formats
        .iter()
        .copied()
        .find(|f| !f.is_srgb())
        .or_else(|| caps.formats.first().copied())
        .ok_or("no surface format")?;
    let config = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        width,
        height,
        present_mode: wgpu::PresentMode::Fifo,
        desired_maximum_frame_latency: 2,
        alpha_mode: caps
            .alpha_modes
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Opaque),
        view_formats: vec![],
        color_space: Default::default(),
    };
    surface.configure(&g.device, &config);
    let texture = g.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Horizon start text"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let shader = g.device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Horizon start"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let pipeline = g
        .device
        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Horizon start"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
    let view = texture.create_view(&Default::default());
    let bind = g.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Horizon start"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&view),
        }],
    });
    Ok(Target {
        surface,
        config,
        pipeline,
        texture,
        bind,
        _window: window,
    })
}

fn present(g: &Gpu, t: &Target) -> Result<(), String> {
    let frame = match t.surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
        other => return Err(format!("{other:?}")),
    };
    let view = frame.texture.create_view(&Default::default());
    let mut encoder = g.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Horizon start"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&t.pipeline);
        pass.set_bind_group(0, &t.bind, &[]);
        pass.draw(0..3, 0..1);
    }
    g.queue.submit([encoder.finish()]);
    g.queue.present(frame);
    // The activity's loading overlay covered the window until this frame.
    crate::intent::hide_loading();
    Ok(())
}

/// One triangle over the screen; the text texture is read pixel for pixel.
const SHADER: &str = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;
@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}
@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(tex, vec2<i32>(pos.xy), 0);
}
"#;

const BACKGROUND: [u8; 3] = [0x17, 0x1a, 0x16];
const ACCENT: [u8; 3] = [0x5d, 0x9c, 0x3f];
const TITLE: [u8; 3] = [0xf2, 0xf4, 0xef];
const BODY: [u8; 3] = [0xc4, 0xc9, 0xbf];

/// The frame: a column in the middle, title, paragraphs, and the bar when importing.
fn raster(
    (bold, regular): &(FontRef<'static>, FontRef<'static>),
    w: u32,
    h: u32,
    dp: f32,
    title: &str,
    body: &[String],
    bar: Option<f32>,
) -> Vec<u8> {
    let mut px = vec![0u8; (w * h * 4) as usize];
    for p in px.chunks_exact_mut(4) {
        p[..3].copy_from_slice(&BACKGROUND);
        p[3] = 255;
    }
    let column = (w as f32 - 48.0 * dp).min(620.0 * dp).max(100.0);
    let x0 = (w as f32 - column) / 2.0;
    let title_px = 28.0 * dp;
    let body_px = 17.0 * dp;
    let title_lines = wrap(bold, title_px, title, column);
    let body_lines: Vec<Vec<String>> = body
        .iter()
        .map(|p| wrap(regular, body_px, p, column))
        .collect();
    let line = |size: f32| size * 1.35;
    let mut height = title_lines.len() as f32 * line(title_px) + 16.0 * dp;
    for p in &body_lines {
        height += p.len() as f32 * line(body_px) + 10.0 * dp;
    }
    if bar.is_some() {
        height += 28.0 * dp;
    }
    let mut y = ((h as f32 - height) / 2.0).max(24.0 * dp);
    for l in &title_lines {
        draw(&mut px, w, h, bold, title_px, l, x0, y + title_px, TITLE);
        y += line(title_px);
    }
    y += 16.0 * dp;
    if let Some(fraction) = bar {
        let (bh, by) = (8.0 * dp, y);
        fill(&mut px, w, h, x0, by, column, bh, [0x2c, 0x31, 0x2a]);
        fill(
            &mut px,
            w,
            h,
            x0,
            by,
            column * fraction.clamp(0.0, 1.0),
            bh,
            ACCENT,
        );
        y += 28.0 * dp;
    }
    for p in &body_lines {
        for l in p {
            draw(&mut px, w, h, regular, body_px, l, x0, y + body_px, BODY);
            y += line(body_px);
        }
        y += 10.0 * dp;
    }
    px
}

fn width(font: &FontRef, size: f32, s: &str) -> f32 {
    let f = font.as_scaled(PxScale::from(size));
    s.chars().map(|c| f.h_advance(f.glyph_id(c))).sum()
}

fn wrap(font: &FontRef, size: f32, text: &str, max: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if width(font, size, &candidate) > max && !current.is_empty() {
            lines.push(std::mem::take(&mut current));
            current = word.to_string();
        } else {
            current = candidate;
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn fill(px: &mut [u8], w: u32, h: u32, x: f32, y: f32, rw: f32, rh: f32, c: [u8; 3]) {
    let (x1, y1) = ((x + rw).min(w as f32) as u32, (y + rh).min(h as f32) as u32);
    for yy in (y.max(0.0) as u32)..y1 {
        for xx in (x.max(0.0) as u32)..x1 {
            let i = ((yy * w + xx) * 4) as usize;
            px[i..i + 3].copy_from_slice(&c);
        }
    }
}

fn draw(
    px: &mut [u8],
    w: u32,
    h: u32,
    font: &FontRef,
    size: f32,
    s: &str,
    x: f32,
    baseline: f32,
    c: [u8; 3],
) {
    let scaled = font.as_scaled(PxScale::from(size));
    let mut pen = x;
    for ch in s.chars() {
        let id = scaled.glyph_id(ch);
        let glyph = id.with_scale_and_position(size, point(pen, baseline));
        pen += scaled.h_advance(id);
        let Some(outline) = font.outline_glyph(glyph) else {
            continue;
        };
        let bounds = outline.px_bounds();
        outline.draw(|gx, gy, cov| {
            let (xx, yy) = (
                bounds.min.x as i32 + gx as i32,
                bounds.min.y as i32 + gy as i32,
            );
            if xx < 0 || yy < 0 || xx >= w as i32 || yy >= h as i32 {
                return;
            }
            let i = ((yy as u32 * w + xx as u32) * 4) as usize;
            for k in 0..3 {
                let bg = f32::from(px[i + k]);
                px[i + k] = (bg + (f32::from(c[k]) - bg) * cov.min(1.0)) as u8;
            }
        });
    }
}
