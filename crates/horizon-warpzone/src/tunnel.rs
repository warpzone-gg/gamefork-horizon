//! Online play through Warpzone: vanilla's TCP stream over a Warpzone room.
//!
//! Host: [`Host::start`] opens a room for the world P1 shares (the integrated server listening
//! on a loopback port, as Open to LAN does). Every connection a guest's client makes arrives as
//! a stream on the reliable peer channel and is connected to that port.
//!
//! Guest: [`join`] listens on a loopback port at once and returns it, so the client connects
//! there as to any LAN world; every connection it makes there (one per splitscreen player at
//! that machine) becomes a stream to the host.
//!
//! Frames on [`CHANNEL`] (reliable, ordered, at most [`MAX_CHUNK`] bytes of payload):
//! `stream: u16 BE`, `kind: u8` (0 open, 1 data, 2 close), payload.

use std::collections::{BTreeMap, VecDeque};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use warpzone_core::client::{Client, Config, Event, HostOptions};
use warpzone_core::net::PeerId;

/// The peer channel the tunnel uses (the tier-0 tunnel reserves 250/251).
pub const CHANNEL: u8 = 40;
/// Warpzone fork (0.2.23): a join target starting with this watches the room as a spectator
/// (`warpzone:watch:ROOM`): vanilla's spectator mode, not counted as a player, nothing saved.
pub const WATCH: &str = "watch:";
/// Payload bytes per frame: the datagram limit less the frame header.
pub const MAX_CHUNK: usize = 1100 - 3;
/// Reliable messages in flight to one peer before reading from TCP pauses (backpressure).
const BACKLOG: usize = 768;

const OPEN: u8 = 0;
const DATA: u8 = 1;
const CLOSE: u8 = 2;

fn frame(stream: u16, kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut f = Vec::with_capacity(3 + payload.len());
    f.extend_from_slice(&stream.to_be_bytes());
    f.push(kind);
    f.extend_from_slice(payload);
    f
}

fn parse(f: &[u8]) -> Option<(u16, u8, &[u8])> {
    (f.len() >= 3).then(|| (u16::from_be_bytes([f[0], f[1]]), f[2], &f[3..]))
}

/// A typed join code, normalised (upper case, no spaces or dashes).
pub fn normalize_code(typed: &str) -> String {
    warpzone_core::protocol::names::normalize_code(typed)
}

/// Whether a normalised code can be a room's join code.
pub fn is_room_code(code: &str) -> bool {
    warpzone_core::protocol::names::is_code(code, warpzone_core::protocol::names::ROOM_CODE_LEN)
}

/// What the host's room looks like now, for the Play with Friends screen.
#[derive(Debug, Clone, Default)]
pub struct HostState {
    /// The room's join code (6 letters), once the room is up.
    pub code: Option<String>,
    pub invite: Option<String>,
    pub room: Option<String>,
    /// Guests in the room (Warpzone names).
    pub guests: Vec<String>,
    /// Spectators watching (Warpzone names).
    pub watchers: Vec<String>,
    /// Connections carried right now.
    pub streams: usize,
    pub error: Option<String>,
}

/// Where a guest's tunnel stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum GuestStatus {
    #[default]
    Joining,
    Connected {
        relayed: bool,
    },
    Failed(String),
    Closed,
    /// Warpzone fork: the room plays with other mods than this process loaded (its lockfile
    /// hash; none: no Warpzone mods): [`crate::mods::switch`] before connecting.
    OtherMods(Option<String>),
}

/// One TCP connection carried by the tunnel.
struct Stream {
    tcp: TcpStream,
    out: VecDeque<u8>,
    /// The far side closed: shut down once `out` is written.
    closing: bool,
    /// A room guest's connection to the world, known to [`crate::identity`] by this port.
    guest_port: Option<u16>,
}

impl Drop for Stream {
    fn drop(&mut self) {
        if let Some(port) = self.guest_port {
            crate::identity::unregister_stream(port);
        }
    }
}

impl Stream {
    fn new(tcp: TcpStream) -> io::Result<Self> {
        tcp.set_nonblocking(true)?;
        let _ = tcp.set_nodelay(true);
        Ok(Self {
            tcp,
            out: VecDeque::new(),
            closing: false,
            guest_port: None,
        })
    }

    /// Write what is queued. `false`: the stream is finished (closed after flushing, or broken).
    fn flush(&mut self) -> bool {
        while !self.out.is_empty() {
            let (a, _) = self.out.as_slices();
            match self.tcp.write(a) {
                Ok(0) => return false,
                Ok(n) => {
                    self.out.drain(..n);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => return true,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => return false,
            }
        }
        if self.closing {
            let _ = self.tcp.shutdown(std::net::Shutdown::Both);
            return false;
        }
        true
    }
}

/// The pump both sides share: streams per peer, TCP ⇄ peer channel.
#[derive(Default)]
struct Streams {
    map: BTreeMap<(PeerId, u16), Stream>,
}

impl Streams {
    /// Read from every stream to its peer while the peer's backlog has room, write what
    /// arrived. Returns whether anything moved.
    fn pump(&mut self, client: &mut Client) -> bool {
        let mut moved = false;
        let mut done = Vec::new();
        let mut buf = [0u8; MAX_CHUNK];
        for (&(peer, id), s) in self.map.iter_mut() {
            if !s.flush() {
                done.push((peer, id, !s.closing));
                continue;
            }
            if s.closing {
                continue;
            }
            for _ in 0..64 {
                if client.peer_backlog(peer).unwrap_or(0) >= BACKLOG {
                    break;
                }
                match s.tcp.read(&mut buf) {
                    Ok(0) => {
                        done.push((peer, id, true));
                        break;
                    }
                    Ok(n) => {
                        moved = true;
                        client.send(peer, CHANNEL, &frame(id, DATA, &buf[..n]), true);
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(_) => {
                        done.push((peer, id, true));
                        break;
                    }
                }
            }
        }
        for (peer, id, tell) in done {
            if self.map.remove(&(peer, id)).is_some() && tell {
                client.send(peer, CHANNEL, &frame(id, CLOSE, &[]), true);
            }
            moved = true;
        }
        moved
    }

    fn data(&mut self, peer: PeerId, id: u16, kind: u8, payload: &[u8]) {
        match kind {
            DATA => {
                if let Some(s) = self.map.get_mut(&(peer, id)) {
                    s.out.extend(payload);
                }
            }
            CLOSE => {
                if let Some(s) = self.map.get_mut(&(peer, id)) {
                    s.closing = true;
                }
            }
            _ => {}
        }
    }

    fn drop_peer(&mut self, peer: PeerId) {
        self.map.retain(|(p, _), _| *p != peer);
    }
}

pub(crate) fn new_client(player: Option<&str>) -> io::Result<Client> {
    // P1's own account when it has one, else the machine's default identity.
    let accounts = warpzone_core::accounts::Accounts::open();
    let cfg = player
        .and_then(crate::accounts::find)
        .and_then(|a| {
            accounts
                .client_config(&a.id, crate::GAME_ID, crate::version())
                .ok()
        })
        .unwrap_or_else(|| Config::new(crate::GAME_ID, crate::version()));
    let client = Client::new(cfg).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(client)
}

/// A world shared through a Warpzone room.
pub struct Host {
    state: Arc<Mutex<HostState>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Host {
    /// Open a room for the world served on `127.0.0.1:lan_port`. `world` and `player` name the
    /// room (`<player>'s world`); `player` also picks the account it is hosted as.
    /// `visibility`: who sees the room listed (friends join an unlisted one by code or link).
    pub fn start(
        lan_port: u16,
        world: &str,
        player: Option<&str>,
        visibility: crate::rooms::Visibility,
    ) -> io::Result<Host> {
        let client = new_client(player)?;
        let mut metadata = BTreeMap::new();
        metadata.insert("world".to_owned(), world.chars().take(48).collect());
        metadata.insert("version".to_owned(), horizon_version_label());
        use warpzone_core::protocol::api::Spectators;
        let options = HostOptions {
            max_players: crate::MAX_PLAYERS as u32,
            metadata,
            visibility: visibility.wire(),
            // Warpzone fork (0.2.23): whoever may join may also watch.
            spectators: match visibility {
                crate::rooms::Visibility::Friends => Spectators::Friends,
                _ => Spectators::Everyone,
            },
            // Warpzone fork: the mods this world runs with; joiners install the same set.
            lockfile: crate::mods::loaded().hash().map(String::from),
            ..Default::default()
        };
        // An account whose name the server has not confirmed yet claims it first.
        let register = player
            .and_then(crate::accounts::find)
            .filter(|a| !a.registered)
            .map(|a| a.name);
        let state = Arc::new(Mutex::new(HostState::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (st, sp) = (state.clone(), stop.clone());
        let mods_account = options.lockfile.is_some().then(|| {
            player
                .and_then(crate::accounts::find)
                .map_or_else(|| warpzone_core::accounts::PRIMARY.to_owned(), |a| a.id)
        });
        let thread = std::thread::Builder::new()
            .name("Warpzone host".into())
            .spawn(move || {
                // Warpzone fork: joiners fetch the room's mod set by its hash.
                if let Some(account) = &mods_account {
                    crate::mods::publish_loaded(account);
                }
                host_loop(client, options, register, lan_port, st, sp)
            })?;
        Ok(Host {
            state,
            stop,
            thread: Some(thread),
        })
    }

    pub fn state(&self) -> HostState {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop();
    }
}

fn horizon_version_label() -> String {
    format!("Java Edition 26.3, Horizon {}", crate::version())
}

fn host_loop(
    mut client: Client,
    options: HostOptions,
    register: Option<String>,
    lan_port: u16,
    state: Arc<Mutex<HostState>>,
    stop: Arc<AtomicBool>,
) {
    let mut options = Some(options);
    // Spectators log in and send their camera through the tunnel like any guest.
    client.accept_spectator_data(&[CHANNEL]);
    match register {
        Some(name) => client.register(&name),
        None => client.host(options.take().unwrap()),
    }
    let mut streams = Streams::default();
    let mut names: BTreeMap<PeerId, String> = BTreeMap::new();
    let mut accounts: BTreeMap<PeerId, i64> = BTreeMap::new();
    let mut watchers: BTreeMap<PeerId, String> = BTreeMap::new();
    let lan = SocketAddr::from((Ipv4Addr::LOCALHOST, lan_port));
    while !stop.load(Ordering::Relaxed) {
        client.poll();
        let mut moved = false;
        while let Some(e) = client.next_event() {
            moved = true;
            match e {
                Event::Registered(account) => {
                    log::info!("Warpzone: registered as {}", account.username);
                    if let Some(o) = options.take() {
                        client.host(o);
                    }
                }
                Event::RoomHosted { room, code, invite } => {
                    log::info!("Warpzone: hosting room {} (code {:?})", room.id, code);
                    let mut s = state.lock().unwrap();
                    s.room = Some(room.id);
                    s.code = code;
                    s.invite = Some(invite);
                    s.error = None;
                }
                Event::PeerJoined {
                    peer,
                    account,
                    username,
                } => {
                    accounts.insert(peer, account);
                    names.insert(peer, username);
                }
                Event::SpectatorJoined {
                    peer,
                    account,
                    username,
                } => {
                    log::info!("Warpzone: {username} watches");
                    accounts.insert(peer, account);
                    watchers.insert(peer, username);
                }
                Event::PeerLeft { peer, .. } | Event::SpectatorLeft { peer, .. } => {
                    watchers.remove(&peer);
                    names.remove(&peer);
                    accounts.remove(&peer);
                    streams.drop_peer(peer);
                }
                Event::PeerData {
                    peer,
                    channel: CHANNEL,
                    data,
                    ..
                } => {
                    let Some((id, kind, payload)) = parse(&data) else {
                        continue;
                    };
                    if kind == OPEN {
                        match TcpStream::connect_timeout(&lan, Duration::from_secs(5))
                            .and_then(Stream::new)
                        {
                            Ok(mut s) => {
                                // The world knows the guest's character by their account
                                // (`identity::login`), before its first byte arrives.
                                if let (Some(&account), Ok(local)) =
                                    (accounts.get(&peer), s.tcp.local_addr())
                                {
                                    let watcher = client.is_spectator(peer);
                                    let name = names
                                        .get(&peer)
                                        .or(watchers.get(&peer))
                                        .map_or("", String::as_str);
                                    crate::identity::register_stream(
                                        local.port(),
                                        account,
                                        name,
                                        watcher,
                                    );
                                    s.guest_port = Some(local.port());
                                }
                                streams.map.insert((peer, id), s);
                            }
                            Err(e) => {
                                log::warn!("Warpzone: the world's port {lan_port}: {e}");
                                client.send(peer, CHANNEL, &frame(id, CLOSE, &[]), true);
                            }
                        }
                    } else {
                        streams.data(peer, id, kind, payload);
                    }
                }
                Event::RoomClosed { .. } => {
                    state.lock().unwrap().error = Some("The Warpzone room closed.".into());
                }
                Event::Error { op, code, message } => {
                    log::warn!("Warpzone: {op}: {message} ({code})");
                    if op == "register" {
                        state.lock().unwrap().error = Some(format!(
                            "Warpzone could not register your name: {message}. Play as another profile (Splitscreen Settings) or rename the account in the Warpzone launcher."
                        ));
                    } else if op == "host" || state.lock().unwrap().room.is_none() {
                        state.lock().unwrap().error = Some(message);
                    }
                }
                _ => {}
            }
        }
        moved |= streams.pump(&mut client);
        {
            let mut s = state.lock().unwrap();
            s.guests = names.values().cloned().collect();
            s.watchers = watchers.values().cloned().collect();
            s.streams = streams.map.len();
        }
        if !moved {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    client.leave();
    // Let the leave go out.
    let until = Instant::now() + Duration::from_millis(300);
    while Instant::now() < until {
        client.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A guest's tunnel: the client connects to `127.0.0.1:port`.
pub struct Guest {
    pub port: u16,
    pub status: Arc<Mutex<GuestStatus>>,
}

/// Join the room `target` (a 6-letter join code, a room id or an invite link; [`WATCH`] first
/// to watch it) as `player`.
/// The port is listening when this returns; connections wait there until the host is reached.
/// The tunnel ends by itself once the room is gone, or no connection has used it for a minute.
pub fn join(target: &str, player: Option<&str>) -> io::Result<Guest> {
    let client = new_client(player)?;
    let register = player
        .and_then(crate::accounts::find)
        .filter(|a| !a.registered)
        .map(|a| a.name);
    let target = target.trim().to_owned();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let status = Arc::new(Mutex::new(GuestStatus::Joining));
    let st = status.clone();
    std::thread::Builder::new()
        .name("Warpzone guest".into())
        .spawn(move || guest_loop(client, register, &target, listener, st))?;
    Ok(Guest { port, status })
}

/// [`join`], shared: every connection to the same room from this process (P1's and each
/// splitscreen player's) goes through one tunnel, one room membership. Waits until the host
/// is reached (or `timeout`), calling `status` with what it is doing.
pub fn join_shared(
    target: &str,
    player: Option<&str>,
    timeout: Duration,
    mut status: impl FnMut(&GuestStatus),
) -> io::Result<u16> {
    static TUNNELS: Mutex<BTreeMap<String, Guest>> = Mutex::new(BTreeMap::new());
    let key = target.trim().to_owned();
    let (port, st) = {
        let mut map = TUNNELS.lock().unwrap();
        let alive = map.get(&key).is_some_and(|g| {
            matches!(
                *g.status.lock().unwrap(),
                GuestStatus::Joining | GuestStatus::Connected { .. }
            )
        });
        if !alive {
            map.insert(key.clone(), join(&key, player)?);
        }
        let g = &map[&key];
        (g.port, g.status.clone())
    };
    let until = Instant::now() + timeout;
    let mut last = None;
    loop {
        let now = st.lock().unwrap().clone();
        if last.as_ref() != Some(&now) {
            status(&now);
            last = Some(now.clone());
        }
        match now {
            GuestStatus::Connected { .. } => return Ok(port),
            GuestStatus::Failed(e) => return Err(io::Error::other(e)),
            GuestStatus::Closed => return Err(io::Error::other("The Warpzone room is closed.")),
            GuestStatus::OtherMods(lockfile) => {
                return Err(crate::mods::switch(lockfile.as_deref(), &key));
            }
            GuestStatus::Joining if Instant::now() > until => {
                return Err(io::Error::other("The host could not be reached."));
            }
            GuestStatus::Joining => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// Warpzone fork test hook: whether this process's first tunnel drops now.
fn test_drop(started: Instant) -> bool {
    static DROPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let Some(after) = std::env::var("HORIZON_WARPZONE_TEST_DROP")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
    else {
        return false;
    };
    started.elapsed() > Duration::from_secs(after)
        && !DROPPED.swap(true, std::sync::atomic::Ordering::Relaxed)
}

/// Join the room `target` names: a 6-letter code, an invite link, `ROOM#SECRET` or a room id;
/// as a spectator after [`WATCH`].
fn start_join(client: &mut Client, target: &str) {
    let (watch, target) = match target.strip_prefix(WATCH) {
        Some(t) => (true, t),
        None => (false, target),
    };
    let code = normalize_code(target);
    let join = |client: &mut Client, room: &str, secret: Option<&str>| {
        if watch {
            client.join_spectator(room, None, secret)
        } else {
            client.join(room, None, secret)
        }
    };
    if is_room_code(&code) {
        if watch {
            client.join_code_spectator(&code)
        } else {
            client.join_code(&code)
        }
    } else if let Some((room, secret)) = warpzone_core::launch::parse_invite(target) {
        join(client, &room, secret.as_deref());
    } else {
        let (room, secret) = match target.split_once('#') {
            Some((r, s)) => (r, Some(s)),
            None => (target, None),
        };
        join(client, room, secret);
    }
}

fn guest_loop(
    mut client: Client,
    register: Option<String>,
    target: &str,
    listener: TcpListener,
    status: Arc<Mutex<GuestStatus>>,
) {
    // An account whose name the server has not confirmed yet claims it first.
    let mut pending_join = register.is_some();
    match &register {
        Some(name) => client.register(name),
        None => start_join(&mut client, target),
    }
    let mut streams = Streams::default();
    let mut host_name: Option<String> = None;
    let mut host: Option<PeerId> = None;
    let mut connected = false;
    // Accepted before the host was reached: opened once it is.
    let mut waiting: Vec<(u16, TcpStream)> = Vec::new();
    let mut next_id: u16 = 1;
    let mut last_use = Instant::now();
    let started = Instant::now();
    let set = |s: GuestStatus| *status.lock().unwrap() = s;
    loop {
        client.poll();
        let mut moved = false;
        while let Some(e) = client.next_event() {
            moved = true;
            match e {
                Event::Registered(account) if pending_join => {
                    log::info!("Warpzone: registered as {}", account.username);
                    pending_join = false;
                    start_join(&mut client, target);
                }
                Event::RoomJoined { room, .. } => {
                    log::info!("Warpzone: joined room {} hosted by {}", room.id, room.host);
                    // Warpzone fork: same mods for everyone in a room, before any byte flows.
                    if crate::mods::differs(room.lockfile.as_deref()) {
                        client.leave();
                        client.poll();
                        set(GuestStatus::OtherMods(room.lockfile));
                        return;
                    }
                    host_name = Some(room.host);
                }
                Event::PeerJoined { peer, username, .. } => {
                    if host.is_none()
                        && host_name
                            .as_deref()
                            .is_none_or(|h| h.eq_ignore_ascii_case(&username))
                    {
                        host = Some(peer);
                    }
                }
                Event::PeerConnected { peer, relayed } => {
                    if host.is_none() {
                        host = Some(peer);
                    }
                    if host == Some(peer) {
                        connected = true;
                        set(GuestStatus::Connected { relayed });
                    }
                }
                Event::PeerPathChanged { peer, relayed } if host == Some(peer) => {
                    set(GuestStatus::Connected { relayed });
                }
                Event::PeerData {
                    peer,
                    channel: CHANNEL,
                    data,
                    ..
                } => {
                    if let Some((id, kind, payload)) = parse(&data) {
                        streams.data(peer, id, kind, payload);
                    }
                }
                Event::PeerLeft { peer, .. } if host == Some(peer) => {
                    streams.drop_peer(peer);
                    client.leave();
                    client.poll();
                    set(GuestStatus::Closed);
                    return;
                }
                Event::RoomClosed { .. } | Event::Kicked { .. } => {
                    set(GuestStatus::Closed);
                    return;
                }
                Event::KnockDenied { .. } => {
                    set(GuestStatus::Failed("The host did not let you in.".into()));
                    return;
                }
                Event::Error { op, message, .. } => {
                    log::warn!("Warpzone: {op}: {message}");
                    if !connected {
                        set(GuestStatus::Failed(if op == "register" {
                            format!(
                                "Warpzone could not register your name: {message}. Play as another account."
                            )
                        } else {
                            message
                        }));
                        return;
                    }
                }
                _ => {}
            }
        }
        loop {
            match listener.accept() {
                Ok((tcp, _)) => {
                    waiting.push((next_id, tcp));
                    next_id = next_id.wrapping_add(1).max(1);
                    moved = true;
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        if let (true, Some(peer)) = (connected, host) {
            for (id, tcp) in waiting.drain(..) {
                if let Ok(s) = Stream::new(tcp) {
                    client.send(peer, CHANNEL, &frame(id, OPEN, &[]), true);
                    streams.map.insert((peer, id), s);
                }
            }
        }
        moved |= streams.pump(&mut client);
        if !streams.map.is_empty() || !waiting.is_empty() {
            last_use = Instant::now();
        }
        // Test hook (scripts/warpzone-drop.sh): the first tunnel of this process loses the host
        // `HORIZON_WARPZONE_TEST_DROP` seconds after it reached it, as a dropped network would.
        if connected && test_drop(started) {
            log::warn!("Warpzone: test: dropping the connection to the host");
            if let Some(peer) = host {
                streams.drop_peer(peer);
            }
            client.leave();
            client.poll();
            set(GuestStatus::Closed);
            return;
        }
        if !connected && started.elapsed() > Duration::from_secs(45) {
            set(GuestStatus::Failed("The host could not be reached.".into()));
            return;
        }
        if last_use.elapsed() > Duration::from_secs(60) {
            client.leave();
            client.poll();
            set(GuestStatus::Closed);
            return;
        }
        if !moved {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        let f = frame(513, DATA, b"abc");
        assert_eq!(parse(&f), Some((513, DATA, &b"abc"[..])));
        assert_eq!(parse(&[1, 2]), None);
        assert!(frame(1, DATA, &[0; MAX_CHUNK]).len() <= 1100);
    }
}
