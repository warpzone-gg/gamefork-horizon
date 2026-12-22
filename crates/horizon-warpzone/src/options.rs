//! Per-account options: the player's own options (key bindings, controls, chat, accessibility,
//! language; not this machine's graphics, window, sound device or volumes) follow their
//! Warpzone account to every device. Each `options.txt` a Warpzone account plays with is bound
//! to it ([`pull`], before the game reads it); every save queues the account's options for the
//! server ([`saved`], called by `Settings::save`), and the next start on another device merges
//! them into its own file. The newest change wins (settings, not progress: no question).
//!
//! Stored in the account's sync store for game [`crate::GAME_ID`] under key [`KEY`]: an object
//! `{"options": {"<key>": "<value as in options.txt>", ...}}`.

use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use warpzone_core::accounts::Accounts;
use warpzone_core::sync::{Choice, Store};

/// The sync key.
pub const KEY: &str = "options";

/// The `options.txt` keys that are the player's, not the machine's (vanilla's names). Key
/// bindings (`key_*`) are the player's too.
const PLAYER_KEYS: &[&str] = &[
    "advancedItemTooltips",
    "attackIndicator",
    "autoJump",
    "autoSuggestions",
    "backgroundForChatOnly",
    "bobView",
    "chatColors",
    "chatHeightFocused",
    "chatHeightUnfocused",
    "chatLineSpacing",
    "chatLinks",
    "chatLinksPrompt",
    "chatOpacity",
    "chatScale",
    "chatVisibility",
    "chatWidth",
    "damageTiltStrength",
    "darkMojangStudiosBackground",
    "darknessEffectScale",
    "directionalAudio",
    "discrete_mouse_scroll",
    "forceUnicodeFont",
    "fov",
    "fovEffectScale",
    "glintSpeed",
    "glintStrength",
    "hideLightningFlashes",
    "hideMatchedNames",
    "hideServerAddress",
    "hideSplashTexts",
    "highContrast",
    "highContrastBlockOutline",
    "invertXMouse",
    "invertYMouse",
    "japaneseGlyphVariants",
    "joinedFirstServer",
    "lang",
    "mainHand",
    "mouseSensitivity",
    "mouseWheelSensitivity",
    "musicFrequency",
    "musicToast",
    "narrator",
    "narratorHotkey",
    "onboardAccessibility",
    "onlyShowSecureChat",
    "operatorItemsTab",
    "panoramaScrollSpeed",
    "reducedDebugInfo",
    "rotateWithMinecart",
    "screenEffectScale",
    "showAutosaveIndicator",
    "showSubtitles",
    "skipMultiplayerWarning",
    "sprintWindow",
    "textBackgroundOpacity",
    "toggleAttack",
    "toggleCrouch",
    "toggleSprint",
    "toggleUse",
    "tutorialStep",
];

fn is_player_key(key: &str) -> bool {
    key.starts_with("key_") || PLAYER_KEYS.contains(&key)
}

/// The player's options in an `options.txt` text.
pub fn player_options(text: &str) -> Map<String, Value> {
    text.lines()
        .filter_map(|l| l.split_once(':'))
        .filter(|(k, _)| is_player_key(k))
        .map(|(k, v)| (k.to_owned(), Value::String(v.to_owned())))
        .collect()
}

/// `text` with the player's options `synced` in it: their lines replaced, missing ones added;
/// every other line (this machine's) as it was.
pub fn merge(text: &str, synced: &Map<String, Value>) -> String {
    let mut seen = Vec::new();
    let mut out: Vec<String> = text
        .lines()
        .map(|l| match l.split_once(':') {
            Some((k, _)) if is_player_key(k) => match synced.get(k).and_then(Value::as_str) {
                Some(v) => {
                    seen.push(k.to_owned());
                    format!("{k}:{v}")
                }
                None => l.to_owned(),
            },
            _ => l.to_owned(),
        })
        .collect();
    for (k, v) in synced {
        if let (true, false, Some(v)) = (is_player_key(k), seen.contains(k), v.as_str()) {
            out.push(format!("{k}:{v}"));
        }
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// Warpzone fork (save data per account): `to` (an account's `options.txt`) with this
/// machine's options from `from` (the one played with before here): graphics, window, sound
/// device and volumes stay with the machine when another account plays; the player's own stay
/// with `to`.
pub fn merge_machine(to: &str, from: &str) -> String {
    let machine: Vec<(&str, &str)> = from
        .lines()
        .filter_map(|l| l.split_once(':'))
        .filter(|(k, _)| !k.is_empty() && !is_player_key(k))
        .collect();
    let mut seen = Vec::new();
    let mut out: Vec<String> = to
        .lines()
        .map(|l| match l.split_once(':') {
            Some((k, _)) if !is_player_key(k) => match machine.iter().find(|(m, _)| *m == k) {
                Some((_, v)) => {
                    seen.push(k.to_owned());
                    format!("{k}:{v}")
                }
                None => l.to_owned(),
            },
            _ => l.to_owned(),
        })
        .collect();
    for (k, v) in machine {
        if !seen.iter().any(|s| s == k) {
            out.push(format!("{k}:{v}"));
        }
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// Warpzone fork: the machine's options of the game folder `from` go to the game folder `to`
/// (another account's): `options.txt`'s machine lines and Horizon's graphics settings.
pub fn carry_machine(from: &Path, to: &Path) {
    if from == to {
        return;
    }
    let Ok(old) = std::fs::read_to_string(from.join("options.txt")) else {
        return;
    };
    let path = to.join("options.txt");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let merged = merge_machine(&text, &old);
    if merged != text
        && let Err(e) = std::fs::write(&path, merged)
    {
        log::warn!("Warpzone: this machine's options not carried over: {e}");
    }
    let graphics = from.join("horizon-graphics.txt");
    if graphics.is_file() {
        let _ = std::fs::copy(&graphics, to.join("horizon-graphics.txt"));
    }
}

/// Which account each bound `options.txt` belongs to (local account ids).
fn bound() -> &'static Mutex<HashMap<PathBuf, String>> {
    static B: std::sync::OnceLock<Mutex<HashMap<PathBuf, String>>> = std::sync::OnceLock::new();
    B.get_or_init(Default::default)
}

fn store(id: &str) -> Option<Store> {
    Accounts::open().sync(id, crate::GAME_ID).ok()
}

fn synced(store: &Store) -> Option<Map<String, Value>> {
    match store.get(KEY).ok()?? {
        Value::Object(mut o) => match o.remove("options") {
            Some(Value::Object(m)) => Some(m),
            _ => None,
        },
        _ => None,
    }
}

/// The options file `path` is `player`'s (a Warpzone account): bring the account's options
/// from the server into it now (waiting at most `wait`; offline: the file as it is), and
/// send the file's later saves to the account. True when the file changed.
pub fn pull(player: &str, path: &Path, wait: Duration) -> bool {
    if !crate::enabled() {
        return false;
    }
    let Some(account) = crate::accounts::find(player) else {
        return false;
    };
    bound()
        .lock()
        .unwrap()
        .insert(path.to_path_buf(), account.id.clone());
    let Some(store) = store(&account.id) else {
        return false;
    };
    // Unregistered accounts have no server copy yet (and can't log in): local only.
    if account.registered {
        let s = store.clone();
        let job = crate::accounts::Job::spawn("Warpzone options", move || {
            let api = Accounts::open().api(s.account(), &warpzone_core::server_url())?;
            let r = s.fetch(&api)?;
            if r.pending.iter().any(|p| p.key == KEY) {
                s.resolve_key(KEY, Choice::Newest)?;
            }
            Ok::<_, warpzone_core::Error>(())
        });
        let start = std::time::Instant::now();
        loop {
            match job.poll() {
                Some(Ok(())) => break,
                Some(Err(e)) => {
                    log::info!("Warpzone: {player}'s options not fetched: {e}");
                    break;
                }
                None if start.elapsed() >= wait => {
                    log::info!("Warpzone: {player}'s options: no answer yet");
                    break;
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }
    let text = std::fs::read_to_string(path).unwrap_or_default();
    match synced(&store) {
        Some(remote) => {
            let merged = merge(&text, &remote);
            if merged != text {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Err(e) = std::fs::write(path, merged) {
                    log::warn!("Warpzone: {player}'s options not written: {e}");
                    return false;
                }
                log::info!("Warpzone: {player}'s options from their account");
                return true;
            }
            false
        }
        // Nothing on the account yet: this file's options become the account's (only once the
        // server was asked, so an offline first start never overrides another device's).
        None => {
            if !text.is_empty() {
                queue(&store, &text);
            }
            false
        }
    }
}

/// The options file `path` was saved with `text`: a bound one goes to its account.
pub fn saved(path: &Path, text: &str) {
    let Some(id) = bound().lock().unwrap().get(path).cloned() else {
        return;
    };
    if let Some(store) = store(&id) {
        queue(&store, text);
    }
}

fn queue(store: &Store, text: &str) {
    if !store.status().is_ok_and(|s| s.last_fetch.is_some()) {
        return;
    }
    let options = player_options(text);
    if synced(store).as_ref() == Some(&options) {
        return;
    }
    if let Err(e) = store.set_queued(KEY, json!({ "options": options })) {
        log::warn!("Warpzone: options not queued: {e}");
        return;
    }
    flush_soon(store.clone());
}

/// Send the store's journal in the background (one flush at a time; a save during one is
/// sent by the next save or start).
fn flush_soon(store: Store) {
    static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if RUNNING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("Warpzone sync".into())
        .spawn(move || {
            if let Ok(api) = Accounts::open().api(store.account(), &warpzone_core::server_url())
                && let Err(e) = store.flush(&api)
            {
                log::info!("Warpzone: options not sent yet: {e}");
            }
            RUNNING.store(false, std::sync::atomic::Ordering::Release);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_machines_options_stay_when_another_account_plays() {
        let before = "fov:0.25\nrenderDistance:12\nfullscreen:true\nsoundCategory_master:0.3\n";
        let other = "fov:0.0\nrenderDistance:6\nkey_key.jump:key.keyboard.j\n";
        assert_eq!(
            merge_machine(other, before),
            "fov:0.0\nrenderDistance:12\nkey_key.jump:key.keyboard.j\nfullscreen:true\nsoundCategory_master:0.3\n"
        );
        // A new account: the machine's options only.
        assert_eq!(
            merge_machine("", before),
            "renderDistance:12\nfullscreen:true\nsoundCategory_master:0.3\n"
        );
    }

    #[test]
    fn only_the_players_options_travel() {
        let desktop = "fov:0.25\nrenderDistance:12\nkey_key.jump:key.keyboard.space\nfullscreen:false\nlang:de_de\n";
        let synced = player_options(desktop);
        assert_eq!(synced.len(), 3);
        assert!(synced.contains_key("key_key.jump") && !synced.contains_key("renderDistance"));
        let deck = "fov:0.0\nrenderDistance:6\nfullscreen:true\nguiScale:3\n";
        assert_eq!(
            merge(deck, &synced),
            "fov:0.25\nrenderDistance:6\nfullscreen:true\nguiScale:3\nkey_key.jump:key.keyboard.space\nlang:de_de\n"
        );
        // A machine key that came from elsewhere is never written.
        let mut odd = synced.clone();
        odd.insert("renderDistance".into(), "32".into());
        assert!(!merge(deck, &odd).contains("renderDistance:32"));
    }
}
