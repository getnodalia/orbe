// SPDX-License-Identifier: MIT
//! Orbe's game runtime: the glue that makes a scene alive.
//!
//! A node whose `script` property holds script source gets its own [`orbe_script::Vm`]. A [`Game`]
//! calls `_ready()` on every scripted node once, then `_process(delta)` every frame and
//! `_physics_process(delta)` before every physics step of 1/60 s, feeding scripts the input state. A script that fails is stopped and its error recorded; it never takes
//! the game down.
//!
//! Functions a script can call, besides the language's built-ins:
//!
//! | Function | Does |
//! |---|---|
//! | `get(path, key)` | A property of the node at `path` (`"."` is this node, `".."` its parent, `"/A/B"` from the root); `nil` when missing |
//! | `set(path, key, value)` | Sets a property; fails the script when the node or key is invalid |
//! | `exists(path)` | Whether that node exists |
//! | `get_cell(path, cell)` | The sheet place of the tile at `cell` of a tile layer, or `nil` |
//! | `set_cell(path, cell, tile)`, `erase_cell(path, cell)` | Puts or removes a tile |
//! | `pressed(action)`, `just_pressed(action)`, `just_released(action)` | Action state |
//! | `strength(action)` | 0 to 1 |
//! | `axis(negative, positive)` | -1 to 1 |
//! | `vector(left, right, up, down)` | A `vec2` |
//! | `move_and_slide()`, `move_and_collide(motion)` | Move this `CharacterBody2D` (see the `characters` module) |
//! | `is_on_floor()`, `is_on_wall()`, `is_on_ceiling()`, `floor_normal()` | What it touched when it last moved |
//! | `apply_impulse(path, impulse)`, `apply_impulse(path, impulse, at)` | Pushes a `RigidBody2D` at once, at its centre or `at` this far from its place |
//! | `ray(from, to)`, `ray(from, to, mask)` | The first body between two places of the scene: `{node, position, normal}`, or `nil` |
//! | `mouse()` | The mouse position as a `vec2` |
//! | `time()` | Seconds since the game started |
//! | `print(value)` | Appends to [`Game::log`] |
//!
//! Nodes of kind `AudioStreamPlayer` ask for sounds (see the `sound` module for their properties;
//! [`Game::take_sounds`] hands the requests to the front end). Nodes of kind `Area2D` report what overlaps them and call `_entered`/`_exited` (see the `areas` module). Buttons, sliders, text fields, numbers, drop-downs, scrolled views, tabs and lists answer the mouse and the keyboard and call their own script's `_pressed()`, `_toggled(on)`, `_value_changed(value)`, `_text_changed(text)`, `_text_submitted(text)`, `_tab_changed(tab)`, `_dragged(offset)`, `_item_selected(row)` and `_item_activated(row)` (see the `controls` module). `CPUParticles2D` emitters run on game time (see `orbe-particles`). Nodes of kind `Timer` count down in game time and call their own script's `_timeout()` (see the `timers` module). Bodies are simulated by `orbe-physics` (see the
//! `bodies` module for their kinds and properties, `joints` for what ties them together, `characters` for those a script moves and `rays` for `RayCast2D`), and animations added with [`Game::play_animation`]
//! move node properties every update, before scripts run.

mod animation;
mod areas;
mod bodies;
mod characters;
mod controls;
mod dropdown;
mod fields;
mod joints;
mod navigation;
mod rays;
mod rows;
mod sound;
mod tiles;
mod timers;
mod writing;

use animation::Animations;
use areas::Areas;
pub use areas::{AreaEvent, MAX_EVENTS as MAX_AREA_EVENTS};
use bodies::{Bodies, STEP};
use characters::Characters;
pub use controls::wheel_units;
use controls::{Controls, Frame};
pub use fields::Measure;
use navigation::Navigation;
use orbe_anim::{Animation, Player};
use orbe_core::{Handle, Variant};
use orbe_input::{Event, InputMap, InputState};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use orbe_script::{Host, Script, ScriptError, Vm};
use sound::Sounds;
pub use sound::{SoundRequest, MAX_PENDING};
use timers::Timers;

/// Most scripted nodes a game may run.
pub const MAX_SCRIPTS: usize = 10_000;
/// Most lines the log keeps; older ones are dropped.
pub const MAX_LOG_LINES: usize = 1_000;
/// Most typed characters one update takes.
pub const MAX_TYPED: usize = 10_000;
/// Most animations a game may play at once.
pub const MAX_ANIMATIONS: usize = 1_000;

/// A script that stopped because it failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptFailure {
    /// Path of the node the script belongs to.
    pub node: String,
    /// What went wrong.
    pub error: ScriptError,
}

struct Playing {
    root: Handle<Node>,
    player: Player,
}

struct Scripted {
    node: Handle<Node>,
    vm: Vm,
    ready_done: bool,
}

/// A running game: scene, scripts, input and time.
pub struct Game {
    tree: SceneTree,
    scripts: Vec<Scripted>,
    actions: InputMap,
    input: InputState,
    time: f64,
    log: Vec<String>,
    failures: Vec<ScriptFailure>,
    bodies: Bodies,
    characters: Characters,
    players: Vec<Playing>,
    sounds: Sounds,
    timers: Timers,
    areas: Areas,
    controls: Controls,
    typed: String,
    cut: bool,
    seen: Option<(Vec2, Vec2)>,
    chord: Option<[bool; controls::HELD.len()]>,
    wheel: Vec2,
    pointer: Option<Vec2>,
    navigation: Navigation,
    animations: Animations,
    area_events: Vec<AreaEvent>,
}

/// The view of the game a running script gets.
struct NodeHost<'a> {
    tree: &'a mut SceneTree,
    actions: &'a InputMap,
    input: &'a InputState,
    log: &'a mut Vec<String>,
    bodies: &'a mut Bodies,
    characters: &'a mut Characters,
    node: Handle<Node>,
    time: f64,
    /// How long the call being made is for.
    delta: f64,
}

fn text(v: &Variant) -> String {
    match v {
        Variant::Str(s) => s.clone(),
        Variant::Nil => "nil".to_string(),
        Variant::Bool(b) => b.to_string(),
        Variant::Int(i) => i.to_string(),
        Variant::Float(f) => f.to_string(),
        Variant::Vec2(v) => format!("({}, {})", v.x, v.y),
        other => format!("<{}>", other.type_name()),
    }
}

impl Host for NodeHost<'_> {
    fn call(&mut self, name: &str, args: &[Variant]) -> Option<Result<Variant, String>> {
        let action = |i: usize| match args.get(i) {
            Some(Variant::Str(s)) => Some(s.as_str()),
            _ => None,
        };
        let bad = || Some(Err(format!("{name}: wrong arguments")));
        match (name, args.len()) {
            ("get", 2) => {
                let (Some(Variant::Str(path)), Some(Variant::Str(key))) =
                    (args.first(), args.get(1))
                else {
                    return bad();
                };
                let value = self.tree.find(self.node, path).and_then(|h| {
                    // What the scene does not say is what the node's class says.
                    self.tree.property(h, key).cloned().or_else(|| {
                        let kind = self.tree.node(h)?.kind();
                        orbe_classes::find_prop(kind, key)?.default_value()
                    })
                });
                Some(Ok(value.unwrap_or(Variant::Nil)))
            }
            ("set", 3) => {
                let (Some(Variant::Str(path)), Some(Variant::Str(key)), Some(value)) =
                    (args.first(), args.get(1), args.get(2))
                else {
                    return bad();
                };
                let Some(h) = self.tree.find(self.node, path) else {
                    return Some(Err(format!("set: no node at `{path}`")));
                };
                Some(
                    self.tree
                        .set_property(h, key, value.clone())
                        .map(|_| Variant::Nil)
                        .map_err(|e| format!("set: {e}")),
                )
            }
            ("set_cell", 3) => {
                let (Some(Variant::Str(path)), Some(Variant::Vec2(at)), Some(Variant::Vec2(tile))) =
                    (args.first(), args.get(1), args.get(2))
                else {
                    return bad();
                };
                Some(tiles::set(self.tree, self.node, path, *at, Some(*tile)))
            }
            ("erase_cell", 2) => {
                let (Some(Variant::Str(path)), Some(Variant::Vec2(at))) =
                    (args.first(), args.get(1))
                else {
                    return bad();
                };
                Some(tiles::set(self.tree, self.node, path, *at, None))
            }
            ("get_cell", 2) => {
                let (Some(Variant::Str(path)), Some(Variant::Vec2(at))) =
                    (args.first(), args.get(1))
                else {
                    return bad();
                };
                Some(tiles::get(self.tree, self.node, path, *at))
            }
            ("exists", 1) => match args.first() {
                Some(Variant::Str(path)) => {
                    Some(Ok(Variant::Bool(self.tree.find(self.node, path).is_some())))
                }
                _ => bad(),
            },
            ("pressed", 1) => Some(Ok(Variant::Bool(
                self.input.pressed(self.actions, action(0)?),
            ))),
            ("just_pressed", 1) => Some(Ok(Variant::Bool(
                self.input.just_pressed(self.actions, action(0)?),
            ))),
            ("just_released", 1) => Some(Ok(Variant::Bool(
                self.input.just_released(self.actions, action(0)?),
            ))),
            ("strength", 1) => Some(Ok(Variant::Float(f64::from(
                self.input.strength(self.actions, action(0)?),
            )))),
            ("axis", 2) => Some(Ok(Variant::Float(f64::from(self.input.axis(
                self.actions,
                action(0)?,
                action(1)?,
            ))))),
            ("vector", 4) => Some(Ok(Variant::Vec2(self.input.vector(
                self.actions,
                action(0)?,
                action(1)?,
                action(2)?,
                action(3)?,
            )))),
            ("move_and_slide", 0) => Some(
                self.characters
                    .slide(self.bodies, self.tree, self.node, self.delta)
                    .map(Variant::Bool),
            ),
            ("move_and_collide", 1) => {
                let Some(Variant::Vec2(motion)) = args.first() else {
                    return bad();
                };
                Some(characters::collide(
                    self.bodies,
                    self.tree,
                    self.node,
                    *motion,
                ))
            }
            ("is_on_floor", 0) => Some(Ok(Variant::Bool(
                self.characters.stance(self.node).on_floor(),
            ))),
            ("is_on_wall", 0) => Some(Ok(Variant::Bool(
                self.characters.stance(self.node).on_wall(),
            ))),
            ("is_on_ceiling", 0) => Some(Ok(Variant::Bool(
                self.characters.stance(self.node).on_ceiling(),
            ))),
            ("floor_normal", 0) => Some(Ok(Variant::Vec2(
                self.characters.stance(self.node).floor_normal(),
            ))),
            ("apply_impulse", 2 | 3) => {
                let (Some(Variant::Str(path)), Some(Variant::Vec2(impulse))) =
                    (args.first(), args.get(1))
                else {
                    return bad();
                };
                let at = match args.get(2) {
                    Some(Variant::Vec2(at)) => Some(*at),
                    None => None,
                    _ => return bad(),
                };
                let Some(h) = self.tree.find(self.node, path) else {
                    return Some(Err(format!("apply_impulse: no node at `{path}`")));
                };
                let done = self.bodies.push(self.tree, h, *impulse, at);
                Some(if done {
                    Ok(Variant::Nil)
                } else {
                    Err(format!(
                        "apply_impulse: `{path}` is not a rigid body that can move"
                    ))
                })
            }
            ("ray", 2 | 3) => {
                let (Some(Variant::Vec2(from)), Some(Variant::Vec2(to))) =
                    (args.first(), args.get(1))
                else {
                    return bad();
                };
                let mask = match args.get(2) {
                    Some(Variant::Int(m)) => (*m & 0xffff_ffff) as u32,
                    None => u32::MAX,
                    _ => return bad(),
                };
                let hit = self.bodies.world.ray(*from, *to, mask, &[]);
                Some(Ok(hit.map_or(Variant::Nil, |h| {
                    Variant::Dict(characters::met(self.bodies, self.tree, &h))
                })))
            }
            ("mouse", 0) => Some(Ok(Variant::Vec2(self.input.mouse_position()))),
            ("time", 0) => Some(Ok(Variant::Float(self.time))),
            ("print", 1) => {
                if self.log.len() >= MAX_LOG_LINES {
                    self.log.remove(0);
                }
                let line = args.first().map(text).unwrap_or_default();
                self.log.push(line.chars().take(1_000).collect());
                Some(Ok(Variant::Nil))
            }
            _ => None,
        }
    }
}

impl Game {
    /// Starts a game from a scene. Every node with a string `script` property gets a script;
    /// a script that does not parse is recorded in [`Game::failures`] and skipped.
    pub fn new(tree: SceneTree, actions: InputMap) -> Game {
        let mut tree = tree;
        let bodies = Bodies::new(&tree);
        let sounds = Sounds::new(&mut tree);
        let timers = Timers::new(&mut tree);
        let mut game = Game {
            tree,
            bodies,
            characters: Characters::default(),
            sounds,
            timers,
            areas: Areas::default(),
            controls: Controls::default(),
            typed: String::new(),
            cut: false,
            seen: None,
            chord: None,
            wheel: Vec2::ZERO,
            pointer: None,
            navigation: Navigation::default(),
            animations: Animations::default(),
            area_events: Vec::new(),
            players: Vec::new(),
            scripts: Vec::new(),
            actions,
            input: InputState::new(),
            time: 0.0,
            log: Vec::new(),
            failures: Vec::new(),
        };
        for h in game.tree.subtree(game.tree.root()) {
            let Some(Variant::Str(source)) = game.tree.property(h, "script") else {
                continue;
            };
            if game.scripts.len() >= MAX_SCRIPTS {
                break;
            }
            match Script::parse(source) {
                Ok(script) => game.scripts.push(Scripted {
                    node: h,
                    vm: Vm::new(script),
                    ready_done: false,
                }),
                Err(error) => {
                    let node = game.tree.path_of(h).unwrap_or_default();
                    game.failures.push(ScriptFailure { node, error });
                }
            }
        }
        game
    }

    /// Starts `animation` on the subtree under `root`: its tracks name nodes relative to `root`.
    /// It plays once or loops as the animation says. At most [`MAX_ANIMATIONS`] play at once.
    pub fn play_animation(&mut self, root: Handle<Node>, animation: Animation) -> bool {
        if self.players.len() >= MAX_ANIMATIONS || self.tree.node(root).is_none() {
            return false;
        }
        let mut player = Player::new(animation);
        player.play();
        self.players.push(Playing { root, player });
        true
    }

    /// How many animations are still playing.
    pub fn animation_count(&self) -> usize {
        self.players.len()
    }

    /// How many nodes the physics world simulates.
    pub fn body_count(&self) -> usize {
        self.bodies.len()
    }

    /// Bodies that could not be created, as `path: reason`.
    pub fn physics_problems(&self) -> &[String] {
        self.bodies.problems()
    }

    /// The scene.
    pub fn tree(&self) -> &SceneTree {
        &self.tree
    }

    /// The scene, for the editor or tests to change.
    pub fn tree_mut(&mut self) -> &mut SceneTree {
        &mut self.tree
    }

    /// Seconds simulated so far.
    pub fn time(&self) -> f64 {
        self.time
    }

    /// What scripts printed, oldest first.
    pub fn log(&self) -> &[String] {
        &self.log
    }

    /// Scripts that failed, in the order they did. A failed script no longer runs.
    pub fn failures(&self) -> &[ScriptFailure] {
        &self.failures
    }

    /// How many scripts are still running.
    pub fn script_count(&self) -> usize {
        self.scripts.len()
    }

    /// Feeds one input event; it is visible to scripts from the next [`Game::update`].
    pub fn handle(&mut self, event: Event) {
        if matches!(event, Event::Button { down: true, .. }) {
            let now = controls::held(&self.input);
            let chord = self.chord.get_or_insert_default();
            for (kept, now) in chord.iter_mut().zip(now) {
                *kept |= now;
            }
        }
        self.input.handle(event);
    }

    /// Feeds typed (or pasted) text; the focused text field takes it at the next
    /// [`Game::update`]. At most [`MAX_TYPED`] characters are kept for one update.
    pub fn type_text(&mut self, text: &str) {
        let room = MAX_TYPED.saturating_sub(self.typed.chars().count());
        self.typed.extend(text.chars().take(room));
    }

    /// Says which of the keys that go with others are held: shift, control, alt and the system's
    /// own (Command on a Mac). They are the keys `Shift`, `Control`, `Alt` and `Super`.
    pub fn hold(&mut self, shift: bool, control: bool, alt: bool, system: bool) {
        let down = [shift, control, alt, system];
        for (name, down) in controls::HELD.into_iter().zip(down) {
            if let Some(code) = orbe_input::key_code(name) {
                let input = orbe_input::Input::Key(code);
                self.input.handle(Event::Button { input, down });
            }
        }
    }

    /// What the player selected in the focused text, for the clipboard. A `secret` field gives
    /// nothing.
    pub fn copy(&self) -> Option<String> {
        self.controls.picked(&self.tree)
    }

    /// The same as [`Game::copy`], and the next [`Game::update`] takes it out of the text when it
    /// can be changed.
    pub fn cut(&mut self) -> Option<String> {
        let text = self.copy();
        self.cut = text.is_some();
        text
    }

    /// Turns the wheel: `by` is how far to move the view under the pointer, in its own units,
    /// positive to show what is further down or right. It is used at the next [`Game::update`].
    pub fn turn_wheel(&mut self, by: Vec2) {
        let sum = Vec2::new(self.wheel.x + by.x, self.wheel.y + by.y);
        if sum.is_finite() {
            self.wheel = sum;
        }
    }

    /// Says which point of the scene the pointer is over, for a front end that draws through a
    /// camera; until it is called, controls take the mouse position as that point.
    pub fn point_at(&mut self, world: Vec2) {
        if world.is_finite() {
            self.pointer = Some(world);
        }
    }

    /// Says which part of the scene shows, from its least to its greatest corner, so that menus
    /// open where there is room; until it is called there is room everywhere.
    pub fn see(&mut self, least: Vec2, most: Vec2) {
        let good = least.is_finite() && most.is_finite();
        self.seen = good.then_some((least, most));
    }

    /// Advances the game by `dt` seconds: new `_ready()` calls first, then `_process(dt)` on every
    /// script in tree order, then `_physics_process` and a physics step for each 1/60 s that has gone
    /// by. Non-finite or negative `dt` counts as zero.
    ///
    /// Clicks on a text are placed with the built-in letters; [`Game::update_with`] takes others.
    pub fn update(&mut self, dt: f64) {
        self.update_with(dt, &fields::built_in);
    }

    /// The same as [`Game::update`], for a front end that draws with other letters: `measure` gives
    /// the width of each letter of a text in a control's font.
    pub fn update_with(&mut self, dt: f64, measure: Measure) {
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        self.time += dt;
        let step = dt as f32;
        {
            let Game { tree, players, .. } = &mut *self;
            players.retain_mut(|p| {
                if tree.node(p.root).is_none() {
                    return false;
                }
                p.player.advance(step);
                p.player.apply(tree, p.root);
                p.player.playing()
            });
        }
        self.animations.step(&mut self.tree, step);
        let fired = self.timers.step(&mut self.tree, dt);
        let typed = std::mem::take(&mut self.typed);
        let signals = self.controls.step(
            &mut self.tree,
            &Frame {
                input: &self.input,
                pointer: self.pointer.unwrap_or(self.input.mouse_position()),
                typed: &typed,
                wheel: std::mem::replace(&mut self.wheel, Vec2::ZERO),
                dt,
                cut: std::mem::take(&mut self.cut),
                chord: self.chord.take(),
                seen: self.seen,
                measure,
            },
        );
        for h in self.tree.subtree(self.tree.root()) {
            orbe_particles::advance(&mut self.tree, h, dt);
        }
        self.navigation.step(&mut self.tree);
        let area_events = std::mem::take(&mut self.area_events);
        self.each_script(dt, |node, first, vm, host| {
            if first {
                vm.run(host)?;
                if vm.has_function("_ready") {
                    vm.call("_ready", &[], host)?;
                }
            }
            if vm.has_function("_timeout") {
                let times = fired.iter().find(|(h, _)| *h == node).map_or(0, |f| f.1);
                for _ in 0..times {
                    vm.call("_timeout", &[], host)?;
                }
            }
            for e in area_events.iter().filter(|e| e.area == node) {
                let name = if e.entered { "_entered" } else { "_exited" };
                if vm.has_function(name) {
                    vm.call(name, &[Variant::Str(e.other.clone())], host)?;
                }
            }
            for signal in signals.iter().filter(|c| c.node == node) {
                if vm.has_function(signal.name) {
                    vm.call(signal.name, signal.arg.as_slice(), host)?;
                }
            }
            if vm.has_function("_process") {
                vm.call("_process", &[Variant::Float(dt)], host)?;
            }
            Ok(())
        });
        let mut touched = Vec::new();
        for _ in 0..self.bodies.due(dt) {
            self.each_script(STEP, |_, _, vm, host| {
                if vm.has_function("_physics_process") {
                    vm.call("_physics_process", &[Variant::Float(STEP)], host)?;
                }
                Ok(())
            });
            touched.extend(self.bodies.step(&mut self.tree));
            rays::step(&mut self.bodies, &mut self.tree);
        }
        self.characters.tidy(&self.tree);
        self.sounds.step(&mut self.tree);
        self.area_events = self.areas.step(&mut self.tree);
        touched.truncate(MAX_AREA_EVENTS);
        self.area_events.append(&mut touched);
        // "Just pressed" lasts one update: clear it once scripts have seen it.
        self.input.begin_frame();
    }

    /// Lets every script do something for `delta` seconds, in tree order: `call` gets its node,
    /// whether it is the first time and the script. One that fails is stopped and written down.
    fn each_script(
        &mut self,
        delta: f64,
        mut call: impl FnMut(Handle<Node>, bool, &mut Vm, &mut NodeHost) -> Result<(), ScriptError>,
    ) {
        let mut i = 0;
        while let Some(s) = self.scripts.get_mut(i) {
            if self.tree.node(s.node).is_none() {
                self.scripts.remove(i);
                continue;
            }
            let mut host = NodeHost {
                tree: &mut self.tree,
                actions: &self.actions,
                input: &self.input,
                log: &mut self.log,
                bodies: &mut self.bodies,
                characters: &mut self.characters,
                node: s.node,
                time: self.time,
                delta,
            };
            let first = !std::mem::replace(&mut s.ready_done, true);
            match call(s.node, first, &mut s.vm, &mut host) {
                Ok(()) => i += 1,
                Err(error) => {
                    let node = self.tree.path_of(s.node).unwrap_or_default();
                    self.failures.push(ScriptFailure { node, error });
                    self.scripts.remove(i);
                }
            }
        }
    }

    /// The sounds asked for since the last call, oldest first.
    pub fn take_sounds(&mut self) -> Vec<SoundRequest> {
        self.sounds.take()
    }

    /// The mouse position, for a front end to display.
    pub fn mouse_position(&self) -> Vec2 {
        self.input.mouse_position()
    }
}

#[cfg(test)]
mod physics_tests;
#[cfg(test)]
mod tests;
