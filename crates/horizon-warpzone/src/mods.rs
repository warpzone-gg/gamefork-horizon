//! Warpzone fork: Horizon's content mods (`.hmod`) from the Warpzone mod archive.
//!
//! The launcher's Mods tab keeps one active set per game (`<warpzone home>/mods/horizon/
//! active.lock.json`, descriptor `[mods] loads_active = true`); the game loads it at start,
//! in lockfile order, beside the mods of its own `horizon-mods/` folder. A shared world's room
//! carries the set's hash, and a guest whose loaded set differs installs the room's set and
//! starts again into the room with it ([`switch`]): content mods load only at start.
//!
//! The archive keeps each `.hmod` as it is (`install = "archive"`); Horizon reads the file.

use std::path::PathBuf;
use std::sync::OnceLock;
use warpzone_core::modstore::ModStore;
use warpzone_core::protocol::mods::Lockfile;

/// What the next start loads instead of the active set (written by [`switch`], read once).
const NEXT_START: &str = "horizon-next-start.json";

/// The mod set this process loaded at start.
#[derive(Debug, Default, Clone)]
pub struct Loaded {
    pub lockfile: Option<Lockfile>,
    /// The mods' `.hmod` files, in load order.
    pub paths: Vec<PathBuf>,
}

impl Loaded {
    pub fn hash(&self) -> Option<&str> {
        self.lockfile.as_ref().map(|l| l.hash.as_str())
    }
}

/// The store this game's mods are installed in.
pub fn store() -> ModStore {
    ModStore::new(crate::GAME_ID, false)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct NextStart {
    /// The set to load: a lockfile hash, `None` for no Warpzone mods at all.
    mods: Option<String>,
}

/// The Warpzone mods this process loads, decided once (the first call, before the content
/// loads): the set [`switch`] asked for, else the active set. A set that is not installed
/// completely loads nothing, with a warning.
pub fn loaded() -> &'static Loaded {
    static LOADED: OnceLock<Loaded> = OnceLock::new();
    LOADED.get_or_init(|| {
        if !crate::enabled() {
            return Loaded::default();
        }
        let store = store();
        let next = store.root.join(NEXT_START);
        let wanted = std::fs::read(&next)
            .ok()
            .and_then(|b| serde_json::from_slice::<NextStart>(&b).ok());
        let _ = std::fs::remove_file(&next);
        let active = store.active();
        let lock = match wanted {
            Some(NextStart { mods: None }) => None,
            Some(NextStart { mods: Some(h) }) => active.filter(|l| l.hash == h),
            None => active,
        };
        let Some(lock) = lock else {
            return Loaded::default();
        };
        match store.paths(&lock) {
            Ok(paths) => {
                log::info!(
                    "Warpzone: {} mod(s) from the archive: {}",
                    paths.len(),
                    lock.order.join(", ")
                );
                Loaded {
                    lockfile: Some(lock),
                    paths,
                }
            }
            Err(e) => {
                log::warn!("Warpzone: the active mods are not loaded: {e}");
                Loaded::default()
            }
        }
    })
}

/// Whether a room with the mod set `room` (its lockfile hash) needs other mods than these.
pub fn differs(room: Option<&str>) -> bool {
    loaded().hash() != room
}

/// How the game starts again into a room: `(join target, watch)`. Desktop builds replace the
/// process ([`restart_here`]); Android sets its own ([`set_restart`]).
pub type Restart = fn(&str, bool) -> std::io::Error;

static RESTART: OnceLock<Restart> = OnceLock::new();

/// Android: the activity starts the game again (its intent carries the room).
pub fn set_restart(hook: Restart) {
    let _ = RESTART.set(hook);
}

/// Install the room's mod set `room` (none: play without Warpzone mods), then start the game
/// again into the room `target` (as [`crate::tunnel::join`] takes it) with that set. Returns
/// only when that failed, or (Android) while the activity restarts.
pub fn switch(room: Option<&str>, target: &str) -> std::io::Error {
    let store = store();
    if let Some(hash) = room {
        log::info!("Warpzone: the room plays with the mod set {hash}: installing it");
        let api = match warpzone_core::accounts::Accounts::open().api(
            warpzone_core::accounts::PRIMARY,
            &warpzone_core::server_url(),
        ) {
            Ok(api) => api,
            Err(e) => return std::io::Error::other(e.to_string()),
        };
        let synced = api
            .lockfile(crate::GAME_ID, hash)
            .and_then(|lock| store.sync(&api, &lock, &mut |_, _| {}));
        if let Err(e) = synced {
            return std::io::Error::other(format!("The room's mods could not be installed: {e}"));
        }
    }
    let next = serde_json::to_vec(&NextStart {
        mods: room.map(String::from),
    })
    .unwrap_or_default();
    if let Err(e) = std::fs::create_dir_all(&store.root)
        .and_then(|()| std::fs::write(store.root.join(NEXT_START), next))
    {
        return e;
    }
    let (watch, target) = match target.strip_prefix(crate::tunnel::WATCH) {
        Some(t) => (true, t),
        None => (false, target),
    };
    log::info!("Warpzone: starting again with the room's mods");
    RESTART.get().copied().unwrap_or(restart_here)(target, watch)
}

/// Replace this process with the game started into the room `target` (`WARPZONE_JOIN`),
/// with the same arguments except the launcher's room arguments.
pub fn restart_here(target: &str, watch: bool) -> std::io::Error {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => return e,
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cmd = std::process::Command::new(exe);
    cmd.args(without_room_args(args))
        .env("WARPZONE_JOIN", target)
        .env("WARPZONE_SPECTATE", if watch { "1" } else { "0" })
        .env_remove("WARPZONE_HOST");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.exec()
    }
    #[cfg(not(unix))]
    {
        match cmd.spawn() {
            Ok(_) => std::process::exit(0),
            Err(e) => e,
        }
    }
}

/// `args` without the launcher's room arguments (join, code, host, invite links).
fn without_room_args(args: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--warpzone-join" | "--warpzone-code" => {
                it.next();
            }
            "--warpzone-host" => {}
            _ if a.starts_with("--warpzone-join=") || a.starts_with("--warpzone-code=") => {}
            _ if !a.starts_with("--") && warpzone_core::launch::parse_invite(&a).is_some() => {}
            _ => out.push(a),
        }
    }
    out
}

/// The loaded set, known to the server (a joiner fetches it by its hash). A host calls it
/// before it opens its room; the server keeps a lockfile once.
pub(crate) fn publish_loaded(account: &str) {
    let Some(lock) = loaded().lockfile.clone() else {
        return;
    };
    let api = match warpzone_core::accounts::Accounts::open()
        .api(account, &warpzone_core::server_url())
    {
        Ok(api) => api,
        Err(e) => {
            log::warn!("Warpzone: the room's mod set not published: {e}");
            return;
        }
    };
    if let Err(e) = api.put_lockfile(&lock) {
        log::warn!("Warpzone: the room's mod set not published: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restart_keeps_everything_but_the_room() {
        let args = [
            "--warpzone-players",
            "primary",
            "--warpzone-code",
            "ABCDEF",
            "--warpzone-host",
            "--world",
            "W",
            "--warpzone-join=r_1",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            without_room_args(args),
            ["--warpzone-players", "primary", "--world", "W"]
        );
    }
}
