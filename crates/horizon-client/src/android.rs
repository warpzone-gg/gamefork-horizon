// Warpzone fork: from the closed upstream PR #3676 (Android port), brought up to date.
//! The Android activity this process runs in.
//!
//! winit builds its event loop from the `AndroidApp` that `NativeActivity`
//! handed to `android_main` (`crates/horizon-android`). That wrapper runs on
//! the main thread before anything else, stores it here, and the game loop
//! asks for it when it builds its event loop.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use winit::platform::android::activity::AndroidApp;

static APP: OnceLock<AndroidApp> = OnceLock::new();

/// Hands the activity over, once, before the event loop is built.
pub fn set_app(app: AndroidApp) -> bool {
    APP.set(app).is_ok()
}

/// The activity, when the wrapper handed it over.
pub fn app() -> Option<AndroidApp> {
    APP.get().cloned()
}

/// Warpzone fork: what runs once the game has presented its first frame (the activity's
/// loading overlay goes away: horizon-android). Black seconds before it felt broken.
static FIRST_FRAME: OnceLock<fn()> = OnceLock::new();

/// Sets the first-frame hook, once.
pub fn on_first_frame(hook: fn()) {
    let _ = FIRST_FRAME.set(hook);
}

/// Warpzone fork: set once the first frame was presented (`first_frame`).
static SHOWN: AtomicBool = AtomicBool::new(false);
/// Warpzone fork: the app is in the background (no window surface).
static BACKGROUND: AtomicBool = AtomicBool::new(false);

/// The game's first frame is on the screen.
pub fn first_frame() {
    SHOWN.store(true, Ordering::Relaxed);
    if let Some(hook) = FIRST_FRAME.get() {
        hook();
    }
}

/// Warpzone fork: whether a frame has been presented yet (the start watchdog in
/// horizon-android reports a start that never got there).
pub fn first_frame_shown() -> bool {
    SHOWN.load(Ordering::Relaxed)
}

/// Warpzone fork: the window's surface went away (true) or came back (false).
pub fn set_background(background: bool) {
    BACKGROUND.store(background, Ordering::Relaxed);
    crate::audio::SILENCED.store(background, Ordering::Relaxed);
}

/// Warpzone fork: the app is in the background.
pub fn in_background() -> bool {
    BACKGROUND.load(Ordering::Relaxed)
}
