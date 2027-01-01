// SPDX-License-Identifier: MIT
//! Playing the scene inside the editor: a copy of it runs as a game, the scene being edited is
//! never touched.

use orbe_input::{Event, InputMap};
use orbe_math::Vec2;
use orbe_runtime::{Game, ModelClips, SceneLoader};
use orbe_scene::SceneTree;

/// Longest step the game takes at once, so a stalled window does not make it jump.
const MAX_STEP: f64 = 0.1;

/// A game running in the editor.
pub struct Play {
    game: Game,
    frames: u64,
    pads: orbe_pad::Pads,
    reported: usize,
    /// The generation of the loaded files whose model animations the game knows.
    knows: Option<u64>,
}

/// The key code the game sees for an egui key; a key Orbe has no name for gets one nothing is
/// bound to.
pub fn key_code(key: egui::Key) -> u32 {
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

impl Play {
    /// Starts a game from a copy of `tree`, with `input` as its actions and `scenes` to read the
    /// scenes it holds and spawns. `autoload` are the project's autoloads.
    pub fn start(
        tree: &SceneTree,
        input: InputMap,
        scenes: SceneLoader,
        autoload: &[(String, String)],
    ) -> Play {
        let mut play = Play {
            game: Game::with_globals(tree.clone(), input, scenes, autoload),
            frames: 0,
            pads: orbe_pad::Pads::new(),
            reported: 0,
            knows: None,
        };
        play.cut_solids(orbe_render3d::Models::default());
        play
    }

    /// Gives the game its words and the language to speak.
    pub fn set_words(&mut self, words: orbe_runtime::Translations, locale: &str) {
        self.game.set_translations(words);
        self.game.set_locale(locale);
    }

    /// Says how big the screen of the game is, in its own units.
    pub fn set_screen(&mut self, screen: Vec2) {
        self.game.set_screen(screen);
    }

    /// Says who measures the letters of the game.
    pub fn set_letters(&mut self, letters: Option<orbe_scene::Letters>) {
        self.game.set_letters(letters);
    }

    /// Says what is in the theme files of the project.
    pub fn set_themes(&mut self, themes: &std::sync::Arc<orbe_scene::Themes>) {
        if !std::sync::Arc::ptr_eq(self.game.tree().themes(), themes) {
            self.game.set_themes(std::sync::Arc::clone(themes));
        }
    }

    /// Sets sound buses as the project has them.
    pub fn set_buses(&mut self, buses: &[orbe_speaker::Bus]) {
        self.game.set_buses(buses);
    }

    /// Says where the game keeps what its scripts save.
    pub fn set_save_folder(&mut self, folder: std::path::PathBuf) {
        self.game.set_save_folder(folder);
    }

    /// Tells the game about the model files, when the loaded files have changed.
    pub fn know_models(&mut self, generation: u64, models: &orbe_render3d::Models) {
        if self.knows != Some(generation) {
            self.knows = Some(generation);
            self.game.set_model_clips(ModelClips {
                lengths: models.clip_lengths(),
                carrier: Some(std::sync::Arc::new(models.carrier())),
            });
            self.cut_solids(models.clone());
        }
    }

    /// Tells the game how big the pictures read so far are.
    pub fn know_pictures<'a>(&mut self, sizes: impl Iterator<Item = (&'a str, u32, u32)>) {
        for (path, width, height) in sizes {
            self.game
                .set_picture_size(path, width as f32, height as f32);
        }
    }

    /// Says how CSG solids and soft bodies are cut, with the model files they name.
    fn cut_solids(&mut self, models: orbe_render3d::Models) {
        self.game.set_shaper(Box::new(move |tree, h| {
            orbe_render3d::node_triangles(tree, h, &models)
        }));
    }

    /// The scene as the game has changed it so far.
    pub fn tree(&self) -> &SceneTree {
        self.game.tree()
    }

    /// The number of the scene being played.
    pub fn scene_number(&self) -> u64 {
        self.game.scene_number()
    }

    /// How many frames have run; the picture is redrawn whenever it changes.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Feeds the game what the gamepads did since the last call.
    pub fn read_pads(&mut self) {
        for event in self.pads.events() {
            self.game.handle(event);
        }
    }

    /// Has the gamepads do what the game asked of their motors since the last call.
    pub fn vibrate(&mut self) {
        for asked in self.game.take_vibrations() {
            self.pads.vibrate(asked);
        }
    }

    /// Whether the game asked to close. There is no window of its own to fill the screen with.
    pub fn quits(&mut self) -> bool {
        self.game.take_fullscreen();
        self.game.quits()
    }

    /// Feeds one input event to the game.
    pub fn handle(&mut self, event: Event) {
        self.game.handle(event);
    }

    /// What the game wants of the pointer, and its shape.
    pub fn pointer(&self) -> (orbe_input::MouseMode, &'static str) {
        (self.game.mouse_mode(), self.game.cursor())
    }

    /// Feeds the mouse position, in pixels of the picture.
    pub fn mouse_at(&mut self, position: Vec2) {
        self.game.handle(Event::MousePosition(position));
    }

    /// Says which point of the scene the pointer is over.
    pub fn point_at(&mut self, world: Vec2) {
        self.game.point_at(world);
    }

    /// Says which part of the scene shows.
    pub fn see(&mut self, (least, most): (Vec2, Vec2)) {
        self.game.see(least, most);
    }

    /// Turns the wheel over the game.
    pub fn turn_wheel(&mut self, by: Vec2) {
        self.game.turn_wheel(by);
    }

    /// Says which modifier keys are held (see [`Game::hold`]).
    pub fn hold(&mut self, shift: bool, control: bool, alt: bool, system: bool) {
        self.game.hold(shift, control, alt, system);
    }

    /// What is selected in the game's focused text.
    pub fn copy(&self) -> Option<String> {
        self.game.copy()
    }

    /// The same, taken out of the text.
    pub fn cut(&mut self) -> Option<String> {
        self.game.cut()
    }

    /// Feeds typed text to the game.
    pub fn type_text(&mut self, text: &str) {
        self.game.type_text(text);
    }

    /// Runs the game for `dt` seconds (a stalled frame counts as a short one); `measure` gives the
    /// widths of the letters it is drawn with.
    pub fn step(&mut self, dt: f64, measure: orbe_runtime::Measure) {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, MAX_STEP)
        } else {
            0.0
        };
        self.game.update_with(dt, measure);
        self.frames = self.frames.wrapping_add(1);
    }

    /// Every script that stopped with an error so far.
    pub fn failures(&self) -> &[orbe_runtime::ScriptFailure] {
        self.game.failures()
    }

    /// The newest script failure or physics problem not yet reported, as text.
    pub fn news(&mut self) -> Option<String> {
        let failures = self.game.failures();
        if failures.len() > self.reported {
            let failure = failures.get(self.reported)?;
            self.reported = failures.len();
            let said = crate::app::script::told(&failure.error);
            return Some(format!("{}: {said}", failure.node));
        }
        None
    }

    /// Whether the time each script takes is measured.
    pub fn set_profiling(&mut self, on: bool) {
        self.game.set_profiling(on);
    }

    /// The seconds each script took since the last call, by its node's path.
    pub fn take_profile(&mut self) -> Vec<(String, f64)> {
        self.game.take_profile()
    }

    /// Reports when one of these lines is reached.
    pub fn set_breakpoints(&mut self, breakpoints: orbe_runtime::Breakpoints) {
        self.game.set_breakpoints(breakpoints);
    }

    /// The first breakpoint reached since the last call.
    pub fn take_stop(&mut self) -> Option<(String, orbe_script::Stop)> {
        self.game.take_stop()
    }

    /// The buses that changed since the last call.
    pub fn take_buses(&mut self) -> Vec<orbe_speaker::Bus> {
        self.game.take_buses()
    }

    /// Tells the game how loud its buses are.
    pub fn hear_buses(&mut self, levels: orbe_speaker::Levels) {
        self.game.hear_buses(levels);
    }

    /// The sounds the game asked for since the last call.
    pub fn take_sounds(&mut self) -> Vec<orbe_runtime::SoundRequest> {
        self.game.take_sounds()
    }

    /// What happened to the sounds that play since the last call.
    pub fn take_sound_changes(&mut self) -> Vec<orbe_runtime::SoundChange> {
        self.game.take_sound_changes()
    }

    /// Tells the game that a sound is over, or could not be played.
    pub fn sound_ended(&mut self, voice: u64) {
        self.game.sound_ended(voice);
    }

    /// The web addresses of links pressed since the last call.
    pub fn take_links(&mut self) -> Vec<String> {
        self.game.take_links()
    }

    /// The audio players that stand still, sorted, for their sounds to be held.
    pub fn held_sounds(&self) -> Vec<String> {
        let mut held = self.game.held_sounds();
        held.sort();
        held
    }

    /// Seconds the game has run.
    pub fn time(&self) -> f64 {
        self.game.time()
    }

    /// What scripts have printed.
    pub fn log(&self) -> &[String] {
        self.game.log()
    }

    /// Problems found while building the physics world, as `path: reason`.
    pub fn physics_problems(&self) -> Vec<String> {
        self.game.physics_problems()
    }
}

/// Keeps the keyboard in the game view while a game runs, unless a text field of the editor has it:
/// Tab, the arrows and Escape are the game's then, not a way around the editor.
pub fn hold_keyboard(view: &egui::Response, playing: bool) {
    if !playing {
        view.surrender_focus();
        return;
    }
    if !view.ctx.text_edit_focused() || view.clicked() {
        view.request_focus();
    }
    let all = egui::EventFilter {
        tab: true,
        horizontal_arrows: true,
        vertical_arrows: true,
        escape: true,
    };
    view.ctx
        .memory_mut(|m| m.set_focus_lock_filter(view.id, all));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_a_game_binds_have_names() {
        use egui::Key;
        for key in [
            Key::A,
            Key::Z,
            Key::Num0,
            Key::Num9,
            Key::F1,
            Key::F12,
            Key::ArrowLeft,
            Key::ArrowDown,
            Key::Space,
            Key::Enter,
            Key::Escape,
            Key::Tab,
            Key::Backspace,
            Key::Minus,
            Key::Equals,
            Key::Comma,
            Key::Period,
            Key::Slash,
            Key::Backtick,
        ] {
            assert_ne!(key_code(key), u32::MAX, "{key:?}");
        }
        // Two keys never share a code.
        let mut seen = std::collections::BTreeSet::new();
        for key in Key::ALL {
            let code = key_code(*key);
            assert!(code == u32::MAX || seen.insert(code), "{key:?}");
        }
    }
}
