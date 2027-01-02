// SPDX-License-Identifier: MIT
//! The game in its window: what the player does comes in, the picture and the sound go out. The same
//! in a program and in a web page.

use crate::Content;
use eframe::egui;
use orbe_gpu::Subject;
use orbe_input::{Event, Input, MouseMode};
use orbe_math::{Color, Vec2};
use orbe_render::{build_draw_list_at, MAX_DIMENSION};
use orbe_render3d::{build_scene3d_with, dive, is_space, prepare_with, Orbit, Probes, When};
use orbe_runtime::{Game, SoundChange};
use orbe_screen::Screen;
use std::collections::HashMap;
use std::sync::Arc;

/// Longest step the game takes at once, so a stalled window does not make it jump.
const MAX_STEP: f64 = 0.1;
/// Largest side of the game's view, in its own pixels; a bigger window shows it stretched.
const MAX_SIDE: u32 = 1600;
/// Largest side of the picture a graphics card draws, in pixels.
const FINEST: f32 = 4096.0;
/// The colour behind the scene, linear.
const CLEAR: Color = Color {
    r: 0.012,
    g: 0.014,
    b: 0.02,
    a: 1.0,
};
/// The key code the game sees for an egui key; a key Orbe has no name for gets one nothing is
/// bound to.
fn key_code(key: egui::Key) -> u32 {
    use egui::Key;
    let name = match key {
        Key::ArrowLeft => "ArrowLeft",
        Key::ArrowRight => "ArrowRight",
        Key::ArrowUp => "ArrowUp",
        Key::ArrowDown => "ArrowDown",
        Key::Num0 => "Num0",
        Key::Num1 => "Num1",
        Key::Num2 => "Num2",
        Key::Num3 => "Num3",
        Key::Num4 => "Num4",
        Key::Num5 => "Num5",
        Key::Num6 => "Num6",
        Key::Num7 => "Num7",
        Key::Num8 => "Num8",
        Key::Num9 => "Num9",
        other => other.name(),
    };
    orbe_input::key_code(name).unwrap_or(u32::MAX)
}

struct Running {
    game: Game,
    content: Content,
    orbit: Orbit,
    /// What draws the game and shows it.
    screen: Screen,
    /// What the reflection probes of the scene saw.
    probes: Probes,
    /// How finely the scene is drawn.
    pace: crate::pace::Pace,
    frames: u64,
    reported: usize,
    speaker: Option<orbe_speaker::Speaker>,
    /// Bus volumes set while there is no sound output yet.
    buses: Vec<orbe_speaker::Bus>,
    pads: orbe_pad::Pads,
    /// The sounds already copied out of the pack, by name.
    sounds: HashMap<String, Arc<[u8]>>,
    last_error: Option<String>,
    /// How the scene was shown last.
    shown: Option<orbe_render::Shown>,
    mouse: orbe_screen::Mouse,
}

/// The window of a running game, or why it does not run.
pub struct Player {
    state: Result<Running, String>,
}

impl Player {
    /// Starts the game that was loaded, drawn with `screen`.
    pub fn new(loaded: Result<Content, String>, screen: Screen) -> Player {
        let state = loaded.map(|content| {
            let mut orbit = Orbit::default();
            let mut game = content.game();
            #[cfg(target_arch = "wasm32")]
            game.set_save_store(Box::new(crate::web::Shelf::new(&content.project.name)));
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(folder) = orbe_runtime::save_folder(&content.project.name) {
                game.set_save_folder(folder);
            }
            orbit.frame(&build_scene3d_with(game.tree(), &content.models));
            let last_error = content.problems.first().cloned();
            Running {
                game,
                pads: orbe_pad::Pads::new(),
                content,
                orbit,
                screen,
                probes: Probes::default(),
                pace: Default::default(),
                frames: 0,
                reported: 0,
                speaker: None,
                buses: Vec::new(),
                sounds: HashMap::new(),
                last_error,
                shown: None,
                mouse: Default::default(),
            }
        });
        Player { state }
    }
}

impl eframe::App for Player {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        match &mut self.state {
            Err(message) => {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.centered_and_justified(|ui| {
                        ui.label(message.as_str());
                    });
                });
            }
            Ok(running) => running.frame(ui, &ctx),
        }
    }
}

impl Running {
    /// Starts the sounds the game asked for, opening the sound output the first time; whatever
    /// goes wrong becomes the last error.
    fn play_sounds(&mut self) {
        self.buses.extend(self.game.take_buses());
        let requests = self.game.take_sounds();
        if let Some(speaker) = &self.speaker {
            for bus in self.buses.drain(..) {
                speaker.set_bus(bus);
            }
            self.game.hear_buses(speaker.levels());
        }
        for request in requests {
            let (name, bytes) = match self.content.sound(&request.stream) {
                Ok(found) => found,
                Err(e) => {
                    self.last_error = Some(format!("{}: {e}", request.node));
                    self.game.sound_ended(request.voice);
                    continue;
                }
            };
            if self.speaker.is_none() {
                match orbe_speaker::Speaker::open() {
                    Ok(speaker) => {
                        // What was set before there was anything to hear.
                        for bus in self.buses.drain(..) {
                            speaker.set_bus(bus);
                        }
                        self.speaker = Some(speaker);
                    }
                    Err(e) => {
                        self.last_error = Some(e);
                        self.game.sound_ended(request.voice);
                        continue;
                    }
                }
            }
            let data = match self.sounds.get(&name) {
                Some(data) => Arc::clone(data),
                None => {
                    let data: Arc<[u8]> = Arc::from(bytes);
                    self.sounds.insert(name.clone(), Arc::clone(&data));
                    data
                }
            };
            if let Some(speaker) = &self.speaker {
                let how = orbe_speaker::How {
                    voice: request.voice,
                    heard: request.heard,
                    fade_in: request.fade_in,
                    looping: request.looping,
                    bus: request.bus,
                    tag: request.node,
                };
                speaker.play_bytes(&name, data, how);
            }
        }
        let changes = self.game.take_sound_changes();
        if let Some(speaker) = &self.speaker {
            for change in changes {
                match change {
                    SoundChange::Heard { voice, heard } => speaker.change(voice, heard),
                    SoundChange::Stop { voice, fade } => speaker.stop(voice, fade),
                };
            }
            while let Some(voice) = speaker.ended() {
                self.game.sound_ended(voice);
            }
            let mut held = self.game.held_sounds();
            held.sort();
            speaker.hold(&held);
            speaker.pump();
        }
        if let Some(problem) = self.speaker.as_ref().and_then(|s| s.problem()) {
            self.last_error = Some(problem);
        }
    }

    /// Has the window fill the screen or not as the scripts ask, and tells them how it is.
    fn fill_screen(&mut self, ctx: &egui::Context) {
        let asked = self.game.take_fullscreen();
        #[cfg(not(target_arch = "wasm32"))]
        let full = {
            if let Some(on) = asked {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
            }
            let now = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            asked.unwrap_or(now)
        };
        #[cfg(target_arch = "wasm32")]
        let full = {
            let clicked = ctx.input(|i| i.pointer.any_released() || i.any_touches());
            let first = (self.frames <= 1 && self.content.project.screen.full).then_some(true);
            crate::web::fill_screen(asked.or(first), clicked)
        };
        self.game.fills_screen(full);
    }

    fn frame(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let size = ui.available_size();
        let fitted = self.content.project.screen.fitted(size.x, size.y);
        // A window without an end is drawn with fewer units, each a little bigger.
        let units = fitted.size.0.max(fitted.size.1) as f32;
        let most = match self.content.project.screen.grows {
            orbe_project::Grows::Free => MAX_SIDE as f32,
            _ => MAX_DIMENSION as f32,
        };
        let less = (most / units.max(1.0)).min(1.0);
        let own = |side: u32| ((side as f32 * less) as u32).clamp(1, MAX_DIMENSION);
        let (w, h) = (own(fitted.size.0), own(fitted.size.1));
        self.game.set_screen(Vec2::new(w as f32, h as f32));
        self.game.set_letters(self.content.textures.letters());
        // Before the buttons, so that a click lands where it was made.
        let pointer = ctx.input(|i| i.pointer.latest_pos());
        let captured = self.game.mouse_mode() == MouseMode::Captured;
        #[cfg(target_arch = "wasm32")]
        let by = crate::web::moved(captured, ctx.input(|i| i.pointer.any_pressed()));
        #[cfg(not(target_arch = "wasm32"))]
        let by = self.mouse.is_captured().then(|| self.mouse.moved(ctx));
        if let Some(by) = by {
            if by != Vec2::ZERO {
                self.game.handle(Event::MouseMoved(by));
            }
        } else if let (Some(shown), Some(pos), false) = (&self.shown, pointer, captured) {
            let (pixel, world) = shown.under(Vec2::new(pos.x, pos.y));
            self.game.handle(Event::MousePosition(pixel));
            self.game.point_at(world);
        }
        if let Some((least, most)) = self.shown.map(|s| s.seen()) {
            self.game.see(least, most);
        }
        for event in self.pads.events() {
            self.game.handle(event);
        }
        let mut copied = None;
        let dt = ctx.input(|i| {
            for event in &i.events {
                match event {
                    egui::Event::Key {
                        key,
                        pressed,
                        repeat: false,
                        ..
                    } => self.game.handle(Event::Button {
                        input: Input::Key(key_code(*key)),
                        down: *pressed,
                    }),
                    egui::Event::ModifiersChanged(m) => {
                        self.game.hold(m.shift, m.ctrl, m.alt, m.mac_cmd);
                    }
                    egui::Event::Copy => copied = self.game.copy(),
                    egui::Event::Cut => copied = self.game.cut(),
                    egui::Event::Text(text) | egui::Event::Paste(text) => {
                        self.game.type_text(text);
                    }
                    egui::Event::PointerButton {
                        button, pressed, ..
                    } => self.game.handle(Event::Button {
                        input: Input::MouseButton(match button {
                            egui::PointerButton::Primary => 0,
                            egui::PointerButton::Secondary => 1,
                            egui::PointerButton::Middle => 2,
                            egui::PointerButton::Extra1 => 3,
                            egui::PointerButton::Extra2 => 4,
                        }),
                        down: *pressed,
                    }),
                    egui::Event::MouseWheel { unit, delta, .. } => {
                        self.game.turn_wheel(orbe_runtime::wheel_units(
                            delta.x,
                            delta.y,
                            *unit == egui::MouseWheelUnit::Point,
                        ));
                    }
                    _ => {}
                }
            }
            // Also when the window lost the keyboard and nothing said so.
            let m = i.modifiers;
            self.game.hold(m.shift, m.ctrl, m.alt, m.mac_cmd);
            f64::from(i.stable_dt)
        });
        if is_space(self.game.tree()) {
            self.pace.frame(ctx.input(|i| i.unstable_dt));
        }
        if let Some(text) = copied {
            ctx.copy_text(text);
        }
        let dt = if dt.is_finite() {
            dt.clamp(0.0, MAX_STEP)
        } else {
            0.0
        };
        let textures = &self.content.textures;
        self.game.update_with(dt, &|tree, h, text| {
            orbe_render::letter_widths(tree, textures, h, text)
        });
        self.frames = self.frames.wrapping_add(1);
        let failures = self.game.failures();
        if failures.len() > self.reported {
            if let Some(f) = failures.get(self.reported) {
                self.last_error = Some(format!("{}: {}", f.node, f.error));
            }
            self.reported = failures.len();
        }
        self.play_sounds();
        self.fill_screen(ctx);
        // A page cannot be closed from inside, so there the game goes on.
        #[cfg(not(target_arch = "wasm32"))]
        if self.game.quits() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        for asked in self.game.take_vibrations() {
            self.pads.vibrate(asked);
        }
        let mode = self.game.mouse_mode();
        // In a browser the player takes the pointer back with Escape, and then sees it.
        #[cfg(target_arch = "wasm32")]
        let mode = if captured && by.is_none() {
            MouseMode::Visible
        } else {
            mode
        };
        self.mouse.show(ctx, mode, self.game.cursor(), true, true);
        for link in self.game.take_links() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(link));
        }
        // A card draws every pixel of the screen; the processor draws only the game's own.
        let long = w.max(h) as f32;
        let density = if self.screen.device().is_some() {
            let real = fitted.shown.0.max(fitted.shown.1) * ctx.pixels_per_point();
            let whole = (real.min(FINEST) / long).max(1.0);
            if is_space(self.game.tree()) {
                let grain = self.pace.grain();
                self.screen.set_smooth(grain.smooth);
                whole * grain.size
            } else {
                whole
            }
        } else {
            1.0
        };
        let fine = |side: u32| ((side as f32 * density).round() as u32).clamp(1, MAX_DIMENSION);
        self.content.textures.set_density(density);
        let tree = self.game.tree();
        let camera = orbe_render::scene_camera(tree, &self.content.textures);
        let time = self.game.time() as f32;
        let list = build_draw_list_at(tree, &self.content.textures, time).magnified(w, h, density);
        if is_space(tree) {
            let mut scene = prepare_with(tree, &self.content.models, &self.orbit, false);
            scene.time = time;
            dive(tree, &mut scene);
            let when = When::Playing(self.game.scene_number());
            self.probes.look(&mut scene, when);
            let subject = if list.items.is_empty() {
                Subject::Space(&scene)
            } else {
                Subject::Both(&scene, &list)
            };
            self.screen.draw(ctx, subject, fine(w), fine(h), CLEAR);
        } else {
            self.screen
                .draw(ctx, Subject::Flat(&list), fine(w), fine(h), CLEAR);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(egui::Color32::BLACK))
            .show(ui, |ui| {
                if let Some(texture) = self.screen.picture() {
                    let shown = egui::Rect::from_min_size(
                        ui.max_rect().min + egui::vec2(fitted.corner.0, fitted.corner.1),
                        egui::vec2(fitted.shown.0, fitted.shown.1),
                    );
                    let response = ui.put(
                        shown,
                        egui::Image::new(texture)
                            .fit_to_exact_size(shown.size())
                            .sense(egui::Sense::hover()),
                    );
                    if let Some(error) = &self.last_error {
                        // The newest problem, small in the corner, so a game's mistakes are seen.
                        ui.painter().text(
                            response.rect.left_bottom() + egui::vec2(8.0, -8.0),
                            egui::Align2::LEFT_BOTTOM,
                            error,
                            egui::FontId::proportional(13.0),
                            egui::Color32::from_rgb(240, 120, 110),
                        );
                    }
                    self.shown = Some(orbe_render::Shown {
                        corner: Vec2::new(response.rect.min.x, response.rect.min.y),
                        scale: w as f32 / fitted.shown.0.max(1.0),
                        camera,
                        size: (w, h),
                    });
                }
            });
        ctx.request_repaint();
    }
}
