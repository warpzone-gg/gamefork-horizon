//! Friends and presence: while the game runs, P1's Warpzone account is online for its
//! friends and says it plays Horizon (unless the player chose "appear offline" in the
//! launcher, which the server keeps), and the game knows which friends are online and
//! what they play (shown in Play with Friends and the warp menu).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use warpzone_core::client::Event;

/// A friend as the game shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Friend {
    pub name: String,
    pub online: bool,
    /// The game id they play, when online and they say so.
    pub game: Option<String>,
}

/// The friend list is asked for again this often (presence changes also come as events).
const REFRESH: Duration = Duration::from_secs(60);

/// P1's presence, kept up by a background client until dropped.
pub struct Presence {
    stop: Arc<AtomicBool>,
    friends: Arc<Mutex<Vec<Friend>>>,
    player: Option<String>,
}

impl std::fmt::Debug for Presence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Presence")
            .field("player", &self.player)
            .finish()
    }
}

impl Presence {
    /// Online as `player`'s account (a player name; `None`: the machine's own identity).
    pub fn start(player: Option<String>) -> std::io::Result<Presence> {
        let stop = Arc::new(AtomicBool::new(false));
        let friends = Arc::new(Mutex::new(Vec::new()));
        let (s, f, p) = (stop.clone(), friends.clone(), player.clone());
        std::thread::Builder::new()
            .name("Warpzone presence".into())
            .spawn(move || run(p, f, s))?;
        Ok(Presence {
            stop,
            friends,
            player,
        })
    }

    /// The account it is online as.
    pub fn player(&self) -> Option<&str> {
        self.player.as_deref()
    }

    /// Friends, online ones first (each group by name).
    pub fn friends(&self) -> Vec<Friend> {
        let mut list = self.friends.lock().unwrap().clone();
        list.sort_by(|a, b| {
            b.online
                .cmp(&a.online)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        list
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn run(player: Option<String>, friends: Arc<Mutex<Vec<Friend>>>, stop: Arc<AtomicBool>) {
    let mut client = match crate::tunnel::new_client(player.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            log::warn!("Warpzone: no presence ({e})");
            return;
        }
    };
    client.set_presence(Some(crate::GAME_ID));
    let mut asked = Instant::now() - REFRESH;
    while !stop.load(Ordering::Relaxed) {
        if asked.elapsed() >= REFRESH {
            client.request_friends();
            asked = Instant::now();
        }
        client.poll();
        while let Some(e) = client.next_event() {
            match e {
                Event::Friends(list) => {
                    *friends.lock().unwrap() = list
                        .friends
                        .into_iter()
                        .map(|f| Friend {
                            name: f.username,
                            online: f.online,
                            game: f.game,
                        })
                        .collect();
                }
                Event::FriendPresence {
                    username,
                    online,
                    game,
                    ..
                } => update(&mut friends.lock().unwrap(), username, online, game),
                Event::FriendAccepted { .. } => asked = Instant::now() - REFRESH,
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Leaving: friends see that we stopped playing at once, not after the server's timeout.
    client.set_presence(None);
    let until = Instant::now() + Duration::from_millis(600);
    while Instant::now() < until {
        client.poll();
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn update(list: &mut Vec<Friend>, name: String, online: bool, game: Option<String>) {
    match list.iter_mut().find(|f| f.name == name) {
        Some(f) => {
            f.online = online;
            f.game = game;
        }
        None => list.push(Friend { name, online, game }),
    }
}

/// A game id as players know it: the catalog's name (the launcher's cache), else the id.
pub fn game_name(id: &str) -> String {
    if id == crate::GAME_ID {
        return "Minecraft".into();
    }
    warpzone_kit::warp::catalog::load()
        .into_iter()
        .find(|e| e.desc.id == id)
        .map_or_else(|| id.to_string(), |e| e.desc.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_events_update_the_list() {
        let mut list = vec![Friend {
            name: "Ann".into(),
            online: false,
            game: None,
        }];
        update(&mut list, "Ann".into(), true, Some("horizon".into()));
        update(&mut list, "Bob".into(), true, None);
        assert_eq!(list[0].game.as_deref(), Some("horizon"));
        assert!(list[1].online);
        assert_eq!(game_name("horizon"), "Minecraft");
    }
}

/// The presence of this game's P1, for the whole run.
static CURRENT: std::sync::Mutex<Option<Presence>> = std::sync::Mutex::new(None);

/// Be online as `player` (P1's player name) from now on; another name replaces the one
/// before (a rename). Nothing with Warpzone off or `HORIZON_NO_PRESENCE` set.
pub fn ensure(player: &str) {
    if !crate::enabled() || std::env::var_os("HORIZON_NO_PRESENCE").is_some() {
        return;
    }
    let mut current = CURRENT.lock().unwrap();
    if current.as_ref().and_then(Presence::player) == Some(player) {
        return;
    }
    *current = Presence::start(Some(player.to_string()))
        .map_err(|e| log::warn!("Warpzone: no presence ({e})"))
        .ok();
}

/// P1's friends (empty before the first answer, or without presence).
pub fn friends() -> Vec<Friend> {
    CURRENT
        .lock()
        .unwrap()
        .as_ref()
        .map(Presence::friends)
        .unwrap_or_default()
}

/// Stop being online (the game is ending): friends see it at once.
pub fn stop() {
    let p = CURRENT.lock().unwrap().take();
    if p.is_some() {
        drop(p);
        // The thread says goodbye within 0.6 s; give it the time.
        std::thread::sleep(Duration::from_millis(700));
    }
}
