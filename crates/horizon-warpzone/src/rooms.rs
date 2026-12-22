//! The room browser: open Warpzone rooms of this game (public ones, and friends-only rooms of
//! this account's friends), listed in the background while the Multiplayer screen is open,
//! and the visibility a shared world's room gets.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use warpzone_core::client::Event;
use warpzone_core::protocol::api::{RoomInfo, Visibility as WzVisibility};

/// Who sees a shared world's room in their browser.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Visibility {
    /// Nobody: friends join with the code or the invite link.
    #[default]
    Unlisted,
    /// The host's Warpzone friends (they join without a code).
    Friends,
    /// Everyone playing Horizon on Warpzone.
    Public,
}

impl Visibility {
    pub const ALL: [Visibility; 3] = [Self::Unlisted, Self::Friends, Self::Public];

    /// The next one, as a cycle button steps.
    pub fn next(self) -> Self {
        match self {
            Self::Unlisted => Self::Friends,
            Self::Friends => Self::Public,
            Self::Public => Self::Unlisted,
        }
    }

    /// The word stored in `horizon.txt` (`warpzoneVisibility`).
    pub fn key(self) -> &'static str {
        match self {
            Self::Unlisted => "unlisted",
            Self::Friends => "friends",
            Self::Public => "public",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.key() == s.trim())
    }

    pub(crate) fn wire(self) -> WzVisibility {
        match self {
            Self::Unlisted => WzVisibility::Unlisted,
            Self::Friends => WzVisibility::Friends,
            Self::Public => WzVisibility::Public,
        }
    }
}

/// A room as the Multiplayer list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Room {
    /// What to join (`warpzone:` + this): the room's id, with its server when it is elsewhere.
    pub id: String,
    /// The world's name (the host's metadata), else the room's generated name.
    pub world: String,
    pub host: String,
    pub players: u32,
    pub max_players: u32,
    /// Listed only for the host's friends.
    pub friends_only: bool,
    /// The host's game version label ("Java Edition 26.3, Horizon 0.3.0").
    pub version: String,
    /// Warpzone fork (0.2.23): spectators may watch it (`warpzone:watch:` + `id`).
    pub watchable: bool,
}

impl Room {
    fn from_info(r: RoomInfo) -> Self {
        let id = match &r.server {
            Some(server) => match warpzone_core::protocol::federation::authority(server) {
                Some(auth) => format!("{auth}/{}", r.id),
                None => r.id.clone(),
            },
            None => r.id.clone(),
        };
        Self {
            world: r
                .metadata
                .get("world")
                .cloned()
                .filter(|w| !w.trim().is_empty())
                .unwrap_or(r.name),
            version: r.metadata.get("version").cloned().unwrap_or(r.game_version),
            id,
            host: r.host,
            players: r.players,
            max_players: r.max_players,
            friends_only: r.visibility == WzVisibility::Friends,
            watchable: r.spectators != warpzone_core::protocol::api::Spectators::Nobody,
        }
    }

    /// The line under the header: `World (Host, 2/16)`.
    pub fn summary(&self) -> String {
        format!(
            "{} ({}, {}/{})",
            self.world, self.host, self.players, self.max_players
        )
    }
}

/// How often the list is asked for again while the browser lives.
pub const REFRESH: Duration = Duration::from_secs(8);
/// How long one answer may take.
const ANSWER: Duration = Duration::from_secs(10);

/// Lists rooms in the background until dropped; `on_list` gets every fresh list.
pub struct Browser {
    stop: Arc<AtomicBool>,
}

impl Browser {
    /// `player`: the account to list as (friends-only rooms need its friends).
    pub fn start(
        player: Option<String>,
        on_list: impl FnMut(Vec<Room>) + Send + 'static,
    ) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let sp = stop.clone();
        std::thread::Builder::new()
            .name("Warpzone rooms".into())
            .spawn(move || browse(player, on_list, sp))?;
        Ok(Self { stop })
    }
}

impl std::fmt::Debug for Browser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Browser")
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn browse(player: Option<String>, mut on_list: impl FnMut(Vec<Room>), stop: Arc<AtomicBool>) {
    let mut client = match crate::tunnel::new_client(player.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            log::warn!("Warpzone: no room list ({e})");
            return;
        }
    };
    let mut asked: Option<Instant> = None;
    let mut next = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        if asked.is_none() && Instant::now() >= next {
            client.list_rooms(false);
            asked = Some(Instant::now());
        }
        client.poll();
        while let Some(e) = client.next_event() {
            match e {
                Event::RoomList(list) => {
                    let me = crate::GAME_ID;
                    let rooms = list
                        .into_iter()
                        .filter(|r| r.game == me)
                        .map(Room::from_info)
                        .collect();
                    on_list(rooms);
                    asked = None;
                    next = Instant::now() + REFRESH;
                }
                Event::Error { op, message, .. } if op == "list" => {
                    log::debug!("Warpzone: room list: {message}");
                    asked = None;
                    next = Instant::now() + REFRESH;
                }
                _ => {}
            }
        }
        if asked.is_some_and(|t| t.elapsed() > ANSWER) {
            asked = None;
            next = Instant::now() + REFRESH;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Keep the rooms of `fresh` in `shown`: rooms seen before keep their place (a list the
/// player is looking at does not jump), their numbers are updated, new ones are added at the
/// end. Rooms that closed stay until the screen closes, as vanilla's LAN list keeps its worlds.
pub fn merge(shown: &mut Vec<Room>, fresh: Vec<Room>) {
    for room in fresh {
        match shown.iter_mut().find(|r| r.id == room.id) {
            Some(r) => *r = room,
            None => shown.push(room),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(id: &str, players: u32) -> Room {
        Room {
            id: id.into(),
            world: "W".into(),
            host: "Alex".into(),
            players,
            max_players: 16,
            friends_only: false,
            version: String::new(),
            watchable: false,
        }
    }

    #[test]
    fn visibility_cycles_and_round_trips() {
        let mut v = Visibility::default();
        assert_eq!(v, Visibility::Unlisted);
        for _ in 0..3 {
            assert_eq!(Visibility::from_key(v.key()), Some(v));
            v = v.next();
        }
        assert_eq!(v, Visibility::Unlisted);
        assert_eq!(Visibility::from_key("nonsense"), None);
    }

    #[test]
    fn merged_rooms_keep_their_place() {
        let mut shown = vec![room("a", 1), room("b", 1)];
        merge(&mut shown, vec![room("c", 1), room("b", 3)]);
        let ids: Vec<_> = shown.iter().map(|r| (r.id.as_str(), r.players)).collect();
        assert_eq!(ids, [("a", 1), ("b", 3), ("c", 1)]);
    }

    #[test]
    fn a_listed_room_shows_its_world_and_server() {
        let json = r#"{"id":"k3x9q2m7ab","game":"horizon","game_version":"0.3.0","name":"Alex's world","host":"Alex","players":2,"max_players":16,"visibility":"friends","entry":"open","audience":{},"ranked":false,"staged":false,"metadata":{"world":"Island"},"members":["Alex"],"created":0,"server":"https://b.example.org/"}"#;
        let info: RoomInfo = serde_json::from_str(json).unwrap();
        let r = Room::from_info(info);
        assert_eq!(r.id, "b.example.org/k3x9q2m7ab");
        assert_eq!(r.summary(), "Island (Alex, 2/16)");
        assert!(r.friends_only);
    }
}
