//! The Warpzone accounts of this machine (`WARPZONE_HOME`, else the shared Warpzone home) as
//! Horizon players: one controller, one player, one account. P1 plays as the account used
//! last; every splitscreen player picks one on the profile page, and New Profile... makes a
//! new account (offline at first: Warpzone registers its name when the server is reachable).

use warpzone_core::accounts::{Accounts, RegisterOutcome};

/// One account as the game shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// The local id (`primary` or 8 hex digits): never shown.
    pub id: String,
    /// The account's name as it is (Warpzone's rule: 3-16 of `A-Z a-z 0-9 _ -`).
    pub name: String,
    /// The name it plays under ([`crate::player_name`]).
    pub player: String,
    pub registered: bool,
    /// The name was taken (or refused) when the server was asked: the player picks another.
    pub conflict: bool,
}

impl Account {
    fn of(a: warpzone_core::accounts::LocalAccount) -> Account {
        Account {
            name: a.display_name().to_owned(),
            player: crate::player_name(a.display_name()),
            registered: a.is_registered(),
            conflict: a.state() == warpzone_core::accounts::AccountState::NameConflict,
            id: a.id,
        }
    }
}

/// Work that needs the server, on a thread of its own: the game polls it every frame and
/// never waits for it.
pub struct Job<T>(std::sync::mpsc::Receiver<T>);

impl<T: Send + 'static> Job<T> {
    pub fn spawn(name: &str, f: impl FnOnce() -> T + Send + 'static) -> Job<T> {
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let _ = tx.send(f());
            });
        if let Err(e) = spawned {
            log::warn!("Warpzone: no thread for {name}: {e}");
        }
        Job(rx)
    }

    /// The answer, once (`None` while it runs; a job whose thread died never answers).
    pub fn poll(&self) -> Option<T> {
        self.0.try_recv().ok()
    }
}

fn store() -> Accounts {
    Accounts::open()
}

/// Every named account, used most recently first.
pub fn list() -> Vec<Account> {
    if !crate::enabled() {
        return Vec::new();
    }
    let mut all = store().list().unwrap_or_default();
    all.sort_by(|a, b| b.last_used.cmp(&a.last_used).then(a.id.cmp(&b.id)));
    all.into_iter()
        .filter(|a| a.username.is_some() || a.pending_name.is_some())
        .map(Account::of)
        .collect()
}

/// The account a player name belongs to.
pub fn find(player: &str) -> Option<Account> {
    list()
        .into_iter()
        .find(|a| a.player.eq_ignore_ascii_case(player))
}

/// The player name of the account with this local id (`primary` or 8 hex digits).
pub fn player_of(id: &str) -> Option<String> {
    list().into_iter().find(|a| a.id == id).map(|a| a.player)
}

/// P1's name when the game was given none: the account used last.
/// Warpzone fork (save data per account): the machine's current player first (the launcher's
/// player switch), else the account used last.
pub fn default_player() -> Option<String> {
    crate::saves::current_player().or_else(|| list().into_iter().next().map(|a| a.player))
}

/// A new account on this machine named `name` (a Minecraft player name).
pub fn create(name: &str) -> Result<Account, String> {
    let a = store().create(name).map_err(|e| e.to_string())?;
    Ok(Account::of(a))
}

/// Why a profile action failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Someone else has the name: pick another.
    Taken(String),
    /// The server does not allow the name (its rules), and why.
    Refused(String, String),
    /// The link code is wrong or has expired.
    BadCode,
    /// The server could not be reached.
    Offline,
    Other(String),
}

fn failure(e: warpzone_core::Error) -> Failure {
    match e {
        warpzone_core::Error::Network(_) => Failure::Offline,
        e => Failure::Other(e.to_string()),
    }
}

/// The account after an attempt to claim its name: taken and refused names are failures,
/// offline is not (the name is claimed later).
fn claimed(id: &str, r: warpzone_core::Result<RegisterOutcome>) -> Result<Account, Failure> {
    let a = store().get(id).map(Account::of).map_err(failure)?;
    match r.map_err(failure)? {
        RegisterOutcome::NameTaken => Err(Failure::Taken(a.name)),
        RegisterOutcome::NameRejected(why) => Err(Failure::Refused(a.name, why)),
        _ => Ok(a),
    }
}

/// The account `player` takes the name `name` instead of the one that was taken, and claims it
/// on the server (offline: later, as any new account). `Err` says why it can't (taken too).
pub fn rename(player: &str, name: &str) -> Job<Result<Account, Failure>> {
    let id = find(player).map(|a| a.id);
    let name = name.trim().to_owned();
    Job::spawn("Warpzone rename", move || {
        let id = id.ok_or_else(|| Failure::Other(format!("no Warpzone account {name}")))?;
        store().rename(&id, &name).map_err(failure)?;
        claimed(&id, store().register(&id, &warpzone_core::server_url()))
    })
}

/// `player`'s account claims its name on the server (already registered: at once). P1's
/// title screen asks for another name on `Failure::Taken`.
pub fn claim(player: &str) -> Job<Result<Account, Failure>> {
    let a = find(player);
    let player = player.to_owned();
    Job::spawn("Warpzone claim", move || {
        let a = a.ok_or_else(|| Failure::Other(format!("no Warpzone account {player}")))?;
        if a.registered {
            return Ok(a);
        }
        claimed(&a.id, store().register(&a.id, &warpzone_core::server_url()))
    })
}

/// A free-looking name instead of a taken one: `name` cut to 12 characters and 4 digits.
pub fn suggest(name: &str) -> String {
    let base: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(12)
        .collect();
    let base = if base.len() < 3 {
        "Player".into()
    } else {
        base
    };
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() ^ d.as_secs() as u32);
    format!("{base}{:04}", n % 10_000)
}

/// A link code made on another device adds that account here (a new profile).
pub fn link(code: &str) -> Job<Result<Account, Failure>> {
    let code: String = code.trim().to_owned();
    Job::spawn("Warpzone link", move || {
        let a = store()
            .link(&code, &warpzone_core::server_url())
            .map_err(|e| match e {
                warpzone_core::Error::Api {
                    status: 400..=499, ..
                } => Failure::BadCode,
                e => failure(e),
            })?;
        Ok(Account::of(a))
    })
}

/// A code that adds `player`'s account to another device (valid for minutes), and how many
/// seconds it lasts. An account whose name is not claimed yet claims it first.
pub fn link_code(player: &str) -> Job<Result<(String, u64), Failure>> {
    let id = find(player).map(|a| a.id);
    let player = player.to_owned();
    Job::spawn("Warpzone link code", move || {
        let id = id.ok_or_else(|| Failure::Other(format!("no Warpzone account {player}")))?;
        let server = warpzone_core::server_url();
        if !claimed(&id, store().register(&id, &server))?.registered {
            return Err(Failure::Offline);
        }
        let r = store().link_code(&id, &server).map_err(failure)?;
        Ok((r.code, r.expires_in))
    })
}

/// The player started playing as this account: first in the pickers next time.
pub fn touch(player: &str) {
    if let Some(a) = find(player) {
        let _ = store().touch(&a.id);
    }
}

/// The primary key (the one the Android launcher handed over): learn its name from the server
/// if it has none here yet, waiting at most `wait` (offline: the background reconcile names it
/// later), then make it the account used last.
pub fn learn_primary(wait: std::time::Duration) {
    use warpzone_core::accounts::PRIMARY;
    let named = |s: &Accounts| {
        s.get(PRIMARY)
            .is_ok_and(|a| a.username.is_some() || a.pending_name.is_some())
    };
    if !named(&store()) {
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("Warpzone identity".into())
            .spawn(move || {
                let r = store().register(PRIMARY, &warpzone_core::server_url());
                let _ = tx.send(r);
            });
        match rx.recv_timeout(wait) {
            Ok(Ok(r)) => log::info!("Warpzone: launcher identity: {r:?}"),
            Ok(Err(e)) => log::info!("Warpzone: launcher identity not named yet: {e}"),
            Err(_) => log::info!("Warpzone: launcher identity: no answer yet"),
        }
    }
    // Warpzone fork: still nameless (offline at the first start): a made-up name for now, so
    // the launcher's player is listed and plays as P1 (not an older account of this game); the
    // server's real name replaces it once online (`register` asks who the key is first).
    for attempt in 0..5u32 {
        if named(&store()) {
            break;
        }
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos())
            .wrapping_add(attempt * 7919);
        if let Err(e) = store().rename(PRIMARY, &format!("Player{:05}", n % 100_000)) {
            log::info!("Warpzone: launcher identity not named for now: {e}");
        }
    }
    let _ = store().touch(PRIMARY);
}

/// Warpzone fork (Android): the launcher's other players (`warpzone.players`: one entry per
/// player, the key's 64 hex digits, then optionally a space and the name the launcher knows).
/// Each becomes a local account here (id: its public key's first 8 hex digits), named at once
/// when the launcher gave the name (the background reconcile asks the server otherwise). Players
/// adopted from the launcher before and no longer in its list are removed again (their save
/// folders stay); the game's own accounts are never touched.
pub fn adopt_players(entries: &[String]) -> Vec<String> {
    adopt_players_in(&store(), entries)
}

fn adopt_players_in(store: &Accounts, entries: &[String]) -> Vec<String> {
    use warpzone_core::accounts::PRIMARY;
    use warpzone_core::identity::Identity;
    let marker = store.home().join("accounts").join("launcher-players");
    let before: Vec<String> = std::fs::read_to_string(&marker)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect();
    // The launcher's players as (key, name); entries that are no key are skipped.
    let players: Vec<(Identity, Option<&str>)> = entries
        .iter()
        .filter_map(|entry| {
            let mut parts = entry.trim().splitn(2, ' ');
            let seed = hex::decode(parts.next().unwrap_or_default())
                .ok()
                .and_then(|v| <[u8; 32]>::try_from(v).ok());
            if seed.is_none() {
                log::warn!("Warpzone: a launcher player that is not a key");
            }
            let name = parts.next().map(str::trim).filter(|n| !n.is_empty());
            Some((Identity::from_seed(seed?), name))
        })
        .collect();
    let keys: Vec<String> = players.iter().map(|(i, _)| i.public_hex()).collect();
    // Players that left the launcher first, so a newcomer may take a name they had.
    for a in store.list().unwrap_or_default() {
        if before.contains(&a.id) && !keys.contains(&a.public_key) {
            match store.remove(&a.id) {
                Ok(()) => log::info!("Warpzone: launcher player {} left the launcher", a.id),
                Err(e) => log::info!("Warpzone: launcher player {} not removed: {e}", a.id),
            }
        }
    }
    let mut adopted = Vec::new();
    for ((identity, name), public) in players.iter().zip(&keys) {
        let list = store.list().unwrap_or_default();
        if let Some(a) = list.iter().find(|a| &a.public_key == public) {
            if a.id != PRIMARY && before.contains(&a.id) {
                // Warpzone fork: one whose name clashed on the first pass (the primary still
                // had it) is named now.
                if let Some(name) = name
                    && a.username.is_none()
                    && a.pending_name.is_none()
                {
                    let _ = store.rename(&a.id, name);
                }
                adopted.push(a.id.clone());
            }
            continue;
        }
        let id: String = public.chars().take(8).collect();
        if list.iter().any(|a| a.id == id) {
            log::warn!("Warpzone: launcher player {id} clashes with a local account");
            continue;
        }
        let path = store.dir(&id).join("identity.key");
        if let Err(e) = std::fs::create_dir_all(store.dir(&id)).and_then(|()| identity.save(&path))
        {
            log::warn!("Warpzone: launcher player {id} not stored: {e}");
            continue;
        }
        // The index takes the new key on its next read (as a key a crash left behind).
        let _ = store.list();
        if let Some(name) = name
            && let Err(e) = store.rename(&id, name)
        {
            log::info!("Warpzone: launcher player {id} named later ({name}: {e})");
        }
        adopted.push(id);
    }
    let _ = std::fs::write(&marker, adopted.join("\n"));
    adopted
}

/// Warpzone fork (Android, launcher 0.3.26+): one entry of `warpzone.players`, the launcher's
/// players as JSON (`[{"seed", "name", "account_id", "server"}, …]`, the current one first).
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct LauncherPlayer {
    pub seed: String,
    #[serde(default)]
    pub name: Option<String>,
}

/// `warpzone.players` → the players with a key (an entry that is not one is skipped).
pub fn parse_launcher_players(json: &str) -> Vec<LauncherPlayer> {
    let entries: Vec<serde_json::Value> = serde_json::from_str(json).unwrap_or_else(|e| {
        log::warn!("Warpzone: warpzone.players is not a list: {e}");
        Vec::new()
    });
    entries
        .into_iter()
        .filter_map(|v| serde_json::from_value::<LauncherPlayer>(v).ok())
        .filter(|p| !p.seed.trim().is_empty())
        .collect()
}

/// Warpzone fork (Android): adopt the launcher's players (`warpzone.players`) instead of only
/// its current one (`warpzone.identity`): the first is the `primary` account (named at once
/// with the launcher's name), the others further accounts; players adopted before and no longer
/// in the launcher's list go. Returns whether the primary key changed.
pub fn adopt_launcher_players(
    players: &[LauncherPlayer],
    wait: std::time::Duration,
) -> std::io::Result<bool> {
    let Some(first) = players.first() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "no launcher players",
        ));
    };
    let changed = warpzone_core::launch::adopt_identity(&first.seed)?;
    let store = store();
    let adopted = settle_launcher_players(&store, players);
    log::info!(
        "Warpzone: launcher players adopted (primary changed: {changed}, {} more)",
        adopted.len()
    );
    learn_primary(wait);
    if let Err(e) = crate::saves::set_active(&store, warpzone_core::accounts::PRIMARY) {
        log::warn!("Warpzone: the launcher's player not made current: {e}");
    }
    Ok(changed)
}

/// The accounts once the first player's key is the primary's: the others adopted, the primary
/// named.
fn settle_launcher_players(store: &Accounts, players: &[LauncherPlayer]) -> Vec<String> {
    let rest: Vec<String> = players
        .iter()
        .skip(1)
        .map(|p| format!("{} {}", p.seed.trim(), p.name.as_deref().unwrap_or("")))
        .collect();
    // The others first: one of them may be the old copy of the new primary key, holding its name.
    adopt_players_in(store, &rest);
    name_primary(store, players.first().and_then(|p| p.name.as_deref()));
    // Again: an old primary's name is free now for the account its key became.
    adopt_players_in(store, &rest)
}

/// The primary takes the launcher's name unless the server already named its key here (a name
/// left from the key it had before is replaced).
fn name_primary(store: &Accounts, name: Option<&str>) {
    use warpzone_core::accounts::PRIMARY;
    let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) else {
        return;
    };
    match store.get(PRIMARY) {
        Ok(a) if a.username.is_none() && a.pending_name.as_deref() != Some(name) => {
            if let Err(e) = store.rename(PRIMARY, name) {
                log::info!("Warpzone: launcher player named later ({name}: {e})");
            }
        }
        _ => {}
    }
}

/// Warpzone fork (Android): accounts the game made from a made-up name (`Player12345`) before
/// the launcher handed its player over, with no worlds of their own: removed, so the profile
/// list shows the launcher's players only. One with worlds stays.
pub fn drop_made_up() {
    let store = store();
    for a in store.list().unwrap_or_default() {
        let name = a.display_name();
        let made_up = name.len() == 11
            && name.starts_with("Player")
            && name[6..].bytes().all(|b| b.is_ascii_digit());
        if a.is_primary() || !made_up {
            continue;
        }
        let worlds = crate::saves::save_id(&a);
        let saves = store
            .home()
            .join("saves")
            .join(worlds)
            .join(crate::GAME_ID)
            .join("saves");
        let has_worlds = std::fs::read_dir(&saves)
            .map(|mut d| d.any(|e| e.is_ok_and(|e| e.path().is_dir())))
            .unwrap_or(false);
        if has_worlds {
            continue;
        }
        match store.remove(&a.id) {
            Ok(()) => log::info!("Warpzone: made-up account {name} removed"),
            Err(e) => log::info!("Warpzone: made-up account {name} kept: {e}"),
        }
    }
}

/// Register pending accounts' names now that the server may be reachable (in the background:
/// never blocks a start).
pub fn reconcile_in_background() {
    if !crate::enabled() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("Warpzone accounts".into())
        .spawn(|| {
            let server = warpzone_core::server_url();
            for (id, r) in store().reconcile(&server) {
                if let Err(e) = r {
                    log::info!("Warpzone: account {id} not registered yet: {e}");
                }
            }
        });
}

#[cfg(test)]
mod tests {
    #[test]
    fn launcher_players_json_switch_swaps_names() {
        use super::{LauncherPlayer, parse_launcher_players, settle_launcher_players};
        use warpzone_core::identity::Identity;
        let home = std::env::temp_dir().join(format!("hz-players-json-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let store = warpzone_core::accounts::Accounts::at(&home);
        let (max, eva) = ("11".repeat(32), "22".repeat(32));
        let json = format!(
            r#"[{{"seed":"{max}","name":"Steve","account_id":7,"server":"https://x"}},
               {{"seed":"{eva}","name":"Noor","account_id":8,"server":"https://x"}},
               {{"name":"no key"}}]"#
        );
        let players = parse_launcher_players(&json);
        assert_eq!(players.len(), 2);
        assert_eq!(
            parse_launcher_players("not json"),
            Vec::<LauncherPlayer>::new()
        );
        let primary_key = |seed: &str| {
            let seed: [u8; 32] = hex::decode(seed).unwrap().try_into().unwrap();
            Identity::from_seed(seed)
                .save(&home.join("identity.key"))
                .unwrap();
        };
        primary_key(&max);
        settle_launcher_players(&store, &players);
        let names = |store: &warpzone_core::accounts::Accounts| {
            let mut v: Vec<(bool, String)> = store
                .list()
                .unwrap()
                .iter()
                .map(|a| (a.is_primary(), a.display_name().to_owned()))
                .collect();
            v.sort();
            v
        };
        assert_eq!(
            names(&store),
            vec![(false, "Noor".into()), (true, "Steve".into())]
        );
        // The launcher switched to Noor: she is the primary now, Steve one of the others.
        primary_key(&eva);
        let swapped = vec![players[1].clone(), players[0].clone()];
        settle_launcher_players(&store, &swapped);
        assert_eq!(
            names(&store),
            vec![(false, "Steve".into()), (true, "Noor".into())]
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn launcher_players_become_accounts_and_leave_with_the_launcher() {
        let home = std::env::temp_dir().join(format!("hz-players-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let store = warpzone_core::accounts::Accounts::at(&home);
        let own = store.create("Mine").unwrap();
        let max = format!("{} Steve", "11".repeat(32));
        let eva = "22".repeat(32);
        let ids = super::adopt_players_in(&store, &[max.clone(), eva.clone(), "nonsense".into()]);
        assert_eq!(ids.len(), 2);
        let list = store.list().unwrap();
        let max_account = list.iter().find(|a| a.id == ids[0]).unwrap();
        assert_eq!(max_account.display_name(), "Steve");
        // Unnamed until the server answers: not listed by `list()`, but stored.
        assert!(list.iter().any(|a| a.id == ids[1]));
        // Again: nothing new.
        assert_eq!(super::adopt_players_in(&store, &[max.clone(), eva]), ids);
        assert_eq!(store.list().unwrap().len(), list.len());
        // Noor left the launcher: gone here too; the game's own account stays.
        assert_eq!(
            super::adopt_players_in(&store, &[max]),
            vec![ids[0].clone()]
        );
        let list = store.list().unwrap();
        assert!(!list.iter().any(|a| a.id == ids[1]));
        assert!(list.iter().any(|a| a.id == own.id));
        // Steve comes back with another key (linked again): the new one is "Steve".
        let again = super::adopt_players_in(&store, &[format!("{} Steve", "33".repeat(32))]);
        let list = store.list().unwrap();
        assert!(!list.iter().any(|a| a.id == ids[0]));
        assert_eq!(
            list.iter()
                .find(|a| a.id == again[0])
                .unwrap()
                .display_name(),
            "Steve"
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn suggested_names_follow_warpzones_rule() {
        for name in ["Alex", "abcdefghijklmnop", "ü", "a b c d"] {
            let s = super::suggest(name);
            assert!((3..=16).contains(&s.len()), "{s}");
            assert!(
                s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
                "{s}"
            );
            assert_ne!(s, name);
        }
    }
}
