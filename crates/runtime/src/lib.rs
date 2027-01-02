// SPDX-License-Identifier: MIT
//! Orbe's game runtime: the glue that makes a scene alive.
//!
//! A node whose `script` property holds script source gets its own [`orbe_script::Vm`]. A [`Game`]
//! calls `_ready()` on every scripted node once, then `_input(event)` for every key, button, pointer move and pad axis, `_process(delta)` every frame and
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
//! | `cell_name(path, cell)` | What the sheet calls the tile there, or `nil` |
//! | `cell_at(path, place)` | The cell of a layer that a place of the scene is in |
//! | `path_length(path)` | How long a `Path2D` or a `Path3D` is |
//! | `path_point(path, distance)` | The place in the scene that far along it |
//! | `path_nearest(path, place)` | How far along it the place nearest to that one is |
//! | `set_land(path, cell, land)` | Puts a land of the sheet in a cell, with the edges it asks for there and around |
//! | `get_cell(path, cell)`, `set_cell(path, cell, piece)`, `set_cell(path, cell, piece, turns)`, `erase_cell(path, cell)` | The same for a `GridMap`, with a `vec3` for the cell and the name of a piece |
//! | `ground_height(path, place)` | How high the ground of a `Terrain3D` is at a place of the scene, or `nil` outside it and in its holes |
//! | `ground_layer(path, place)` | The layer there is most of there, from 1 to 4, or `nil` |
//! | `water_height(place)` | How high the waves of a `Water3D` are over or under a place of the scene, or `nil` where there is no water |
//! | `shape_ground(path, place, radius, metres)` | Raises the ground around a place by these metres in the middle, or digs when they are less than 0 |
//! | `paint_ground(path, place, radius, layer)` | Lays a layer of the ground over the others around a place |
//! | `open_ground(path, place, radius)`, `close_ground(path, place, radius)` | Opens a hole in the ground around a place, or closes those there are |
//! | `pressed(action)`, `just_pressed(action)`, `just_released(action)` | Action state |
//! | `strength(action)` | 0 to 1 |
//! | `axis(negative, positive)` | -1 to 1 |
//! | `vector(left, right, up, down)` | A `vec2` |
//! | `move_and_slide()`, `move_and_collide(motion)` | Move this `CharacterBody2D` or `CharacterBody3D` (see the `characters` module) |
//! | `is_on_floor()`, `is_on_wall()`, `is_on_ceiling()`, `floor_normal()` | What it touched when it last moved |
//! | `apply_impulse(path, impulse)`, `apply_impulse(path, impulse, at)` | Pushes a rigid body at once, at its centre or `at` this far from its place |
//! | `apply_torque_impulse(path, impulse)` | Turns a rigid body at once: a number in 2D, a `vec3` in 3D |
//! | `ray(from, to)`, `ray(from, to, mask)` | The first body between two places of the scene: `{node, position, normal}`, or `nil`. `vec2`s look among 2D bodies and `vec3`s among 3D ones |
//! | `mouse()` | The mouse position as a `vec2` |
//! | `screen_ray()`, `screen_ray(place)` | What the 3D camera looks at through the mouse or another place of the screen, as `{from, to}` for `ray`; `nil` without a camera |
//! | `on_screen(place)` | Where on the screen a `vec3` of the scene is seen, also past its edges, or `nil` when it is behind the camera |
//! | `mouse_moved()` | How far the mouse has gone since the last update, also while its pointer is captured |
//! | `mouse_mode(mode)` | What the pointer does: `"visible"`, `"hidden"`, `"captured"` (unseen and still, for looking around) or `"confined"` (it cannot leave the window); without a mode, which it is |
//! | `set_cursor(shape)` | The shape of the pointer, by its name on the web: `"crosshair"`, `"pointer"`, `"grab"`, `"wait"`…; `nil` leaves it to what is under it |
//! | `focus(path)` | Gives the keyboard to a control; `nil` takes it from whoever has it |
//! | `focused()`, `mouse_over()` | The path of the control with the keyboard, and of the one that answers the pointer, or `nil` |
//! | `screen_size()` | How big the screen of the game is, as a `vec2`, in its own units |
//! | `time()` | Seconds since the game started |
//! | `time_scale(speed)`, `time_scale()` | How fast the game goes: 1 as it was made, 0.5 in slow motion, up to 10; the controls and the sounds keep their pace |
//! | `fullscreen(on)`, `fullscreen()` | Whether the window of the game fills the screen |
//! | `quit()` | Closes the game once this update ends; a page stays open |
//! | `print(value)` | Appends to [`Game::log`] |
//!
//! Nodes of kind `AudioStreamPlayer` ask for sounds (see the `sound` module for their properties;
//! [`Game::take_sounds`] hands the requests to the front end). A node with an `instance` property
//! holds another scene, and scripts add, remove and switch scenes (see the `spawning` module). Nodes of kind `Area2D` and `Area3D` report what overlaps them and call `_entered`/`_exited` (see the `areas` module). Buttons, sliders, text fields, numbers, drop-downs, scrolled views, tabs and lists answer the mouse and the keyboard and call their own script's `_pressed()`, `_toggled(on)`, `_value_changed(value)`, `_text_changed(text)`, `_text_submitted(text)`, `_tab_changed(tab)`, `_dragged(offset)`, `_item_selected(row)`, `_multi_selected(row)`, `_item_activated(row)` and `_meta_clicked(meta)` (a link of a `RichTextLabel`) (see the `controls` module). `CPUParticles2D` emitters run on game time (see `orbe-particles`). Nodes of kind `Timer` count down in game time and call their own script's `_timeout()` (see the `timers` module). Nodes of kind `NavigationAgent2D` and `NavigationAgent3D` find their way across the regions of the scene and call `_path_changed()`, `_waypoint_reached(position)`, `_target_reached()`, `_navigation_finished()` and `_velocity_computed(velocity)` (see the `navigation` module). Bodies are simulated by `orbe-physics` and `orbe-physics3d` (see the
//! `bodies` module for their kinds and properties, `joints` for what ties them together, `characters` for those a script moves and `rays` for `RayCast2D` and `RayCast3D`), and animations added with [`Game::play_animation`]
//! move node properties every update, before scripts run.

mod aim;
mod animation;
mod areas;
mod blending;
mod bodies;
mod bones;
mod buses;
mod characters;
mod controls;
mod deep;
mod dropdown;
mod eye;
mod fields;
mod flat;
mod gearbox;
mod globals;
mod ground;
mod joints;
mod motion;
mod navigation;
mod network;
mod paints;
mod pause;
mod picker;
mod po;
mod pointing;
mod rays;
mod reach;
mod remote;
mod rows;
mod saves;
mod skids;
mod soft;
mod solids;
mod sound;
mod space;
mod spawning;
mod splash;
mod states;
mod tiles;
mod timers;
mod touch;
mod translations;
mod tweens;
mod vehicles;
mod water;
mod way;
mod web;
mod whole;
mod writing;

pub use animation::decode_animation;
use animation::Animations;
pub use areas::{AreaEvent, MAX_EVENTS as MAX_AREA_EVENTS};
use bodies::STEP;
pub use controls::wheel_units;
use controls::{Controls, Frame};
pub use fields::Measure;
pub use globals::MAX_GLOBALS;
pub use motion::{
    advance_model, Carrier, ClipLengths, ModelClips, MODEL_CLOCK, SWING, SWING_CLOCK,
};
use navigation::Navigation;
use orbe_anim::{Animation, Player};
pub use orbe_audio::{Bus, Heard};
use orbe_core::{Handle, Variant};
use orbe_input::{Event, Input, InputMap, InputState, MouseMode, Vibration};
use orbe_land::Tool;
use orbe_math::{Mat4, Vec2};
use orbe_physics::World as Flat;
use orbe_physics3d::World as Deep;
use orbe_scene::{Node, SceneTree};
use orbe_script::{Host, Script, ScriptError, Stop, Vm};
use orbe_tiles::grid::{self, Placed};
pub use solids::Shaper;
use sound::Sounds;
pub use sound::{SoundChange, SoundRequest, MAX_PENDING};
use space::{kind_in, Physics, Space};
use spawning::{listeners, Orders, Scenes};
pub use spawning::{SceneLoader, MAX_GAME_NODES, MAX_MESSAGES};
use splash::Splashes;
pub use states::{
    state_value, Ask, Change, Group, MixSpace, State, States, Test, GIVEN, MAX_STATES, STATE,
    STATES,
};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use timers::Timers;
pub use translations::Translations;

/// Most scripted nodes a game may run.
pub const MAX_SCRIPTS: usize = 10_000;
/// Most lines the log keeps; older ones are dropped.
pub const MAX_LOG_LINES: usize = 1_000;
/// Most typed characters one update takes.
pub const MAX_TYPED: usize = 10_000;
/// Most animations a game may play at once.
pub const MAX_ANIMATIONS: usize = 1_000;

/// Most physics steps one update may run; the rest of the time is dropped.
const MAX_STEPS: u32 = 8;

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
    /// How many scripts began before it, which says who goes first among equals.
    rank: u64,
}

pub use saves::{save_folder, Store};

/// The lines to stop at, by the path of the node whose script has them. Each may have an
/// expression that has to hold there; with nothing it always stops.
pub type Breakpoints = BTreeMap<String, BTreeMap<u32, String>>;

/// A running game: scene, scripts, input and time.
pub struct Game {
    tree: SceneTree,
    scripts: Vec<Scripted>,
    /// How many scripts have begun, and whether any has a `process_priority` that moves it.
    ranks: u64,
    ranked: bool,
    /// The lines to stop at while someone looks for what goes wrong.
    breakpoints: Option<Breakpoints>,
    /// The seconds each node's script has taken since last asked, while that is measured.
    costs: Option<HashMap<Handle<Node>, f64>>,
    /// The first breakpoint or failure reached and not yet asked for.
    stopped: Option<(String, Stop)>,
    actions: InputMap,
    input: InputState,
    time: f64,
    log: Vec<String>,
    failures: Vec<ScriptFailure>,
    flat: Physics<Flat>,
    deep: Physics<Deep>,
    /// Time that is not a whole physics step yet.
    carry: f64,
    players: Vec<Playing>,
    sounds: Sounds,
    timers: Timers,
    controls: Controls,
    typed: String,
    /// What happened on the devices since the last update, for `_input`.
    events: Vec<Variant>,
    cut: bool,
    seen: Option<(Vec2, Vec2)>,
    chord: Option<[bool; controls::HELD.len()]>,
    wheel: Vec2,
    pointer: Option<Vec2>,
    navigation: Navigation,
    animations: Animations,
    area_events: Vec<AreaEvent>,
    splashes: Splashes,
    scenes: Scenes,
    orders: Orders,
    /// How long the animations of the models last.
    clips: ModelClips,
    /// Tells the scene being played from any other played by this program.
    scene_number: u64,
    /// The top node of each autoload.
    globals: Vec<Handle<Node>>,
    /// What the autoloads' scripts declare for every other script.
    shared: Script,
    /// Where the random numbers are at.
    seed: u64,
    tweens: tweens::Tweens,
    links: Vec<String>,
    vibrations: Vec<Vibration>,
    saves: saves::Saves,
    shaper: Option<Shaper>,
    softs: soft::Softs,
    net: orbe_net::Net,
    web: web::Web,
    translations: Translations,
    /// What each key says in the language of `words_in`.
    words: Arc<BTreeMap<String, String>>,
    words_in: Option<String>,
    /// The language `tr` answers in; empty says the first one of the file.
    locale: String,
    /// Whether `pause(true)` holds the game.
    paused: bool,
    touch: touch::Touch,
    pointing: pointing::Pointing,
    /// What the scripts want of the pointer and of the keyboard.
    wants: Wants,
}

/// What the scripts want of the pointer and of the keyboard, and what they are told of them.
#[derive(Default)]
struct Wants {
    mouse: MouseMode,
    /// The shape of the pointer everywhere, whatever is under it.
    cursor: Option<&'static str>,
    /// Which control is to have the keyboard from the next update on; `None` inside for none.
    focus: Option<Option<Handle<Node>>>,
    /// Which control has the keyboard.
    focused: Option<Handle<Node>>,
    /// Which control answers the pointer.
    under: Option<Handle<Node>>,
    /// What they want of the game as a whole.
    whole: whole::Whole,
}

/// The view of the game a running script gets.
struct NodeHost<'a> {
    tree: &'a mut SceneTree,
    actions: &'a InputMap,
    input: &'a InputState,
    log: &'a mut Vec<String>,
    flat: &'a mut Physics<Flat>,
    deep: &'a mut Physics<Deep>,
    softs: &'a mut soft::Softs,
    node: Handle<Node>,
    scenes: &'a mut Scenes,
    orders: &'a mut Orders,
    /// Where the random numbers are at.
    seed: &'a mut u64,
    tweens: &'a mut tweens::Tweens,
    saves: &'a mut saves::Saves,
    sounds: &'a mut Sounds,
    vibrations: &'a mut Vec<Vibration>,
    net: &'a mut orbe_net::Net,
    web: &'a mut web::Web,
    translations: &'a Translations,
    locale: &'a mut String,
    paused: &'a mut bool,
    wants: &'a mut Wants,
    time: f64,
    /// How long the call being made is for.
    delta: f64,
}

/// What a function that only does something answers, with its name in front of what went wrong.
fn done(name: &str, what: Result<(), String>) -> Result<Variant, String> {
    match what {
        Ok(()) => Ok(Variant::Nil),
        Err(why) => Err(format!("{name}: {why}")),
    }
}

fn number(v: &Variant) -> Option<f64> {
    match v {
        Variant::Int(i) => Some(*i as f64),
        Variant::Float(f) => Some(*f),
        _ => None,
    }
}

/// The next number from 0 up to 1 (splitmix64).
fn random(seed: &mut u64) -> f64 {
    *seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *seed;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64
}

fn text(v: &Variant) -> String {
    match v {
        Variant::Str(s) => s.clone(),
        Variant::Nil => "nil".to_string(),
        Variant::Bool(b) => b.to_string(),
        Variant::Int(i) => i.to_string(),
        Variant::Float(f) => f.to_string(),
        Variant::Vec2(v) => format!("({}, {})", v.x, v.y),
        Variant::Vec3(v) => format!("({}, {}, {})", v.x, v.y, v.z),
        // Lists and dictionaries show what is in them.
        Variant::Array(a) => format!("[{}]", a.iter().map(text).collect::<Vec<_>>().join(", ")),
        Variant::Dict(d) => format!(
            "{{{}}}",
            d.iter()
                .map(|(k, v)| format!("{k}: {}", text(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        other => format!("<{}>", other.type_name()),
    }
}

/// What a script asks about or of the character it is on.
fn walking<S: Space>(
    name: &str,
    physics: &mut Physics<S>,
    tree: &mut SceneTree,
    h: Handle<Node>,
    delta: f64,
) -> Result<Variant, String> {
    if name == "move_and_slide" {
        let Physics {
            bodies, characters, ..
        } = physics;
        return characters.slide(bodies, tree, h, delta).map(Variant::Bool);
    }
    let stance = physics.characters.stance(h);
    Ok(match name {
        "floor_normal" => stance.map_or(S::ZERO, |s| s.floor_normal()).into(),
        "is_on_floor" => Variant::Bool(stance.is_some_and(|s| s.on_floor())),
        "is_on_wall" => Variant::Bool(stance.is_some_and(|s| s.on_wall())),
        _ => Variant::Bool(stance.is_some_and(|s| s.on_ceiling())),
    })
}

/// Most device events kept for `_input` between two updates.
const MAX_EVENTS: usize = 128;

/// An event as `_input` is handed it: a dictionary with its `type` and what goes with it.
/// `mouse` is where the pointer was before it.
fn described(event: Event, mouse: Vec2) -> Variant {
    let text = |s: &str| Variant::Str(s.to_string());
    let number = |n: u8| Variant::Int(i64::from(n));
    let button = |kind: &str, key: &'static str, value: Variant, down: bool| {
        vec![
            ("type", text(kind)),
            (key, value),
            ("pressed", Variant::Bool(down)),
        ]
    };
    let parts = match event {
        Event::Button {
            input: Input::Key(code),
            down,
        } => button(
            "key",
            "key",
            text(orbe_input::key_name(code).unwrap_or("")),
            down,
        ),
        Event::Button {
            input: Input::MouseButton(n),
            down,
        } => {
            let mut parts = button("mouse_button", "button", number(n), down);
            parts.push(("position", Variant::Vec2(mouse)));
            parts
        }
        Event::Button {
            input: Input::PadButton(n),
            down,
        } => button("pad_button", "button", number(n), down),
        // A device never reports an axis direction as a button.
        Event::Button {
            input: Input::PadAxis { axis, .. },
            down,
        } => button("pad_button", "button", number(axis), down),
        Event::Axis { axis, value } => vec![
            ("type", text("pad_axis")),
            ("axis", number(axis)),
            ("value", Variant::Float(value.into())),
        ],
        Event::MousePosition(at) => vec![
            ("type", text("mouse_motion")),
            ("position", Variant::Vec2(at)),
            ("relative", Variant::Vec2(at - mouse)),
        ],
        Event::MouseMoved(by) => vec![
            ("type", text("mouse_motion")),
            ("position", Variant::Vec2(mouse)),
            ("relative", Variant::Vec2(by)),
        ],
    };
    Variant::Dict(parts.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// Whether an action of the game's own is on the cross of a pad.
fn uses_cross(actions: &InputMap) -> bool {
    let own = actions.actions().filter(|a| !a.starts_with("ui_"));
    own.flat_map(|a| actions.bindings(a))
        .any(|i| matches!(i, Input::PadButton(11..=14)))
}

/// Most web addresses waiting to be opened.
const MAX_LINKS: usize = 4;
/// The vibrations kept between two calls of [`Game::take_vibrations`]; past them the oldest goes.
const MAX_VIBRATIONS: usize = 16;
/// Longest web address that is opened.
const MAX_URI: usize = 2048;

/// Whether `uri` is one a game may open: a web page, never a file or another program.
fn web_address(uri: &str) -> bool {
    uri.len() <= MAX_URI
        && (uri.starts_with("https://") || uri.starts_with("http://"))
        && !uri.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// The first body between two places, for a script.
fn first_between<S: Space>(
    physics: &Physics<S>,
    tree: &SceneTree,
    from: S::Vector,
    to: S::Vector,
    mask: u32,
) -> Variant {
    let hit = physics.bodies.world.ray(from, to, mask, &[]);
    hit.map_or(Variant::Nil, |hit| {
        Variant::Dict(characters::met(&physics.bodies, tree, &hit))
    })
}

/// The solid bodies of a game, as what stands in the way of a sound.
struct Solids<'a> {
    flat: &'a Physics<Flat>,
    deep: &'a Physics<Deep>,
}

/// Most bodies of the player and of the listener themselves that a sound goes through.
const OWN_BODIES: usize = 4;

/// Whether something solid stands between two places, but for `but` and what holds them.
fn blocked<S: Space>(
    physics: &Physics<S>,
    tree: &SceneTree,
    from: S::Vector,
    to: S::Vector,
    but: [Option<Handle<Node>>; 2],
) -> bool {
    let mut own = Vec::new();
    while own.len() <= OWN_BODIES {
        let Some(hit) = physics.bodies.world.ray(from, to, u32::MAX, &own) else {
            return false;
        };
        let holds = |h: Handle<Node>| {
            but.iter().flatten().any(|n| {
                std::iter::successors(Some(*n), |n| tree.node(*n).and_then(Node::parent))
                    .any(|above| above == h)
            })
        };
        if !physics.bodies.owner(hit.body).is_some_and(holds) {
            return true;
        }
        own.push(hit.body);
    }
    false
}

impl sound::Walls for Solids<'_> {
    fn between_2d(
        &self,
        tree: &SceneTree,
        from: Vec2,
        to: Vec2,
        but: [Option<Handle<Node>>; 2],
    ) -> bool {
        blocked(self.flat, tree, from, to, but)
    }

    fn between_3d(
        &self,
        tree: &SceneTree,
        from: orbe_math::Vec3,
        to: orbe_math::Vec3,
        but: [Option<Handle<Node>>; 2],
    ) -> bool {
        blocked(self.deep, tree, from, to, but)
    }
}

impl NodeHost<'_> {
    /// Notes that a script sets `key` of `h`, for what is made again when it changes.
    fn changed(&mut self, h: Handle<Node>, key: &str) {
        let grid = matches!(key, orbe_tiles::CELLS | "cell_size" | "use_collision")
            && self.tree.node(h).is_some_and(|n| n.kind() == grid::KIND);
        if grid {
            self.orders.grids.insert(h);
        }
    }
}

impl Host for NodeHost<'_> {
    /// A name the script does not declare is a property of its node: what the scene says, or what
    /// the node's class says.
    fn property(&mut self, name: &str) -> Option<Variant> {
        self.tree.property(self.node, name).cloned().or_else(|| {
            let kind = self.tree.node(self.node)?.kind();
            orbe_classes::find_prop(kind, name)?.default_value()
        })
    }

    fn set_property(&mut self, name: &str, value: Variant) -> Result<(), String> {
        self.changed(self.node, name);
        self.tree
            .set_property(self.node, name, value)
            .map_err(|e| format!("{name}: {e}"))
    }

    fn call(&mut self, name: &str, args: &[Variant]) -> Option<Result<Variant, String>> {
        let action = |i: usize| match args.get(i) {
            Some(Variant::Str(s)) => Some(s.as_str()),
            _ => None,
        };
        let bad = || Some(Err(format!("{name}: wrong arguments")));
        if name.starts_with("net_") {
            if let Some(done) = network::call(self.net, name, args) {
                return Some(done);
            }
        }
        if let Some(done) = self.sounds.call(self.tree, self.node, name, args) {
            return Some(done);
        }
        match (name, args.len()) {
            ("after", 2) => {
                let (Some(seconds), Some(Variant::Str(function))) =
                    (args.first().and_then(number), args.get(1))
                else {
                    return bad();
                };
                Some(
                    self.tweens
                        .after(self.node, seconds, function)
                        .map(|()| Variant::Nil),
                )
            }
            ("tween", 4 | 5) => {
                let (Some(Variant::Str(path)), Some(Variant::Str(key)), Some(to), Some(seconds)) = (
                    args.first(),
                    args.get(1),
                    args.get(2),
                    args.get(3).and_then(number),
                ) else {
                    return bad();
                };
                let ease = match args.get(4) {
                    None => Some(tweens::Ease::Linear),
                    Some(Variant::Str(s)) => tweens::Ease::of(s),
                    Some(_) => None,
                };
                let Some(ease) = ease else {
                    return bad();
                };
                let Some(h) = self.tree.find(self.node, path) else {
                    return Some(Err(format!("tween: no node at `{path}`")));
                };
                let from = self.tree.property(h, key).cloned().or_else(|| {
                    let kind = self.tree.node(h)?.kind();
                    orbe_classes::find_prop(kind, key)?.default_value()
                });
                let Some(from) = from else {
                    return Some(Err(format!("tween: `{path}` has no `{key}`")));
                };
                Some(
                    self.tweens
                        .tween(h, key, from, to.clone(), seconds, ease)
                        .map(|()| Variant::Nil),
                )
            }
            ("set_bus_volume", 2) => {
                let (Some(Variant::Str(bus)), Some(volume)) =
                    (args.first(), args.get(1).and_then(number))
                else {
                    return bad();
                };
                let set = self.sounds.buses.set_volume(bus, volume);
                Some(done(name, set))
            }
            ("set_bus_effect", 3) => {
                let (Some(Variant::Str(bus)), Some(Variant::Str(effect)), Some(value)) =
                    (args.first(), args.get(1), args.get(2))
                else {
                    return bad();
                };
                let set = self.sounds.buses.set_effect(bus, effect, value);
                Some(done(name, set))
            }
            ("set_bus_into", 2) => {
                let (Some(Variant::Str(bus)), Some(Variant::Str(into))) =
                    (args.first(), args.get(1))
                else {
                    return bad();
                };
                let set = self.sounds.buses.send(bus, into);
                Some(done(name, set))
            }
            ("vibrate", 3 | 4) => {
                let (Some(strong), Some(weak), Some(seconds)) = (
                    args.first().and_then(number),
                    args.get(1).and_then(number),
                    args.get(2).and_then(number),
                ) else {
                    return bad();
                };
                let pad = match args.get(3) {
                    None | Some(Variant::Nil) => None,
                    // A number no pad has stays one no pad has.
                    Some(Variant::Int(n)) => Some(u8::try_from(*n).unwrap_or(0)),
                    Some(_) => return bad(),
                };
                let Some(asked) = Vibration::new(pad, strong, weak, seconds) else {
                    return Some(Err(format!(
                        "vibrate: pads go from 1 to {}",
                        orbe_input::PAD_PLAYERS
                    )));
                };
                if self.vibrations.len() >= MAX_VIBRATIONS {
                    self.vibrations.remove(0);
                }
                self.vibrations.push(asked);
                Some(Ok(Variant::Nil))
            }
            ("tr", 1) => {
                let Some(Variant::Str(key)) = args.first() else {
                    return bad();
                };
                let said = self.translations.text(key, self.locale).to_string();
                Some(Ok(Variant::Str(said)))
            }
            ("tr_n", 2) => {
                let (Some(Variant::Str(key)), Some(Variant::Int(count))) =
                    (args.first(), args.get(1))
                else {
                    return bad();
                };
                let said = self.translations.plural(key, *count, self.locale);
                Some(Ok(Variant::Str(said.to_string())))
            }
            ("set_locale", 1) => {
                let Some(Variant::Str(code)) = args.first() else {
                    return bad();
                };
                self.locale.clone_from(code);
                Some(Ok(Variant::Nil))
            }
            ("locale", 0) => Some(Ok(Variant::Str(self.locale.clone()))),
            ("pause", 1) => {
                let Some(Variant::Bool(on)) = args.first() else {
                    return bad();
                };
                *self.paused = *on;
                Some(Ok(Variant::Nil))
            }
            ("paused", 0) => Some(Ok(Variant::Bool(*self.paused))),
            ("request", 2..=4) => {
                let (Some(path), Some(url)) = (action(0), action(1)) else {
                    return bad();
                };
                let body = match args.get(2) {
                    None | Some(Variant::Nil) => None,
                    Some(Variant::Str(body)) => Some(body.clone()),
                    Some(_) => return bad(),
                };
                let how = match args.get(3) {
                    None => None,
                    Some(Variant::Dict(how)) => Some(how),
                    Some(_) => return bad(),
                };
                let Some(h) = self.tree.find(self.node, path) else {
                    return Some(Err(format!("request: no node {path}")));
                };
                Some(
                    self.web
                        .request(self.tree, h, url, body, how)
                        .map(Variant::Bool)
                        .map_err(|e| format!("request: {e}")),
                )
            }
            ("bus_volume" | "bus_level", 1) => {
                let Some(Variant::Str(bus)) = args.first() else {
                    return bad();
                };
                let buses = &self.sounds.buses;
                let much = if name == "bus_volume" {
                    buses.volume(bus)
                } else {
                    buses.level(bus)
                };
                Some(Ok(Variant::Float(f64::from(much))))
            }
            ("save", 2) => {
                let (Some(Variant::Str(name)), Some(value)) = (args.first(), args.get(1)) else {
                    return bad();
                };
                Some(
                    self.saves
                        .save(name, value)
                        .map(|()| Variant::Nil)
                        .map_err(|e| format!("save: {e}")),
                )
            }
            // `load(name)`, or `load(name, value)` to get `value` while nothing is saved.
            ("load", 1 | 2) => {
                let Some(Variant::Str(name)) = args.first() else {
                    return bad();
                };
                Some(
                    self.saves
                        .load(name)
                        .map(|v| v.or_else(|| args.get(1).cloned()).unwrap_or_default())
                        .map_err(|e| format!("load: {e}")),
                )
            }
            ("random", 0 | 2) => {
                let unit = random(self.seed);
                Some(Ok(match args {
                    [] => Variant::Float(unit),
                    [Variant::Int(a), Variant::Int(b)] if a <= b => {
                        let span = (*b - *a) as f64 + 1.0;
                        Variant::Int(a.saturating_add((unit * span) as i64).min(*b))
                    }
                    [a, b] => match (number(a), number(b)) {
                        (Some(a), Some(b)) => Variant::Float(a + (b - a) * unit),
                        _ => return bad(),
                    },
                    _ => return bad(),
                }))
            }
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
                self.changed(h, key);
                Some(
                    self.tree
                        .set_property(h, key, value.clone())
                        .map(|_| Variant::Nil)
                        .map_err(|e| format!("set: {e}")),
                )
            }
            ("set_paint", 3) => {
                let (Some(Variant::Str(path)), Some(Variant::Str(setting)), Some(value)) =
                    (args.first(), args.get(1), args.get(2))
                else {
                    return bad();
                };
                let Some(h) = self.tree.find(self.node, path) else {
                    return Some(Err(format!("set_paint: no node at `{path}`")));
                };
                Some(
                    paints::set_paint(self.tree, h, setting, value)
                        .map(|()| Variant::Nil)
                        .map_err(|e| format!("set_paint: {e}")),
                )
            }
            ("look_at", 2) => {
                let (Some(Variant::Str(path)), Some(target)) = (args.first(), args.get(1)) else {
                    return bad();
                };
                let Some(h) = self.tree.find(self.node, path) else {
                    return Some(Err(format!("look_at: no node at `{path}`")));
                };
                Some(
                    aim::look_at(self.tree, h, target)
                        .map(|()| Variant::Nil)
                        .map_err(|e| format!("look_at: {e}")),
                )
            }
            ("set_cell", 3 | 4) if matches!(args.get(1), Some(Variant::Vec3(_))) => {
                let turns = match args.get(3) {
                    None => Some(0),
                    Some(Variant::Int(n)) => Some(n.rem_euclid(4) as u8),
                    Some(_) => None,
                };
                let (
                    Some(Variant::Str(path)),
                    Some(Variant::Vec3(at)),
                    Some(Variant::Str(piece)),
                    Some(turns),
                ) = (args.first(), args.get(1), args.get(2), turns)
                else {
                    return bad();
                };
                let piece = piece.clone();
                let placed = Some(Placed { piece, turns });
                let grid = tiles::place(self.tree, self.node, path, *at, placed);
                Some(grid.map(|h| {
                    self.orders.grids.insert(h);
                    Variant::Nil
                }))
            }
            ("erase_cell", 2) if matches!(args.get(1), Some(Variant::Vec3(_))) => {
                let (Some(Variant::Str(path)), Some(Variant::Vec3(at))) =
                    (args.first(), args.get(1))
                else {
                    return bad();
                };
                let grid = tiles::place(self.tree, self.node, path, *at, None);
                Some(grid.map(|h| {
                    self.orders.grids.insert(h);
                    Variant::Nil
                }))
            }
            ("get_cell", 2) if matches!(args.get(1), Some(Variant::Vec3(_))) => {
                let (Some(Variant::Str(path)), Some(Variant::Vec3(at))) =
                    (args.first(), args.get(1))
                else {
                    return bad();
                };
                Some(tiles::piece(self.tree, self.node, path, *at))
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
            ("cell_name" | "cell_at", 2) => {
                let (Some(Variant::Str(path)), Some(Variant::Vec2(at))) =
                    (args.first(), args.get(1))
                else {
                    return bad();
                };
                let told = if name == "cell_name" {
                    tiles::name
                } else {
                    tiles::under
                };
                Some(told(self.tree, self.node, path, *at))
            }
            ("set_land", 3) => {
                let (Some(Variant::Str(path)), Some(Variant::Vec2(at)), Some(Variant::Int(land))) =
                    (args.first(), args.get(1), args.get(2))
                else {
                    return bad();
                };
                Some(tiles::lay(self.tree, self.node, path, *at, *land))
            }
            ("path_length", 1) => match args.first() {
                Some(Variant::Str(path)) => Some(way::length(self.tree, self.node, path)),
                _ => bad(),
            },
            ("path_point", 2) => {
                let along = match args.get(1) {
                    Some(Variant::Float(f)) => *f,
                    Some(Variant::Int(i)) => *i as f64,
                    _ => return bad(),
                };
                match args.first() {
                    Some(Variant::Str(path)) => Some(way::point(self.tree, self.node, path, along)),
                    _ => bad(),
                }
            }
            ("path_nearest", 2) => match (args.first(), args.get(1)) {
                (Some(Variant::Str(path)), Some(to @ (Variant::Vec2(_) | Variant::Vec3(_)))) => {
                    Some(way::nearest(self.tree, self.node, path, to))
                }
                _ => bad(),
            },
            ("ground_height" | "ground_layer", 2) => match (args.first(), args.get(1)) {
                (Some(Variant::Str(path)), Some(Variant::Vec3(place))) => {
                    let told = if name == "ground_height" {
                        ground::height
                    } else {
                        ground::layer
                    };
                    Some(told(self.tree, self.node, path, *place))
                }
                _ => bad(),
            },
            ("water_height", 1) => match args.first() {
                Some(Variant::Vec3(place)) => Some(Ok(water::height(self.tree, *place, self.time))),
                _ => bad(),
            },
            ("shape_ground" | "paint_ground", 4) => {
                let (Some(Variant::Str(path)), Some(Variant::Vec3(place)), Some(radius), Some(by)) = (
                    args.first(),
                    args.get(1),
                    args.get(2).and_then(Variant::as_float),
                    args.get(3),
                ) else {
                    return bad();
                };
                let tool = match by {
                    Variant::Int(n) if name == "paint_ground" => Tool::Paint {
                        layer: usize::try_from(n.wrapping_sub(1)).unwrap_or(usize::MAX),
                        by: 1.0,
                    },
                    Variant::Int(_) | Variant::Float(_) if name == "shape_ground" => {
                        Tool::Raise(by.as_float().unwrap_or(f64::NAN) as f32)
                    }
                    _ => return bad(),
                };
                let done = ground::work(self.tree, self.node, path, (*place, radius), tool);
                Some(done.map(|h| {
                    if let (Some(h), Tool::Raise(_)) = (h, tool) {
                        self.orders.grounds.insert(h);
                    }
                    Variant::Nil
                }))
            }
            ("open_ground" | "close_ground", 3) => {
                let (Some(Variant::Str(path)), Some(Variant::Vec3(place)), Some(radius)) = (
                    args.first(),
                    args.get(1),
                    args.get(2).and_then(Variant::as_float),
                ) else {
                    return bad();
                };
                let tool = match name {
                    "open_ground" => Tool::Open,
                    _ => Tool::Close,
                };
                let done = ground::work(self.tree, self.node, path, (*place, radius), tool);
                Some(done.map(|h| {
                    self.orders.grounds.extend(h);
                    Variant::Nil
                }))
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
            (
                "move_and_slide" | "is_on_floor" | "is_on_wall" | "is_on_ceiling" | "floor_normal",
                0,
            ) => Some(if kind_in::<Deep>(self.tree, self.node).is_some() {
                walking(name, self.deep, self.tree, self.node, self.delta)
            } else {
                walking(name, self.flat, self.tree, self.node, self.delta)
            }),
            ("move_and_collide", 1) => Some(match args.first() {
                Some(Variant::Vec2(by)) => {
                    characters::collide(&mut self.flat.bodies, self.tree, self.node, *by)
                }
                Some(Variant::Vec3(by)) => {
                    characters::collide(&mut self.deep.bodies, self.tree, self.node, *by)
                }
                _ => return bad(),
            }),
            ("apply_impulse" | "apply_torque_impulse", 2 | 3) => {
                let Some(Variant::Str(path)) = args.first() else {
                    return bad();
                };
                let Some(h) = self.tree.find(self.node, path) else {
                    return Some(Err(format!("{name}: no node at `{path}`")));
                };
                let (flat, deep) = (&mut self.flat.bodies, &mut self.deep.bodies);
                let done = match (name, args.get(1), args.get(2)) {
                    ("apply_impulse", Some(Variant::Vec2(by)), None) => {
                        flat.push(self.tree, h, *by, None)
                    }
                    ("apply_impulse", Some(Variant::Vec2(by)), Some(Variant::Vec2(at))) => {
                        flat.push(self.tree, h, *by, Some(*at))
                    }
                    ("apply_impulse", Some(Variant::Vec3(by)), None) => {
                        self.softs.push(self.tree, h, *by, None)
                            || deep.push(self.tree, h, *by, None)
                    }
                    ("apply_impulse", Some(Variant::Vec3(by)), Some(Variant::Vec3(at))) => {
                        self.softs.push(self.tree, h, *by, Some(*at))
                            || deep.push(self.tree, h, *by, Some(*at))
                    }
                    ("apply_torque_impulse", Some(Variant::Float(by)), None) => {
                        flat.twist(self.tree, h, *by as f32)
                    }
                    ("apply_torque_impulse", Some(Variant::Int(by)), None) => {
                        flat.twist(self.tree, h, *by as f32)
                    }
                    ("apply_torque_impulse", Some(Variant::Vec3(by)), None) => {
                        deep.twist(self.tree, h, *by)
                    }
                    _ => return bad(),
                };
                Some(if done {
                    Ok(Variant::Nil)
                } else {
                    Err(format!(
                        "{name}: `{path}` is not a rigid body that can move so"
                    ))
                })
            }
            ("ray", 2 | 3) => {
                let mask = match args.get(2) {
                    Some(Variant::Int(m)) => (*m & 0xffff_ffff) as u32,
                    None => u32::MAX,
                    _ => return bad(),
                };
                Some(Ok(match (args.first(), args.get(1)) {
                    (Some(Variant::Vec2(from)), Some(Variant::Vec2(to))) => {
                        first_between(self.flat, self.tree, *from, *to, mask)
                    }
                    (Some(Variant::Vec3(from)), Some(Variant::Vec3(to))) => {
                        first_between(self.deep, self.tree, *from, *to, mask)
                    }
                    _ => return bad(),
                }))
            }
            ("screen_ray", 0 | 1) => {
                let at = match args.first() {
                    None => self.input.mouse_position(),
                    Some(Variant::Vec2(at)) => *at,
                    _ => return bad(),
                };
                let way = eye::through(self.tree, at);
                Some(Ok(way.map_or(Variant::Nil, |(from, to)| {
                    let ends = [("from", from), ("to", to)];
                    let ends = ends.map(|(key, v)| (key.to_string(), Variant::Vec3(v)));
                    Variant::Dict(ends.into_iter().collect())
                })))
            }
            ("on_screen", 1) => match args.first() {
                Some(Variant::Vec3(place)) => {
                    let at = eye::seen_at(self.tree, *place);
                    Some(Ok(at.map_or(Variant::Nil, Variant::Vec2)))
                }
                _ => bad(),
            },
            ("mouse", 0) => Some(Ok(Variant::Vec2(self.input.mouse_position()))),
            ("mouse_moved", 0) => Some(Ok(Variant::Vec2(self.input.mouse_moved()))),
            ("mouse_mode", 0) => Some(Ok(Variant::from(self.wants.mouse.name()))),
            ("mouse_mode", 1) => Some(match args.first() {
                Some(Variant::Str(name)) => match MouseMode::named(name) {
                    Some(mode) => {
                        self.wants.mouse = mode;
                        Ok(Variant::Nil)
                    }
                    None => Err(format!(
                        "mouse_mode: `{name}` is none of \"visible\", \"hidden\", \"captured\" and \"confined\""
                    )),
                },
                _ => return bad(),
            }),
            ("set_cursor", 1) => Some(match args.first() {
                Some(Variant::Nil) => {
                    self.wants.cursor = None;
                    Ok(Variant::Nil)
                }
                Some(Variant::Str(name)) => {
                    match reach::CURSORS.into_iter().find(|c| c == name) {
                        Some(shape) => {
                            self.wants.cursor = Some(shape);
                            Ok(Variant::Nil)
                        }
                        None => Err(format!(
                            "set_cursor: `{name}` is none of {}",
                            reach::CURSORS.join(", ")
                        )),
                    }
                }
                _ => return bad(),
            }),
            ("focus", 1) => Some(match args.first() {
                Some(Variant::Nil) => {
                    self.wants.focus = Some(None);
                    Ok(Variant::Nil)
                }
                Some(Variant::Str(path)) => match self.tree.find(self.node, path) {
                    Some(h) if controls::focusable(self.tree, h) => {
                        self.wants.focus = Some(Some(h));
                        Ok(Variant::Nil)
                    }
                    Some(_) => Err(format!("focus: `{path}` cannot have the keyboard now")),
                    None => Err(format!("focus: no node at `{path}`")),
                },
                _ => return bad(),
            }),
            ("focused" | "mouse_over", 0) => {
                let h = match name {
                    "focused" => self.wants.focus.unwrap_or(self.wants.focused),
                    _ => self.wants.under,
                };
                let path = h.and_then(|h| self.tree.path_of(h));
                Some(Ok(path.map_or(Variant::Nil, |p| {
                    Variant::Str(if p == "." { "/".into() } else { format!("/{p}") })
                })))
            }
            ("screen_size", 0) => Some(Ok(Variant::Vec2(self.tree.screen()))),
            ("time", 0) => Some(Ok(Variant::Float(self.time))),
            ("print", 1) => {
                if self.log.len() >= MAX_LOG_LINES {
                    self.log.remove(0);
                }
                let line = args.first().map(text).unwrap_or_default();
                self.log.push(line.chars().take(1_000).collect());
                Some(Ok(Variant::Nil))
            }
            _ => whole::call(name, args, &mut self.wants.whole).or_else(|| {
                spawning::call(name, args, self.tree, self.node, self.scenes, self.orders)
            }),
        }
    }
}

fn next_scene_number() -> u64 {
    static SCENES: AtomicU64 = AtomicU64::new(1);
    SCENES.fetch_add(1, Ordering::Relaxed)
}

impl Game {
    /// Starts a game from a scene. Every node with a string `script` property gets a script;
    /// a script that does not parse is recorded in [`Game::failures`] and skipped.
    pub fn new(tree: SceneTree, actions: InputMap) -> Game {
        Game::with_scenes(
            tree,
            actions,
            Box::new(|_| Err("no scene files".to_string())),
        )
    }

    /// The same as [`Game::new`], with `load` to read the scenes that nodes hold and that scripts
    /// spawn or change to. A scene that cannot be read is recorded in [`Game::failures`].
    pub fn with_scenes(tree: SceneTree, actions: InputMap, load: SceneLoader) -> Game {
        Game::with_globals(tree, actions, load, &[])
    }

    /// Says where `save` and `load` keep their files. Without it what is saved lasts as long as
    /// the game.
    pub fn set_save_folder(&mut self, folder: std::path::PathBuf) {
        self.saves.set_folder(folder);
    }

    /// Keeps the game's saved values in `store` instead of a folder.
    pub fn set_save_store(&mut self, store: Box<dyn Store>) {
        self.saves.set_store(store);
    }

    /// Says how the triangles of a CSG solid are had, so those with `use_collision` are stood on
    /// and bumped into, now and in the scenes that come later.
    pub fn set_shaper(&mut self, shaper: Shaper) {
        for h in self.tree.subtree(self.tree.root()) {
            solids::make(&mut self.tree, &shaper, h);
        }
        self.shaper = Some(shaper);
    }

    /// Gives `tr` the words of the game.
    pub fn set_translations(&mut self, translations: Translations) {
        self.translations = translations;
        self.words_in = None;
        self.speak();
    }

    /// The language `tr` answers in, such as `es` or `pt_BR`.
    pub fn set_locale(&mut self, code: &str) {
        self.locale = code.to_string();
        self.speak();
    }

    /// Hands the tree the words of the language in use, so controls show them.
    fn speak(&mut self) {
        if self.words_in.as_deref() != Some(self.locale.as_str()) {
            self.words = Arc::new(self.translations.all(&self.locale));
            self.words_in = Some(self.locale.clone());
        }
        self.tree.set_words(Arc::clone(&self.words));
    }

    /// Says how big the screen of the game is, in its own units: what the controls that hold on
    /// to its edges and `screen_size()` go by.
    pub fn set_screen(&mut self, screen: Vec2) {
        self.tree.set_screen(screen);
    }

    /// Says who measures the letters, so that the controls are as big as their text.
    pub fn set_letters(&mut self, letters: Option<orbe_scene::Letters>) {
        self.tree.set_letters(letters);
    }

    /// Says what is in the theme files of the project.
    pub fn set_themes(&mut self, themes: Arc<orbe_scene::Themes>) {
        self.tree.set_themes(themes);
    }

    /// Tells the game how big a picture is, by the path scenes name it with, for the buttons
    /// that are as big as their picture.
    pub fn set_picture_size(&mut self, path: &str, width: f32, height: f32) {
        self.touch.set_picture(path, Vec2::new(width, height));
    }

    /// Says how long the animations of the models last, so that one that does not loop can
    /// stop and call `_animation_finished`, and how they carry the models along.
    pub fn set_model_clips(&mut self, clips: ModelClips) {
        self.clips = clips;
    }

    /// The same as [`Game::with_scenes`], keeping the scenes of `globals` (a name and a path each:
    /// a project's autoloads) in the game whatever scene it changes to. At most [`MAX_GLOBALS`].
    pub fn with_globals(
        tree: SceneTree,
        actions: InputMap,
        load: SceneLoader,
        globals: &[(String, String)],
    ) -> Game {
        let mut game = Game {
            flat: Physics::new(&tree),
            deep: Physics::new(&tree),
            tree,
            clips: ModelClips::default(),
            carry: 0.0,
            sounds: Sounds::default(),
            translations: Translations::default(),
            words: Arc::default(),
            words_in: None,
            locale: String::new(),
            paused: false,
            touch: touch::Touch::default(),
            pointing: pointing::Pointing::default(),
            wants: Wants::default(),
            timers: Timers::default(),
            controls: Controls::default(),
            typed: String::new(),
            events: Vec::new(),
            cut: false,
            seen: None,
            chord: None,
            wheel: Vec2::ZERO,
            pointer: None,
            navigation: Navigation::default(),
            animations: Animations::default(),
            area_events: Vec::new(),
            splashes: Splashes::default(),
            players: Vec::new(),
            scripts: Vec::new(),
            ranks: 0,
            ranked: false,
            breakpoints: None,
            costs: None,
            stopped: None,
            actions,
            input: InputState::new(),
            time: 0.0,
            log: Vec::new(),
            failures: Vec::new(),
            scenes: Scenes::new(load),
            orders: Orders::default(),
            globals: Vec::new(),
            shared: Script::default(),
            seed: web_time::SystemTime::now()
                .duration_since(web_time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos() as u64),
            tweens: tweens::Tweens::default(),
            saves: saves::Saves::default(),
            shaper: None,
            softs: soft::Softs::default(),
            net: orbe_net::Net::default(),
            links: Vec::new(),
            vibrations: Vec::new(),
            scene_number: 0,
            web: web::Web::default(),
        };
        let root = game.tree.root();
        for problem in game.scenes.fill(&mut game.tree, root) {
            game.fail(problem);
        }
        let (tops, problems) = globals::load(&mut game.tree, &mut game.scenes, globals);
        for problem in problems {
            game.fail(problem);
        }
        game.globals = tops;
        game.start_scene();
        game
    }

    fn fail(&mut self, message: String) {
        self.failures.push(ScriptFailure {
            node: ".".to_string(),
            error: ScriptError { message, line: 0 },
        });
    }

    /// Starts the whole tree, the autoloads first so the scene finds them ready.
    fn start_scene(&mut self) {
        self.scene_number = next_scene_number();
        let mut nodes: Vec<Handle<Node>> = self
            .globals
            .iter()
            .flat_map(|g| self.tree.subtree(*g))
            .collect();
        let first: std::collections::HashSet<Handle<Node>> = nodes.iter().copied().collect();
        let rest = self.tree.subtree(self.tree.root());
        nodes.extend(rest.into_iter().filter(|h| !first.contains(h)));
        self.attach_nodes(&nodes);
    }

    /// Whether `h` is an autoload or under one.
    fn in_a_global(&self, h: Handle<Node>) -> bool {
        let mut at = Some(h);
        while let Some(node) = at {
            if self.globals.contains(&node) {
                return true;
            }
            at = self.tree.node(node).and_then(Node::parent);
        }
        false
    }

    /// Starts the scripts, timers and sounds of the subtree at `top`.
    fn attach(&mut self, top: Handle<Node>) {
        self.attach_nodes(&self.tree.subtree(top));
    }

    fn attach_nodes(&mut self, nodes: &[Handle<Node>]) {
        for &h in nodes {
            self.timers.watch(&mut self.tree, h);
            self.sounds.watch(&mut self.tree, h);
            bones::remember(&mut self.tree, h);
            solids::lay(&mut self.tree, h);
            solids::plant(&mut self.tree, h);
            if let Some(shaper) = &self.shaper {
                solids::make(&mut self.tree, shaper, h);
            }
            listeners(&mut self.tree, h, "ready", &[], &mut self.orders.mail);
            let Some(Variant::Str(source)) = self.tree.property(h, "script") else {
                continue;
            };
            if self.scripts.len() >= MAX_SCRIPTS {
                continue;
            }
            match Script::parse(source) {
                Ok(mut script) => {
                    // The classes of the autoloads' scripts, attached first, serve every script.
                    if self.in_a_global(h) {
                        self.shared.adopt(&script);
                    }
                    script.adopt(&self.shared);
                    self.scripts.push(Scripted {
                        node: h,
                        vm: Vm::new(script),
                        ready_done: false,
                        rank: self.ranks,
                    });
                    self.ranks = self.ranks.wrapping_add(1);
                }
                Err(error) => {
                    let node = self.tree.path_of(h).unwrap_or_default();
                    self.failures.push(ScriptFailure { node, error });
                }
            }
        }
    }

    /// Keeps the web address of every `LinkButton` pressed, up to a few at a time.
    fn note_links(&mut self, signals: &[controls::Signal]) {
        for s in signals.iter().filter(|s| s.name == "_pressed") {
            if self.links.len() >= MAX_LINKS {
                return;
            }
            let link = self
                .tree
                .node(s.node)
                .filter(|n| n.kind() == "LinkButton")
                .and_then(|_| self.tree.property(s.node, "uri"));
            if let Some(Variant::Str(uri)) = link {
                if web_address(uri) {
                    self.links.push(uri.clone());
                }
            }
        }
    }

    /// Carries out what the scripts asked for that waits for the end of an update.
    fn obey(&mut self) {
        for h in std::mem::take(&mut self.orders.gone) {
            let _ = self.tree.remove(h);
        }
        for h in std::mem::take(&mut self.orders.grounds) {
            solids::lay(&mut self.tree, h);
            for over in self.tree.subtree(h) {
                solids::plant(&mut self.tree, over);
            }
        }
        let grids = std::mem::take(&mut self.orders.grids);
        if let Some(shaper) = &self.shaper {
            for h in grids {
                solids::again(&mut self.tree, shaper, h);
            }
        }
        let Some(mut tree) = self.orders.next.take() else {
            return;
        };
        tree.set_screen(self.tree.screen());
        tree.set_letters(self.tree.letters().cloned());
        tree.set_themes(Arc::clone(self.tree.themes()));
        // The autoloads go on to the new scene with all they hold.
        let mut moved = globals::Moved::new();
        let mut tops = Vec::new();
        let mut problems = Vec::new();
        for &g in &self.globals {
            let Some(name) = self.tree.node(g).map(Node::name) else {
                continue;
            };
            let (top, said) = globals::graft(&self.tree, g, &mut tree, name, &mut moved);
            tops.extend(top);
            problems.extend(said);
        }
        self.flat = Physics::new(&tree);
        self.deep = Physics::new(&tree);
        self.softs = soft::Softs::default();
        self.tree = tree;
        self.globals = tops;
        self.carry = 0.0;
        self.timers.carry(&moved);
        self.sounds.carry(&moved);
        self.controls = Controls::default();
        self.navigation = Navigation::default();
        self.animations = Animations::default();
        self.area_events = Vec::new();
        self.splashes.clear();
        self.players = Vec::new();
        self.scene_number = next_scene_number();
        self.scripts.retain_mut(|s| match moved.get(&s.node) {
            Some(new) => {
                s.node = *new;
                true
            }
            None => false,
        });
        // What the autoloads were still to hear and to start goes with them.
        let mut orders = std::mem::take(&mut self.orders);
        orders.born.retain_mut(|h| match moved.get(h) {
            Some(new) => {
                *h = *new;
                true
            }
            None => false,
        });
        orders.mail.retain_mut(|c| match moved.get(&c.node) {
            Some(new) => {
                c.node = *new;
                true
            }
            None => false,
        });
        self.orders.born = orders.born;
        self.orders.mail = orders.mail;
        for problem in problems {
            self.fail(problem);
        }
        let kept: std::collections::HashSet<Handle<Node>> = moved.values().copied().collect();
        let rest = self.tree.subtree(self.tree.root());
        let new: Vec<Handle<Node>> = rest.into_iter().filter(|h| !kept.contains(h)).collect();
        self.attach_nodes(&new);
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
        self.flat.bodies.len() + self.deep.bodies.len()
    }

    /// Bodies that could not be created, as `path: reason`.
    pub fn physics_problems(&self) -> Vec<String> {
        [
            self.flat.bodies.problems(),
            self.deep.bodies.problems(),
            self.softs.problems(),
        ]
        .concat()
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

    /// A number for the scene being played, which no other scene played by this program has.
    pub fn scene_number(&self) -> u64 {
        self.scene_number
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

    /// Whether a script asked the game to close.
    pub fn quits(&self) -> bool {
        self.wants.whole.quit
    }

    /// Whether the scripts want the window to fill the screen or not, if they said since the last
    /// call.
    pub fn take_fullscreen(&mut self) -> Option<bool> {
        self.wants.whole.asked.take()
    }

    /// Tells the game whether its window fills the screen.
    pub fn fills_screen(&mut self, full: bool) {
        self.wants.whole.full = full;
    }

    /// What the scripts want the pointer to do.
    pub fn mouse_mode(&self) -> MouseMode {
        self.wants.mouse
    }

    /// The shape of the pointer, as the web names it: `default`, `pointer`, `text`…
    pub fn cursor(&self) -> &'static str {
        self.wants.cursor.unwrap_or(self.controls.cursor())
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
        if self.events.len() < MAX_EVENTS {
            self.events
                .push(described(event, self.input.mouse_position()));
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
    /// script in tree order (the lowest `process_priority` first), then `_physics_process` and a physics step for each 1/60 s that has gone
    /// by. Non-finite or negative `dt` counts as zero.
    ///
    /// Clicks on a text are placed with the built-in letters; [`Game::update_with`] takes others.
    pub fn update(&mut self, dt: f64) {
        self.update_with(dt, &fields::built_in);
    }

    /// The same as [`Game::update`], for a front end that draws with other letters: `measure` gives
    /// the width of each letter of a text in a control's font.
    pub fn update_with(&mut self, dt: f64, measure: Measure) {
        // What the person does goes at their pace; the game, at its own.
        let real = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        let dt = real * self.wants.whole.speed;
        self.time += dt;
        let step = dt as f32;
        for h in std::mem::take(&mut self.orders.born) {
            self.attach(h);
        }
        self.line_up();
        let mail = std::mem::take(&mut self.orders.mail);
        let still = pause::stopped(&self.tree, self.paused);
        {
            let Game { tree, players, .. } = &mut *self;
            players.retain_mut(|p| {
                if tree.node(p.root).is_none() {
                    return false;
                }
                if still.contains(&p.root) {
                    return true;
                }
                p.player.advance(step);
                p.player.apply(tree, p.root);
                p.player.playing()
            });
        }
        let due = self.tweens.step(&mut self.tree, step.into(), &still);
        let mut called = self.animations.step(&mut self.tree, step, &still);
        called.extend(due.into_iter().map(|(node, name)| animation::Called {
            node,
            name,
            args: Vec::new(),
        }));
        called.extend(mail);
        let fired = self.timers.step(&mut self.tree, dt, &still);
        let typed = std::mem::take(&mut self.typed);
        let (touched_signals, actions) = self.touch.step(
            &mut self.tree,
            &touch::Pointer {
                input: &self.input,
                world: self.pointer.unwrap_or(self.input.mouse_position()),
                screen: self.input.mouse_position(),
            },
            &still,
        );
        // Before the scripts run, so they see the actions this update.
        self.input.hold_actions(actions);
        if let Some(h) = self.wants.focus.take() {
            self.controls.give_focus(&mut self.tree, h);
        }
        // A captured pointer is over nothing.
        let captured = self.wants.mouse == MouseMode::Captured;
        let place = |at: Vec2| if captured { controls::FAR } else { at };
        let mut signals = self.controls.step(
            &mut self.tree,
            &Frame {
                input: &self.input,
                pointer: place(self.pointer.unwrap_or(self.input.mouse_position())),
                screen: place(self.input.mouse_position()),
                typed: &typed,
                wheel: std::mem::replace(&mut self.wheel, Vec2::ZERO),
                dt: real,
                cut: std::mem::take(&mut self.cut),
                chord: self.chord.take(),
                seen: self.seen,
                measure,
                still: &still,
                cross: !uses_cross(&self.actions),
            },
        );
        (self.wants.focused, self.wants.under) = self.controls.told();
        signals.extend(touched_signals);
        self.note_links(&signals);
        remote::step(&mut self.tree);
        for h in self.tree.subtree(self.tree.root()) {
            if !still.contains(&h) {
                let world = match self.tree.node(h).map_or("", |n| n.kind()) {
                    kind if orbe_particles::is_2d(kind) => {
                        Mat4::from_flat(orbe_collision::world_transform(&self.tree, h))
                    }
                    kind if orbe_particles::is_3d(kind) => {
                        orbe_collision::space::world_transform(&self.tree, h)
                    }
                    _ => continue,
                };
                orbe_particles::advance(&mut self.tree, h, dt, &world);
            }
        }
        let mut moved = motion::step(&mut self.tree, dt, &self.clips, self.seen, &still);
        let ended = self.animations.take_ended();
        moved.extend(ended.into_iter().map(|h| (h, "_animation_finished")));
        let quiet = self.sounds.take_ended();
        moved.extend(quiet.into_iter().map(|h| (h, "_sound_finished")));
        let found = if self.paused {
            Vec::new()
        } else {
            self.navigation.step(&mut self.tree, step)
        };
        let area_events = std::mem::take(&mut self.area_events);
        // What happened to a node also reaches whoever is connected to it.
        let mut heard = Vec::new();
        for c in &found {
            let signal = c.name.trim_start_matches('_');
            listeners(&mut self.tree, c.node, signal, &c.args, &mut heard);
        }
        for (node, times) in &fired {
            for _ in 0..*times {
                listeners(&mut self.tree, *node, "timeout", &[], &mut heard);
            }
        }
        for e in &area_events {
            let signal = if e.entered { "entered" } else { "exited" };
            let other = [Variant::Str(e.other.clone())];
            listeners(&mut self.tree, e.area, signal, &other, &mut heard);
        }
        for s in &signals {
            let signal = s.name.trim_start_matches('_');
            listeners(&mut self.tree, s.node, signal, s.arg.as_slice(), &mut heard);
        }
        for (node, function) in moved {
            let signal = function.trim_start_matches('_');
            listeners(&mut self.tree, node, signal, &[], &mut heard);
            called.push(animation::Called {
                node,
                name: function.to_string(),
                args: Vec::new(),
            });
        }
        for (node, reply) in self.web.poll() {
            let args = vec![reply];
            listeners(&mut self.tree, node, "request_completed", &args, &mut heard);
            called.push(animation::Called {
                node,
                name: "_request_completed".to_string(),
                args,
            });
        }
        called.extend(found);
        called.extend(heard);
        let pointer = pointing::Pointer {
            flat: self.pointer.unwrap_or(self.input.mouse_position()),
            deep: eye::through(&self.tree, self.input.mouse_position()),
            taken: captured || self.wants.under.is_some(),
        };
        called.extend(self.pointing.step(
            &mut self.tree,
            &self.deep,
            &pointer,
            &self.events,
            &still,
        ));
        let online: Vec<_> = self
            .net
            .poll()
            .into_iter()
            .filter(|e| {
                !network::taken(
                    &mut self.tree,
                    e,
                    &mut self.scenes,
                    &mut self.orders,
                    &mut called,
                )
            })
            .map(network::called)
            .collect();
        let events = std::mem::take(&mut self.events);
        self.each_script(dt, |node, first, vm, host| {
            if first {
                vm.run(host)?;
                if vm.has_function("_ready") {
                    vm.call("_ready", &[], host)?;
                }
            }
            for c in called.iter().filter(|c| c.node == node) {
                if vm.has_function(&c.name) {
                    vm.call(&c.name, &c.args, host)?;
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
            for (name, args) in &online {
                if vm.has_function(name) {
                    vm.call(name, args, host)?;
                }
            }
            if vm.has_function("_input") && !still.contains(&node) {
                for event in &events {
                    vm.call("_input", std::slice::from_ref(event), host)?;
                }
            }
            if vm.has_function("_process") && !still.contains(&node) {
                vm.call("_process", &[Variant::Float(dt)], host)?;
            }
            Ok(())
        });
        let mut touched = Vec::new();
        let steps = self.due(dt);
        // When each step happens: the last one is as late as what is left over.
        let end = self.time - self.carry;
        for left in (0..steps).rev() {
            self.each_script(STEP, |node, _, vm, host| {
                if vm.has_function("_physics_process") && !still.contains(&node) {
                    vm.call("_physics_process", &[Variant::Float(STEP)], host)?;
                }
                Ok(())
            });
            // The physics world stands still while the game is paused.
            if !self.paused {
                touched.extend(self.flat.step(&mut self.tree));
                vehicles::drive(&mut self.deep.bodies, &mut self.tree);
                let now = end - f64::from(left) * STEP;
                let dips = water::lift(&mut self.deep.bodies, &mut self.tree, now);
                touched.extend(self.splashes.look(&mut self.tree, &dips, now));
                touched.extend(self.deep.step(&mut self.tree));
                let (deep, shaper) = (&mut self.deep.bodies, self.shaper.as_ref());
                self.softs.step(deep, &mut self.tree, shaper);
            }
        }
        let walls = Solids {
            flat: &self.flat,
            deep: &self.deep,
        };
        self.sounds
            .step(&mut self.tree, self.seen, &still, &walls, real);
        self.area_events = self.flat.settle(&mut self.tree);
        self.area_events.extend(self.deep.settle(&mut self.tree));
        touched.truncate(MAX_AREA_EVENTS);
        self.area_events.append(&mut touched);
        // "Just pressed" lasts one update: clear it once scripts have seen it.
        self.input.begin_frame();
        network::share(&mut self.net, &mut self.tree, real);
        self.obey();
        self.speak();
    }

    /// How many physics steps the next `dt` seconds take.
    fn due(&mut self, dt: f64) -> u32 {
        self.carry += dt;
        let steps = (self.carry / STEP + 1e-6).floor();
        let most = MAX_STEPS * self.wants.whole.speed.ceil().max(1.0) as u32;
        if steps >= f64::from(most) {
            self.carry = 0.0;
            return most;
        }
        self.carry = (self.carry - steps * STEP).max(0.0);
        steps as u32
    }

    /// Puts the scripts in the order they go in: the lowest `process_priority` first, and those
    /// with the same one as they began.
    fn line_up(&mut self) {
        let tree = &self.tree;
        let priority = |h| match tree.property(h, "process_priority") {
            Some(Variant::Int(i)) => *i,
            _ => 0,
        };
        let moved = self.scripts.iter().any(|s| priority(s.node) != 0);
        // Once more after the last goes back to its place.
        if moved || self.ranked {
            self.scripts
                .sort_by_cached_key(|s| (priority(s.node), s.rank));
        }
        self.ranked = moved;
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
            if let Some(all) = &self.breakpoints {
                let path = (!all.is_empty()).then(|| self.tree.path_of(s.node));
                let lines = path.flatten().and_then(|p| all.get(&p));
                s.vm.watch(lines.unwrap_or(&BTreeMap::new()), true);
            }
            let mut host = NodeHost {
                tree: &mut self.tree,
                actions: &self.actions,
                input: &self.input,
                log: &mut self.log,
                flat: &mut self.flat,
                deep: &mut self.deep,
                softs: &mut self.softs,
                node: s.node,
                scenes: &mut self.scenes,
                orders: &mut self.orders,
                seed: &mut self.seed,
                tweens: &mut self.tweens,
                saves: &mut self.saves,
                sounds: &mut self.sounds,
                vibrations: &mut self.vibrations,
                net: &mut self.net,
                web: &mut self.web,
                translations: &self.translations,
                locale: &mut self.locale,
                paused: &mut self.paused,
                wants: &mut self.wants,
                time: self.time,
                delta,
            };
            let first = !std::mem::replace(&mut s.ready_done, true);
            let began = self.costs.as_ref().map(|_| std::time::Instant::now());
            let outcome = call(s.node, first, &mut s.vm, &mut host);
            if let (Some(costs), Some(began)) = (&mut self.costs, began) {
                *costs.entry(s.node).or_default() += began.elapsed().as_secs_f64();
            }
            if let Some(stop) = s.vm.take_stop() {
                let path = self.tree.path_of(s.node).unwrap_or_default();
                self.stopped.get_or_insert((path, stop));
            }
            match outcome {
                Ok(()) => i += 1,
                Err(error) => {
                    let node = self.tree.path_of(s.node).unwrap_or_default();
                    self.failures.push(ScriptFailure { node, error });
                    self.scripts.remove(i);
                }
            }
        }
    }

    /// Starts or stops measuring the time each script takes.
    pub fn set_profiling(&mut self, on: bool) {
        if on != self.costs.is_some() {
            self.costs = on.then(HashMap::new);
        }
    }

    /// The seconds each script took since the last call, by its node's path; empty unless
    /// [`Game::set_profiling`] is on.
    pub fn take_profile(&mut self) -> Vec<(String, f64)> {
        let Some(costs) = &mut self.costs else {
            return Vec::new();
        };
        std::mem::take(costs)
            .into_iter()
            .filter_map(|(h, took)| Some((self.tree.path_of(h)?, took)))
            .collect()
    }

    /// The lines of scripts to report when they are reached (see [`Game::take_stop`]). From then on
    /// a script that fails is reported the same way.
    pub fn set_breakpoints(&mut self, breakpoints: Breakpoints) {
        self.breakpoints = Some(breakpoints);
    }

    /// The first breakpoint or failure reached since the last call, with the path of its node. The update
    /// it was reached in is carried out to the end.
    pub fn take_stop(&mut self) -> Option<(String, Stop)> {
        self.stopped.take()
    }

    /// The buses that changed since the last call, to be set before the sounds are played.
    pub fn take_buses(&mut self) -> Vec<Bus> {
        self.sounds.buses.take()
    }

    /// Sets buses as the project has them; the host hears of them with the next
    /// [`Game::take_buses`].
    pub fn set_buses(&mut self, buses: &[Bus]) {
        for bus in buses {
            self.sounds.buses.set(bus);
        }
    }

    /// Says how loud the left and the right of each bus are, for scripts that ask.
    pub fn hear_buses(&mut self, levels: Vec<(String, [f32; 2])>) {
        self.sounds.buses.hear(levels);
    }

    /// The sounds asked for since the last call, oldest first.
    pub fn take_sounds(&mut self) -> Vec<SoundRequest> {
        self.sounds.take()
    }

    /// What happened to the sounds that play since the last call: how they are heard now, and
    /// which are to stop. To be applied after [`Game::take_sounds`].
    pub fn take_sound_changes(&mut self) -> Vec<SoundChange> {
        self.sounds.take_changes()
    }

    /// Tells the game that a sound it asked for is over, or could not be played.
    pub fn sound_ended(&mut self, voice: u64) {
        self.sounds.over(voice);
    }

    /// The audio players that stand still now (a paused game, a `process_mode`), by their path,
    /// for a front end to hold what they are playing.
    pub fn held_sounds(&self) -> Vec<String> {
        let still = pause::stopped(&self.tree, self.paused);
        self.sounds
            .players()
            .iter()
            .copied()
            .filter(|h| still.contains(h) || sound::flag(&self.tree, *h, "stream_paused"))
            .filter_map(|h| self.tree.path_of(h))
            .collect()
    }

    /// The web addresses of `LinkButton`s pressed since the last call, for a front end to open in
    /// the person's browser. Only `http` and `https` ones are given.
    pub fn take_links(&mut self) -> Vec<String> {
        std::mem::take(&mut self.links)
    }

    /// What scripts asked of the gamepads' motors since the last call, oldest first.
    pub fn take_vibrations(&mut self) -> Vec<Vibration> {
        std::mem::take(&mut self.vibrations)
    }

    /// The mouse position, for a front end to display.
    pub fn mouse_position(&self) -> Vec2 {
        self.input.mouse_position()
    }
}

#[cfg(test)]
mod blending_tests;
#[cfg(test)]
mod carrying_tests;
#[cfg(test)]
mod globals_tests;
#[cfg(test)]
mod navigation_tests;
#[cfg(test)]
mod physics3d_tests;
#[cfg(test)]
mod physics_tests;
#[cfg(test)]
mod pointing_tests;
#[cfg(test)]
mod reach_tests;
#[cfg(test)]
mod soft_tests;
#[cfg(test)]
mod spawning_tests;
#[cfg(test)]
mod states_tests;
#[cfg(test)]
mod tests;
