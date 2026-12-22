//! Which character a Warpzone player has in a world: a UUID made from their Warpzone account,
//! never from their name (the same account always resumes the same
//! character, whichever controller or seat it plays on, after a rename too).
//!
//! Vanilla's offline mode names a player `UUID.nameUUIDFromBytes("OfflinePlayer:" + name)`,
//! and a world keeps their character in `players/data/<uuid>.dat`. A Warpzone player gets
//! instead:
//!
//! * the server's account id, once the account is registered ([`of_account`]): the same on
//!   every device and seat, and for a guest who joins over a room (the room tells the host
//!   the guest's account, [`register_stream`]), so nobody can play another's character by
//!   taking their name;
//! * before that, the account's public key ([`of_key`]).
//!
//! These UUIDs are version 8 ([`is_warpzone`]): vanilla's offline ones are version 3,
//! Mojang's version 4. A world's earlier files under the player's key or offline name move
//! to the new UUID on their first join ([`Player::earlier`]).

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;

/// One Warpzone player's character: its UUID, and the UUIDs older builds (or the account
/// before its registration) kept it under, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Player {
    pub uuid: u128,
    pub earlier: Vec<u128>,
}

fn v8(text: &str) -> u128 {
    let hash = Sha256::digest(text.as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&hash[..16]);
    // RFC 9562: version 8 (vendor-specific), IETF variant.
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    u128::from_be_bytes(bytes)
}

/// The character of a registered Warpzone account (the server's account id).
pub fn of_account(account_id: i64) -> u128 {
    v8(&format!("warpzone-account:{account_id}"))
}

/// The character of an account the server has not registered yet (its public key, hex).
pub fn of_key(public_key: &str) -> u128 {
    v8(&format!("warpzone-key:{}", public_key.to_ascii_lowercase()))
}

/// Whether a UUID is a Warpzone player's ([`of_account`], [`of_key`]).
pub fn is_warpzone(uuid: u128) -> bool {
    (uuid >> 76) & 0xf == 8 && (uuid >> 62) & 0b11 == 0b10
}

/// The local Warpzone account playing under this player name (P1 or a splitscreen seat).
/// `offline` is vanilla's UUID for the name, which older builds saved the character under.
pub fn local(player: &str, offline: u128) -> Option<Player> {
    if !crate::enabled() {
        return None;
    }
    let all = warpzone_core::accounts::Accounts::open().list().ok()?;
    let a = all.into_iter().find(|a| {
        (a.username.is_some() || a.pending_name.is_some())
            && crate::player_name(a.display_name()).eq_ignore_ascii_case(player)
    })?;
    let key = (!a.public_key.is_empty()).then(|| of_key(&a.public_key));
    let uuid = a.account_id.map(of_account).or(key)?;
    let mut earlier: Vec<u128> = key.into_iter().filter(|k| *k != uuid).collect();
    earlier.push(offline);
    Some(Player { uuid, earlier })
}

/// Room guests' connections to the shared world's port, by the port the tunnel connected
/// from: their Warpzone account id and name, and whether they only watch.
static STREAMS: Mutex<Option<HashMap<u16, (i64, String, bool)>>> = Mutex::new(None);

/// Warpzone fork (0.2.23): the characters of the room's spectators (logged in through a
/// watcher's tunnel): spectator mode, never saved.
static WATCHING: Mutex<Vec<u128>> = Mutex::new(Vec::new());

/// The tunnel opened a connection to the world for a room guest (`local_port` is the
/// connection's own end, which the server sees as the guest's address). `watcher`: the guest
/// joined the room as a spectator.
pub fn register_stream(local_port: u16, account: i64, name: &str, watcher: bool) {
    let mut s = STREAMS.lock().unwrap_or_else(|e| e.into_inner());
    s.get_or_insert_with(HashMap::new)
        .insert(local_port, (account, name.to_owned(), watcher));
}

/// Whether the player with this UUID watches the world as a room's spectator: they play in
/// spectator mode and nothing of theirs is saved.
pub fn is_watching(uuid: u128) -> bool {
    WATCHING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&uuid)
}

/// The character of a room's spectator: apart from the account's own, so watching never
/// touches it.
pub fn of_watcher(account: i64, name: &str) -> u128 {
    v8(&format!(
        "warpzone-watch:{account}:{}",
        name.to_ascii_lowercase()
    ))
}

/// That connection closed.
pub fn unregister_stream(local_port: u16) {
    let mut s = STREAMS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = s.as_mut() {
        m.remove(&local_port);
    }
}

/// The room guest behind a connection to the world from `peer`, if it came through the
/// tunnel.
pub fn room_guest(peer: SocketAddr) -> Option<(i64, String)> {
    room_stream(peer).map(|(account, name, _)| (account, name))
}

fn room_stream(peer: SocketAddr) -> Option<(i64, String, bool)> {
    if !peer.ip().is_loopback() {
        return None;
    }
    let s = STREAMS.lock().unwrap_or_else(|e| e.into_inner());
    s.as_ref()?.get(&peer.port()).cloned()
}

/// A player logging in to a world without online mode: their Warpzone character, if they are
/// a Warpzone player. `memory`: a seat of this machine (splitscreen, P1); else a connection
/// from `peer`, which is a room guest when the tunnel opened it. A plain LAN guest stays a
/// vanilla offline player.
pub fn login(memory: bool, peer: SocketAddr, name: &str, offline: u128) -> Option<Player> {
    if !crate::enabled() {
        return None;
    }
    if memory {
        return local(name, offline);
    }
    let (account, account_name, watcher) = room_stream(peer)?;
    if watcher {
        let uuid = of_watcher(account, name);
        let mut w = WATCHING.lock().unwrap_or_else(|e| e.into_inner());
        if !w.contains(&uuid) {
            w.push(uuid);
        }
        return Some(Player {
            uuid,
            earlier: Vec::new(),
        });
    }
    // Warpzone fork (0.2.23): another name through the same guest's tunnel is a splitscreen
    // player at that guest's screen: a character of its own, not the guest's (which logged it
    // out: "You logged in from another location").
    let own =
        account_name.is_empty() || crate::player_name(&account_name).eq_ignore_ascii_case(name);
    Some(Player {
        uuid: if own {
            of_account(account)
        } else {
            of_seat(account, name)
        },
        earlier: vec![offline],
    })
}

/// The character of a splitscreen player at a room guest's screen: the guest's account and the
/// player's name (the host does not learn that player's own account).
pub fn of_seat(guest_account: i64, name: &str) -> u128 {
    v8(&format!(
        "warpzone-seat:{guest_account}:{}",
        name.to_ascii_lowercase()
    ))
}

/// The UUIDs a joining Warpzone player's character may still be saved under in a world, newest
/// first: for a local account its key (before registration) and its offline name; for anyone
/// else the offline name.
pub fn earlier(uuid: u128, name: &str, offline: u128) -> Vec<u128> {
    if !is_warpzone(uuid) {
        return Vec::new();
    }
    match local(name, offline) {
        Some(p) if p.uuid == uuid => p.earlier,
        _ => vec![offline],
    }
}

/// Whether `uuid` is a character of a Warpzone player other than `player` that the world may
/// name as its single player: a Warpzone UUID, or the offline UUID of another local account
/// (`offline_of` makes vanilla's offline UUID of a name). P1 then plays their own character
/// instead of taking over the one level.dat names.
pub fn someone_else(uuid: u128, player: &str, offline_of: impl Fn(&str) -> u128) -> bool {
    if !crate::enabled() {
        return false;
    }
    if is_warpzone(uuid) {
        return true;
    }
    crate::accounts::list()
        .iter()
        .any(|a| !a.player.eq_ignore_ascii_case(player) && offline_of(&a.player) == uuid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_and_key_uuids_are_stable_and_marked() {
        assert_eq!(of_account(42), of_account(42));
        assert_ne!(of_account(42), of_account(43));
        assert_eq!(of_key("ABCDEF"), of_key("abcdef"));
        assert!(is_warpzone(of_account(7)));
        assert!(is_warpzone(of_key("00ff")));
        // Vanilla's offline UUID of "Player" (version 3) and a Mojang UUID (version 4) are not.
        assert!(!is_warpzone(0xa01e3843_e521_3998_958a_f459800e4d11));
        assert!(!is_warpzone(0x069a79f4_44e9_4726_a5be_fca90e38aaf5));
    }

    #[test]
    fn a_room_guest_is_known_by_the_port_the_tunnel_connected_from() {
        let peer: SocketAddr = "127.0.0.1:50123".parse().unwrap();
        assert_eq!(room_guest(peer), None);
        register_stream(50123, 9, "Noor", false);
        assert_eq!(room_guest(peer), Some((9, "Noor".into())));
        assert_eq!(room_guest("192.168.1.5:50123".parse().unwrap()), None);
        let p = login(false, peer, "noor", 1).unwrap();
        assert_eq!(p.uuid, of_account(9));
        assert_eq!(p.earlier, vec![1]);
        // A splitscreen partner through Noor's tunnel: a character of its own, kept per name.
        let partner = login(false, peer, "Steve", 2).unwrap().uuid;
        assert!(partner != of_account(9) && is_warpzone(partner));
        assert_eq!(login(false, peer, "STEVE", 2).unwrap().uuid, partner);
        unregister_stream(50123);
        assert_eq!(room_guest(peer), None);
        assert_eq!(login(false, peer, "Noor", 1), None);
        // The same account watching: a character apart, in spectator mode.
        register_stream(50124, 9, "Noor", true);
        let w = login(false, "127.0.0.1:50124".parse().unwrap(), "Noor", 1).unwrap();
        assert!(w.uuid != of_account(9) && is_watching(w.uuid) && !is_watching(of_account(9)));
        unregister_stream(50124);
    }
}
