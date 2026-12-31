// SPDX-License-Identifier: MIT
//! Orbe's player. A game exported from the editor is this program with the game's pack appended,
//! so it needs nothing beside it. For trying a game out it also takes a pack file or a project
//! folder: `orbe-player [--check] [game.orbepack | project-folder]`.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]
#![cfg_attr(windows, windows_subsystem = "windows")]

use eframe::egui;
use orbe_export::Pack;
use orbe_gpu::{Renderer, Subject};
use orbe_input::{Event, Input};
use orbe_math::{Color, Vec2};
use orbe_player::Content;
use orbe_render::{build_draw_list_with, MAX_DIMENSION};
use orbe_render3d::{build_scene3d_with, is_space, prepare_with, Orbit};
use orbe_runtime::Game;
use orbe_screen::Screen;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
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

/// Where the game comes from.
enum Source {
    /// The pack carried by this program.
    Embedded(Pack),
    /// A pack file or a project folder given on the command line.
    Given(PathBuf),
}

fn main() -> ExitCode {
    let mut check = false;
    let mut given = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--version" | "-V" => {
                println!("orbe-player {}", orbe_core::VERSION);
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                println!("Usage: orbe-player [--check] [game.orbepack | project-folder]");
                println!("       orbe-player --export project-folder output-file");
                return ExitCode::SUCCESS;
            }
            "--export" => {
                return match (args.next(), args.next(), args.next()) {
                    (Some(folder), Some(out), None) => export(Path::new(&folder), Path::new(&out)),
                    _ => fail("--export takes a project folder and an output file", true),
                };
            }
            "--check" => check = true,
            path => given = Some(PathBuf::from(path)),
        }
    }
    let source = match find_source(given) {
        Ok(source) => source,
        Err(e) => return fail(&e, check),
    };
    let loaded = load(source);
    if check {
        return match loaded {
            Ok(mut content) => {
                let scripts = content.script_problems();
                content.problems.extend(scripts);
                println!(
                    "{}: ok ({} images, {} problems)",
                    content.project.name,
                    content.images,
                    content.problems.len()
                );
                for p in &content.problems {
                    println!("  {p}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => fail(&e, true),
        };
    }
    let title = match &loaded {
        Ok(c) if !c.project.name.is_empty() => c.project.name.clone(),
        _ => "Orbe".to_string(),
    };
    let viewport = egui::ViewportBuilder::default()
        .with_title(title.clone())
        .with_inner_size([1280.0, 720.0])
        .with_min_inner_size([320.0, 200.0]);
    let renderer = Renderer::from_env();
    let result = orbe_screen::run(&title, renderer, viewport, move |cc| {
        let screen = Screen::new(renderer, cc.wgpu_render_state.clone());
        Ok(Box::new(Player::new(loaded, screen)))
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e.to_string(), true),
    }
}

/// Makes a game of the project in `folder` for the platform this player runs on: a copy of this
/// program with the game's pack appended.
fn export(folder: &Path, out: &Path) -> ExitCode {
    let result = (|| -> Result<usize, String> {
        let pack = Pack::from_folder(folder).map_err(|e| e.to_string())?;
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        orbe_export::export_executable(&me, &pack, out).map_err(|e| e.to_string())?;
        Ok(pack.len())
    })();
    match result {
        Ok(files) => {
            println!("{}: {files} files", out.display());
            ExitCode::SUCCESS
        }
        Err(e) => fail(&e, true),
    }
}

fn fail(message: &str, print: bool) -> ExitCode {
    if print {
        eprintln!("orbe-player: {message}");
    }
    ExitCode::FAILURE
}

fn find_source(given: Option<PathBuf>) -> Result<Source, String> {
    if let Some(path) = given {
        return Ok(Source::Given(path));
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    match orbe_export::embedded_pack(&exe).map_err(|e| e.to_string())? {
        Some(pack) => Ok(Source::Embedded(pack)),
        None => Err("this player carries no game; give it a pack file or a project folder".into()),
    }
}

fn load(source: Source) -> Result<Content, String> {
    let pack = match source {
        Source::Embedded(pack) => pack,
        Source::Given(path) => pack_from(&path)?,
    };
    Content::from_pack(&pack).map_err(|e| e.to_string())
}

fn pack_from(path: &Path) -> Result<Pack, String> {
    // The project file stands for the folder it is in.
    let named = path
        .file_name()
        .is_some_and(|n| n == "project.orb" || n == "project.orbe");
    let path = match path.parent() {
        Some(folder) if named && folder.as_os_str().is_empty() => Path::new("."),
        Some(folder) if named => folder,
        _ => path,
    };
    if path.is_dir() {
        Pack::from_folder(path).map_err(|e| e.to_string())
    } else {
        // A pack file, or a program that carries one.
        if let Some(pack) = orbe_export::embedded_pack(path).map_err(|e| e.to_string())? {
            return Ok(pack);
        }
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Pack::from_bytes(&bytes).map_err(|e| e.to_string())
    }
}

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
    frames: u64,
    reported: usize,
    speaker: Option<orbe_speaker::Speaker>,
    /// Bus volumes set while there is no sound output yet.
    bus_volumes: Vec<(String, f32)>,
    bus_effects: Vec<(String, orbe_speaker::Effect, f32)>,
    pads: orbe_pad::Pads,
    /// The sounds already copied out of the pack, by name.
    sounds: HashMap<String, Arc<[u8]>>,
    last_error: Option<String>,
    /// How the scene was shown last.
    shown: Option<orbe_render::Shown>,
}

struct Player {
    state: Result<Running, String>,
}

impl Player {
    fn new(loaded: Result<Content, String>, screen: Screen) -> Player {
        let state = loaded.map(|content| {
            let mut orbit = Orbit::default();
            let mut game = content.game();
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
                frames: 0,
                reported: 0,
                speaker: None,
                bus_volumes: Vec::new(),
                bus_effects: Vec::new(),
                sounds: HashMap::new(),
                last_error,
                shown: None,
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
        let buses = self.game.take_bus_volumes();
        let effects = self.game.take_bus_effects();
        let requests = self.game.take_sounds();
        if let Some(speaker) = &self.speaker {
            for (name, volume) in &buses {
                speaker.set_bus_volume(name, *volume);
            }
        } else {
            self.bus_volumes.extend(buses);
        }
        if let Some(speaker) = &self.speaker {
            for (name, effect, value) in &effects {
                speaker.set_bus_effect(name, *effect, *value);
            }
        } else {
            self.bus_effects.extend(effects);
        }
        for request in requests {
            let (name, bytes) = match self.content.sound(&request.stream) {
                Ok(found) => found,
                Err(e) => {
                    self.last_error = Some(format!("{}: {e}", request.node));
                    continue;
                }
            };
            if self.speaker.is_none() {
                match orbe_speaker::Speaker::open() {
                    Ok(speaker) => {
                        // What was set before there was anything to hear.
                        for (name, volume) in std::mem::take(&mut self.bus_volumes) {
                            speaker.set_bus_volume(&name, volume);
                        }
                        for (name, effect, value) in std::mem::take(&mut self.bus_effects) {
                            speaker.set_bus_effect(&name, effect, value);
                        }
                        self.speaker = Some(speaker);
                    }
                    Err(e) => {
                        self.last_error = Some(e);
                        return;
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
                    volume: request.volume,
                    pan: request.pan,
                    pitch: request.pitch,
                    looping: request.looping,
                    bus: request.bus,
                    tag: request.node,
                };
                speaker.play_bytes(&name, data, how);
            }
        }
        if let Some(speaker) = &self.speaker {
            let mut held = self.game.held_sounds();
            held.sort();
            speaker.hold(&held);
        }
        if let Some(problem) = self.speaker.as_ref().and_then(|s| s.problem()) {
            self.last_error = Some(problem);
        }
    }

    fn frame(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // Before the buttons, so that a click lands where it was made.
        let pointer = ctx.input(|i| i.pointer.latest_pos());
        if let (Some(shown), Some(pos)) = (&self.shown, pointer) {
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
        for link in self.game.take_links() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(link));
        }
        let size = ui.available_size();
        let scale = (MAX_SIDE as f32 / size.x.max(size.y).max(1.0)).min(1.0);
        let w = ((size.x * scale) as u32).clamp(1, MAX_DIMENSION);
        let h = ((size.y * scale) as u32).clamp(1, MAX_DIMENSION);
        // A card draws every pixel of the screen; the processor draws only the game's own.
        let long = w.max(h) as f32;
        let density = if self.screen.device().is_some() {
            let real = size.x.max(size.y) * ctx.pixels_per_point();
            (real.min(FINEST) / long).max(1.0)
        } else {
            1.0
        };
        let fine = |side: u32| ((side as f32 * density).round() as u32).clamp(1, MAX_DIMENSION);
        self.content.textures.set_density(density);
        let tree = self.game.tree();
        let camera = orbe_render::scene_camera(tree, &self.content.textures);
        let list = build_draw_list_with(tree, &self.content.textures).magnified(w, h, density);
        if is_space(tree) {
            let scene = prepare_with(tree, &self.content.models, &self.orbit, false);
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
                    let response = ui.add(
                        egui::Image::new(texture)
                            .fit_to_exact_size(size)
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
                        scale,
                        camera,
                        size: (w, h),
                    });
                }
            });
        ctx.request_repaint();
    }
}
