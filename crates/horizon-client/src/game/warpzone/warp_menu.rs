//! Warpzone fork: warp mode's menu (`horizon_warpzone::warp`). In warp mode ESC or START
//! opens this instead of the pause menu, with the layout and keys every Warpzone game has:
//! the world's summary on top (click or Y / M: the game's own pause menu, for Options and
//! the world's settings), a tile per player, and Resume (A, Esc), Change Mode (Y, M), Switch
//! Game (X, G: another Warpzone game with the same players), Players (RB, P: Splitscreen
//! Settings) and Quit to Title (hold B or Q).
use super::{Game, Screen};
use horizon_client::gamepad::MenuJob;
use horizon_client::pad_glyph::{Glyph, Glyphs};
use horizon_client::{
    Result,
    gamepad::Button,
    hud::{HudAtlas, HudBatch, rgba},
    lang,
    text::Text,
    ui,
};
use horizon_warpzone::warp::{self as wz, MenuAction};
use horizon_warpzone::warpzone_kit::input::{Key, PadButton};
use horizon_warpzone::warpzone_kit::warp::{MenuInput, WarpMenu};
use std::time::Instant;

/// Warp mode, on P1's game.
pub(super) struct Warp {
    /// The players' local account ids in seat order (the warp state's key).
    pub(super) ids: Vec<String>,
    menu: WarpMenu,
    last: Instant,
    /// The Switch Game list: still being looked up, or the games.
    switching: Option<Switching>,
    /// Q is held (the menu was told).
    key_hold: bool,
    /// The options were opened from here (Players): closing them comes back here.
    pub(super) options_return: bool,
}

enum Switching {
    Looking(
        horizon_warpzone::accounts::Job<Vec<horizon_warpzone::warpzone_kit::warp::SwitchableGame>>,
    ),
    Games(Vec<horizon_warpzone::warpzone_kit::warp::SwitchableGame>),
    Failed(String),
}

impl Warp {
    pub(super) fn new(ids: Vec<String>) -> Self {
        Self {
            ids,
            menu: WarpMenu::new(""),
            last: Instant::now(),
            switching: None,
            key_hold: false,
            options_return: false,
        }
    }
}

const WHITE: u32 = u32::MAX;
fn grey() -> u32 {
    rgba(160, 160, 160, 255)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Action(MenuAction),
    Game(usize),
    Back,
}

struct Button_ {
    rect: [f32; 4],
    label: String,
    hit: Hit,
    active: bool,
}

/// A seat's tile: name, how they play, what they play as. A free seat's is dimmed.
struct Tile {
    name: String,
    input: String,
    status: String,
    free: bool,
}

/// A tile's size, and the step to the next one.
const TILE_W: f32 = 96.0;
const TILE_H: f32 = 36.0;
const TILE_STEP: f32 = 100.0;
/// Local seats the tiles offer (P1 and free ones up to this): Minecraft's splitscreen has
/// more, but four is what fits a screen.
const SHOWN_SEATS: usize = 4;

/// What shows a binding: the controller's glyph while the pad drives, else the key cap.
#[derive(Clone)]
enum Cap {
    Pad(Glyph),
    /// The key's name on the cap.
    Key(String),
}

fn pad_job(b: PadButton) -> MenuJob {
    match b {
        PadButton::South => MenuJob::Confirm,
        PadButton::North => MenuJob::Extra,
        PadButton::West => MenuJob::Alternate,
        PadButton::East => MenuJob::Back,
        PadButton::RightBumper => MenuJob::PageNext,
        PadButton::LeftBumper => MenuJob::PagePrev,
        _ => MenuJob::Start,
    }
}

fn key_text(k: &Key) -> String {
    match k {
        Key::Esc => "Esc".into(),
        Key::Enter => "Enter".into(),
        Key::Char(c) => c.to_string(),
        other => format!("{other:?}"),
    }
}

fn cap_of(action: MenuAction, pad: Option<Glyphs>) -> Cap {
    let b = horizon_warpzone::warpzone_kit::warp::binding(action);
    match pad {
        Some(glyphs) => Cap::Pad(Glyph::menu(pad_job(b.button), glyphs)),
        None => Cap::Key(key_text(&b.key)),
    }
}

fn cap_width(atlas: &HudAtlas, cap: &Cap) -> f32 {
    match cap {
        Cap::Pad(g) => horizon_client::pad_glyph::width(atlas, *g),
        Cap::Key(k) => HudBatch::text_width(atlas, k).ceil() + 5.0,
    }
}

/// The cap over the 8 pixel text line at `(x, y)` (its box starts one pixel left of `x`).
fn draw_cap(batch: &mut HudBatch, atlas: &HudAtlas, cap: &Cap, x: f32, y: f32) {
    match cap {
        Cap::Pad(g) => horizon_client::pad_glyph::draw(batch, atlas, *g, x, y),
        Cap::Key(k) => {
            let w = cap_width(atlas, cap);
            let h = horizon_client::pad_glyph::HEIGHT;
            batch.fill(atlas, x - 1.0, y - 2.0, w, h, rgba(200, 200, 200, 255));
            batch.fill(atlas, x, y - 1.0, w - 2.0, h - 3.0, rgba(48, 48, 48, 255));
            batch.text(atlas, k, x + 2.0, y, WHITE, false);
        }
    }
}

/// Back from the game list: B, or Esc.
fn back_cap(pad: Option<Glyphs>) -> Cap {
    match pad {
        Some(glyphs) => Cap::Pad(Glyph::menu(MenuJob::Back, glyphs)),
        None => Cap::Key(key_text(&Key::Esc)),
    }
}

/// The hint bar at the bottom: every action's cap and label, the held one says so. Rows wrap
/// when a language's labels are too long for one.
fn draw_hint_bar(batch: &mut HudBatch, atlas: &HudAtlas, w: f32, h: f32, pad: Option<Glyphs>) {
    use horizon_warpzone::warpzone_kit::{i18n::text, warp::bindings};
    let items: Vec<(Cap, String, f32)> = bindings()
        .iter()
        .map(|b| {
            let cap = cap_of(b.action, pad);
            let label = if b.hold {
                text("wz-menu-hold")
            } else {
                b.text()
            };
            let width = cap_width(atlas, &cap) + 3.0 + HudBatch::text_width(atlas, &label);
            (cap, label, width)
        })
        .collect();
    const GAP: f32 = 10.0;
    let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
    let mut used = 0.0;
    for (i, item) in items.iter().enumerate() {
        let row = rows.last_mut().expect("a row");
        if !row.is_empty() && used + GAP + item.2 > w - 8.0 {
            rows.push(vec![i]);
            used = item.2;
        } else {
            used += if row.is_empty() { 0.0 } else { GAP } + item.2;
            row.push(i);
        }
    }
    let bar = 14.0 * rows.len() as f32 + 4.0;
    batch.fill(atlas, 0.0, h - bar, w, bar, rgba(0, 0, 0, 150));
    for (r, row) in rows.iter().enumerate() {
        let total: f32 =
            row.iter().map(|&i| items[i].2).sum::<f32>() + GAP * (row.len() - 1) as f32;
        let mut x = ((w - total) / 2.0).floor();
        let y = h - bar + 5.0 + 14.0 * r as f32;
        for &i in row {
            let (cap, label, width) = &items[i];
            draw_cap(batch, atlas, cap, x + 1.0, y);
            let cw = cap_width(atlas, cap);
            batch.text(atlas, label, x + cw + 3.0, y, WHITE, true);
            x += width + GAP;
        }
    }
}

/// The hold ring around a cap's box `[x, y, w, h]`: `f` of it drawn, clockwise from the top.
fn draw_ring(batch: &mut HudBatch, atlas: &HudAtlas, [x, y, w, h]: [f32; 4], f: f32) {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let r = w.max(h) / 2.0 + 3.0;
    const DOTS: usize = 32;
    let lit = (f.clamp(0.0, 1.0) * DOTS as f32).round() as usize;
    for i in 0..DOTS {
        let a = i as f32 / DOTS as f32 * std::f32::consts::TAU;
        let (px, py) = (cx + r * a.sin(), cy - r * a.cos());
        let color = if i < lit {
            rgba(255, 255, 255, 240)
        } else {
            rgba(255, 255, 255, 60)
        };
        batch.fill(atlas, px - 1.0, py - 1.0, 2.0, 2.0, color);
    }
}

/// The menu's buttons for a screen of `w`×`h` GUI pixels below `top`.
fn buttons(w: f32, top: f32, switching: Option<&Switching>) -> Vec<Button_> {
    let cx = (w / 2.0).floor();
    let mut v = Vec::new();
    match switching {
        None => {
            let label = |a| wz::binding_text(a);
            v.push(Button_ {
                rect: [cx - 100.0, top, 200.0, 20.0],
                label: label(MenuAction::Resume),
                hit: Hit::Action(MenuAction::Resume),
                active: true,
            });
            v.push(Button_ {
                rect: [cx - 100.0, top + 24.0, 98.0, 20.0],
                label: label(MenuAction::ChangeMode),
                hit: Hit::Action(MenuAction::ChangeMode),
                active: true,
            });
            v.push(Button_ {
                rect: [cx + 2.0, top + 24.0, 98.0, 20.0],
                label: label(MenuAction::SwitchGame),
                hit: Hit::Action(MenuAction::SwitchGame),
                active: true,
            });
            v.push(Button_ {
                rect: [cx - 100.0, top + 48.0, 98.0, 20.0],
                label: label(MenuAction::Players),
                hit: Hit::Action(MenuAction::Players),
                active: true,
            });
            v.push(Button_ {
                rect: [cx + 2.0, top + 48.0, 98.0, 20.0],
                label: label(MenuAction::QuitToMenu),
                hit: Hit::Action(MenuAction::QuitToMenu),
                active: true,
            });
        }
        Some(s) => {
            if let Switching::Games(games) = s {
                for (i, g) in games.iter().enumerate().take(6) {
                    v.push(Button_ {
                        rect: [cx - 100.0, top + 24.0 * i as f32, 200.0, 20.0],
                        label: g.name.clone(),
                        hit: Hit::Game(i),
                        active: true,
                    });
                }
            }
            let n = match s {
                Switching::Games(g) => g.len().min(6),
                _ => 1,
            };
            v.push(Button_ {
                rect: [cx - 100.0, top + 24.0 * n as f32 + 8.0, 200.0, 20.0],
                label: lang::get("gui.back"),
                hit: Hit::Back,
                active: true,
            });
        }
    }
    v
}

/// Warpzone fork: the kit's texts (wz-*) follow Minecraft's language (de_de, zh_cn...).
fn sync_kit_language() {
    static SHOWN: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    let code = lang::code();
    let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    if *shown != code {
        horizon_warpzone::warpzone_kit::i18n::set_language(&code);
        *shown = code;
    }
}

fn wrap_lines(atlas: &HudAtlas, text: &str, width: f32) -> Vec<String> {
    horizon_client::multiplayer::wrap(text, width, atlas)
}

impl Game<'_> {
    /// Warp mode is on (P1's game, in a world).
    pub(super) fn in_warp_mode(&self) -> bool {
        self.warp.is_some() && !self.options.split_guest
    }

    /// ESC / START while playing in warp mode.
    pub(super) fn open_warp_menu(&mut self) {
        if let Some(w) = self.warp.as_mut() {
            w.switching = None;
            w.last = Instant::now();
            w.options_return = false;
        }
        sync_kit_language();
        self.pause_focus = None;
        self.screen = Screen::Warp;
        self.pause_menu = true;
        self.capture(false);
    }

    fn warp_summary(&self) -> String {
        use horizon_client::command::args::GameMode;
        let mode = match self.mode {
            GameMode::Survival => "gameMode.survival",
            GameMode::Creative => "gameMode.creative",
            GameMode::Adventure => "gameMode.adventure",
            GameMode::Spectator => "gameMode.spectator",
        };
        let difficulty = match self.ui.difficulty {
            0 => "options.difficulty.peaceful",
            1 => "options.difficulty.easy",
            3 => "options.difficulty.hard",
            _ => "options.difficulty.normal",
        };
        let world = self
            .integrated
            .as_ref()
            .map(|i| i.world_name.clone())
            .unwrap_or_else(|| lang::get("menu.multiplayer"));
        format!("{world} · {} · {}", lang::get(mode), lang::get(difficulty))
    }

    /// The controller's glyph style while the pad drives the menu, else none (key caps).
    fn warp_pad_style(&self) -> Option<Glyphs> {
        self.pad.in_use.then_some(self.ui.options.pad_glyphs)
    }

    /// One tile per seat: P1, the other local players, free local seats (splitscreen on), then
    /// the players on other machines.
    fn warp_tiles(&self) -> Vec<Tile> {
        use horizon_warpzone::warpzone_kit::i18n::{Arg, format, text};
        let seat = |n: usize| format("wz-tile-seat", &[("seat", Arg::from(n as i64))]);
        let me = self.options.player_name();
        let mut tiles = vec![Tile {
            name: me.clone(),
            input: text(if self.pad.in_use {
                "wz-tile-controller"
            } else {
                "wz-tile-keyboard"
            }),
            status: seat(1),
            free: false,
        }];
        let mut locals = self.split_hud.seats.clone();
        locals.sort_by_key(|(n, _)| *n);
        let mut free: Vec<usize> = if self.settings.extras.splitscreen {
            (2..=SHOWN_SEATS)
                .filter(|n| locals.iter().all(|(s, _)| s != n))
                .collect()
        } else {
            Vec::new()
        };
        free.truncate(SHOWN_SEATS.saturating_sub(1 + locals.len()));
        // Local seats in order: a player (their profile's name, or still picking one), or free.
        let mut seats: Vec<(usize, Option<Option<String>>)> = locals
            .iter()
            .map(|(n, name)| (*n, Some(name.clone())))
            .chain(free.iter().map(|n| (*n, None)))
            .collect();
        seats.sort_by_key(|(n, _)| *n);
        let mut next = seats.last().map_or(1, |s| s.0);
        for (n, player) in seats {
            tiles.push(match player {
                Some(name) => Tile {
                    name: name.unwrap_or_else(|| lang::get("horizon.warpzone.warp.picking")),
                    input: text("wz-tile-controller"),
                    status: seat(n),
                    free: false,
                },
                None => Tile {
                    name: lang::get("horizon.warpzone.warp.free"),
                    input: lang::get("horizon.warpzone.warp.join"),
                    status: seat(n),
                    free: true,
                },
            });
        }
        let local_names: Vec<&String> = locals.iter().filter_map(|(_, n)| n.as_ref()).collect();
        let mut remote = self.remote_online_names().unwrap_or_default();
        remote.retain(|n| *n != me && !local_names.contains(&n));
        for name in remote {
            next += 1;
            tiles.push(Tile {
                name,
                input: text("wz-tile-remote"),
                status: seat(next),
                free: false,
            });
        }
        tiles
    }

    /// Where the buttons start (below the summary, the tiles and the friends line).
    fn warp_layout(&self, w: f32, h: f32) -> (f32, Vec<Tile>, Vec<String>) {
        let tiles = self.warp_tiles();
        let per_row = ((w - 16.0) / TILE_STEP).floor().clamp(1.0, 6.0) as usize;
        let rows = tiles.len().div_ceil(per_row).min(3);
        let mut y = 36.0 + rows as f32 * (TILE_H + 4.0) + 6.0;
        #[cfg(feature = "friends")]
        let friends = super::friends::friends_online_text()
            .map(|t| wrap_lines(&self.gui.atlas, &t, (w - 40.0).min(310.0)))
            .unwrap_or_default();
        // A build without Play with Friends has no Warpzone friends list either.
        #[cfg(not(feature = "friends"))]
        let friends: Vec<String> = Vec::new();
        y += 10.0 * friends.len() as f32 + 6.0;
        let room = (h - 110.0).max(40.0);
        (y.min(room), tiles, friends)
    }

    pub(super) fn draw_warp_menu(&mut self, batch: &mut HudBatch) {
        self.tick_warp_menu();
        let (w, h) = (batch.width, batch.height);
        let pad = self.warp_pad_style();
        // Touch alone (Android without a controller) has no keys to show.
        let caps = pad.is_some() || !cfg!(target_os = "android");
        let (top, tiles, friends) = self.warp_layout(w, h);
        let summary = self.warp_summary();
        let atlas = &self.gui.atlas;
        // The game's frame dimmed behind, as the pause menu has it.
        ui::menu_background(batch, atlas, 0.0, 0.0, w, h, true);
        horizon_client::widgets::begin_screen(|| {
            horizon_client::widgets::ScreenInfo::new("warp", "Warp")
        });
        let cx = (w / 2.0).floor();
        let switching = self.warp.as_ref().and_then(|w| w.switching.as_ref());
        // The mode summary on top, with Change Mode's cap (a click on it changes mode too).
        let summary = match switching {
            Some(_) => horizon_warpzone::warpzone_kit::i18n::text("wz-switch-title"),
            None => summary,
        };
        let sw = HudBatch::text_width(atlas, &summary);
        let mut sx = (cx - sw / 2.0).floor();
        if switching.is_none() && caps {
            let cap = cap_of(MenuAction::ChangeMode, pad);
            let cw = cap_width(atlas, &cap);
            sx = (cx - (sw + cw + 4.0) / 2.0).floor();
            draw_cap(batch, atlas, &cap, sx + 1.0, 15.0);
            sx += cw + 4.0;
        }
        batch.text(atlas, &summary, sx, 15.0, WHITE, true);
        if switching.is_none() {
            let per_row = ((w - 16.0) / TILE_STEP).floor().clamp(1.0, 6.0) as usize;
            let shown = tiles.len().min(per_row * 3);
            for (i, t) in tiles.iter().enumerate().take(shown) {
                let (row, col) = (i / per_row, i % per_row);
                let in_row = shown.saturating_sub(row * per_row).min(per_row);
                let x = (cx - (in_row as f32 * TILE_STEP - (TILE_STEP - TILE_W)) / 2.0
                    + col as f32 * TILE_STEP)
                    .floor();
                let y = 32.0 + row as f32 * (TILE_H + 4.0);
                let (back, name_color) = if t.free {
                    (rgba(0, 0, 0, 60), grey())
                } else {
                    (rgba(0, 0, 0, 140), WHITE)
                };
                horizon_client::graphics_style::fill(batch, atlas, [x, y, TILE_W, TILE_H], back);
                for (j, (line, color)) in [
                    (&t.name, name_color),
                    (&t.input, grey()),
                    (&t.status, grey()),
                ]
                .into_iter()
                .enumerate()
                {
                    let mut s = line.clone();
                    while HudBatch::text_width(atlas, &s) > TILE_W - 6.0 && s.pop().is_some() {}
                    batch.text(atlas, &s, x + 3.0, y + 3.0 + 11.0 * j as f32, color, true);
                }
            }
            for (i, line) in friends.iter().enumerate() {
                let lw = HudBatch::text_width(atlas, line);
                let y = top - 6.0 - 10.0 * (friends.len() - i) as f32;
                batch.text(atlas, line, (cx - lw / 2.0).floor(), y, grey(), true);
            }
        } else if let Some(s) = switching {
            let line = match s {
                Switching::Looking(_) => Some(lang::get("horizon.warpzone.asking")),
                Switching::Games(g) if g.is_empty() => {
                    Some(horizon_warpzone::warpzone_kit::i18n::text("wz-switch-none"))
                }
                Switching::Failed(e) => Some(e.clone()),
                Switching::Games(_) => None,
            };
            if let Some(line) = line {
                let line: String = line;
                for (i, l) in wrap_lines(atlas, &line, (w - 40.0).min(310.0))
                    .iter()
                    .enumerate()
                {
                    let lw = HudBatch::text_width(atlas, l);
                    batch.text(
                        atlas,
                        l,
                        (cx - lw / 2.0).floor(),
                        40.0 + 10.0 * i as f32,
                        WHITE,
                        true,
                    );
                }
            }
        }
        let btn_top = if switching.is_some() { 64.0 } else { top };
        let hold = self.warp.as_ref().and_then(|w| w.menu.hold_progress());
        for b in buttons(w, btn_top, switching) {
            let [x, y, bw, bh] = b.rect;
            let hover = b.active && ui::hovered(self.cursor, x, y, bw, bh);
            let cap = match b.hit {
                _ if !caps => None,
                Hit::Action(a) => Some(cap_of(a, pad)),
                Hit::Back => Some(back_cap(pad)),
                Hit::Game(_) => None,
            };
            let room = cap.as_ref().map_or(0.0, |c| cap_width(atlas, c) + 3.0);
            let label = Text::literal(b.label.clone());
            ui::button_room(batch, atlas, b.rect, &label, b.active, hover, room);
            if let Some(cap) = &cap {
                let (gx, gy) = (x + 4.0, y + ((bh - 8.0) / 2.0).floor());
                draw_cap(batch, atlas, cap, gx, gy);
                if b.hit == Hit::Action(MenuAction::QuitToMenu)
                    && let Some((MenuAction::QuitToMenu, f)) = hold
                {
                    let cw = cap_width(atlas, cap);
                    let rect = [gx - 1.0, gy - 2.0, cw, horizon_client::pad_glyph::HEIGHT];
                    draw_ring(batch, atlas, rect, f);
                }
            }
        }
        if hold.is_some() {
            let t = horizon_warpzone::warpzone_kit::i18n::text("wz-menu-hold");
            let tw = HudBatch::text_width(atlas, &t);
            batch.text(
                atlas,
                &t,
                (cx - tw / 2.0).floor(),
                btn_top + 74.0,
                grey(),
                true,
            );
        }
        if switching.is_none() && caps {
            draw_hint_bar(batch, atlas, w, h, pad);
        }
    }

    /// Time for held actions, and the Switch Game lookup.
    fn tick_warp_menu(&mut self) {
        let q = self.physical_keys.contains(&winit::keyboard::KeyCode::KeyQ);
        let Some(w) = self.warp.as_mut() else { return };
        let ms = w.last.elapsed().as_millis().min(250) as u32;
        w.last = Instant::now();
        if q != w.key_hold {
            w.key_hold = q;
            w.menu.input(MenuInput::Key(Key::Char('Q'), q));
        }
        let act = w.menu.input(MenuInput::Tick { ms });
        if let Some(Switching::Looking(job)) = &w.switching
            && let Some(games) = job.poll()
        {
            w.switching = Some(Switching::Games(games));
        }
        if let Some(a) = act
            && let Err(e) = self.warp_action(a)
        {
            log::warn!("Warpzone: warp menu: {e}");
        }
    }

    fn warp_action(&mut self, action: MenuAction) -> Result<()> {
        match action {
            MenuAction::Resume => {
                self.screen = Screen::Playing;
                self.capture(true);
            }
            MenuAction::ChangeMode => {
                self.pause_focus = None;
                self.screen = Screen::Paused;
            }
            MenuAction::SwitchGame => {
                if let Some(w) = self.warp.as_mut() {
                    w.switching = Some(Switching::Looking(horizon_warpzone::accounts::Job::spawn(
                        "Warpzone games",
                        wz::switchable,
                    )));
                }
            }
            MenuAction::Players => {
                if let Some(w) = self.warp.as_mut() {
                    w.options_return = true;
                }
                self.open_split_settings();
            }
            MenuAction::QuitToMenu => {
                self.warp = None;
                self.close_world()?;
            }
        }
        Ok(())
    }

    fn warp_switch(&mut self, index: usize) -> Result<()> {
        let Some(w) = self.warp.as_mut() else {
            return Ok(());
        };
        let Some(Switching::Games(games)) = &w.switching else {
            return Ok(());
        };
        let Some(game) = games.get(index).cloned() else {
            return Ok(());
        };
        match wz::switch_to(&game.id, &w.ids) {
            Ok(()) => {
                // The other game starts; this one saves and quits as on a stop signal.
                horizon_threads::request_stop();
            }
            Err(e) => w.switching = Some(Switching::Failed(e)),
        }
        Ok(())
    }

    pub(super) fn warp_menu_click(&mut self) -> Result<()> {
        let (w, h) = self.gui_size();
        let switching = self.warp.as_ref().and_then(|w| w.switching.as_ref());
        let top = if switching.is_some() {
            64.0
        } else {
            self.warp_layout(w, h).0
        };
        // The summary line: Change Mode.
        if switching.is_none() && self.cursor.1 >= 12.0 && self.cursor.1 < 26.0 {
            self.audio.play_button_click();
            return self.warp_action(MenuAction::ChangeMode);
        }
        let hit = buttons(w, top, switching)
            .into_iter()
            .find(|b| {
                b.active && ui::hovered(self.cursor, b.rect[0], b.rect[1], b.rect[2], b.rect[3])
            })
            .map(|b| b.hit);
        let Some(hit) = hit else { return Ok(()) };
        self.audio.play_button_click();
        match hit {
            // A click on Quit quits at once: holding is for the keys a press could hit by mistake.
            Hit::Action(a) => self.warp_action(a),
            Hit::Game(i) => self.warp_switch(i),
            Hit::Back => {
                if let Some(w) = self.warp.as_mut() {
                    w.switching = None;
                }
                Ok(())
            }
        }
    }

    /// A key in the warp menu (Esc resumes, or leaves the game list).
    pub(super) fn warp_menu_key(&mut self, key: winit::keyboard::KeyCode) -> Result<()> {
        use winit::keyboard::KeyCode as K;
        if key == K::Escape
            && let Some(w) = self.warp.as_mut()
            && w.switching.is_some()
        {
            w.switching = None;
            return Ok(());
        }
        let k = match key {
            K::Escape => Key::Esc,
            K::Enter | K::NumpadEnter => Key::Enter,
            K::KeyM => Key::Char('M'),
            K::KeyG => Key::Char('G'),
            K::KeyP => Key::Char('P'),
            _ => return Ok(()),
        };
        let action = self
            .warp
            .as_mut()
            .and_then(|w| w.menu.input(MenuInput::Key(k, true)));
        match action {
            Some(a) => self.warp_action(a),
            None => Ok(()),
        }
    }

    /// A controller button in the warp menu. `true` when the menu took it.
    pub(super) fn warp_menu_pad(&mut self, button: Button, down: bool) -> Result<bool> {
        let b = match button {
            Button::North => PadButton::North,
            Button::West => PadButton::West,
            Button::RightBumper => PadButton::RightBumper,
            Button::East => PadButton::East,
            Button::Start if down => {
                let switching = self.warp.as_ref().is_some_and(|w| w.switching.is_some());
                if switching {
                    if let Some(w) = self.warp.as_mut() {
                        w.switching = None;
                    }
                    return Ok(true);
                }
                self.warp_action(MenuAction::Resume)?;
                return Ok(true);
            }
            _ => return Ok(false),
        };
        let Some(w) = self.warp.as_mut() else {
            return Ok(false);
        };
        if w.switching.is_some() {
            // In the game list B goes back; the other buttons are the list's.
            if b == PadButton::East && down {
                w.switching = None;
                return Ok(true);
            }
            return Ok(b == PadButton::East);
        }
        if let Some(a) = w.menu.input(MenuInput::Button(b, down)) {
            self.warp_action(a)?;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_has_the_five_actions_and_a_way_back_from_the_list() {
        let main = buttons(427.0, 120.0, None);
        let hits: Vec<Hit> = main.iter().map(|b| b.hit).collect();
        assert_eq!(
            hits,
            [
                Hit::Action(MenuAction::Resume),
                Hit::Action(MenuAction::ChangeMode),
                Hit::Action(MenuAction::SwitchGame),
                Hit::Action(MenuAction::Players),
                Hit::Action(MenuAction::QuitToMenu),
            ]
        );
        // No two buttons overlap.
        for (i, a) in main.iter().enumerate() {
            for b in &main[i + 1..] {
                let apart = a.rect[0] + a.rect[2] <= b.rect[0]
                    || b.rect[0] + b.rect[2] <= a.rect[0]
                    || a.rect[1] + a.rect[3] <= b.rect[1]
                    || b.rect[1] + b.rect[3] <= a.rect[1];
                assert!(apart, "{:?} {:?}", a.hit, b.hit);
            }
        }
        let empty = buttons(427.0, 64.0, Some(&Switching::Games(Vec::new())));
        assert_eq!(empty.iter().map(|b| b.hit).collect::<Vec<_>>(), [Hit::Back]);
    }
}
