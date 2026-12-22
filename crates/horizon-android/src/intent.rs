//! Warpzone fork: what the activity was started with, through JNI: a zip opened with the app
//! (VIEW from Files, or SEND from a share sheet), and the Warpzone launcher's extras
//! (`warpzone.args`, `warpzone.identity`, `warpzone.server`; docs/integration.md#android).
use android_activity::AndroidApp;
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JByteArray, JObject, JObjectArray, JString, JValue},
};

pub(crate) type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Default)]
pub(crate) struct Launch {
    /// A `content://` (or `file://`) URI of a zip to import.
    pub zip: Option<String>,
    pub args: Vec<String>,
    pub identity: Option<String>,
    pub server: Option<String>,
    /// Warpzone fork: `warpzone.players` (launcher 0.3.26+), all the launcher's players as
    /// JSON, the current one first (`horizon_warpzone::accounts::adopt_launcher_players`).
    pub players: Option<String>,
}

pub(crate) fn vm(app: &AndroidApp) -> Result<JavaVM> {
    // Safety: the pointer is the process's JavaVM, valid for its whole life.
    unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }.map_err(|e| e.to_string())
}

fn activity(app: &AndroidApp) -> JObject<'static> {
    // Safety: the activity outlives android_main; the reference is only used on this thread.
    unsafe { JObject::from_raw(app.activity_as_ptr().cast()) }
}

/// A JNI error, with a pending Java exception described and cleared.
fn fail(env: &mut JNIEnv, e: jni::errors::Error) -> String {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    e.to_string()
}

fn string(env: &mut JNIEnv, obj: JObject) -> Result<Option<String>> {
    if obj.is_null() {
        return Ok(None);
    }
    let s = JString::from(obj);
    let text: String = env.get_string(&s).map_err(|e| fail(env, e))?.into();
    Ok(Some(text))
}

fn call_string(
    env: &mut JNIEnv,
    obj: &JObject,
    name: &str,
    sig: &str,
    args: &[JValue],
) -> Result<Option<String>> {
    let value = env
        .call_method(obj, name, sig, args)
        .and_then(|v| v.l())
        .map_err(|e| fail(env, e))?;
    string(env, value)
}

/// Warpzone fork: the game drew its first frame; the activity's loading overlay
/// (`HorizonActivity.hideLoading`) goes away. Once per process; on any thread.
pub(crate) fn hide_loading() {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if DONE.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let Some(app) = horizon_client::android::app().or_else(|| APP.get().cloned()) else {
        return;
    };
    let result = vm(&app).and_then(|vm| {
        let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
        env.call_method(activity(&app), "hideLoading", "()V", &[])
            .map(|_| ())
            .map_err(|e| fail(&mut env, e))
    });
    if let Err(e) = result {
        crate::say(&format!("Horizon: loading overlay not hidden: {e}"));
    }
}

/// Warpzone fork: start the game again into the Warpzone room `target` (its mods differ:
/// `horizon_warpzone::mods::switch`): the activity gets an intent with the room in
/// `warpzone.args`, and `HorizonActivity.onNewIntent` restarts the game with it.
pub(crate) fn restart_into(target: &str, watch: bool) -> std::io::Error {
    let Some(app) = horizon_client::android::app().or_else(|| APP.get().cloned()) else {
        return std::io::Error::other("no activity");
    };
    let mut args = vec!["--warpzone-join".to_owned(), target.to_owned()];
    if watch {
        args.push("--warpzone-spectate".to_owned());
    }
    let result = vm(&app).and_then(|vm| {
        let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
        let activity = activity(&app);
        let intent = env
            .new_object("android/content/Intent", "()V", &[])
            .map_err(|e| fail(&mut env, e))?;
        let class = env
            .new_string("gg.warpzone.horizon.HorizonActivity")
            .map_err(|e| fail(&mut env, e))?;
        env.call_method(
            &intent,
            "setClassName",
            "(Landroid/content/Context;Ljava/lang/String;)Landroid/content/Intent;",
            &[JValue::Object(&activity), JValue::Object(&class)],
        )
        .map_err(|e| fail(&mut env, e))?;
        let array = env
            .new_object_array(args.len() as i32, "java/lang/String", JObject::null())
            .map_err(|e| fail(&mut env, e))?;
        for (i, a) in args.iter().enumerate() {
            let a = env.new_string(a).map_err(|e| fail(&mut env, e))?;
            env.set_object_array_element(&array, i as i32, a)
                .map_err(|e| fail(&mut env, e))?;
        }
        let key = env
            .new_string("warpzone.args")
            .map_err(|e| fail(&mut env, e))?;
        env.call_method(
            &intent,
            "putExtra",
            "(Ljava/lang/String;[Ljava/lang/String;)Landroid/content/Intent;",
            &[JValue::Object(&key), JValue::Object(&array)],
        )
        .map_err(|e| fail(&mut env, e))?;
        env.call_method(
            &activity,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&intent)],
        )
        .map(|_| ())
        .map_err(|e| fail(&mut env, e))
    });
    match result {
        Ok(()) => std::io::Error::other("Starting again with this world's mods…"),
        Err(e) => std::io::Error::other(e),
    }
}

/// Warpzone fork: the pre-game screen cannot draw; the activity's loading overlay shows
/// `title` and `body` instead (`HorizonActivity.showMessage`), so the app never just loads.
pub(crate) fn show_message(title: &str, body: &str) {
    let Some(app) = horizon_client::android::app().or_else(|| APP.get().cloned()) else {
        return;
    };
    let result = vm(&app).and_then(|vm| {
        let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
        let title = env.new_string(title).map_err(|e| fail(&mut env, e))?;
        let body = env.new_string(body).map_err(|e| fail(&mut env, e))?;
        env.call_method(
            activity(&app),
            "showMessage",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[JValue::Object(&title), JValue::Object(&body)],
        )
        .map(|_| ())
        .map_err(|e| fail(&mut env, e))
    });
    if let Err(e) = result {
        crate::say(&format!("Horizon: message not shown: {e}"));
    }
}

/// The activity, for `hide_loading` before the game has it (the pre-game screen).
pub(crate) static APP: std::sync::OnceLock<AndroidApp> = std::sync::OnceLock::new();

pub(crate) fn read(app: &AndroidApp) -> Result<Launch> {
    let vm = vm(app)?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let activity = activity(app);
    let intent = env
        .call_method(&activity, "getIntent", "()Landroid/content/Intent;", &[])
        .and_then(|v| v.l())
        .map_err(|e| fail(&mut env, e))?;
    let mut launch = Launch::default();
    if intent.is_null() {
        return Ok(launch);
    }
    let action = call_string(&mut env, &intent, "getAction", "()Ljava/lang/String;", &[])?;
    let uri = match action.as_deref() {
        Some("android.intent.action.VIEW") => env
            .call_method(&intent, "getData", "()Landroid/net/Uri;", &[])
            .and_then(|v| v.l())
            .map_err(|e| fail(&mut env, e))?,
        Some("android.intent.action.SEND") => {
            let key = env
                .new_string("android.intent.extra.STREAM")
                .map_err(|e| fail(&mut env, e))?;
            env.call_method(
                &intent,
                "getParcelableExtra",
                "(Ljava/lang/String;)Landroid/os/Parcelable;",
                &[JValue::Object(&key)],
            )
            .and_then(|v| v.l())
            .map_err(|e| fail(&mut env, e))?
        }
        _ => JObject::null(),
    };
    if !uri.is_null() {
        launch.zip = call_string(&mut env, &uri, "toString", "()Ljava/lang/String;", &[])?;
    }
    let extra = |env: &mut JNIEnv, name: &str| -> Result<Option<String>> {
        let key = env.new_string(name).map_err(|e| fail(env, e))?;
        call_string(
            env,
            &intent,
            "getStringExtra",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[JValue::Object(&key)],
        )
    };
    launch.identity = extra(&mut env, "warpzone.identity")?.filter(|s| !s.is_empty());
    launch.server = extra(&mut env, "warpzone.server")?.filter(|s| !s.is_empty());
    // Warpzone fork: the launcher's players (JSON), for the profile list.
    launch.players = extra(&mut env, "warpzone.players")?.filter(|s| !s.trim().is_empty());
    let key = env
        .new_string("warpzone.args")
        .map_err(|e| fail(&mut env, e))?;
    let array = env
        .call_method(
            &intent,
            "getStringArrayExtra",
            "(Ljava/lang/String;)[Ljava/lang/String;",
            &[JValue::Object(&key)],
        )
        .and_then(|v| v.l())
        .map_err(|e| fail(&mut env, e))?;
    if !array.is_null() {
        let array = JObjectArray::from(array);
        let n = env
            .get_array_length(&array)
            .map_err(|e| fail(&mut env, e))?;
        for i in 0..n {
            let item = env
                .get_object_array_element(&array, i)
                .map_err(|e| fail(&mut env, e))?;
            if let Some(arg) = string(&mut env, item)? {
                launch.args.push(arg);
            }
        }
    }
    Ok(launch)
}

/// A `String[]` extra of `intent`; `None` when it is not there (an older launcher).
/// The system language (`Locale.getDefault().getLanguage()`): "de", "en"...
pub(crate) fn language(app: &AndroidApp) -> Result<String> {
    let vm = vm(app)?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let locale = env
        .call_static_method(
            "java/util/Locale",
            "getDefault",
            "()Ljava/util/Locale;",
            &[],
        )
        .and_then(|v| v.l())
        .map_err(|e| fail(&mut env, e))?;
    Ok(call_string(
        &mut env,
        &locale,
        "getLanguage",
        "()Ljava/lang/String;",
        &[],
    )?
    .unwrap_or_default())
}

/// A `content://` URI's bytes (`ContentResolver.openInputStream`), read on any thread.
pub(crate) struct UriReader {
    vm: JavaVM,
    stream: GlobalRef,
    buffer: GlobalRef,
    size: i32,
}

impl UriReader {
    pub(crate) fn open(app: &AndroidApp, uri: &str) -> Result<Self> {
        let vm = vm(app)?;
        let (stream, buffer, size) = {
            let mut env = vm
                .attach_current_thread_permanently()
                .map_err(|e| e.to_string())?;
            let activity = activity(app);
            let text = env.new_string(uri).map_err(|e| fail(&mut env, e))?;
            let parsed = env
                .call_static_method(
                    "android/net/Uri",
                    "parse",
                    "(Ljava/lang/String;)Landroid/net/Uri;",
                    &[JValue::Object(&text)],
                )
                .and_then(|v| v.l())
                .map_err(|e| fail(&mut env, e))?;
            let resolver = env
                .call_method(
                    &activity,
                    "getContentResolver",
                    "()Landroid/content/ContentResolver;",
                    &[],
                )
                .and_then(|v| v.l())
                .map_err(|e| fail(&mut env, e))?;
            let stream = env
                .call_method(
                    &resolver,
                    "openInputStream",
                    "(Landroid/net/Uri;)Ljava/io/InputStream;",
                    &[JValue::Object(&parsed)],
                )
                .and_then(|v| v.l())
                .map_err(|e| fail(&mut env, e))?;
            if stream.is_null() {
                return Err("the file cannot be opened".into());
            }
            let size = 1 << 20;
            let buffer = env.new_byte_array(size).map_err(|e| fail(&mut env, e))?;
            let stream = env.new_global_ref(stream).map_err(|e| fail(&mut env, e))?;
            let buffer = env.new_global_ref(buffer).map_err(|e| fail(&mut env, e))?;
            (stream, buffer, size)
        };
        Ok(Self {
            vm,
            stream,
            buffer,
            size,
        })
    }
}

impl std::io::Read for UriReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let io = |e: String| std::io::Error::other(e);
        let mut env = self
            .vm
            .attach_current_thread_permanently()
            .map_err(|e| io(e.to_string()))?;
        let want = (out.len().min(self.size as usize)) as i32;
        // Safety: the global reference holds a byte[] (made in `open`).
        let array = unsafe { JByteArray::from_raw(self.buffer.as_obj().as_raw()) };
        let n = env
            .call_method(
                self.stream.as_obj(),
                "read",
                "([BII)I",
                &[JValue::Object(&array), JValue::Int(0), JValue::Int(want)],
            )
            .and_then(|v| v.i())
            .map_err(|e| io(fail(&mut env, e)))?;
        if n <= 0 {
            return Ok(0);
        }
        let n = n as usize;
        // Safety: u8 and i8 have the same layout.
        let target = unsafe { std::slice::from_raw_parts_mut(out.as_mut_ptr().cast::<i8>(), n) };
        env.get_byte_array_region(&array, 0, target)
            .map_err(|e| io(fail(&mut env, e)))?;
        std::mem::forget(array);
        Ok(n)
    }
}

impl Drop for UriReader {
    fn drop(&mut self) {
        if let Ok(mut env) = self.vm.attach_current_thread_permanently() {
            let _ = env.call_method(self.stream.as_obj(), "close", "()V", &[]);
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
        }
    }
}
