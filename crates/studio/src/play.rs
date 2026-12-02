// SPDX-License-Identifier: MIT
//! Playing the scene inside the editor: a copy of it runs as a game, the scene being edited is
//! never touched.

use orbe_input::{Event, Input, InputMap};
use orbe_math::Vec2;
use orbe_runtime::Game;
use orbe_scene::SceneTree;

/// Longest step the game takes at once, so a stalled window does not make it jump.
const MAX_STEP: f64 = 0.1;

/// A game running in the editor.
pub struct Play {
    game: Game,
    frames: u64,
    reported: usize,
}

/// The key code the game sees for an egui key: its position in egui's list, which is stable
/// within one build.
pub fn key_code(key: egui::Key) -> u32 {
    key as u32
}

/// The actions every game gets until a scene brings its own: the arrows and WASD, accept on
/// Space and Enter, and `click` on the primary mouse button.
pub fn default_actions() -> InputMap {
    use egui::Key;
    let mut map = InputMap::new();
    let bindings: [(&str, &[Key]); 5] = [
        ("ui_left", &[Key::ArrowLeft, Key::A]),
        ("ui_right", &[Key::ArrowRight, Key::D]),
        ("ui_up", &[Key::ArrowUp, Key::W]),
        ("ui_down", &[Key::ArrowDown, Key::S]),
        ("ui_accept", &[Key::Space, Key::Enter]),
    ];
    for (action, keys) in bindings {
        for key in keys {
            // The map refuses nothing here: five actions with two bindings each.
            let _ = map.bind(action, Input::Key(key_code(*key)));
        }
    }
    let _ = map.bind("click", Input::MouseButton(0));
    map
}

impl Play {
    /// Starts a game from a copy of `tree`.
    pub fn start(tree: &SceneTree) -> Play {
        Play {
            game: Game::new(tree.clone(), default_actions()),
            frames: 0,
            reported: 0,
        }
    }

    /// The scene as the game has changed it so far.
    pub fn tree(&self) -> &SceneTree {
        self.game.tree()
    }

    /// How many frames have run; the picture is redrawn whenever it changes.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Feeds one input event to the game.
    pub fn handle(&mut self, event: Event) {
        self.game.handle(event);
    }

    /// Feeds the mouse position, in pixels of the picture.
    pub fn mouse_at(&mut self, position: Vec2) {
        self.game.handle(Event::MousePosition(position));
    }

    /// Runs the game for `dt` seconds (a stalled frame counts as a short one).
    pub fn step(&mut self, dt: f64) {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, MAX_STEP)
        } else {
            0.0
        };
        self.game.update(dt);
        self.frames = self.frames.wrapping_add(1);
    }

    /// The newest script failure or physics problem not yet reported, as text.
    pub fn news(&mut self) -> Option<String> {
        let failures = self.game.failures();
        if failures.len() > self.reported {
            let failure = failures.get(self.reported)?;
            self.reported = failures.len();
            return Some(format!("{}: {}", failure.node, failure.error));
        }
        None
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
    pub fn physics_problems(&self) -> &[String] {
        self.game.physics_problems()
    }
}
