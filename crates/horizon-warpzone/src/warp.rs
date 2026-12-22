//! Warp mode: the launcher's ⚡ Warp (`--warpzone-warp`), the title screen's Warp button, or
//! the common setting "start games in warp mode" drop the players straight into a world:
//! the one this set of players played last, else a new one with the same settings as last
//! time. ESC (START) in warp mode opens the warp menu (game/warp_menu.rs).
//!
//! The state is kept per player set (sorted account ids) under the synced key `_wz.warp`
//! of every player's account (`warpzone_kit::warp`), so whoever is here resumes, on any
//! machine whose saves have the world.
//!
//! Warpzone fork (2026-11-22): the launcher's main player (the first account) decides: the
//! world is always in their game folder, and the record is kept per set and main player
//! (`key_of`), so the same players with the same main player always continue the same world.

use serde_json::json;
use warpzone_kit::warp::{self as kit, KvStore, WarpState};

pub use kit::{MenuAction, WarpLaunch};

/// Whether this start warps: `--warpzone-warp` or a hand-off, else the launcher's "start
/// games in warp mode" for a start without Warpzone arguments (`WARPZONE_WARP=0` keeps the
/// menus, `=1` warps).
pub fn launch(args: &[String]) -> WarpLaunch {
    let mut all = vec![String::from("horizon")];
    all.extend(args.iter().cloned());
    if !crate::enabled() {
        return WarpLaunch::default();
    }
    let common = warpzone_kit::settings::common();
    WarpLaunch::from_args(&all).with_default(
        &all,
        common.warp_by_default,
        std::env::var("WARPZONE_WARP").ok().as_deref(),
    )
}

/// Where a set of players left off, as Horizon reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resume {
    /// The world folder in `saves/` of the main player's game folder to continue.
    pub world: Option<String>,
    /// The game mode a new world gets: `survival`, `creative` or `hardcore`.
    pub mode: String,
}

/// Warpzone fork (2026-11-22, Warpzone 0.3.56 "the main player decides the saves"): the
/// record's key players. The launcher's first account is the main player (`ids[0]`,
/// `WarpLaunch::main_player`); the same set with another main player is another record, so
/// a switch at the launcher's top follows that player's world. One player: the set itself.
fn key_of(ids: &[String]) -> Vec<String> {
    let mut key = ids.to_vec();
    if key.len() > 1 {
        key[0] = format!("main:{}", key[0]);
    }
    key
}

/// The save id (`saves::save_id`) of local account `id`.
fn save_id_of(store: &warpzone_core::accounts::Accounts, id: &str) -> Option<String> {
    store.get(id).ok().map(|a| crate::saves::save_id(&a))
}

fn stores(ids: &[String]) -> Vec<warpzone_core::sync::Store> {
    let accounts = warpzone_core::accounts::Accounts::open();
    ids.iter()
        .filter_map(|id| accounts.sync(id, crate::GAME_ID).ok())
        .collect()
}

/// The local account ids of a set of players (player names), unknown ones left out.
pub fn ids_of(players: &[String]) -> Vec<String> {
    players
        .iter()
        .filter_map(|p| crate::accounts::find(p))
        .map(|a| a.id)
        .collect()
}

/// What `ids` (local account ids, the main player first) played last: their record with this
/// main player, else (records from before 0.2.21 were per set only) the set's record when it
/// points into the main player's folder.
pub fn load(ids: &[String]) -> Option<Resume> {
    if ids.is_empty() {
        return None;
    }
    let stores = stores(ids);
    let refs: Vec<&dyn KvStore> = stores.iter().map(|s| s as &dyn KvStore).collect();
    if let Some(state) = kit::load_state(&refs, &key_of(ids)) {
        return Some(resume_of(state));
    }
    if ids.len() < 2 {
        return None;
    }
    let state = kit::load_state(&refs, ids)?;
    let main_save = save_id_of(&warpzone_core::accounts::Accounts::open(), &ids[0]);
    legacy_in_main_folder(&state, main_save.as_deref()).then(|| resume_of(state))
}

/// Whether a per-set record (before 0.2.21) is the main player's: its folder (`owner_save`)
/// is theirs, or it names none (it was seat 1's folder then; the caller checks the world is
/// in the main player's).
fn legacy_in_main_folder(state: &WarpState, main_save: Option<&str>) -> bool {
    match state.settings["owner_save"]
        .as_str()
        .filter(|s| !s.is_empty())
    {
        Some(owner) => main_save == Some(owner),
        None => true,
    }
}

fn resume_of(state: WarpState) -> Resume {
    Resume {
        world: state.save.filter(|s| !s.is_empty()),
        mode: state.mode,
    }
}

/// `ids` (the main player first) play `world`, a folder in `saves/` of the main player's game
/// folder, in `mode` now.
pub fn save(ids: &[String], world: &str, mode: &str) {
    if ids.is_empty() || !crate::enabled() {
        return;
    }
    let owner_save = save_id_of(&warpzone_core::accounts::Accounts::open(), &ids[0]);
    let state = WarpState {
        mode: mode.to_string(),
        settings: json!({ "owner_account": ids[0], "owner_save": owner_save }),
        save: Some(world.to_string()),
        updated_at: warpzone_kit::unix_now(),
    };
    let mut stores = stores(ids);
    let mut refs: Vec<&mut dyn KvStore> =
        stores.iter_mut().map(|s| s as &mut dyn KvStore).collect();
    if let Err(e) = kit::save_state(&mut refs, &key_of(ids), &state) {
        log::warn!("Warpzone: warp state not saved: {e}");
        return;
    }
    // Out to the server in the background, for the players' other machines.
    let _ = std::thread::Builder::new()
        .name("Warpzone warp sync".into())
        .spawn(move || {
            let accounts = warpzone_core::accounts::Accounts::open();
            for store in stores {
                if let Ok(api) = accounts.api(store.account(), &warpzone_core::server_url())
                    && let Err(e) = store.flush(&api)
                {
                    log::info!("Warpzone: warp state not sent yet: {e}");
                }
            }
        });
}

/// A folder name for a new warp world that `exists` does not have yet: "Warp World",
/// "Warp World 2"...
pub fn new_world_name(exists: impl Fn(&str) -> bool) -> String {
    let base = "Warp World";
    if !exists(base) {
        return base.into();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|n| !exists(n))
        .expect("a free name")
}

/// The games this machine can switch to with the same players, by name (a scan of the
/// disk: call it off the frame loop). Empty without a catalog (no launcher ran here).
pub fn switchable() -> Vec<kit::SwitchableGame> {
    let catalog = kit::catalog::load();
    let here = kit::local_availability(&catalog);
    kit::switchable_games(&here, &[], crate::GAME_ID)
}

/// Warp the players (`ids` in seat order) into game `to` (the launcher installs it when
/// needed). The caller quits once this returned `Ok`.
pub fn switch_to(to: &str, ids: &[String]) -> Result<(), String> {
    let players = ids
        .iter()
        .enumerate()
        .map(|(seat, id)| kit::HandoffPlayer {
            account: id.clone(),
            device: if seat == 0 {
                "keyboard".into()
            } else {
                String::new()
            },
            seat: seat as u32,
        })
        .collect();
    kit::switch_to(crate::GAME_ID, to, players, None)
        .map(|s| {
            log::info!(
                "Warpzone: warping to {to} (hand-off {}, launcher: {})",
                s.handoff.display(),
                s.via_launcher
            );
        })
        .map_err(|e| e.to_string())
}

/// The warp menu's keyboard and controller bindings in the player's language (the kit's).
pub fn binding_text(action: MenuAction) -> String {
    kit::binding(action).text()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_warp_worlds_get_free_names() {
        assert_eq!(new_world_name(|_| false), "Warp World");
        let taken = ["Warp World", "Warp World 2"];
        assert_eq!(new_world_name(|n| taken.contains(&n)), "Warp World 3");
    }

    #[test]
    fn a_player_set_resumes_its_own_world() {
        let home = std::env::temp_dir().join(format!("hz-wz-warp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let accounts = warpzone_core::accounts::Accounts::at(&home);
        let a = accounts.create("Alpha").unwrap().id;
        let b = accounts.create("Beta").unwrap().id;
        let open = |ids: &[String]| -> Vec<warpzone_core::sync::Store> {
            ids.iter()
                .map(|id| accounts.sync(id, crate::GAME_ID).unwrap())
                .collect()
        };
        let save_in = |ids: &[String], world: &str| {
            let mut s = open(ids);
            let mut r: Vec<&mut dyn KvStore> =
                s.iter_mut().map(|s| s as &mut dyn KvStore).collect();
            let state = WarpState {
                mode: "creative".into(),
                settings: json!({}),
                save: Some(world.into()),
                updated_at: 5,
            };
            kit::save_state(&mut r, ids, &state).unwrap();
        };
        let load_in = |ids: &[String]| {
            let s = open(ids);
            let r: Vec<&dyn KvStore> = s.iter().map(|s| s as &dyn KvStore).collect();
            kit::load_state(&r, ids).and_then(|s| s.save)
        };
        save_in(&[a.clone()], "Solo");
        save_in(&[a.clone(), b.clone()], "Together");
        assert_eq!(load_in(&[a.clone()]).as_deref(), Some("Solo"));
        // Seat order does not matter, and B alone has played nothing yet.
        assert_eq!(
            load_in(&[b.clone(), a.clone()]).as_deref(),
            Some("Together")
        );
        assert_eq!(load_in(&[b]), None);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Warpzone fork (2026-11-22): the same set with another main player is another record;
    /// an old per-set record counts only when it is in the main player's folder.
    #[test]
    fn the_main_player_decides_the_world() {
        let (a, b) = (String::from("aaaa"), String::from("bbbb"));
        assert_eq!(key_of(&[a.clone()]), [a.clone()]);
        let ab = kit::player_set_key(&key_of(&[a.clone(), b.clone()]));
        let ba = kit::player_set_key(&key_of(&[b.clone(), a.clone()]));
        assert_ne!(ab, ba);
        assert_ne!(ab, kit::player_set_key(&[a.clone(), b.clone()]));
        let old = |owner: serde_json::Value| WarpState {
            mode: "survival".into(),
            settings: owner,
            save: Some("Together".into()),
            updated_at: 1,
        };
        assert!(legacy_in_main_folder(
            &old(json!({"owner_save": "sa"})),
            Some("sa")
        ));
        assert!(!legacy_in_main_folder(
            &old(json!({"owner_save": "sb"})),
            Some("sa")
        ));
        assert!(legacy_in_main_folder(&old(json!({})), Some("sa")));
    }
}
