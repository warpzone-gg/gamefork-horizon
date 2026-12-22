// game-module-cfg: any(target_os = "android", test)
// Warpzone fork: from the closed upstream PR #3676 (Android port), brought up to date, then
// reworked after the official touch editions ("several at once, like the
// official Minecraft touch versions").
//! The touchscreen (Android). In the world every finger is followed on its own, so moving,
//! turning, jumping and breaking all work at the same time:
//!
//! * left half: a floating stick appears where the thumb lands; pushed past its ring
//!   straight ahead, the player sprints;
//! * anywhere else: drag to turn the view; a short tap acts on what is under the finger
//!   (attacks an entity, else uses or places), holding the finger still breaks the block
//!   under it (or uses the held item for as long as it is held: food, bows, shields);
//! * buttons: jump (fly up), sneak (a toggle; fly down while flying), the hotbar (tap to
//!   pick, hold to drop), the inventory beside it, chat and the pause menu at the top.
//!
//! In menus a finger is a plain pointer. The controls are laid out like the HUD, in GUI
//! pixels, so they keep their place whatever the screen's density. They feed the same key
//! presses and mouse buttons the physical keyboard does, so rebinds and screens need no
//! Android code of their own; the finger only changes where the pick looks (`touch_aim`).
#![cfg_attr(not(target_os = "android"), allow(dead_code))]
use super::{Game, Screen, Source};
use horizon_client::hud::{HudAtlas, HudBatch, rgba};
use std::time::{Duration, Instant};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalPosition,
    event::{ElementState, MouseButton, TouchPhase, WindowEvent},
    event_loop::ActiveEventLoop,
    keyboard::KeyCode,
    window::WindowId,
};

/// The stick's radius and deadzone, in GUI pixels.
const STICK_RADIUS: f32 = 38.0;
const STICK_DEADZONE: f32 = 0.12;
/// Pushed this far (in radii) and mostly forward, the stick sprints.
const SPRINT_PUSH: f32 = 1.05;
/// A press reaches this far past a button's edge (a thumb is not a cursor).
const SLOP: f32 = 1.2;
/// The hotbar: 182x22 GUI pixels at the bottom centre (`Hud.hotbar`).
const HOTBAR_WIDTH: f32 = 182.0;
const HOTBAR_SLOT: f32 = 20.0;
/// A finger that travels less than this (GUI pixels) is still: a tap or a hold.
const STILL: f64 = 6.0;
/// Held still this long, a finger breaks (or uses) instead of tapping.
const HOLD: Duration = Duration::from_millis(280);
/// Held this long on a hotbar slot, the item is dropped.
const DROP_HOLD: Duration = Duration::from_millis(500);
/// A drag turns the view this many times what a mouse moved as far (in GUI pixels) would:
/// a third of the screen's width turns it about 80 degrees at the default sensitivity.
const LOOK_SPEED: f64 = 3.5;
/// After a finger lifts, the pick still looks where it was: a tap's click is handled by the
/// next tick.
const AIM_AFTER_LIFT: Duration = Duration::from_millis(400);

/// A button on screen. Each is the vanilla key it stands for; they carry icons, not words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Control {
    Jump,
    Sneak,
    Inventory,
    Chat,
    Pause,
}

/// Where the controls sit for a window of `(width, height)` GUI pixels: centre and half size.
struct Layout {
    size: (f32, f32),
    /// The stick's place while no thumb holds it.
    stick: (f32, f32),
    buttons: Vec<(Control, (f32, f32), f32)>,
}

impl Layout {
    fn new((w, h): (f32, f32)) -> Self {
        use Control::*;
        Self {
            size: (w, h),
            stick: (STICK_RADIUS + 18.0, h - STICK_RADIUS - 18.0),
            buttons: vec![
                (Jump, (w - 38.0, h - 42.0), 20.0),
                (Sneak, (w - 38.0, h - 92.0), 15.0),
                (
                    Inventory,
                    (w / 2.0 + HOTBAR_WIDTH / 2.0 + 13.0, h - 11.0),
                    10.0,
                ),
                // Top left: toasts and effects take the top right.
                (Pause, (16.0, 16.0), 11.0),
                (Chat, (44.0, 16.0), 11.0),
            ],
        }
    }

    fn button_at(&self, pos: (f64, f64)) -> Option<Control> {
        self.buttons
            .iter()
            .find(|(_, (cx, cy), r)| {
                let reach = f64::from(r * SLOP);
                (pos.0 - f64::from(*cx)).abs() <= reach && (pos.1 - f64::from(*cy)).abs() <= reach
            })
            .map(|(control, _, _)| *control)
    }

    /// The stick takes a thumb that lands in the lower left of the screen.
    fn in_stick_zone(&self, pos: (f64, f64)) -> bool {
        let (w, h) = self.size;
        pos.0 < f64::from(w * 0.4) && pos.1 > f64::from(h * 0.3)
    }

    /// A stick centred on the thumb, moved in so its ring stays on the screen.
    fn stick_centre(&self, pos: (f64, f64)) -> (f64, f64) {
        let (w, h) = self.size;
        let r = f64::from(STICK_RADIUS) + 4.0;
        (
            pos.0.clamp(r, f64::from(w) - r),
            pos.1.clamp(r, f64::from(h) - r),
        )
    }
}

/// What one finger is doing.
#[derive(Clone, Copy, Debug)]
enum Gesture {
    /// Moving: the stick's centre, where the thumb went down.
    Stick { centre: (f64, f64) },
    /// Turning the view, and tapping or holding on what is under the finger.
    Look {
        last: (f64, f64),
        travel: f64,
        down: Instant,
        /// The mouse button a hold presses (`None` until the hold starts).
        held: Option<MouseButton>,
    },
    /// Holding a button.
    Button(Control),
    /// On a hotbar slot: a tap picks it, a hold drops its item.
    Hotbar {
        slot: usize,
        down: Instant,
        dropped: bool,
    },
}

/// Where the pick looks: a finger's place in normalised device coordinates.
#[derive(Clone, Copy, Debug)]
struct Aim {
    finger: u64,
    ndc: [f64; 2],
    lifted: Option<Instant>,
}

/// The touchscreen's state: every finger on the glass and the controls they drive.
#[derive(Default)]
pub(super) struct Touch {
    fingers: Vec<(u64, Gesture)>,
    /// The stick's direction, `[left, forward]`, as `Keys.analog` reads it.
    stick: [f32; 2],
    /// The knob's offset in radii (for drawing), and whether the stick sprints.
    knob: [f32; 2],
    sprinting: bool,
    /// The buttons down, for their highlight.
    pressed: Vec<Control>,
    aim: Option<Aim>,
}

impl Game<'_> {
    /// A touch: the controls in the world, the pointer in every screen.
    pub(super) fn touch(
        &mut self,
        event_loop: &ActiveEventLoop,
        window: WindowId,
        touch: &winit::event::Touch,
    ) {
        if self.touch_in_world() {
            self.touch_world(touch);
        } else {
            // A screen opened while fingers were down: they hold nothing in the world.
            self.touch_release_all();
            self.touch_pointer(event_loop, window, touch);
        }
    }

    fn touch_in_world(&self) -> bool {
        self.screen == Screen::Playing
            && self.title.is_none()
            && self.player.is_some()
            && !self.ui.hide_gui
    }

    /// The stick's push while a finger holds it (`Keys::analog`).
    pub(super) fn touch_stick(&self) -> Option<[f32; 2]> {
        (self.touch_ui.stick != [0.0, 0.0]).then_some(self.touch_ui.stick)
    }

    /// Where the pick looks while a finger aims (`Game::aim`): from the eyes through the
    /// finger's place on the screen, a unit vector. `None`: the crosshair's direction.
    pub(super) fn touch_aim(&self, eye: [f64; 3]) -> Option<[f64; 3]> {
        let aim = self.touch_ui.aim?;
        if aim.lifted.is_some_and(|at| at.elapsed() > AIM_AFTER_LIFT) {
            return None;
        }
        let [w, h] = self.touch_pixels();
        let aspect = f64::from(w.max(1)) / f64::from(h.max(1));
        let fov = f64::from(self.fov_degrees(1.0, eye));
        Some(screen_ray(self.yaw, self.pitch, fov, aspect, aim.ndc))
    }

    /// Once a tick: fingers held still start breaking (or using), a held hotbar slot drops.
    pub(super) fn touch_tick(&mut self) {
        if !self.touch_in_world() {
            self.touch_release_all();
            return;
        }
        let mut fingers = std::mem::take(&mut self.touch_ui.fingers);
        for (_, gesture) in &mut fingers {
            match gesture {
                Gesture::Look {
                    travel,
                    down,
                    held: held @ None,
                    ..
                } if *travel < STILL && down.elapsed() >= HOLD => {
                    // An item used over time (food, a bow, a shield) is used; anything else
                    // breaks what is under the finger.
                    let using = self.held().is_some_and(|s| self.use_duration(s) > 0);
                    let button = if using {
                        MouseButton::Right
                    } else {
                        MouseButton::Left
                    };
                    self.touch_mouse(button, true);
                    *held = Some(button);
                }
                Gesture::Hotbar {
                    slot,
                    down,
                    dropped: dropped @ false,
                } if down.elapsed() >= DROP_HOLD => {
                    self.selected = *slot;
                    self.touch_key(KeyCode::KeyQ, true);
                    self.touch_key(KeyCode::KeyQ, false);
                    *dropped = true;
                }
                _ => {}
            }
        }
        // Fingers that arrived meanwhile stay.
        fingers.append(&mut self.touch_ui.fingers);
        self.touch_ui.fingers = fingers;
    }

    fn touch_world(&mut self, touch: &winit::event::Touch) {
        let size = self.touch_pixels();
        let batch = HudBatch::new(size, self.settings.gui_scale_inputs());
        let layout = Layout::new((batch.width, batch.height));
        let scale = f64::from(batch.scale);
        let pos = (touch.location.x / scale, touch.location.y / scale);
        let ndc = [
            pos.0 / f64::from(batch.width) * 2.0 - 1.0,
            1.0 - pos.1 / f64::from(batch.height) * 2.0,
        ];
        let id = touch.id;
        match touch.phase {
            TouchPhase::Started => {
                // Like a click into the window: the first touch takes the pointer.
                if !self.captured {
                    self.capture(true);
                }
                // A finger the system never ended (it lost it) is replaced.
                self.touch_end(id, false);
                let has_stick = self
                    .touch_ui
                    .fingers
                    .iter()
                    .any(|(_, g)| matches!(g, Gesture::Stick { .. }));
                let gesture = if let Some(control) = layout.button_at(pos) {
                    self.touch_button(control, true);
                    Gesture::Button(control)
                } else if let Some(slot) = hotbar_slot(pos, layout.size) {
                    // A tap on a hotbar slot picks it, as the number keys do.
                    self.selected = slot;
                    Gesture::Hotbar {
                        slot,
                        down: Instant::now(),
                        dropped: false,
                    }
                } else if !has_stick && layout.in_stick_zone(pos) {
                    let centre = layout.stick_centre(pos);
                    self.touch_ui.knob = [0.0; 2];
                    Gesture::Stick { centre }
                } else {
                    self.touch_ui.aim = Some(Aim {
                        finger: id,
                        ndc,
                        lifted: None,
                    });
                    Gesture::Look {
                        last: pos,
                        travel: 0.0,
                        down: Instant::now(),
                        held: None,
                    }
                };
                self.touch_ui.fingers.push((id, gesture));
            }
            TouchPhase::Moved => {
                let Some(index) = self.touch_ui.fingers.iter().position(|(f, _)| *f == id) else {
                    return;
                };
                let mut gesture = self.touch_ui.fingers[index].1;
                match &mut gesture {
                    Gesture::Look { last, travel, .. } => {
                        let (dx, dy) = (pos.0 - last.0, pos.1 - last.1);
                        *travel += (dx * dx + dy * dy).sqrt();
                        *last = pos;
                        // MouseHandler.onMove with the pointer grabbed: the view turns once
                        // the frame applies the accumulated movement. A finger's motion is
                        // relative from the start: no "first move after the grab" to drop.
                        self.mouse.add_motion(dx * LOOK_SPEED, dy * LOOK_SPEED);
                        self.last_input = Instant::now();
                        if let Some(aim) = &mut self.touch_ui.aim
                            && aim.finger == id
                        {
                            aim.ndc = ndc;
                        }
                    }
                    Gesture::Stick { centre } => {
                        let push = [
                            (pos.0 - centre.0) as f32 / STICK_RADIUS,
                            -((pos.1 - centre.1) as f32 / STICK_RADIUS),
                        ];
                        self.touch_stick_to(push);
                    }
                    Gesture::Button(_) | Gesture::Hotbar { .. } => {}
                }
                self.touch_ui.fingers[index].1 = gesture;
            }
            TouchPhase::Ended => self.touch_end(id, true),
            TouchPhase::Cancelled => self.touch_end(id, false),
        }
    }

    /// The stick pushed by `push` radii (`[right, forward]` as the finger moved).
    fn touch_stick_to(&mut self, push: [f32; 2]) {
        let length = (push[0] * push[0] + push[1] * push[1]).sqrt();
        let shown = if length > 1.0 {
            [push[0] / length, push[1] / length]
        } else {
            push
        };
        self.touch_ui.knob = shown;
        self.touch_ui.stick =
            horizon_client::gamepad::move_vector(push, STICK_DEADZONE).unwrap_or([0.0; 2]);
        // Pushed past the ring, straight ahead: sprint (and keep sprinting until the thumb
        // comes back well inside it).
        let ahead = push[1] > 0.0 && push[0].abs() < push[1] * 0.6;
        let sprint = if self.touch_ui.sprinting {
            ahead && length > 0.8
        } else {
            ahead && length >= SPRINT_PUSH
        };
        if sprint != self.touch_ui.sprinting {
            self.touch_ui.sprinting = sprint;
            self.touch_key(KeyCode::ControlLeft, sprint);
        }
    }

    /// A finger left the glass (`lifted`) or the system took it back.
    fn touch_end(&mut self, id: u64, lifted: bool) {
        let Some(index) = self.touch_ui.fingers.iter().position(|(f, _)| *f == id) else {
            return;
        };
        let (_, gesture) = self.touch_ui.fingers.remove(index);
        if let Some(aim) = &mut self.touch_ui.aim
            && aim.finger == id
        {
            aim.lifted = Some(Instant::now());
        }
        match gesture {
            Gesture::Look {
                held: Some(button), ..
            } => self.touch_mouse(button, false),
            // A tap: an entity under the finger is attacked, anything else is used (a
            // block placed, a door opened, an item thrown), as the official touch editions do.
            Gesture::Look { travel, .. } if lifted && travel < STILL => {
                let button = if self.pick_entity_hit().is_some() {
                    MouseButton::Left
                } else {
                    MouseButton::Right
                };
                self.touch_mouse(button, true);
                self.touch_mouse(button, false);
            }
            Gesture::Look { .. } | Gesture::Hotbar { .. } => {}
            Gesture::Stick { .. } => {
                self.touch_ui.stick = [0.0; 2];
                self.touch_ui.knob = [0.0; 2];
                if self.touch_ui.sprinting {
                    self.touch_ui.sprinting = false;
                    self.touch_key(KeyCode::ControlLeft, false);
                }
            }
            Gesture::Button(control) => self.touch_button(control, false),
        }
    }

    /// Every finger lets go (a screen opened, the world closed).
    fn touch_release_all(&mut self) {
        let ids: Vec<u64> = self.touch_ui.fingers.iter().map(|(f, _)| *f).collect();
        for id in ids {
            self.touch_end(id, false);
        }
        self.touch_ui.aim = None;
    }

    fn touch_cursor(
        &mut self,
        event_loop: &ActiveEventLoop,
        window: WindowId,
        touch: &winit::event::Touch,
    ) {
        let device_id = touch.device_id;
        let position: PhysicalPosition<f64> = touch.location;
        self.window_event(
            event_loop,
            window,
            WindowEvent::CursorMoved {
                device_id,
                position,
            },
        );
    }

    /// The finger left the glass: a touchscreen has no pointer that stays, so nothing stays
    /// hovered (a tooltip shown under the finger went with it, Warpzone fork).
    fn touch_lift(
        &mut self,
        event_loop: &ActiveEventLoop,
        window: WindowId,
        device_id: winit::event::DeviceId,
    ) {
        self.window_event(
            event_loop,
            window,
            WindowEvent::CursorMoved {
                device_id,
                position: PhysicalPosition::new(-10_000.0, -10_000.0),
            },
        );
    }

    /// The touchscreen as a mouse, for menus and every other screen: a tap
    /// moves the cursor and presses the left button; a drag moves the cursor
    /// and, with the pointer grabbed, turns the view through relative motion,
    /// as a mouse's does. Only the finger that began the touch is followed.
    fn touch_pointer(
        &mut self,
        event_loop: &ActiveEventLoop,
        window: WindowId,
        touch: &winit::event::Touch,
    ) {
        let (x, y) = (touch.location.x, touch.location.y);
        let device_id = touch.device_id;
        let press = |state| WindowEvent::MouseInput {
            device_id,
            state,
            button: MouseButton::Left,
        };
        let last = match (touch.phase, self.touch) {
            (TouchPhase::Started, _) => {
                self.ime_touch(y);
                self.touch = Some((touch.id, (x, y)));
                self.touch_cursor(event_loop, window, touch);
                self.window_event(event_loop, window, press(ElementState::Pressed));
                return;
            }
            (TouchPhase::Cancelled, Some((finger, _))) if finger == touch.id => {
                self.touch = None;
                self.window_event(event_loop, window, press(ElementState::Released));
                self.touch_lift(event_loop, window, device_id);
                return;
            }
            (TouchPhase::Moved | TouchPhase::Ended, Some((finger, last))) if finger == touch.id => {
                Some(last)
            }
            _ => None,
        };
        if let Some((last_x, last_y)) = last {
            self.touch_cursor(event_loop, window, touch);
            if touch.phase == TouchPhase::Ended {
                self.touch = None;
                self.window_event(event_loop, window, press(ElementState::Released));
                self.touch_lift(event_loop, window, device_id);
            } else {
                self.touch = Some((touch.id, (x, y)));
                self.device_event(
                    event_loop,
                    device_id,
                    winit::event::DeviceEvent::MouseMotion {
                        delta: (x - last_x, y - last_y),
                    },
                );
            }
        }
    }

    fn touch_key(&mut self, key: KeyCode, down: bool) {
        if let Err(e) = self.mapped_key(key, down, false, key, Source::Keyboard) {
            log::warn!("Horizon: touch key {key:?}: {e}");
        }
    }

    fn touch_mouse(&mut self, button: MouseButton, down: bool) {
        if let Err(e) = self.play_mouse(button, down) {
            log::warn!("Horizon: touch {button:?}: {e}");
        }
    }

    fn touch_flying(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.flying)
    }

    fn touch_sneaking(&self) -> bool {
        self.keys.raw(&KeyCode::ShiftLeft)
    }

    /// An on-screen button: the key it stands for.
    fn touch_button(&mut self, control: Control, down: bool) {
        if down {
            self.touch_ui.pressed.push(control);
        } else {
            self.touch_ui.pressed.retain(|c| *c != control);
        }
        match control {
            Control::Jump => self.touch_key(KeyCode::Space, down),
            // Flying, sneak is held to sink; on foot it is a toggle, as in the touch editions.
            Control::Sneak if self.touch_flying() => self.touch_key(KeyCode::ShiftLeft, down),
            Control::Sneak if down => {
                let on = !self.touch_sneaking();
                // With Sneak set to Toggle, every press flips it; with Hold, the key stays down.
                if self.settings.toggle_crouch {
                    self.touch_key(KeyCode::ShiftLeft, true);
                    self.touch_key(KeyCode::ShiftLeft, false);
                } else {
                    self.touch_key(KeyCode::ShiftLeft, on);
                }
            }
            Control::Sneak => {}
            // These open a screen: only the press matters, so a finger still down when the
            // screen opens leaves no key held in the world.
            Control::Inventory if down => self.touch_press(KeyCode::KeyE),
            Control::Chat if down => self.touch_press(KeyCode::KeyT),
            Control::Pause if down => self.touch_press(KeyCode::Escape),
            Control::Inventory | Control::Chat | Control::Pause => {}
        }
    }

    fn touch_press(&mut self, key: KeyCode) {
        if let Err(e) = self.key_pressed(key, key) {
            log::warn!("Horizon: touch key {key:?}: {e}");
        }
    }

    /// The window in physical pixels, as the renderer last saw it.
    fn touch_pixels(&self) -> [u32; 2] {
        self.renderer.as_ref().map_or_else(
            || {
                self.window
                    .as_ref()
                    .map(|w| w.inner_size().into())
                    .unwrap_or([1, 1])
            },
            |r| [r.config.width, r.config.height],
        )
    }

    /// Draw the controls over the HUD (Android, in the world).
    pub(super) fn draw_touch_controls(&mut self, batch: &mut HudBatch) {
        let layout = Layout::new((batch.width, batch.height));
        let atlas = &self.gui.atlas;
        let stick = self.touch_ui.fingers.iter().find_map(|(_, g)| match g {
            Gesture::Stick { centre } => Some((centre.0 as f32, centre.1 as f32)),
            _ => None,
        });
        let (sx, sy) = stick.unwrap_or(layout.stick);
        let active = stick.is_some();
        ring(
            batch,
            atlas,
            (sx, sy),
            STICK_RADIUS,
            STICK_RADIUS - 2.0,
            rgba(255, 255, 255, if active { 110 } else { 60 }),
        );
        disc(
            batch,
            atlas,
            (sx, sy),
            STICK_RADIUS - 2.0,
            rgba(0, 0, 0, if active { 70 } else { 45 }),
        );
        let knob = STICK_RADIUS * 0.42;
        let [kx, ky] = self.touch_ui.knob;
        // `knob` is `[right, forward]` and the batch draws y down, so forward lifts it.
        let knob_colour = if self.touch_ui.sprinting {
            rgba(140, 220, 110, 200)
        } else {
            rgba(255, 255, 255, if active { 170 } else { 90 })
        };
        disc(
            batch,
            atlas,
            (sx + kx * STICK_RADIUS, sy - ky * STICK_RADIUS),
            knob,
            knob_colour,
        );
        let flying = self.touch_flying();
        let sneaking = self.touch_sneaking();
        for (control, (cx, cy), r) in &layout.buttons {
            let lit = self.touch_ui.pressed.contains(control)
                || (*control == Control::Sneak && sneaking && !flying);
            panel(batch, atlas, (*cx, *cy), *r, lit);
            let white = rgba(255, 255, 255, 230);
            match control {
                Control::Jump => arrow(batch, atlas, (*cx, *cy), 6.0, true, white),
                Control::Sneak if flying => arrow(batch, atlas, (*cx, *cy), 5.0, false, white),
                Control::Sneak => {
                    // A crouching figure's cue: a bar under a down arrow.
                    arrow(batch, atlas, (*cx, *cy - 2.0), 4.0, false, white);
                    batch.fill(atlas, cx - 5.0, cy + 4.0, 10.0, 2.0, white);
                }
                Control::Inventory => {
                    for i in -1..=1 {
                        batch.fill(atlas, cx + i as f32 * 4.0 - 1.0, cy - 1.0, 2.0, 2.0, white);
                    }
                }
                Control::Pause => {
                    batch.fill(atlas, cx - 4.0, cy - 4.0, 3.0, 8.0, white);
                    batch.fill(atlas, cx + 1.0, cy - 4.0, 3.0, 8.0, white);
                }
                Control::Chat => {
                    batch.fill(atlas, cx - 5.0, cy - 4.0, 10.0, 6.0, white);
                    batch.fill(atlas, cx - 3.0, cy + 2.0, 2.0, 2.0, white);
                    batch.fill(atlas, cx - 3.0, cy - 2.0, 6.0, 1.0, rgba(40, 40, 40, 230));
                }
            }
        }
    }
}

/// From the eyes through a place on the screen (`ndc`, -1..1, y up), a unit vector, for a
/// view of `yaw`/`pitch` with a vertical field of view of `fov` degrees.
fn screen_ray(yaw: f32, pitch: f32, fov: f64, aspect: f64, ndc: [f64; 2]) -> [f64; 3] {
    let (y, p) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
    let forward = [-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos()];
    let right = [-y.cos(), 0.0, -y.sin()];
    // right x forward.
    let up = [
        right[1] * forward[2] - right[2] * forward[1],
        right[2] * forward[0] - right[0] * forward[2],
        right[0] * forward[1] - right[1] * forward[0],
    ];
    let t = (fov.to_radians() / 2.0).tan();
    let (sx, sy) = (ndc[0] * t * aspect, ndc[1] * t);
    let d: [f64; 3] = std::array::from_fn(|i| forward[i] + right[i] * sx + up[i] * sy);
    let length = d.iter().map(|v| v * v).sum::<f64>().sqrt();
    d.map(|v| v / length)
}

/// A filled circle, in rows of GUI pixels.
fn disc(batch: &mut HudBatch, atlas: &HudAtlas, (cx, cy): (f32, f32), r: f32, colour: u32) {
    let rows = r.ceil() as i32;
    for i in -rows..rows {
        let y = i as f32 + 0.5;
        let half = (r * r - y * y).max(0.0).sqrt().round();
        if half > 0.0 {
            batch.fill(
                atlas,
                (cx - half).round(),
                (cy + i as f32).round(),
                half * 2.0,
                1.0,
                colour,
            );
        }
    }
}

/// A ring between radii `inner` and `outer`.
fn ring(
    batch: &mut HudBatch,
    atlas: &HudAtlas,
    (cx, cy): (f32, f32),
    outer: f32,
    inner: f32,
    colour: u32,
) {
    let rows = outer.ceil() as i32;
    for i in -rows..rows {
        let y = i as f32 + 0.5;
        let ho = (outer * outer - y * y).max(0.0).sqrt().round();
        let hi = (inner * inner - y * y).max(0.0).sqrt().round();
        let top = (cy + i as f32).round();
        if ho <= 0.0 {
            continue;
        }
        if hi <= 0.0 {
            batch.fill(atlas, (cx - ho).round(), top, ho * 2.0, 1.0, colour);
        } else {
            batch.fill(atlas, (cx - ho).round(), top, ho - hi, 1.0, colour);
            batch.fill(atlas, (cx + hi).round(), top, ho - hi, 1.0, colour);
        }
    }
}

/// A button's square: dark glass with a light edge, lighter while pressed.
fn panel(batch: &mut HudBatch, atlas: &HudAtlas, (cx, cy): (f32, f32), r: f32, lit: bool) {
    let edge = rgba(255, 255, 255, if lit { 160 } else { 70 });
    let (x, y, s) = ((cx - r).round(), (cy - r).round(), (r * 2.0).round());
    batch.fill(atlas, x, y, s, 1.0, edge);
    batch.fill(atlas, x, y + s - 1.0, s, 1.0, edge);
    batch.fill(atlas, x, y + 1.0, 1.0, s - 2.0, edge);
    batch.fill(atlas, x + s - 1.0, y + 1.0, 1.0, s - 2.0, edge);
    batch.fill(
        atlas,
        x + 1.0,
        y + 1.0,
        s - 2.0,
        s - 2.0,
        if lit {
            rgba(200, 200, 200, 110)
        } else {
            rgba(0, 0, 0, 90)
        },
    );
}

/// An arrow pointing up (or down) with its head `size` rows tall.
fn arrow(
    batch: &mut HudBatch,
    atlas: &HudAtlas,
    (cx, cy): (f32, f32),
    size: f32,
    up: bool,
    colour: u32,
) {
    let rows = size as i32;
    let total = size * 1.6;
    let top = (cy - total / 2.0).round();
    for k in 0..rows {
        let row = if up { k } else { rows - 1 - k } as f32;
        let half = row + 1.0;
        batch.fill(
            atlas,
            cx.round() - half,
            top + if up {
                k as f32
            } else {
                total - rows as f32 + k as f32
            },
            half * 2.0,
            1.0,
            colour,
        );
    }
    let stem = (total - size).round();
    let stem_top = if up { top + size } else { top };
    batch.fill(atlas, cx.round() - 1.5, stem_top, 3.0, stem, colour);
}

/// The hotbar slot under `pos`, if the press landed on the hotbar.
fn hotbar_slot(pos: (f64, f64), (w, h): (f32, f32)) -> Option<usize> {
    let x0 = f64::from(w / 2.0 - HOTBAR_WIDTH / 2.0);
    let y0 = f64::from(h - 23.0);
    if pos.0 >= x0 && pos.0 < x0 + f64::from(HOTBAR_WIDTH) && pos.1 >= y0 && pos.1 <= f64::from(h) {
        Some((((pos.0 - x0) / f64::from(HOTBAR_SLOT)) as usize).min(8))
    } else {
        None
    }
}

/// The tutorial toast's title and description for a touchscreen (`None`: vanilla's text fits).
pub(super) fn tutorial_text(hint: super::tutorial::Hint) -> Option<(String, String)> {
    use super::tutorial::Hint;
    use horizon_client::lang::get_or;
    Some(match hint {
        Hint::Move => (
            get_or("horizon.touch.tutorial.move.title", "Move with the stick"),
            get_or(
                "horizon.touch.tutorial.move.jump",
                "Jump with the arrow on the right",
            ),
        ),
        Hint::Look => (
            get_or("tutorial.look.title", "Look around"),
            get_or(
                "horizon.touch.tutorial.look.description",
                "Drag across the screen to turn",
            ),
        ),
        Hint::PunchTree => (
            get_or("tutorial.punch_tree.title", "Punch the tree"),
            get_or(
                "horizon.touch.tutorial.punch_tree.description",
                "Hold your finger on the tree",
            ),
        ),
        Hint::OpenInventory => (
            get_or("tutorial.open_inventory.title", "Open inventory"),
            get_or(
                "horizon.touch.tutorial.open_inventory.description",
                "Tap the button beside the hotbar",
            ),
        ),
        Hint::FindTree | Hint::CraftPlanks | Hint::SocialInteractions => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    #[test]
    fn the_screen_centre_is_the_view_direction() {
        for (yaw, pitch) in [(0.0, 0.0), (90.0, 30.0), (-135.0, -60.0)] {
            let centre = screen_ray(yaw, pitch, 70.0, 16.0 / 9.0, [0.0, 0.0]);
            assert!(close(centre, super::super::view_vector(yaw, pitch)));
        }
    }

    #[test]
    fn the_screen_edges_are_half_the_field_of_view_away() {
        // Facing south (+z): the right edge of a square 90° view is 45° toward west (-x),
        // the top edge 45° up.
        let s = std::f64::consts::FRAC_1_SQRT_2;
        assert!(close(
            screen_ray(0.0, 0.0, 90.0, 1.0, [1.0, 0.0]),
            [-s, 0.0, s]
        ));
        assert!(close(
            screen_ray(0.0, 0.0, 90.0, 1.0, [0.0, 1.0]),
            [0.0, s, s]
        ));
    }

    #[test]
    fn hotbar_slots_follow_the_hud() {
        let size = (400.0, 240.0);
        assert_eq!(hotbar_slot((109.5, 230.0), size), Some(0));
        assert_eq!(hotbar_slot((290.0, 230.0), size), Some(8));
        assert_eq!(hotbar_slot((200.0, 200.0), size), None);
    }

    #[test]
    fn controls_do_not_overlap_the_stick_or_each_other() {
        for size in [
            (427.0, 267.0),
            (600.0, 270.0),
            (480.0, 270.0),
            (360.0, 240.0),
        ] {
            let layout = Layout::new(size);
            for (control, (cx, cy), _) in &layout.buttons {
                let at = (f64::from(*cx), f64::from(*cy));
                assert_eq!(layout.button_at(at), Some(*control), "{size:?}");
                assert!(hotbar_slot(at, size).is_none(), "{control:?} on the hotbar");
            }
        }
    }
}
