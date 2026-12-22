// game-module-cfg: feature = "friends"
//! Play with friends, host side: "Start Sharing" on the Play with Friends
//! screen (`screen`, the pause menu's Friends button) opens the world to LAN if
//! it isn't (with Open to LAN's defaults) and shares that port behind an
//! invite code (horizon-friends). The code holds this computer's addresses
//! and the key, so friends join with no server of ours; a relay the player
//! configured adds a short code and a fallback. The integrated server is the
//! LAN one, unchanged: tunnelled guests are LAN guests that connect from the
//! loopback address. The joining side is horizon-friends' (`game`), registered by
//! horizon-official.
use super::{Game, lan::LanSettings};
use horizon_client::{Result, hud::HudBatch, lang, text::Text};
use horizon_friends::{Host, HostConfig, HostEvent, PathMode, host::DEFAULT_PORT, reach, stun};
use horizon_protocol::{GAME_VERSION, PROTOCOL_VERSION};
use horizon_warpzone::rooms::Visibility;
use std::time::{Duration, Instant};

#[path = "friends/screen.rs"]
mod screen;

use screen::{self as friends_screen, Action, FriendsView};
pub use screen::{TITLE, title};

pub(super) struct Sharing {
    /// horizon-friends' invite code: only when Warpzone is off (`HORIZON_WARPZONE=0`).
    host: Option<Host>,
    /// Warpzone fork: the world's Warpzone room (its 6-letter code), on by default.
    warpzone: Option<horizon_warpzone::tunnel::Host>,
    /// Sharing opened the world to LAN, so stopping closes it again.
    opened_lan: bool,
    code: Option<String>,
    /// Wrong codes tried so far.
    wrong: u32,
    notice: Option<String>,
    copied: Option<Instant>,
    /// Sessions carried directly and through the relay so far.
    paths: (u32, u32),
    /// Warpzone fork: the room's visibility, and when its invite link was copied.
    visibility: Visibility,
    invite_copied: Option<Instant>,
    /// Warpzone fork: the room is up (a listed room has no join code).
    room_open: bool,
}

/// Warpzone fork: P1's Warpzone friends who are online ("Ann (Minecraft), Bob"), or none.
pub(super) fn friends_online_text() -> Option<String> {
    let online: Vec<String> = horizon_warpzone::presence::friends()
        .into_iter()
        .filter(|f| f.online)
        .map(|f| match f.game {
            Some(g) => format!("{} ({})", f.name, horizon_warpzone::presence::game_name(&g)),
            None => f.name,
        })
        .collect();
    (!online.is_empty()).then(|| {
        lang::get_or(
            "horizon.warpzone.friends_online",
            "Warpzone friends online: %s",
        )
        .replacen("%s", &online.join(", "), 1)
    })
}

/// Warpzone fork: the visibility the next room gets (horizon.txt's, read once).
static VISIBILITY: std::sync::Mutex<Option<Visibility>> = std::sync::Mutex::new(None);

fn chosen_visibility() -> Visibility {
    *VISIBILITY
        .lock()
        .unwrap()
        .get_or_insert_with(horizon_client::net::warpzone_visibility)
}

fn choose_visibility(v: Visibility) {
    *VISIBILITY.lock().unwrap() = Some(v);
    horizon_client::net::save_warpzone_visibility(v);
}

/// Warpzone fork: where a listed room (no join code) is found.
fn listed_text(v: Visibility) -> String {
    if v == Visibility::Friends {
        lang::get_or(
            "horizon.warpzone.listed_friends",
            "Your world is listed in your Warpzone friends' Multiplayer screen: they join with a click. Send anyone else the invite link.",
        )
    } else {
        lang::get_or(
            "horizon.warpzone.listed_public",
            "Your world is listed in everyone's Multiplayer screen on Warpzone: they join with a click, or with the invite link.",
        )
    }
}

/// Warpzone fork: the visibility button's label.
fn visibility_label(v: Visibility) -> String {
    let (key, english) = match v {
        Visibility::Unlisted => (
            "horizon.warpzone.visibility.unlisted",
            "Unlisted (code or link)",
        ),
        Visibility::Friends => ("horizon.warpzone.visibility.friends", "Friends"),
        Visibility::Public => ("horizon.warpzone.visibility.public", "Public"),
    };
    lang::get_or("horizon.warpzone.visibility", "Room: %s").replacen(
        "%s",
        &lang::get_or(key, english),
        1,
    )
}

pub const HELP: &[&str] = &[
    "friends host                   share the open world behind an invite code",
    "friends stop                   stop sharing",
    "friends status                 the code, how friends reach this host, the guests",
    "friends visibility [V]         the next Warpzone room: unlisted, friends or public",
];

/// `HORIZON_STUN_SERVERS`, else `friendsStun` in horizon.txt, else the defaults.
fn stun_servers() -> Vec<String> {
    if std::env::var_os("HORIZON_STUN_SERVERS").is_some() {
        return stun::servers_from_env();
    }
    let dir = std::env::current_dir().unwrap_or_default();
    match horizon_client::ui_theme::preference(&dir, "friendsStun") {
        Some(list) => stun::parse_servers(&list),
        None => stun::servers_from_env(),
    }
}

fn env_flag(name: &str, default: bool) -> bool {
    std::env::var(name).map_or(default, |v| v != "0")
}

impl Game<'_> {
    /// The world's name for a Warpzone room's listing.
    fn world_name_for_sharing(&self) -> String {
        self.options
            .world
            .clone()
            .unwrap_or_else(|| lang::get_or("horizon.warpzone.a_world", "a world"))
    }

    /// Start sharing the open world.
    pub(super) fn friends_start(&mut self) -> Result<()> {
        if self.friends.is_some() {
            return Ok(());
        }
        // Single player on its server thread shares that server, as Open to
        // LAN publishes it; another server can't be shared.
        if self.title.is_some() || (self.remote.is_some() && self.integrated.is_none()) {
            return Err("open a singleplayer world first".into());
        }
        let opened_lan = self.lan_port().is_none();
        if opened_lan {
            // ShareToLanScreen's defaults, as the world options screen offers them.
            self.lan_open(LanSettings {
                port: horizon_client::lan::available_port(),
                guest_commands: false,
                force_game_mode: true,
            })?;
        }
        let port = self.lan_port().ok_or("the world isn't open to LAN")?;
        if horizon_warpzone::enabled() {
            let world = self.world_name_for_sharing();
            let player = self.options.player_name();
            let visibility = chosen_visibility();
            match horizon_warpzone::tunnel::Host::start(port, &world, Some(&player), visibility) {
                Ok(wz) => {
                    self.friends = Some(Sharing {
                        host: None,
                        warpzone: Some(wz),
                        opened_lan,
                        code: None,
                        wrong: 0,
                        notice: None,
                        copied: None,
                        paths: (0, 0),
                        visibility,
                        invite_copied: None,
                        room_open: false,
                    });
                    return Ok(());
                }
                Err(e) => log::warn!("Warpzone: can't host ({e}); sharing an invite code instead"),
            }
        }
        let host = match Host::start(HostConfig {
            lan: std::net::SocketAddr::from(([127, 0, 0, 1], port)),
            protocol: PROTOCOL_VERSION,
            game: GAME_VERSION.to_owned(),
            relay: horizon_client::net::friends_relay_setting(),
            path: PathMode::from_env(),
            port: std::env::var("HORIZON_FRIENDS_PORT")
                .ok()
                .and_then(|p| p.parse().ok())
                .unwrap_or(DEFAULT_PORT),
            reach: reach::Options {
                // HORIZON_FRIENDS_UPNP=0 leaves the router alone.
                map_port: env_flag("HORIZON_FRIENDS_UPNP", true),
                stun: stun_servers(),
                // Both ends on one machine (tests).
                loopback: env_flag("HORIZON_FRIENDS_LOOPBACK", false),
            },
        }) {
            Ok(h) => h,
            Err(e) => {
                if opened_lan {
                    self.lan_close(true);
                }
                return Err(e.into());
            }
        };
        self.friends = Some(Sharing {
            host: Some(host),
            warpzone: None,
            opened_lan,
            code: None,
            wrong: 0,
            notice: None,
            copied: None,
            paths: (0, 0),
            visibility: Visibility::Unlisted,
            invite_copied: None,
            room_open: false,
        });
        Ok(())
    }

    /// Stop sharing: the code ends (direct port closed, router mapping
    /// deleted); the world closes to LAN again if sharing opened it.
    pub(super) fn friends_stop(&mut self) {
        let Some(mut sharing) = self.friends.take() else {
            return;
        };
        if let Some(h) = sharing.host.as_mut() {
            h.stop();
        }
        if let Some(w) = sharing.warpzone.as_mut() {
            w.stop();
        }
        if sharing.opened_lan {
            self.lan_close(true);
        } else {
            self.system_message(Text::literal(lang::get_or(
                "horizon.friends.stopped",
                "Stopped sharing the invite code.",
            )));
        }
    }

    /// The LAN server is closing: the code goes with it.
    pub(super) fn friends_lan_closed(&mut self) {
        if let Some(mut sharing) = self.friends.take() {
            if let Some(h) = sharing.host.as_mut() {
                h.stop();
            }
            if let Some(w) = sharing.warpzone.as_mut() {
                w.stop();
            }
        }
    }

    /// New codes and sessions, once a tick and while the pause menu is drawn.
    pub(super) fn tick_friends(&mut self) {
        let me = self.options.player_name();
        let Some(sharing) = self.friends.as_mut() else {
            return;
        };
        let mut announce = false;
        if let Some(wz) = &sharing.warpzone {
            let state = wz.state();
            // Warpzone fork: an unlisted room has a join code; a listed one only its link.
            if !sharing.room_open && state.room.is_some() {
                sharing.room_open = true;
                sharing.code = state.code.clone();
                announce = true;
                // Warpzone fork: an achievement for opening one's world to friends.
                horizon_warpzone::achievements::unlock(
                    &me,
                    horizon_warpzone::achievements::ROOM_HOST,
                );
            }
            if let Some(e) = state.error {
                sharing.notice = Some(e);
            }
        }
        let mut stopped = None;
        let events = sharing.host.as_ref().map(|h| h.poll()).unwrap_or_default();
        for event in events {
            match event {
                HostEvent::Code(code) => {
                    if sharing.code.is_some() && sharing.wrong >= horizon_friends::host::MAX_WRONG {
                        sharing.notice = Some(lang::get_or(
                            "horizon.friends.short_code_changed",
                            "Someone kept trying a wrong short code, so it changed.",
                        ));
                        sharing.wrong = 0;
                    }
                    announce = sharing.code.is_none();
                    sharing.code = Some(code);
                }
                HostEvent::WrongCode { count } => {
                    sharing.wrong = count;
                    sharing.notice = Some(lang::get_or(
                        "horizon.friends.wrong_code",
                        "Someone tried a wrong code.",
                    ));
                }
                HostEvent::Connected { direct: true, .. } => sharing.paths.0 += 1,
                HostEvent::Connected { direct: false, .. } => sharing.paths.1 += 1,
                HostEvent::Disconnected { .. } => {}
                HostEvent::RelayStopped => {
                    let text = lang::get_or(
                        "horizon.friends.relay_stopped",
                        "Too many wrong short codes, so the relay is off until you share again. Friends can still join with the full code.",
                    );
                    sharing.notice = Some(text.clone());
                    stopped = Some(text);
                }
            }
        }
        if let Some(text) = stopped {
            self.system_message(Text::literal(text));
        }
        let warpzone = self.friends.as_ref().is_some_and(|s| s.warpzone.is_some());
        if announce && warpzone {
            let (code, visibility) = self
                .friends
                .as_ref()
                .map(|s| (s.code.clone(), s.visibility))
                .unwrap_or_default();
            let text = match code {
                Some(code) => lang::get_or(
                    "horizon.warpzone.code_ready",
                    "Your world is open on Warpzone. Friends join with the code %s (Multiplayer, Direct Connection) or from the Warpzone launcher.",
                )
                .replacen("%s", &code, 1),
                None => listed_text(visibility),
            };
            self.system_message(Text::literal(text));
        } else if announce {
            self.system_message(Text::literal(lang::get_or(
                "horizon.friends.code_ready",
                "Your invite code is ready: Game Menu, Play with Friends. Copy it and send it to your friends.",
            )));
        }
    }

    pub(super) fn friends_copy(&mut self) {
        let Some(code) = self.friends.as_ref().and_then(|s| s.code.clone()) else {
            return;
        };
        use horizon_client::clipboard::Clipboard;
        self.clipboard.set(&code);
        if let Some(s) = self.friends.as_mut() {
            s.copied = Some(Instant::now());
        }
    }

    /// Warpzone fork: copy the room's invite link.
    pub(super) fn friends_copy_invite(&mut self) {
        let Some(invite) = self
            .friends
            .as_ref()
            .and_then(|s| s.warpzone.as_ref())
            .and_then(|w| w.state().invite)
        else {
            return;
        };
        use horizon_client::clipboard::Clipboard;
        self.clipboard.set(&invite);
        if let Some(s) = self.friends.as_mut() {
            s.invite_copied = Some(Instant::now());
        }
    }

    /// Play with Friends. The world is paused under it in singleplayer, so
    /// new codes and sessions are read while it is drawn.
    pub(super) fn draw_friends_screen(&mut self, batch: &mut HudBatch) {
        self.tick_friends();
        let view = self.friends_view();
        horizon_client::widgets::begin_screen(|| {
            horizon_client::widgets::ScreenInfo::new("friends", friends_screen::TITLE)
        });
        friends_screen::draw(
            batch,
            &self.gui.atlas,
            self.cursor,
            &view,
            true,
            &mut |phase, batch| self.draw_screen_phase(batch, phase),
        );
    }
    pub(super) fn friends_screen_click(&mut self) {
        let view = self.friends_view();
        let Some(action) =
            friends_screen::click(&self.gui.atlas, self.gui_size(), self.cursor, &view)
        else {
            return;
        };
        self.audio.play_button_click();
        match action {
            Action::Share => {
                if let Err(e) = self.friends_start() {
                    self.system_message(Text::literal(
                        lang::get_or(
                            "horizon.friends.share_failed",
                            "Couldn't share the world: %s",
                        )
                        .replacen("%s", &e.to_string(), 1),
                    ));
                }
            }
            Action::Copy => self.friends_copy(),
            Action::CopyInvite => self.friends_copy_invite(),
            Action::Visibility => choose_visibility(chosen_visibility().next()),
            Action::Stop => self.friends_stop(),
            // The system browser, as the folder buttons open their folders.
            Action::Help => {
                if let Some(url) = &view.help {
                    super::packs::open_uri(url);
                }
            }
            Action::Done => self.set_screen(super::Screen::Paused),
        }
    }

    /// Whether the pause menu offers Play with Friends (a singleplayer world).
    pub(super) fn friends_shown(&self) -> bool {
        self.friends_view().shown
    }

    /// What Play with Friends shows.
    pub(super) fn friends_view(&self) -> FriendsView {
        let mut view = self.friends_view_inner();
        view.friends_online = friends_online_text();
        view
    }
    fn friends_view_inner(&self) -> FriendsView {
        let guests = match &self.lan {
            Some(h) => h.hub.guests.iter().map(|g| g.name.clone()).collect(),
            // On the server thread: the other players the server lists.
            None if self.integrated.is_some() => {
                let me = self.options.player_name();
                let mut names = self.remote_online_names().unwrap_or_default();
                names.retain(|n| *n != me);
                names
            }
            None => Vec::new(),
        };
        let Some(s) = &self.friends else {
            return FriendsView {
                shown: self.remote.is_none() || self.integrated.is_some(),
                visibility: horizon_warpzone::enabled()
                    .then(|| visibility_label(chosen_visibility())),
                ..FriendsView::default()
            };
        };
        if let Some(wz) = &s.warpzone {
            let st = wz.state();
            let status = match (&s.code, &st.error) {
                (_, Some(e)) => e.clone(),
                (None, None) if !s.room_open => {
                    lang::get_or("horizon.warpzone.opening", "Opening a Warpzone room…")
                }
                (None, None) => listed_text(s.visibility),
                (Some(_), None) => lang::get_or(
                    "horizon.warpzone.sharing",
                    "Friends join with this code: Multiplayer, Direct Connection, or Join in the Warpzone launcher. Warpzone connects you directly, or through its relay.",
                ),
            };
            return FriendsView {
                shown: true,
                sharing: true,
                code: s.code.clone(),
                status,
                reachable: st.error.is_none(),
                help: None,
                guests,
                notice: s.notice.clone(),
                copied: s
                    .copied
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(2)),
                visibility: Some(visibility_label(s.visibility)),
                invite: st.invite.is_some(),
                invite_copied: s
                    .invite_copied
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(2)),
                friends_online: None,
            };
        }
        let Some(host) = &s.host else {
            return FriendsView::default();
        };
        let state = host.state();
        let mut status = if s.code.is_none() {
            lang::get_or(
                "horizon.friends.finding_route",
                "Finding how friends can reach you…",
            )
        } else {
            state.summary.clone()
        };
        if let Some(short) = &state.short {
            status.push_str(&format!(" Short code for the relay: {short}."));
        }
        if let Some(problem) = &state.relay_problem {
            status.push(' ');
            status.push_str(problem);
        }
        let reachable = matches!(
            state.verdict,
            Some(reach::Verdict::Mapped(_) | reach::Verdict::Public)
        ) || state.short.is_some();
        FriendsView {
            shown: true,
            sharing: true,
            code: s.code.clone(),
            status,
            reachable,
            help: (!reachable && s.code.is_some()).then(|| reach::HELP_URL.to_owned()),
            guests,
            notice: s.notice.clone(),
            copied: s
                .copied
                .is_some_and(|t| t.elapsed() < Duration::from_secs(2)),
            ..FriendsView::default()
        }
    }

    /// `horizon-ctl friends ...`.
    pub(super) fn friends_control(&mut self, words: &[&str]) -> Result<Option<serde_json::Value>> {
        use serde_json::json;
        if words[0] != "friends" {
            return Ok(None);
        }
        match words.get(1).copied() {
            Some("host") => {
                self.friends_start()?;
                Ok(Some(json!({ "ok": true, "lan_port": self.lan_port() })))
            }
            Some("stop") => {
                self.friends_stop();
                Ok(Some(json!({ "ok": true })))
            }
            // Warpzone fork: the next room's visibility.
            Some("visibility") => {
                if let Some(v) = words.get(2) {
                    choose_visibility(
                        Visibility::from_key(v)
                            .ok_or("friends visibility unlisted|friends|public")?,
                    );
                }
                Ok(Some(json!({ "visibility": chosen_visibility().key() })))
            }
            Some("status") => {
                self.tick_friends();
                let view = self.friends_view();
                let state = self
                    .friends
                    .as_ref()
                    .and_then(|s| s.host.as_ref())
                    .map(|h| h.state());
                let warpzone = self
                    .friends
                    .as_ref()
                    .and_then(|s| s.warpzone.as_ref())
                    .map(|w| w.state());
                Ok(Some(json!({
                    "sharing": view.sharing,
                    "code": view.code,
                    "short": state.as_ref().and_then(|s| s.short.as_ref().map(ToString::to_string)),
                    "summary": view.status,
                    "reachable": view.reachable,
                    "verdict": state.as_ref().and_then(|s| s.verdict.as_ref().map(|v| format!("{v:?}"))),
                    "direct_port": state.as_ref().map(|s| s.port),
                    "sessions": self.friends.as_ref().and_then(|s| s.host.as_ref()).map_or(0, |h| h.sessions()),
                    "warpzone_room": warpzone.as_ref().and_then(|w| w.room.clone()),
                    "warpzone_invite": warpzone.as_ref().and_then(|w| w.invite.clone()),
                    "warpzone_visibility": self.friends.as_ref().filter(|s| s.warpzone.is_some()).map(|s| s.visibility.key()),
                    "warpzone_guests": warpzone.as_ref().map(|w| w.guests.clone()),
                    "warpzone_streams": warpzone.as_ref().map(|w| w.streams),
                    "direct": self.friends.as_ref().map_or(0, |s| s.paths.0),
                    "relayed": self.friends.as_ref().map_or(0, |s| s.paths.1),
                    "guests": view.guests,
                    "lan_port": self.lan_port(),
                })))
            }
            _ => Err("friends host|stop|status|visibility [unlisted|friends|public]".into()),
        }
    }
}
