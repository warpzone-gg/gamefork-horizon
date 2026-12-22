//! Warpzone fork: Horizon on Android.
//!
//! `gg.warpzone.horizon.HorizonActivity` (a `NativeActivity`, packaging/warpzone/android)
//! loads `libhorizon_android.so`; `android_main` below is the whole entry point. It points the
//! game at the app's own folders, takes the Warpzone launcher's extras, imports the game files
//! when a zip of them was opened with the app, and runs the game.
//!
//! The APK carries none of Minecraft's files. The player's PC prepares them from their own
//! Minecraft (`horizon-client --export-android` writes the zip), and the zip reaches the
//! device through Warpzone's "Send to my other devices", a USB cable or anything else; the
//! player opens it with Horizon from the Files app. Until then the app says how.
#![cfg(target_os = "android")]

mod import;
mod intent;
mod screen;

use std::path::{Path, PathBuf};

use android_activity::AndroidApp;

/// The activity: called by `android-activity` on its own thread, before any other Horizon
/// thread exists.
#[allow(improper_ctypes_definitions)]
#[unsafe(no_mangle)]
pub extern "C" fn android_main(app: AndroidApp) {
    let home = app
        .internal_data_path()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/data/local/tmp/horizon"));
    let external = app.external_data_path().map(PathBuf::from);
    say(&format!("Horizon: data folder {}", home.display()));
    let _ = std::fs::create_dir_all(&home);

    let _ = intent::APP.set(app.clone());
    horizon_client::android::on_first_frame(intent::hide_loading);
    // Warpzone fork: a room with other mods starts the game again through the activity.
    horizon_warpzone::mods::set_restart(intent::restart_into);
    let launch = intent::read(&app).unwrap_or_else(|e| {
        say(&format!("Horizon: cannot read the start intent: {e}"));
        intent::Launch::default()
    });
    let lang = intent::language(&app).unwrap_or_else(|_| "en".into());

    // Before any other thread reads the environment.
    unsafe {
        std::env::set_var("HORIZON_HOME", &home);
        std::env::set_var("WARPZONE_HOME", home.join("warpzone"));
        std::env::set_var("HORIZON_NO_DISCORD", "1");
        // Warpzone fork: threads that compile pipelines (post effects, shader packs) need room
        // for the GPU driver's compiler: Adreno's overflowed 2 MiB (SIGSEGV on start, 0.2.19).
        std::env::set_var("RUST_MIN_STACK", (16usize << 20).to_string());
        std::env::set_var("HORIZON_ARGS", launch.args.join("\u{1f}"));
        // Warpzone fork: the phone's language for the first start (sys-locale has none here).
        std::env::set_var("HORIZON_SYSTEM_LANGUAGE", &lang);
        // `available_parallelism` reads the cgroup's CPU quota under /sys/fs/cgroup, which
        // SELinux denies apps (a logcat denial per call); the affinity mask answers the same.
        if let Some(cpus) = affinity_cpus() {
            std::env::set_var("HORIZON_WORKER_THREADS", cpus.to_string());
        }
        if let Some(server) = &launch.server {
            std::env::set_var("WARPZONE_SERVER", server);
        }
    }
    let _ = std::env::set_current_dir(&home);
    handheld_defaults(&home);
    // Warpzone fork: the last run's native crash, noted by HorizonActivity.noteNativeCrash.
    let crash = home.join("native-crash.txt");
    if let Ok(text) = std::fs::read_to_string(&crash) {
        let _ = std::fs::remove_file(&crash);
        say("Horizon: reporting how the previous run ended");
        horizon_warpzone::report::fault(
            "Android: abnormal end (previous run)",
            &text,
            std::time::Duration::ZERO,
        );
    }

    // Warpzone fork: launcher 0.3.26+ passes all its players (the game's account list is
    // exactly theirs); older launchers only the current one's key.
    let players = launch
        .players
        .as_deref()
        .map(horizon_warpzone::accounts::parse_launcher_players)
        .filter(|p| !p.is_empty());
    let wait = std::time::Duration::from_secs(3);
    let adopted = if let Some(players) = &players {
        Some(horizon_warpzone::accounts::adopt_launcher_players(
            players, wait,
        ))
    } else {
        launch
            .identity
            .as_deref()
            .map(|seed| horizon_warpzone::adopt_identity(seed, wait))
    };
    if let Some(adopted) = adopted {
        // Its name comes from the launcher or the server: this start already plays under it.
        match adopted {
            Ok(changed) => say(&format!(
                "Warpzone: launcher identity adopted (changed: {changed}, players: {})",
                players.as_ref().map_or(1, Vec::len)
            )),
            Err(e) => say(&format!("Warpzone: launcher identity refused: {e}")),
        }
        // The names this game made up before the launcher's player arrived go.
        horizon_warpzone::accounts::drop_made_up();
    }

    let target = import::target(&home);
    let text = screen::Text::new(&lang);
    // A zip opened with the app (Files: VIEW or share), else one an `adb push` put into the
    // app's external folder.
    let source = launch.zip.clone().map(import::Source::Uri).or_else(|| {
        external
            .as_deref()
            .and_then(import::pushed_zip)
            .map(import::Source::File)
    });
    if let Some(source) = source {
        say(&format!("Horizon: importing game files from {source:?}"));
        let job = import::start(app.clone(), source, target.clone());
        screen::run(&app, &text, screen::Mode::Import(job));
    }

    let Some(resources) = find_resources(&target, external.as_deref()) else {
        say("Horizon: no game files yet; showing how to get them");
        // Warpzone fork: files an older preparer made (this update needs new ones) say so.
        let text = if outdated(&target, external.as_deref()) {
            text.outdated()
        } else {
            text
        };
        screen::run(&app, &text, screen::Mode::Missing);
        // The screen returns only when the activity goes away.
        std::process::exit(0);
    };
    say(&format!("Horizon: resources {}", resources.display()));
    unsafe { std::env::set_var("HORIZON_RESOURCES", &resources) };

    if !horizon_client::android::set_app(app.clone()) {
        say("Horizon: the activity was already handed over");
        return;
    }
    watchdog();
    // The desktop's start: log, crash reporter, mod hooks, then the game.
    horizon_game::main();
    // A NativeActivity's process outlives android_main; winit's event loop cannot be built a
    // second time in it, so the next start must be a new process.
    // Warpzone fork: `_exit`, not `exit`: the C exit handlers tear down mutexes the Java UI's
    // threads (hwui) still lock, and the process ended in SIGABRT. The game has saved by now.
    unsafe { libc::_exit(0) };
}

/// Warpzone fork: the settings a phone runs at 60 frames per second
/// (`Settings::apply_handheld_defaults`), put into `options.txt` once per profile
/// version: a fresh install and one that still has the desktop's defaults get them, and
/// what the player changes later stays.
fn handheld_defaults(home: &Path) {
    const VERSION: &str = "1";
    let marker = home.join("warpzone-handheld-defaults.txt");
    if std::fs::read_to_string(&marker).is_ok_and(|v| v.trim() == VERSION) {
        return;
    }
    let path = home.join("options.txt");
    let mut settings = horizon_client::settings::Settings::load(&path);
    settings.apply_handheld_defaults();
    settings.save(&path);
    match std::fs::write(&marker, VERSION) {
        Ok(()) => say("Horizon: handheld graphics defaults applied"),
        Err(e) => say(&format!(
            "Horizon: handheld defaults marker not written: {e}"
        )),
    }
}

/// Warpzone fork (a report of "sometimes only a black screen and nothing else"): a game
/// in the foreground that has drawn nothing for [`BLACK_FOR`] (no first frame yet, or none
/// since it came back) reports what it was doing, once per stall, with the log's last lines.
fn watchdog() {
    const BLACK_FOR: std::time::Duration = std::time::Duration::from_secs(60);
    let spawned = std::thread::Builder::new()
        .name("black-watchdog".into())
        .stack_size(256 << 10)
        .spawn(|| {
            use std::sync::atomic::Ordering;
            let started = std::time::Instant::now();
            let tick = std::time::Duration::from_secs(1);
            let mut last = 0;
            let mut black = std::time::Duration::ZERO;
            let mut reported = false;
            loop {
                std::thread::sleep(tick);
                let drawn = horizon_client::gfx::FRAMES_DRAWN.load(Ordering::Relaxed);
                if drawn != last || horizon_client::android::in_background() {
                    last = drawn;
                    black = std::time::Duration::ZERO;
                    reported = false;
                    continue;
                }
                black += tick;
                if black < BLACK_FOR || reported {
                    continue;
                }
                reported = true;
                let first = horizon_client::android::first_frame_shown();
                say(&format!(
                    "Horizon: nothing drawn for {} s (first frame shown: {first})",
                    black.as_secs()
                ));
                let mut detail = format!(
                    "nothing drawn in the foreground for {} s; {} s since start; frames drawn \
                     before: {drawn}; loading overlay hidden: {first}\n{}\n{}\n\nlog:\n",
                    black.as_secs(),
                    started.elapsed().as_secs(),
                    device(),
                    memory(),
                );
                let lines = horizon_client::logging::recent_lines();
                for line in &lines[lines.len().saturating_sub(120)..] {
                    detail.push_str(line);
                    detail.push('\n');
                }
                horizon_warpzone::report::fault(
                    "Android: black screen (nothing drawn)",
                    &detail,
                    std::time::Duration::ZERO,
                );
            }
        });
    if let Err(e) = spawned {
        say(&format!("Horizon: no black-screen watchdog: {e}"));
    }
}

/// The phone, for reports.
fn device() -> String {
    let prop = |name: &str| {
        std::process::Command::new("getprop")
            .arg(name)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    };
    format!(
        "device: {} {}, Android {}, {}",
        prop("ro.product.manufacturer"),
        prop("ro.product.model"),
        prop("ro.build.version.release"),
        prop("ro.hardware")
    )
}

/// Free memory, for reports: a black screen after other big games may be memory.
fn memory() -> String {
    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let pick = |key: &str| {
        info.lines()
            .find(|l| l.starts_with(key))
            .map_or("?", |l| l[key.len()..].trim())
            .to_string()
    };
    let own = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let rss = own
        .lines()
        .find(|l| l.starts_with("VmRSS:"))
        .map_or("?", |l| l["VmRSS:".len()..].trim());
    format!(
        "memory: available {} of {}, swap free {}, this process {rss}",
        pick("MemAvailable:"),
        pick("MemTotal:"),
        pick("SwapFree:")
    )
}

/// The imported files, else a prepared folder pushed into the external folder (tests).
fn find_resources(target: &Path, external: Option<&Path>) -> Option<PathBuf> {
    candidates(target, external).into_iter().find(|dir| match readable(dir) {
        // Warpzone fork: only files this build's preparer made (its OUTPUT_VERSION); older
        // ones lack what the game now reads ("fluid_state_definitions Missing").
        Ok(()) if current(dir) => true,
        Ok(()) => {
            say(&format!("Horizon: skipping {}: prepared by an older preparer", dir.display()));
            false
        }
        Err(e) if dir.join("horizon-resources.json").exists() => {
            say(&format!("Horizon: skipping {}: {e}", dir.display()));
            false
        }
        Err(_) => false,
    })
}

/// Whether the prepared files in `dir` come from this build's preparer (`horizon-prepare.json`).
fn current(dir: &Path) -> bool {
    std::fs::read(dir.join(horizon_prepare::STAMP))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.get("output_version").and_then(serde_json::Value::as_u64))
        .is_some_and(|v| v >= u64::from(horizon_prepare::OUTPUT_VERSION))
}

/// Whether game files are there, but from an older preparer.
fn outdated(target: &Path, external: Option<&Path>) -> bool {
    candidates(target, external)
        .iter()
        .any(|dir| readable(dir).is_ok() && !current(dir))
}

/// Where the game files may be, in the order they are taken.
fn candidates(target: &Path, external: Option<&Path>) -> Vec<PathBuf> {
    let version = horizon_core::VANILLA_VERSION;
    let mut candidates = vec![target.to_path_buf()];
    if let Some(root) = external {
        candidates.push(root.join("horizon-client").join(version));
        candidates.push(root.join(version));
        candidates.push(root.join("prepared").join(version));
    }
    // Where the Warpzone setup on a computer copies them (readable once the app has storage
    // access, or as root: tests).
    candidates.push(PathBuf::from("/sdcard/Warpzone/Minecraft/prepared").join(version));
    // A folder the app can see but not read (the shared one without storage access) is
    // skipped (`find_resources`): taking it ended the game with "Permission denied (os error 13)".
    candidates
}

/// The marker file and every top-level folder of a prepared tree can actually be read.
fn readable(dir: &Path) -> std::io::Result<()> {
    use std::io::Read;
    std::fs::File::open(dir.join("horizon-resources.json"))?.read(&mut [0u8; 1])?;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            std::fs::read_dir(entry.path())?.next().transpose()?;
        }
    }
    Ok(())
}

/// The CPUs this process may run on.
fn affinity_cpus() -> Option<usize> {
    // Safety: a zeroed `cpu_set_t` is valid, and the call writes at most its size.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        if libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &mut set) != 0 {
            return None;
        }
        usize::try_from(libc::CPU_COUNT(&set))
            .ok()
            .filter(|&n| n > 0)
    }
}

/// logcat and stdout (an app's stdout goes nowhere on Android).
pub(crate) fn say(message: &str) {
    println!("{message}");
    use std::ffi::{CString, c_char, c_int};
    unsafe extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }
    let Ok(text) = CString::new(message) else {
        return;
    };
    // Safety: both are NUL-terminated strings that outlive the call.
    unsafe {
        __android_log_write(4, c"Horizon".as_ptr(), text.as_ptr());
    }
}
