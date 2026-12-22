//! Warpzone achievements, earned per seat: every local player (P1 and each splitscreen
//! player) earns them on their own Warpzone account, offline too (`warpzone_kit::
//! achievements` keeps a journal and sends it whenever a server answers).
//!
//! Most come from vanilla advancements a player completes (the client sees them in the
//! server's advancement updates, so single player, LAN, Warpzone rooms and other servers
//! alike), a few from Warpzone play itself. Ids, names and descriptions are our own
//! (`packaging/warpzone/horizon.toml`'s `[[achievements]]`), never Minecraft's titles.

use std::sync::OnceLock;
use warpzone_kit::achievements::Achievements;

/// Vanilla advancement → our achievement id.
pub const FROM_ADVANCEMENTS: &[(&str, &str)] = &[
    ("minecraft:story/root", "workbench"),
    ("minecraft:story/mine_stone", "stone-age"),
    ("minecraft:story/smelt_iron", "iron-ingot"),
    ("minecraft:story/obtain_armor", "suited-up"),
    ("minecraft:story/mine_diamond", "blue-gems"),
    ("minecraft:story/enchant_item", "enchanter"),
    ("minecraft:story/enter_the_nether", "nether"),
    ("minecraft:story/follow_ender_eye", "stronghold"),
    ("minecraft:end/root", "the-end"),
    ("minecraft:end/kill_dragon", "dragon"),
    ("minecraft:end/elytra", "wings"),
    ("minecraft:nether/obtain_blaze_rod", "blaze-rod"),
    ("minecraft:nether/summon_wither", "wither"),
    ("minecraft:adventure/kill_a_mob", "first-hunt"),
    ("minecraft:adventure/sleep_in_bed", "lights-out"),
    ("minecraft:adventure/trade", "fair-deal"),
    ("minecraft:husbandry/plant_seed", "green-thumb"),
    ("minecraft:husbandry/breed_an_animal", "family-farm"),
    ("minecraft:husbandry/tame_an_animal", "companion"),
];

/// Splitscreen: two or more players on this computer in one world.
pub const COUCH: &str = "couch-coop";
/// Joined a friend's world through a Warpzone room.
pub const ROOM_GUEST: &str = "room-guest";
/// Shared one's own world as a Warpzone room.
pub const ROOM_HOST: &str = "room-host";

/// Every id this game reports (the descriptor lists exactly these).
pub fn all_ids() -> Vec<&'static str> {
    let mut ids: Vec<&str> = FROM_ADVANCEMENTS.iter().map(|(_, id)| *id).collect();
    ids.extend([COUCH, ROOM_GUEST, ROOM_HOST]);
    ids
}

/// Our achievement for a vanilla advancement.
pub fn for_advancement(advancement: &str) -> Option<&'static str> {
    FROM_ADVANCEMENTS
        .iter()
        .find(|(a, _)| *a == advancement)
        .map(|(_, id)| *id)
}

fn session() -> &'static Achievements {
    static SESSION: OnceLock<Achievements> = OnceLock::new();
    SESSION.get_or_init(|| Achievements::open(crate::GAME_ID))
}

/// `player` (a player name, as each seat's options have it) earns `id` on its Warpzone
/// account. Nothing for a player with no account here (an offline profile) or with
/// Warpzone off. `true` the first time on this machine.
pub fn unlock(player: &str, id: &str) -> bool {
    if !crate::enabled() || std::env::var_os("HORIZON_NO_ACHIEVEMENTS").is_some() {
        return false;
    }
    let Some(account) = crate::accounts::find(player) else {
        return false;
    };
    match session().unlock(&account.id, id) {
        Ok(new) => {
            if new {
                log::info!("Warpzone: {player} earned the achievement {id}");
            }
            new
        }
        Err(e) => {
            log::warn!("Warpzone: achievement {id} for {player}: {e}");
            false
        }
    }
}

/// What `player`'s account has earned here (ids).
pub fn earned(player: &str) -> Vec<String> {
    let Some(account) = crate::accounts::find(player) else {
        return Vec::new();
    };
    session()
        .list(&account.id)
        .map(|l| l.into_iter().map(|u| u.id).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_valid() {
        let ids = all_ids();
        let set: std::collections::BTreeSet<_> = ids.iter().collect();
        assert_eq!(set.len(), ids.len());
        for id in ids {
            assert!(
                (1..=32).contains(&id.len())
                    && id
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-.".contains(c)),
                "{id}"
            );
        }
        assert_eq!(
            for_advancement("minecraft:story/mine_diamond"),
            Some("blue-gems")
        );
        assert_eq!(for_advancement("minecraft:recipes/misc/x"), None);
    }

    #[test]
    fn the_descriptor_lists_every_id() {
        let toml = include_str!("../../../packaging/warpzone/horizon.toml");
        let listed: Vec<&str> = toml
            .lines()
            .filter_map(|l| l.trim().strip_prefix("id = \""))
            .filter_map(|l| l.strip_suffix('"'))
            .filter(|id| *id != "horizon" && *id != "minecraft" && *id != "android-files")
            .collect();
        let mut want = all_ids();
        want.sort_unstable();
        let mut listed = listed;
        listed.sort_unstable();
        assert_eq!(listed, want);
    }
}
