//! Save data per account (Warpzone 0.3.24, 2026-11-06): every Warpzone account keeps its
//! own worlds, options and the rest of a Minecraft game folder in
//! `<warpzone home>/saves/<save id>/horizon/`, and the game runs in that folder. The primary
//! account decides which: seat 1's (P1's), else the machine's current player
//! (`<home>/accounts/active`, which the launcher's player switch sets). P1 picking another
//! account makes it the current player, so the launcher and the next game follow.
//!
//! The layout is libwarpzone 0.3.24's (`wz_accounts_save_dir`, `wz_accounts_active`,
//! `wz_accounts_adopt_legacy_saves`), written here for the warpzone-core this fork links
//! (older, without them): the save id is the first 16 hex digits of the account's public key,
//! and the folder that played before this (one for everybody) goes once, as a copy, to the
//! first account that starts (`saves/.legacy/horizon` remembers it).

use std::io;
use std::path::{Path, PathBuf};
use warpzone_core::accounts::{Accounts, LocalAccount};

/// What of an old shared game folder is a player's: worlds, options and the files Horizon
/// keeps beside them. Never the game's own files (the desktop game folder is the install).
const DIRS: &[&str] = &[
    "saves",
    "screenshots",
    "backups",
    "resourcepacks",
    "shaderpacks",
    "splitscreen",
    "config",
];

fn adoptable_file(name: &str) -> bool {
    matches!(name, "servers.dat" | "servers.dat_old" | "hotbar.nbt")
        || (name.starts_with("options") && name.ends_with(".txt"))
        || (name.starts_with("horizon-") && name.ends_with(".txt"))
        || (name.starts_with("warpzone-") && (name.ends_with(".txt") || name.ends_with(".json")))
}

/// An account's save id: the first 16 hex digits of its public key.
pub fn save_id(account: &LocalAccount) -> String {
    account.public_key.chars().take(16).collect()
}

fn active_file(store: &Accounts) -> PathBuf {
    store.home().join("accounts").join("active")
}

/// The machine's current player (a local id; `primary` when none was chosen, or the chosen one
/// is no longer on this machine).
pub fn active(store: &Accounts) -> String {
    let id = std::fs::read_to_string(active_file(store)).unwrap_or_default();
    let id = id.trim();
    if !id.is_empty() && store.get(id).is_ok() {
        id.to_owned()
    } else {
        "primary".to_owned()
    }
}

/// `id` is the machine's current player from now on.
pub fn set_active(store: &Accounts, id: &str) -> io::Result<()> {
    if active(store) == id {
        return Ok(());
    }
    let path = active_file(store);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, id)?;
    std::fs::rename(&tmp, &path)
}

/// The save folder of account `id` for this game (created).
pub fn dir(store: &Accounts, id: &str) -> io::Result<PathBuf> {
    let account = store.get(id).map_err(io::Error::other)?;
    let sid = save_id(&account);
    if sid.len() != 16 || !sid.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(io::Error::other(format!("account {id} has no key")));
    }
    let dir = store.home().join("saves").join(sid).join(crate::GAME_ID);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// The old shared folder `legacy` goes to account `id` as a copy, once for this machine (the
/// first account that starts gets it). True when something was copied.
pub fn adopt_legacy(store: &Accounts, id: &str, legacy: &Path) -> io::Result<bool> {
    let marker = store
        .home()
        .join("saves")
        .join(".legacy")
        .join(crate::GAME_ID);
    if marker.exists() {
        return Ok(false);
    }
    let dest = dir(store, id)?;
    if same(legacy, &dest) {
        return Ok(false);
    }
    let Ok(entries) = std::fs::read_dir(legacy) else {
        return Ok(false);
    };
    let mut copied = false;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let ty = e.file_type()?;
        let wanted = if ty.is_dir() {
            DIRS.contains(&name.as_str())
        } else {
            ty.is_file() && adoptable_file(&name)
        };
        if wanted {
            copy(&e.path(), &dest.join(&name), &dest)?;
            copied = true;
        }
    }
    if copied {
        if let Some(d) = marker.parent() {
            std::fs::create_dir_all(d)?;
        }
        let account = store.get(id).map_err(io::Error::other)?;
        std::fs::write(&marker, save_id(&account))?;
    }
    Ok(copied)
}

fn same(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// `inner` is `outer` or inside it.
fn within(inner: &Path, outer: &Path) -> bool {
    matches!((inner.canonicalize(), outer.canonicalize()), (Ok(i), Ok(o)) if i.starts_with(&o))
}

/// `from` to `to`, recursively; files already at `to` stay as they are. A folder in `from`
/// that holds `avoid` (the Warpzone home's `saves/` when it is the old folder's) is left out.
fn copy(from: &Path, to: &Path, avoid: &Path) -> io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)?.flatten() {
            let p = e.path();
            if p.is_dir() && within(avoid, &p) {
                continue;
            }
            copy(&p, &to.join(e.file_name()), avoid)?;
        }
        Ok(())
    } else if to.exists() {
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

/// The primary account's player name when no seat chose one: the machine's current player,
/// if it has a name.
pub fn current_player() -> Option<String> {
    if !crate::enabled() {
        return None;
    }
    let store = Accounts::open();
    let id = active(&store);
    crate::accounts::list()
        .into_iter()
        .find(|a| a.id == id)
        .map(|a| a.player)
}

/// Warpzone fork (2026-11-20): the player whose game folder this run plays in when it is not
/// P1's (warp found the set's world in another seat's folder); P1's own files stay in P1's
/// folder (`--player-dir`).
static GUEST_FOLDER: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// This run plays in `player`'s game folder, not P1's (`None`: P1's again).
pub fn set_folder_player(player: Option<String>) {
    *GUEST_FOLDER.lock().unwrap_or_else(|e| e.into_inner()) = player;
}

/// The player whose game folder (worlds) this run plays in: `p1`, unless warp moved it into
/// another seat's.
pub fn folder_player(p1: &str) -> String {
    GUEST_FOLDER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| p1.to_owned())
}

/// P1 plays as `player`: it becomes the machine's current player, the folder the game played
/// in before (`legacy`) is adopted once, and its save folder is returned.
pub fn enter(player: &str, legacy: &Path) -> Result<PathBuf, String> {
    let account =
        crate::accounts::find(player).ok_or_else(|| format!("no Warpzone account {player}"))?;
    let store = Accounts::open();
    if let Err(e) = set_active(&store, &account.id) {
        log::warn!("Warpzone: {player} not made the current player: {e}");
    }
    match adopt_legacy(&store, &account.id, legacy) {
        Ok(true) => log::info!(
            "Warpzone: the saves of {} are now {player}'s",
            legacy.display()
        ),
        Ok(false) => {}
        Err(e) => log::warn!("Warpzone: old saves not copied for {player}: {e}"),
    }
    dir(&store, &account.id).map_err(|e| format!("{player}'s save folder: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_account_has_its_own_folder_and_the_old_one_goes_to_the_first() {
        let home = std::env::temp_dir().join(format!("hz-saves-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let store = Accounts::at(&home);
        let a = store.create("Alpha").unwrap();
        let b = store.create("Beta").unwrap();
        assert_eq!(active(&store), "primary");
        set_active(&store, &a.id).unwrap();
        assert_eq!(active(&store), a.id);
        // libwarpzone's layout: the save id is the key's first 16 hex digits.
        let da = dir(&store, &a.id).unwrap();
        assert_eq!(
            da,
            home.join("saves").join(&a.public_key[..16]).join("horizon")
        );
        let db = dir(&store, &b.id).unwrap();
        assert_ne!(da, db);

        let legacy = home.join("old");
        std::fs::create_dir_all(legacy.join("saves/World")).unwrap();
        std::fs::write(legacy.join("saves/World/level.dat"), "w").unwrap();
        std::fs::write(legacy.join("options.txt"), "fov:0.5\n").unwrap();
        std::fs::write(legacy.join("horizon-client"), "binary").unwrap();
        std::fs::create_dir_all(legacy.join("prepared")).unwrap();
        assert!(adopt_legacy(&store, &a.id, &legacy).unwrap());
        assert!(da.join("saves/World/level.dat").is_file());
        assert!(da.join("options.txt").is_file());
        assert!(!da.join("horizon-client").exists() && !da.join("prepared").exists());
        // Once: the next account starts empty.
        assert!(!adopt_legacy(&store, &b.id, &legacy).unwrap());
        assert!(!db.join("saves").exists());
        // An account no longer here is not the current player.
        std::fs::write(home.join("accounts/active"), "deadbeef").unwrap();
        assert_eq!(active(&store), "primary");
        let _ = std::fs::remove_dir_all(&home);
    }
}
