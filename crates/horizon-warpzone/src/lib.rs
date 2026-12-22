//! Warpzone for Horizon (the Warpzone fork; nothing here is upstream Horizon).
//!
//! * [`accounts`]: the Warpzone accounts of this machine are the splitscreen profiles: every
//!   local player plays as one account, its name is the player name.
//! * [`tunnel`]: online play. A Horizon world is shared the way Open to LAN shares it: the
//!   integrated server listens on a loopback TCP port. A Warpzone room carries the bytes of
//!   every guest connection to that port over Warpzone's encrypted peer channel (direct, or
//!   relayed when NAT traversal fails), so neither the server nor the guest's client change.
//! * [`rooms`]: the room browser (open rooms of friends and public ones) and a shared
//!   world's visibility (unlisted, friends, public).
//! * [`options`]: each account's own options follow it to every device.
//! * [`worlds`]: P1's worlds (their progress) follow the account as cloud saves.
//! * [`common`]: the launcher's common settings (display mode, volumes, language).
//! * [`achievements`]: our own achievements, earned per seat (from vanilla advancements).
//! * [`presence`]: P1 is online for Warpzone friends; which friends are online.
//! * [`identity`]: a player's character in a world follows their account, not their name.
//! * [`saves`]: each account's own game folder (worlds, options); P1's decides.
//! * [`warp`]: warp mode (straight into the players' last world) and game switching.
//! * [`report`]: real faults (crashes) go to the project's fault queue, fire and forget.
//!
//! Game id on the Warpzone server: [`GAME_ID`].

pub mod accounts;
pub mod achievements;
pub mod common;
pub mod identity;
pub mod mods;
pub mod options;
pub mod party;
pub mod presence;
pub mod report;
pub mod rooms;
pub mod saves;
pub mod tunnel;
pub mod warp;
pub mod worlds;

pub use warpzone_core;
pub use warpzone_kit;

/// The game's id in the Warpzone catalog (`packaging/warpzone/horizon.toml`).
pub const GAME_ID: &str = "horizon";

/// Addresses of the form `warpzone:CODE` (a room's join code or id) join a Warpzone room
/// through the tunnel, as `friend:` joins a horizon-friends invite.
pub const ADDRESS_PREFIX: &str = "warpzone:";

/// Players a shared world takes when Warpzone is on: a Warpzone room's size, and the
/// integrated server's limit (vanilla's `IntegratedServer.MAX_PLAYERS` is 8).
pub const MAX_PLAYERS: usize = 16;

/// Whether Warpzone is used at all: on unless `HORIZON_WARPZONE=0`.
pub fn enabled() -> bool {
    std::env::var("HORIZON_WARPZONE").map_or(true, |v| v != "0")
}

/// This build's version, as rooms and reports name it.
pub fn version() -> &'static str {
    option_env!("HORIZON_WARPZONE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// A Warpzone account name as a Minecraft player name: Minecraft allows `A-Z a-z 0-9 _`,
/// Warpzone also `-`, which becomes `_`.
pub fn player_name(account_name: &str) -> String {
    account_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(16)
        .collect()
}

/// `--warpzone-join ROOM` / `--warpzone-code CODE` / `--warpzone-host` (and their
/// `WARPZONE_*` environment forms), as the launcher passes them.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Launch {
    /// Join this room (id, code or invite link).
    pub join: Option<String>,
    pub secret: Option<String>,
    /// Warpzone fork (0.2.23): watch the room in `join` as a spectator (the launcher's Watch,
    /// `WARPZONE_SPECTATE=1`).
    pub spectate: bool,
    /// Host: open the world to Warpzone as soon as P1 is in it.
    pub host: bool,
    /// `--warpzone-players ID,ID`: the local account ids in seat order (`primary` = the
    /// launcher's own player). Seat 1 plays as the first, not as the account used last.
    pub players: Vec<String>,
}

impl Launch {
    pub fn from_args<S: AsRef<str>>(args: &[S]) -> Self {
        let i = warpzone_core::launch::from_args(args);
        Self {
            join: i.join.or(i.code),
            secret: i.secret,
            // Warpzone fork: `--warpzone-spectate`, as the Android restart into a room passes it.
            spectate: i.spectate || args.iter().any(|a| a.as_ref() == "--warpzone-spectate"),
            host: i.host,
            players: players_arg(args),
        }
    }

    /// The account seat 1 plays as when the launcher named one (its player name).
    pub fn first_player(&self) -> Option<String> {
        self.players.first().and_then(|id| accounts::player_of(id))
    }

    /// The address the client connects to for `join` (`warpzone:ROOM`, `#SECRET` for an
    /// invite link's secret).
    pub fn join_address(&self) -> Option<String> {
        let watch = if self.spectate { tunnel::WATCH } else { "" };
        self.join.as_ref().map(|j| match &self.secret {
            Some(s) => format!("{ADDRESS_PREFIX}{watch}{j}#{s}"),
            None => format!("{ADDRESS_PREFIX}{watch}{j}"),
        })
    }

    /// The launcher's Warpzone arguments taken out of `args` (the game's own parser knows
    /// none of them), and what they ask for.
    pub fn split_args(args: Vec<String>) -> (Vec<String>, Launch) {
        let launch = Launch::from_args(&args);
        let mut rest = Vec::new();
        let mut it = args.into_iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--warpzone-join" | "--warpzone-code" => {
                    it.next();
                }
                // Warp mode is not one of Horizon's: its arguments are taken out, not refused.
                "--warpzone-players" | "--warpzone-handoff" => {
                    it.next();
                }
                "--warpzone-host" | "--warpzone-warp" | "--warpzone-spectate" => {}
                _ if a.starts_with("--warpzone-join=")
                    || a.starts_with("--warpzone-code=")
                    || a.starts_with("--warpzone-players=")
                    || a.starts_with("--warpzone-handoff=") => {}
                _ if warpzone_core::launch::parse_invite(&a).is_some() => {}
                _ => rest.push(a),
            }
        }
        (rest, launch)
    }
}

/// `--warpzone-players a,b` (or `=a,b`): the ids, trimmed, in order.
fn players_arg<S: AsRef<str>>(args: &[S]) -> Vec<String> {
    let mut value = None;
    let mut it = args.iter().map(|s| s.as_ref());
    while let Some(a) = it.next() {
        if a == "--warpzone-players" {
            value = it.next();
        } else if let Some(v) = a.strip_prefix("--warpzone-players=") {
            value = Some(v);
        }
    }
    value
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_names_become_player_names() {
        assert_eq!(player_name("Alex"), "Alex");
        assert_eq!(player_name("anna-k"), "anna_k");
        assert_eq!(player_name("abcdefghijklmnopq"), "abcdefghijklmnop");
    }

    #[test]
    fn launch_arguments() {
        let l = Launch::from_args(&["horizon", "--warpzone-join", "r_abc"]);
        assert_eq!(l.join.as_deref(), Some("r_abc"));
        assert_eq!(l.join_address().as_deref(), Some("warpzone:r_abc"));
        assert!(Launch::from_args(&["--warpzone-host"]).host);
        let (rest, l) = Launch::split_args(
            [
                "--name",
                "Alex",
                "--warpzone-code",
                "abc-def",
                "--world",
                "W",
            ]
            .map(String::from)
            .to_vec(),
        );
        assert_eq!(rest, ["--name", "Alex", "--world", "W"]);
        assert_eq!(l.join_address().as_deref(), Some("warpzone:ABCDEF"));
        // The launcher's player and warp arguments never reach the game's own parser.
        let (rest, l) = Launch::split_args(
            [
                "--warpzone-players",
                "primary, a1",
                "--warpzone-warp",
                "--warpzone-handoff=h.json",
                "--world",
                "W",
            ]
            .map(String::from)
            .to_vec(),
        );
        assert_eq!(rest, ["--world", "W"]);
        assert_eq!(l.players, ["primary", "a1"]);
    }

    #[test]
    fn launcher_seat_one_wins_over_the_account_used_last() {
        let home = std::env::temp_dir().join(format!("hz-wz-seat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        // SAFETY: the only test in this crate that touches the environment.
        unsafe { std::env::set_var("WARPZONE_HOME", &home) };
        let picked = accounts::create("Alpha").unwrap();
        let other = accounts::create("Beta").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        accounts::touch(&other.player);
        assert_eq!(
            accounts::default_player().as_deref(),
            Some(other.player.as_str())
        );
        let (_, l) = Launch::split_args(vec!["--warpzone-players".into(), picked.id.clone()]);
        assert_eq!(l.first_player().as_deref(), Some(picked.player.as_str()));
        let _ = std::fs::remove_dir_all(&home);
    }
}

/// The Android launcher's device key (`warpzone.identity`): this game plays as that player.
/// Call before anything reads the identity (`WARPZONE_HOME` set first).
///
/// The key's player name lives on the server: it is asked for now (at most `wait`), so this
/// very start already plays under it, and the account becomes the one P1 plays as (used
/// last), also over a name the game made up before the launcher handed its key over.
pub fn adopt_identity(seed_hex: &str, wait: std::time::Duration) -> std::io::Result<bool> {
    let changed = warpzone_core::launch::adopt_identity(seed_hex)?;
    accounts::learn_primary(wait);
    // Warpzone fork (save data per account): the launcher's player is the current player.
    let store = warpzone_core::accounts::Accounts::open();
    if let Err(e) = saves::set_active(&store, warpzone_core::accounts::PRIMARY) {
        log::warn!("Warpzone: the launcher's player not made current: {e}");
    }
    Ok(changed)
}
