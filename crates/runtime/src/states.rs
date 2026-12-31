// SPDX-License-Identifier: MIT
//! The states a model goes through by itself, such as standing, walking, running and jumping.
//!
//! `model_states` of a `MeshInstance3D` is `{ start, states, changes }`. `states` holds by name
//! what each plays: `{ clip, loop, speed, mix, mix_by, mix_from, mix_to, at }`, where `mix` is a
//! second animation that comes in as the value `mix_by` goes from `mix_from` to `mix_to`, and `at`
//! is where the editor draws it. Instead of `mix` it may have `space`, animations laid out over
//! two values, such as the speed ahead and to the side:
//! `{ across, up, home, points: [{ clip, at }] }`. `across` and `up` name the values, `home` is
//! where the state's own `clip` is, and what shows is a mix of the ones around the place the values
//! give. A change is `{ from, to, when, at_end, fade, in_step }`:
//!
//! | Of a change | Meaning |
//! |---|---|
//! | `from` | The state it leaves, any of them when empty |
//! | `when` | What has to be true, all of it: a list of `{ value, is, than }` |
//! | `at_end` | Whether it waits for the animation to come to its end, `false` by default |
//! | `fade` | Seconds in which one takes over from the other, `0.2` by default |
//! | `in_step` | Whether the next goes on from the same part of its animation, as from a walk to a run |
//!
//! `is` is `">"` or `"<"` with the number `than`, `"on"`, `"off"`, or `"once"`: on, and turned off
//! again as the change happens. A change that asks for nothing never happens by itself.
//!
//! A value is a property of the model that a script writes, or else of the body that holds it. Five
//! are always there for a model in a `CharacterBody3D`: `ground_speed`, `forward_speed` and
//! `side_speed` (how much of it is the way the model faces, which is its +Z, and to its right),
//! `rise_speed` (below zero as it falls) and `on_floor`. So a character walks, runs and jumps with no script for it.
//!
//! The first change that can happen does, and it ends before another begins. The state is in
//! `model_state`; a script that writes it goes there at once. Every change calls `_state_changed()`.

use crate::motion::{flag, length_of, number, word, ClipLengths, MAX_MIXES};
use orbe_anim::shares;
use orbe_core::{Handle, Variant};
use orbe_math::{Vec2, Vec3};
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;

/// The property a model keeps its states in.
pub const STATES: &str = "model_states";
/// The property that says which one it is in.
pub const STATE: &str = "model_state";
/// The values a model in a character has without a script: its speed over the ground, ahead and to
/// its right, how fast it goes up, and whether it stands on something.
pub const GIVEN: [&str; 5] = [
    "ground_speed",
    "forward_speed",
    "side_speed",
    "rise_speed",
    "on_floor",
];
const SHOWN: &str = "model_state_shown";
/// Most states, changes and conditions of a change that are read.
pub const MAX_STATES: usize = 256;
const MAX_CHANGES: usize = 1024;
const MAX_TESTS: usize = 16;
/// Most seconds a change may take.
const MAX_FADE: f64 = 60.0;
/// Seconds a change takes when it does not say.
const FADE: f64 = 0.2;
/// How quickly a mix goes after its value, so a sudden stop is not a jerk.
const MIX_RATE: f64 = 10.0;

/// Animations laid out over two values, mixed by where those are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MixSpace {
    /// The value that goes from left to right.
    pub across: String,
    /// The value that goes from below to above.
    pub up: String,
    /// Where the state's own animation is.
    pub home: Vec2,
    /// The others, and where each is.
    pub points: Vec<(String, Vec2)>,
}

impl MixSpace {
    /// How much of the state's own animation shows with the values at `at`, and of each other.
    pub fn shares(&self, at: Vec2) -> Vec<f32> {
        let mut places = vec![self.home];
        places.extend(self.points.iter().map(|(_, at)| *at));
        // One value may be a speed and the other an angle, so each counts by how far it goes.
        let wide = |of: fn(&Vec2) -> f32| {
            let (low, high) = places
                .iter()
                .map(of)
                .fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)));
            if high > low {
                high - low
            } else {
                1.0
            }
        };
        let size = Vec2::new(wide(|p| p.x), wide(|p| p.y));
        let small = |p: Vec2| Vec2::new(p.x / size.x, p.y / size.y);
        let places: Vec<Vec2> = places.into_iter().map(small).collect();
        shares(&places, small(at))
    }
}

/// What a model plays in one of its states.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// The animation.
    pub clip: String,
    /// Whether it starts again.
    pub repeats: bool,
    /// How fast it goes.
    pub speed: f64,
    /// An animation that is mixed in, none when empty.
    pub mix: String,
    /// The value that says how much of it.
    pub mix_by: String,
    /// The value at which it is not there.
    pub mix_from: f64,
    /// The value at which it is all that shows.
    pub mix_to: f64,
    /// Animations over two values, instead of the one mixed in.
    pub space: Option<MixSpace>,
    /// Where the editor draws it.
    pub at: Vec2,
}

impl Default for State {
    fn default() -> State {
        State {
            clip: String::new(),
            repeats: true,
            speed: 1.0,
            mix: String::new(),
            mix_by: String::new(),
            mix_from: 0.0,
            mix_to: 1.0,
            space: None,
            at: Vec2::ZERO,
        }
    }
}

/// What a value is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Whether it is over a number.
    Over,
    /// Whether it is under a number.
    Under,
    /// Whether it is on.
    On,
    /// Whether it is off.
    Off,
    /// Whether it is on, turning it off.
    Once,
}

impl Ask {
    /// All of them.
    pub const ALL: [Ask; 5] = [Ask::Over, Ask::Under, Ask::On, Ask::Off, Ask::Once];

    /// How it is written.
    pub fn word(self) -> &'static str {
        match self {
            Ask::Over => ">",
            Ask::Under => "<",
            Ask::On => "on",
            Ask::Off => "off",
            Ask::Once => "once",
        }
    }

    /// The one written `word`.
    pub fn of(word: &str) -> Option<Ask> {
        Ask::ALL.into_iter().find(|a| a.word() == word)
    }

    /// Whether it compares with a number.
    pub fn compares(self) -> bool {
        matches!(self, Ask::Over | Ask::Under)
    }
}

/// One thing that has to be true for a change.
#[derive(Clone, Debug, PartialEq)]
pub struct Test {
    /// The name of the value.
    pub value: String,
    /// What it is asked.
    pub is: Ask,
    /// The number it is compared with.
    pub than: f64,
}

/// A way from one state to another.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// The state it leaves, any when empty.
    pub from: String,
    /// The state it goes to.
    pub to: String,
    /// What has to be true, all of it.
    pub when: Vec<Test>,
    /// Whether it waits for the end of the animation.
    pub at_end: bool,
    /// Seconds one takes to take over from the other.
    pub fade: f64,
    /// Whether the next goes on from the same part of its animation.
    pub in_step: bool,
}

impl Change {
    /// A change between two states that asks for nothing yet.
    pub fn new(from: &str, to: &str) -> Change {
        Change {
            from: from.to_string(),
            to: to.to_string(),
            when: Vec::new(),
            at_end: false,
            fade: FADE,
            in_step: false,
        }
    }
}

/// The states of a model and the ways between them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct States {
    /// The one it starts in, the first when there is none of that name.
    pub start: String,
    /// What each plays, by name.
    pub states: BTreeMap<String, State>,
    /// The ways between them, the first that can happen wins.
    pub changes: Vec<Change>,
}

type Dict = BTreeMap<String, Variant>;

fn num(d: &Dict, key: &str, default: f64) -> f64 {
    let v = match d.get(key) {
        Some(Variant::Float(v)) => *v,
        Some(Variant::Int(v)) => *v as f64,
        _ => default,
    };
    if v.is_finite() {
        v.clamp(-1.0e9, 1.0e9)
    } else {
        default
    }
}

fn text(d: &Dict, key: &str) -> String {
    match d.get(key) {
        Some(Variant::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

fn yes(d: &Dict, key: &str, default: bool) -> bool {
    match d.get(key) {
        Some(Variant::Bool(b)) => *b,
        _ => default,
    }
}

fn place(d: &Dict, key: &str) -> Vec2 {
    match d.get(key) {
        Some(Variant::Vec2(at)) if at.x.is_finite() && at.y.is_finite() => *at,
        _ => Vec2::ZERO,
    }
}

fn read_space(v: &Variant) -> Option<MixSpace> {
    let Variant::Dict(d) = v else {
        return None;
    };
    let points = match d.get("points") {
        Some(Variant::Array(all)) => all.as_slice(),
        _ => &[],
    };
    let points = points.iter().take(MAX_MIXES).filter_map(|p| match p {
        Variant::Dict(p) => Some((text(p, "clip"), place(p, "at"))),
        _ => None,
    });
    Some(MixSpace {
        across: text(d, "across"),
        up: text(d, "up"),
        home: place(d, "home"),
        points: points.collect(),
    })
}

fn read_state(v: &Variant) -> State {
    let Variant::Dict(d) = v else {
        return State::default();
    };
    State {
        clip: text(d, "clip"),
        repeats: yes(d, "loop", true),
        speed: num(d, "speed", 1.0),
        mix: text(d, "mix"),
        mix_by: text(d, "mix_by"),
        mix_from: num(d, "mix_from", 0.0),
        mix_to: num(d, "mix_to", 1.0),
        space: d.get("space").and_then(read_space),
        at: place(d, "at"),
    }
}

fn read_change(v: &Variant) -> Option<Change> {
    let Variant::Dict(d) = v else {
        return None;
    };
    // A condition that cannot be read leaves out the change, which would else happen too easily.
    let when = match d.get("when") {
        Some(Variant::Array(tests)) => tests
            .iter()
            .take(MAX_TESTS)
            .map(|t| match t {
                Variant::Dict(t) => Some(Test {
                    value: text(t, "value"),
                    is: Ask::of(&text(t, "is"))?,
                    than: num(t, "than", 0.0),
                }),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?,
        _ => Vec::new(),
    };
    Some(Change {
        from: text(d, "from"),
        to: text(d, "to"),
        when,
        at_end: yes(d, "at_end", false),
        fade: num(d, "fade", FADE).clamp(0.0, MAX_FADE),
        in_step: yes(d, "in_step", false),
    })
}

fn dict(entries: Vec<(&str, Variant)>) -> Variant {
    let entries = entries.into_iter().map(|(k, v)| (k.to_string(), v));
    Variant::Dict(entries.collect())
}

impl States {
    /// The states kept as `v`, none when it has none.
    pub fn read(v: &Variant) -> Option<States> {
        let Variant::Dict(d) = v else {
            return None;
        };
        let Some(Variant::Dict(states)) = d.get("states") else {
            return None;
        };
        let states: BTreeMap<String, State> = states
            .iter()
            .take(MAX_STATES)
            .map(|(name, s)| (name.clone(), read_state(s)))
            .collect();
        let changes = match d.get("changes") {
            Some(Variant::Array(all)) => all
                .iter()
                .take(MAX_CHANGES)
                .filter_map(read_change)
                .collect(),
            _ => Vec::new(),
        };
        (!states.is_empty()).then(|| States {
            start: text(d, "start"),
            states,
            changes,
        })
    }

    /// The states of the model `h`, none when it has none.
    pub fn of(tree: &SceneTree, h: Handle<Node>) -> Option<States> {
        States::read(tree.property(h, STATES)?)
    }

    /// The same as `model_states` keeps it.
    pub fn write(&self) -> Variant {
        let word = |s: &str| Variant::Str(s.to_string());
        let state = |s: &State| {
            let mut out = vec![
                ("clip", word(&s.clip)),
                ("loop", Variant::Bool(s.repeats)),
                ("speed", Variant::Float(s.speed)),
                ("at", Variant::Vec2(s.at)),
            ];
            if !s.mix.is_empty() {
                out.push(("mix", word(&s.mix)));
                out.push(("mix_by", word(&s.mix_by)));
                out.push(("mix_from", Variant::Float(s.mix_from)));
                out.push(("mix_to", Variant::Float(s.mix_to)));
            }
            if let Some(space) = &s.space {
                let points = space
                    .points
                    .iter()
                    .map(|(clip, at)| dict(vec![("clip", word(clip)), ("at", Variant::Vec2(*at))]));
                out.push((
                    "space",
                    dict(vec![
                        ("across", word(&space.across)),
                        ("up", word(&space.up)),
                        ("home", Variant::Vec2(space.home)),
                        ("points", Variant::Array(points.collect())),
                    ]),
                ));
            }
            dict(out)
        };
        let test = |t: &Test| {
            let mut out = vec![("value", word(&t.value)), ("is", word(t.is.word()))];
            if t.is.compares() {
                out.push(("than", Variant::Float(t.than)));
            }
            dict(out)
        };
        let change = |c: &Change| {
            dict(vec![
                ("from", word(&c.from)),
                ("to", word(&c.to)),
                ("when", Variant::Array(c.when.iter().map(test).collect())),
                ("at_end", Variant::Bool(c.at_end)),
                ("fade", Variant::Float(c.fade)),
                ("in_step", Variant::Bool(c.in_step)),
            ])
        };
        let states = self.states.iter().map(|(name, s)| (name.clone(), state(s)));
        dict(vec![
            ("start", word(&self.start)),
            ("states", Variant::Dict(states.collect())),
            (
                "changes",
                Variant::Array(self.changes.iter().map(change).collect()),
            ),
        ])
    }

    /// The name of the state it starts in.
    pub fn first(&self) -> Option<&str> {
        self.states
            .get_key_value(&self.start)
            .or_else(|| self.states.first_key_value())
            .map(|(name, _)| name.as_str())
    }

    /// Gives a state another name, everywhere. Says whether it could.
    pub fn rename(&mut self, old: &str, new: &str) -> bool {
        if new.is_empty() || self.states.contains_key(new) {
            return false;
        }
        let Some(state) = self.states.remove(old) else {
            return false;
        };
        self.states.insert(new.to_string(), state);
        let ends = self
            .changes
            .iter_mut()
            .flat_map(|c| [&mut c.from, &mut c.to]);
        for name in ends.chain([&mut self.start]).filter(|n| *n == old) {
            *name = new.to_string();
        }
        true
    }

    /// Takes a state away, with the ways to it and from it.
    pub fn remove(&mut self, name: &str) {
        self.states.remove(name);
        self.changes.retain(|c| c.from != name && c.to != name);
        if self.start == name {
            self.start = self.first().unwrap_or_default().to_string();
        }
    }
}

/// The body that holds `h`, however far up.
fn body_of(tree: &SceneTree, h: Handle<Node>) -> Option<Handle<Node>> {
    let mut at = tree.node(h)?.parent();
    while let Some(p) = at {
        let node = tree.node(p)?;
        if node.kind() == "CharacterBody3D" {
            return Some(p);
        }
        at = node.parent();
    }
    None
}

/// What the value `name` of a model is now; on is 1 and off is 0.
pub fn state_value(tree: &SceneTree, h: Handle<Node>, name: &str) -> f64 {
    let as_number = |v: &Variant| match v {
        Variant::Bool(b) => Some(f64::from(u8::from(*b))),
        Variant::Int(i) => Some(*i as f64),
        Variant::Float(f) if f.is_finite() => Some(*f),
        _ => None,
    };
    if let Some(v) = tree.property(h, name).and_then(as_number) {
        return v;
    }
    let Some(body) = body_of(tree, h) else {
        return 0.0;
    };
    let pace = || match tree.property(body, "velocity") {
        Some(Variant::Vec3(v)) if v.is_finite() => *v,
        _ => Vec3::ZERO,
    };
    // How much of its speed goes along `way` of the model, over the ground.
    let along = |way: Vec3| {
        let ahead = orbe_collision::space::world_transform(tree, h).transform_vector(way);
        let flat = Vec3::new(ahead.x, 0.0, ahead.z);
        let long = flat.length();
        if long > 1.0e-6 {
            f64::from(pace().dot(flat) / long)
        } else {
            0.0
        }
    };
    match name {
        "forward_speed" => along(Vec3::Z),
        "side_speed" => along(-Vec3::X),
        "ground_speed" => f64::from(pace().x.hypot(pace().z)),
        "rise_speed" => f64::from(pace().y),
        // One that has not moved yet is taken to stand, or every character would start by falling.
        "on_floor" => tree.property(body, name).and_then(as_number).unwrap_or(1.0),
        _ => tree.property(body, name).and_then(as_number).unwrap_or(0.0),
    }
}

fn holds(tree: &SceneTree, h: Handle<Node>, test: &Test) -> bool {
    let v = state_value(tree, h, &test.value);
    match test.is {
        Ask::Over => v > test.than,
        Ask::Under => v < test.than,
        Ask::On | Ask::Once => v != 0.0,
        Ask::Off => v == 0.0,
    }
}

/// How much of the mixed animation the value of a state asks for.
fn wanted_mix(tree: &SceneTree, h: Handle<Node>, state: &State) -> f64 {
    if state.mix.is_empty() {
        return 0.0;
    }
    let v = state_value(tree, h, &state.mix_by);
    let wide = state.mix_to - state.mix_from;
    if wide == 0.0 {
        return if v >= state.mix_to { 1.0 } else { 0.0 };
    }
    ((v - state.mix_from) / wide).clamp(0.0, 1.0)
}

/// How much of each animation of the space of a state its values ask for, its own first.
fn wanted_shares(tree: &SceneTree, h: Handle<Node>, space: &MixSpace) -> Vec<f64> {
    let at = |name: &str| state_value(tree, h, name) as f32;
    let shares = space.shares(Vec2::new(at(&space.across), at(&space.up)));
    shares.into_iter().map(f64::from).collect()
}

/// The list `model_mixes` keeps for the animations of a space, which leaves out its own.
fn mixes_of(space: &MixSpace, shares: &[f64]) -> Variant {
    let others = space.points.iter().zip(shares.iter().skip(1));
    let pair = |((clip, _), share): (&(String, Vec2), &f64)| {
        Variant::Array(vec![Variant::Str(clip.clone()), Variant::Float(*share)])
    };
    Variant::Array(others.map(pair).collect())
}

/// Moves how much of each animation of a space shows toward what its values ask for.
fn ease_shares(tree: &mut SceneTree, h: Handle<Node>, space: &MixSpace, part: f64) {
    let mut shares = wanted_shares(tree, h, space);
    if let Some(Variant::Array(now)) = tree.property(h, "model_mixes") {
        for (n, share) in shares.iter_mut().skip(1).enumerate() {
            let there = space.points.get(n).map(|(clip, _)| clip);
            if let Some(Variant::Array(pair)) = now.get(n) {
                if let [Variant::Str(clip), Variant::Float(was)] = pair.as_slice() {
                    if Some(clip) == there {
                        *share = was + (*share - was) * part;
                    }
                }
            }
        }
    }
    let _ = tree.set_property(h, "model_mixes", mixes_of(space, &shares));
}

/// Whether the animation of a model comes to its last `fade` seconds in the next `dt`.
fn ends(tree: &SceneTree, h: Handle<Node>, clips: &ClipLengths, fade: f64, dt: f64) -> bool {
    if !flag(tree, h, "model_playing", true) {
        return true;
    }
    let name = word(tree, h, "model_animation");
    let Some(length) = length_of(tree, h, &name, clips).map(f64::from) else {
        return false;
    };
    let speed = number(tree, h, "model_speed", 1.0);
    let time = number(tree, h, "model_time", 0.0);
    // A change longer than the animation would else happen as soon as it begins.
    let early = (fade * speed.abs()).min(length * 0.5);
    if length <= 0.0 {
        return true;
    }
    if !flag(tree, h, "model_loop", true) {
        return if speed < 0.0 {
            time + dt * speed <= early
        } else {
            time + dt * speed >= length - early
        };
    }
    let early = if speed < 0.0 { -early } else { early };
    let round = |t: f64| ((t + early) / length).floor();
    round(time) != round(time + dt * speed)
}

/// Puts a model in the state `name`, over `fade` seconds.
fn enter(
    tree: &mut SceneTree,
    h: Handle<Node>,
    clips: &ClipLengths,
    (name, state): (&str, &State),
    (fade, in_step): (f64, bool),
) {
    let old = word(tree, h, "model_animation");
    let time = number(tree, h, "model_time", 0.0);
    let part = |clip: &str| {
        length_of(tree, h, clip, clips)
            .map(f64::from)
            .filter(|l| *l > 0.0)
    };
    let starts = match (part(&old), part(&state.clip)) {
        (Some(one), Some(next)) if in_step => {
            let at = (time / one).rem_euclid(1.0) * next;
            // The same number would read as a time nobody has set.
            if at == time {
                at + 1.0e-6
            } else {
                at
            }
        }
        _ => 0.0,
    };
    let amount = wanted_mix(tree, h, state);
    let mixes = state.space.as_ref().map_or_else(
        || Variant::Array(Vec::new()),
        |space| mixes_of(space, &wanted_shares(tree, h, space)),
    );
    // The list is only there where a state uses one.
    if state.space.is_some() || tree.property(h, "model_mixes").is_some() {
        let _ = tree.set_property(h, "model_mixes", mixes);
    }
    // One that goes on to another animation begins it by itself.
    if in_step || old == state.clip {
        let _ = tree.set_property(h, "model_time", Variant::Float(starts));
    }
    for (key, value) in [
        (STATE, Variant::Str(name.to_string())),
        (SHOWN, Variant::Str(name.to_string())),
        ("model_animation", Variant::Str(state.clip.clone())),
        ("model_loop", Variant::Bool(state.repeats)),
        ("model_speed", Variant::Float(state.speed)),
        ("model_mix", Variant::Str(state.mix.clone())),
        ("model_mix_amount", Variant::Float(amount)),
        ("model_blend", Variant::Float(fade)),
        ("model_playing", Variant::Bool(true)),
    ] {
        let _ = tree.set_property(h, key, value);
    }
}

/// Moves the model `h` through its states, before its animations go on by `dt` seconds. Says
/// whether it went to another.
pub(crate) fn step(tree: &mut SceneTree, h: Handle<Node>, dt: f64, clips: &ClipLengths) -> bool {
    let Some(all) = States::of(tree, h) else {
        return false;
    };
    let shown = word(tree, h, SHOWN);
    let asked = word(tree, h, STATE);
    let Some((shown, state)) = all.states.get_key_value(&shown) else {
        // The first time, or the state it was in is gone.
        let first = all
            .states
            .get_key_value(&asked)
            .or_else(|| all.states.get_key_value(all.first()?));
        if let Some((name, state)) = first {
            // The animation begins where the scene says it does.
            let time = tree.property(h, "model_time").cloned();
            enter(tree, h, clips, (name, state), (0.0, false));
            if let Some(time) = time {
                let _ = tree.set_property(h, "model_time", time);
            }
        }
        return false;
    };
    if let Some(next) = all.states.get(&asked).filter(|_| asked != *shown) {
        let way = |from: &str| all.changes.iter().find(|c| c.from == from && c.to == asked);
        let how = way(shown)
            .or_else(|| way(""))
            .map_or((FADE, false), |c| (c.fade, c.in_step));
        enter(tree, h, clips, (&asked, next), how);
        return true;
    }
    if asked != *shown {
        // There is no such state.
        let _ = tree.set_property(h, STATE, Variant::Str(shown.clone()));
    }
    if number(tree, h, "model_fade", 1.0) >= 1.0 {
        let change = all.changes.iter().find(|c| {
            (c.from == *shown || (c.from.is_empty() && c.to != *shown))
                && all.states.contains_key(&c.to)
                && (c.at_end || !c.when.is_empty())
                && c.when.iter().all(|t| holds(tree, h, t))
                && (!c.at_end || ends(tree, h, clips, c.fade, dt))
        });
        if let Some((change, next)) = change.and_then(|c| Some((c, all.states.get(&c.to)?))) {
            for test in change.when.iter().filter(|t| t.is == Ask::Once) {
                let owner = match tree.property(h, &test.value) {
                    Some(_) => Some(h),
                    None => body_of(tree, h),
                };
                if let Some(owner) = owner {
                    let _ = tree.set_property(owner, &test.value, Variant::Bool(false));
                }
            }
            let how = (change.fade, change.in_step);
            enter(tree, h, clips, (&change.to, next), how);
            return true;
        }
    }
    let part = 1.0 - (-dt * MIX_RATE).exp();
    if let Some(space) = &state.space {
        ease_shares(tree, h, space, part);
    } else if !state.mix.is_empty() {
        let now = number(tree, h, "model_mix_amount", 0.0);
        let to = wanted_mix(tree, h, state);
        let amount = now + (to - now) * part;
        let _ = tree.set_property(h, "model_mix_amount", Variant::Float(amount));
    }
    false
}
