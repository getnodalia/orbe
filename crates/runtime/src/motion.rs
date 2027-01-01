// SPDX-License-Identifier: MIT
//! What moves by itself as the game runs: `AnimatedSprite2D` going through the frames of its sheet,
//! `PathFollow2D` travelling along the `Path2D` that holds it, and a `Camera2D` with smoothing
//! catching up with where it is (its `position_smoothing_speed`, written to `screen_center`).
//!
//! | `AnimatedSprite2D` | Meaning |
//! |---|---|
//! | `first_frame`, `last_frame` | The frames of the sheet (`hframes` by `vframes`) it goes through; `last_frame` below zero is the last of the sheet |
//! | `fps` | Frames per second, `10` by default |
//! | `loop` | Whether it starts again after the last, `true` by default |
//! | `playing` | Whether it moves, `true` by default; `false` after the last frame of one that does not loop |
//! | `frame` | The frame shown |
//! | `frame_time` | Seconds the frame has shown, written by the runtime |
//! | `animations` | Named runs: a dictionary of `{first, last, fps, loop}` by name |
//! | `animation` | The named run that plays; its values replace the four above, and changing it starts it from its first frame |
//!
//! | `MeshInstance3D` with a model file | Meaning |
//! |---|---|
//! | `model_animation` | The model's animation that plays, none when empty |
//! | `model_speed` | How fast, `1` by default; negative plays backwards |
//! | `model_loop` | Whether it starts again, `true` by default |
//! | `model_playing` | Whether it moves, `true` by default |
//! | `model_blend` | Seconds over which a newly named animation takes over from the last one, none by default |
//! | `model_time` | Seconds into the animation, written by the runtime |
//! | `model_clips` | Other model files whose animations it does too, a list of paths: they are fitted to its own bones, matched by what each is in a body or by name. The one of a file with a single animation is called as the file |
//! | `model_mixes` | Several animations mixed in instead of one, a list of `[name, share]`; the model's own has what they leave of `1` |
//! | `model_mix`, `model_mix_amount` | A second animation and how much of it shows (`0` to `1`), such as a run mixed into a walk by the speed; both keep in step, at a pace between theirs |
//! | `model_over` | An animation on top of the others, such as a wave while it walks; emptied when one that does not repeat ends |
//! | `model_over_from` | The bone it moves with all that hangs from it, the whole model when empty |
//! | `model_over_amount` | How much of it shows, `1` by default |
//! | `model_over_adds` | What it does with the ones under it: nothing or empty takes their place, `start` adds how far it goes from its own first moment (a breath, a recoil) and `rest` how far it is from the model at rest (a lean, a pose that is held) |
//! | `model_over_fade` | Seconds in which it comes in and goes out, `0.15` by default |
//! | `model_over_loop` | Whether it starts again, `false` by default |
//! | `model_over_time` | Seconds into it, written by the runtime |
//! | `model_root` | The bone that carries the model: the way it goes over the ground moves the node instead, so a walk covers as much ground as its steps do. In a `CharacterBody3D` the node stays and its script goes along with `set(".", "velocity", get("Model", "model_velocity"))` |
//! | `model_root_turns` | Whether how that bone turns, turns the node too, `false` by default |
//! | `model_states`, `model_state` | The states it goes through by itself, which then choose the animation, and the one it is in; see the `states` module |
//! | `model_velocity`, `model_turn` | How fast the animation goes, in units per second along the axes of the scene, and how fast it turns, in radians per second around y; written by the runtime |
//!
//! | `PathFollow2D` | Meaning |
//! |---|---|
//! | `progress` | How far along the path it is, in pixels |
//! | `speed` | Pixels per second it goes on by itself, `0` by default |
//! | `loop` | Whether the end leads back to the start, `true` by default |
//! | `rotates` | Whether it turns the way the path goes, `true` by default |
//! | `h_offset`, `v_offset` | Moved along and beside the path (only across the view when it does not turn) |
//!
//! The path goes from one of its `points` to the next, straight or bent by their `handles` (see
//! [`orbe_collision::route`]), and the follower keeps its pace along the bends and turns with
//! them little by little.
//!
//! A `PathFollow3D` does the same along the `points` (a list of 3D places) of its parent `Path3D`,
//! `progress` and `speed` in units, facing along the way with its -Z when `rotates`; its
//! `h_offset` moves it to the right of the way and `v_offset` up from it.
//!
//! A sprite or a model that ends calls its script's `_animation_finished()`, and the animation on
//! top of a model `_layer_finished()`; a follower that reaches the end of
//! a path without looping calls `_path_finished()`. Both are signals too.

use crate::states;
use orbe_collision::route;
use orbe_core::{Handle, Variant};
use orbe_math::{along3, length3, Mat4, Quat, Vec2, Vec3};
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

/// The sprite that animates itself.
pub(crate) const SPRITE: &str = "AnimatedSprite2D";
/// The same, standing in space.
const SPRITE_3D: &str = "AnimatedSprite3D";
/// The line something travels along.
pub(crate) const PATH: &str = "Path2D";
/// Something that travels along a line in space.
const FOLLOW_3D: &str = "PathFollow3D";
/// The line in space something travels along.
const PATH_3D: &str = "Path3D";
/// What travels along it.
pub(crate) const FOLLOW: &str = "PathFollow2D";

/// The camera that may follow smoothly.
pub(crate) const CAMERA: &str = "Camera2D";

/// The mesh that may hold a model with animations of its own.
pub(crate) const MESH: &str = "MeshInstance3D";

/// The layer that scrolls at its own pace.
pub(crate) const PARALLAX: &str = "Parallax2D";
/// What says when it comes into view and leaves it.
pub(crate) const NOTIFIER: &str = "VisibleOnScreenNotifier2D";
/// A notifier that also stops another node while it is out of view.
const ENABLER: &str = "VisibleOnScreenEnabler2D";
/// The same pair for a box in 3D, seen by the camera.
const NOTIFIER_3D: &str = "VisibleOnScreenNotifier3D";
const ENABLER_3D: &str = "VisibleOnScreenEnabler3D";

/// Most frames passed in one update, so a long wait cannot stall the game.
const MAX_STEPS: u32 = 256;

pub(crate) fn number(tree: &SceneTree, h: Handle<Node>, key: &str, default: f64) -> f64 {
    let v = match tree.property(h, key) {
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

pub(crate) fn flag(tree: &SceneTree, h: Handle<Node>, key: &str, default: bool) -> bool {
    match tree.property(h, key) {
        Some(Variant::Bool(b)) => *b,
        _ => default,
    }
}

/// How long the animations of the models last, in seconds: by the model's `mesh` value, then by
/// name. The runtime does not read model files, so whoever does tells it.
pub type ClipLengths = BTreeMap<String, BTreeMap<String, f32>>;

/// How far a bone has carried a model since the start of an animation: given the model's `mesh`
/// value, the animation, the bone, whether its turning counts and the seconds into it.
pub type Carrier = Arc<dyn Fn(&str, &str, &str, bool, f32) -> Option<Mat4> + Send + Sync>;

/// What the runtime has to know about the animations of the models.
#[derive(Clone, Default)]
pub struct ModelClips {
    /// How long they last.
    pub lengths: ClipLengths,
    /// How they carry the models along; without it they stay where they are.
    pub carrier: Option<Carrier>,
}

impl From<ClipLengths> for ModelClips {
    fn from(lengths: ClipLengths) -> ModelClips {
        ModelClips {
            lengths,
            carrier: None,
        }
    }
}

impl std::fmt::Debug for ModelClips {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelClips")
            .field("lengths", &self.lengths)
            .field("carrier", &self.carrier.is_some())
            .finish()
    }
}

/// How long the animation `name` of the model of `h` lasts, when it is known.
pub(crate) fn length_of(
    tree: &SceneTree,
    h: Handle<Node>,
    name: &str,
    clips: &ClipLengths,
) -> Option<f32> {
    match tree.property(h, "mesh") {
        Some(Variant::Str(mesh)) => clips.get(mesh)?.get(name).copied(),
        _ => None,
    }
}

pub(crate) fn word(tree: &SceneTree, h: Handle<Node>, key: &str) -> String {
    match tree.property(h, key) {
        Some(Variant::Str(text)) => text.clone(),
        _ => String::new(),
    }
}

/// Most animations that are mixed into another.
pub(crate) const MAX_MIXES: usize = 64;

/// The properties that say what is mixed in: a list, or one with its amount.
type MixKeys = (&'static str, &'static str, &'static str);
/// What is mixed into the animation of a model.
const MIXED: MixKeys = ("model_mixes", "model_mix", "model_mix_amount");
/// What was when it last moved.
const MIXED_SHOWN: MixKeys = ("model_shown_mixes", "model_shown_mix", "model_shown_amount");
/// What was mixed into the one it changes from.
const MIXED_FROM: MixKeys = ("model_from_mixes", "model_from_mix", "model_from_amount");

/// The animations mixed into the one of `h`, and how much of each shows. Together no more than all.
fn mixes(tree: &SceneTree, h: Handle<Node>, (list, one, amount): MixKeys) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = match tree.property(h, list) {
        Some(Variant::Array(all)) if !all.is_empty() => all
            .iter()
            .take(MAX_MIXES)
            .filter_map(|v| match v {
                Variant::Array(pair) => match pair.as_slice() {
                    [Variant::Str(name), Variant::Float(share)] if share.is_finite() => {
                        Some((name.clone(), share.clamp(0.0, 1.0)))
                    }
                    _ => None,
                },
                _ => None,
            })
            .collect(),
        _ => {
            let share = number(tree, h, amount, 0.0).clamp(0.0, 1.0);
            vec![(word(tree, h, one), share)]
        }
    };
    out.retain(|(_, share)| *share > 0.0);
    let all: f64 = out.iter().map(|(_, share)| share).sum();
    if all > 1.0 {
        out.iter_mut().for_each(|(_, share)| *share /= all);
    }
    out
}

/// Has what is mixed in at `to` be what is at `from`.
fn copy_mixes(tree: &mut SceneTree, h: Handle<Node>, from: MixKeys, to: MixKeys) {
    let list = match tree.property(h, from.0) {
        Some(Variant::Array(all)) => all.clone(),
        _ => Vec::new(),
    };
    // The list is only there where something uses one.
    if !list.is_empty() || tree.property(h, to.0).is_some() {
        let _ = tree.set_property(h, to.0, Variant::Array(list));
    }
    let one = word(tree, h, from.1);
    let amount = number(tree, h, from.2, 0.0);
    let _ = tree.set_property(h, to.1, Variant::Str(one));
    let _ = tree.set_property(h, to.2, Variant::Float(amount));
}

/// How fast the clock of an animation of `length` seconds goes so that it and those mixed into
/// it, which are shown in step, take a time between those of all of them.
fn mixed_pace(tree: &SceneTree, h: Handle<Node>, length: Option<f32>, clips: &ClipLengths) -> f64 {
    let Some(one) = length.map(f64::from).filter(|l| *l > 0.0) else {
        return 1.0;
    };
    let whole = mixes(tree, h, MIXED)
        .iter()
        .filter_map(|(name, share)| {
            let other = f64::from(length_of(tree, h, name, clips)?);
            (other > 0.0).then_some((other - one) * share)
        })
        .fold(one, |whole, more| whole + more);
    if whole > 0.0 {
        one / whole
    } else {
        1.0
    }
}

/// Moves the clock of the animation on top of a model's. Says whether it has just ended, which
/// takes it off.
fn play_over(tree: &mut SceneTree, h: Handle<Node>, dt: f64, clips: &ClipLengths) -> bool {
    let name = word(tree, h, "model_over");
    let shown = word(tree, h, "model_over_shown");
    if name != shown {
        let _ = tree.set_property(h, "model_over_shown", Variant::Str(name.clone()));
        if !shown.is_empty() {
            let _ = tree.set_property(h, "model_over_time", Variant::Float(0.0));
        }
    }
    if name.is_empty() {
        return false;
    }
    let mut time = number(tree, h, "model_over_time", 0.0) + dt;
    let length = length_of(tree, h, &name, clips);
    let ended = !flag(tree, h, "model_over_loop", false)
        && length.is_some_and(|length| time >= f64::from(length));
    if ended {
        time = 0.0;
        for key in ["model_over", "model_over_shown"] {
            let _ = tree.set_property(h, key, Variant::Str(String::new()));
        }
    }
    let _ = tree.set_property(h, "model_over_time", Variant::Float(time));
    ended
}

/// A way gone over the ground: how far in the space of the model as it stood, and how much it
/// turned around y.
#[derive(Clone, Copy, Debug, Default)]
struct Stride {
    way: Vec3,
    turn: f32,
}

impl Stride {
    fn toward(self, to: Stride, share: f64) -> Stride {
        let share = share.clamp(0.0, 1.0) as f32;
        Stride {
            way: self.way + (to.way - self.way) * share,
            turn: self.turn + (to.turn - self.turn) * share,
        }
    }
}

/// Most times over a looping animation is followed in one update.
const MAX_ROUNDS: f64 = 64.0;

/// The way `model_root` goes while the animation `name` goes from one moment to another.
fn stride(
    tree: &SceneTree,
    h: Handle<Node>,
    clips: &ModelClips,
    name: &str,
    (from, to): (f64, f64),
) -> Option<Stride> {
    let carrier = clips.carrier.as_ref()?;
    let Some(Variant::Str(mesh)) = tree.property(h, "mesh") else {
        return None;
    };
    let bone = word(tree, h, "model_root");
    let turns = flag(tree, h, "model_root_turns", false);
    let carried = |time: f64| carrier(mesh, name, &bone, turns, time as f32);
    let length = length_of(tree, h, name, &clips.lengths).map_or(0.0, f64::from);
    let rounds = |t: f64| (t / length).floor();
    let gone = if length > 0.0 && flag(tree, h, "model_loop", true) {
        let (first, last) = (rounds(from), rounds(to));
        let mut gone = carried(from - first * length)?.inverse()?;
        if first != last {
            let whole = carried(length)?;
            let whole = if last > first {
                whole
            } else {
                whole.inverse()?
            };
            for _ in 0..(last - first).abs().min(MAX_ROUNDS) as u32 {
                gone = gone * whole;
            }
        }
        gone * carried(to - last * length)?
    } else {
        carried(from)?.inverse()? * carried(to)?
    };
    let ahead = gone.transform_vector(Vec3::Z);
    Some(Stride {
        way: gone.transform_point(Vec3::ZERO),
        turn: ahead.x.atan2(ahead.z),
    })
    .filter(|s| s.way.is_finite() && s.turn.is_finite())
}

/// The same for an animation with others mixed into it, all in step.
fn mixed_stride(
    tree: &SceneTree,
    h: Handle<Node>,
    clips: &ModelClips,
    (name, mixes): (&str, &[(String, f64)]),
    (from, to): (f64, f64),
) -> Stride {
    let mut gone = stride(tree, h, clips, name, (from, to)).unwrap_or_default();
    let length = |name: &str| length_of(tree, h, name, &clips.lengths).map(f64::from);
    let Some(own) = length(name).filter(|l| *l > 0.0) else {
        return gone;
    };
    let there: Vec<(&str, f64, f64)> = mixes
        .iter()
        .filter_map(|(name, share)| Some((name.as_str(), length(name)?, *share)))
        .collect();
    let mut so_far = 1.0 - there.iter().map(|(_, _, share)| share).sum::<f64>();
    for (name, length, share) in there {
        so_far = so_far.max(0.0) + share;
        let moments = (from / own * length, to / own * length);
        let other = stride(tree, h, clips, name, moments).unwrap_or_default();
        gone = gone.toward(other, share / so_far);
    }
    gone
}

/// How far what the model plays carries it in the `dt` seconds that take its clock to `time`, its
/// clocks having been moved from `before` and, for what it still changes from, by `past`.
fn whole_stride(
    tree: &SceneTree,
    h: Handle<Node>,
    clips: &ModelClips,
    name: &str,
    (before, time, past): (f64, f64, f64),
) -> Stride {
    let mixed = mixes(tree, h, MIXED);
    let now = mixed_stride(tree, h, clips, (name, &mixed), (before, time));
    let fade = number(tree, h, "model_fade", 1.0);
    if fade >= 1.0 {
        return now;
    }
    let old = word(tree, h, "model_from");
    let mixed = mixes(tree, h, MIXED_FROM);
    let to = number(tree, h, "model_from_time", 0.0);
    mixed_stride(tree, h, clips, (&old, &mixed), (to - past, to)).toward(now, fade)
}

/// Moves a model along with its animation, unless it is the script of the body that holds it that
/// does, and writes how fast it goes.
fn carry(tree: &mut SceneTree, h: Handle<Node>, dt: f64, gone: Stride) {
    let world = orbe_collision::space::world_transform(tree, h);
    let pace = if dt > 0.0 { 1.0 / dt as f32 } else { 0.0 };
    let velocity = world.transform_vector(gone.way) * pace;
    if velocity.is_finite() {
        let _ = tree.set_property(h, "model_velocity", Variant::Vec3(velocity));
    }
    let turn = f64::from(gone.turn * pace);
    let _ = tree.set_property(h, "model_turn", Variant::Float(turn));
    let parent = tree.node(h).and_then(Node::parent);
    if parent.is_some_and(|p| tree.node(p).is_some_and(|n| n.kind() == "CharacterBody3D")) {
        return;
    }
    let place = orbe_collision::space::local_transform(tree, h).transform_point(gone.way);
    if gone.way != Vec3::ZERO && place.is_finite() {
        let _ = tree.set_property(h, "position", Variant::Vec3(place));
    }
    let turned = orbe_collision::space::vector(tree, h, "rotation").unwrap_or(Vec3::ZERO);
    if let (true, Some(now), Some(more)) = (
        gone.turn != 0.0,
        Quat::from_euler(turned),
        Quat::from_axis_angle(Vec3::Y, gone.turn),
    ) {
        let angles = (now * more).to_euler();
        let _ = tree.set_property(h, "rotation", Variant::Vec3(angles));
    }
}

/// Moves the clock of a model's animation; what it looks like then is worked out when drawn,
/// which also wraps a looping animation. Says whether one that does not loop has just ended.
fn play_model(tree: &mut SceneTree, h: Handle<Node>, dt: f64, clips: &ModelClips) -> bool {
    let rooted = clips.carrier.is_some() && !word(tree, h, "model_root").is_empty();
    let name = word(tree, h, "model_animation");
    if name.is_empty() || !flag(tree, h, "model_playing", true) {
        if rooted {
            carry(tree, h, dt, Stride::default());
        }
        return false;
    }
    let lengths = &clips.lengths;
    let length = length_of(tree, h, &name, lengths);
    let speed = number(tree, h, "model_speed", 1.0) * mixed_pace(tree, h, length, lengths);
    blend_clips(tree, h, &name, dt, speed);
    let before = number(tree, h, "model_time", 0.0);
    let mut time = before + dt * speed;
    let mut ended = false;
    if let Some(length) = length.filter(|_| !flag(tree, h, "model_loop", true)) {
        let length = f64::from(length);
        ended = (speed > 0.0 && time >= length) || (speed < 0.0 && time <= 0.0);
        if ended {
            time = time.clamp(0.0, length.max(0.0));
            let _ = tree.set_property(h, "model_playing", Variant::Bool(false));
        }
    }
    for key in ["model_time", "model_shown_time"] {
        let _ = tree.set_property(h, key, Variant::Float(time));
    }
    if rooted {
        let gone = whole_stride(tree, h, clips, &name, (before, time, dt * speed));
        carry(tree, h, dt, gone);
    }
    ended
}

/// What the runtime writes on a model to keep the time of its animations.
pub const MODEL_CLOCK: [&str; 15] = [
    "model_time",
    "model_shown",
    "model_shown_time",
    "model_shown_mixes",
    "model_shown_mix",
    "model_shown_amount",
    "model_fade",
    "model_from",
    "model_from_time",
    "model_from_mixes",
    "model_from_mix",
    "model_from_amount",
    "model_over_time",
    "model_over_shown",
    "model_playing",
];

/// Moves the animations of the model `h` alone by `dt` seconds, as a running game does, for a
/// view of them while a scene is edited. Says whether its animation and the one on top ended.
pub fn advance_model(
    tree: &mut SceneTree,
    h: Handle<Node>,
    dt: f64,
    clips: &ModelClips,
) -> (bool, bool) {
    states::step(tree, h, dt, &clips.lengths);
    let over = play_over(tree, h, dt, &clips.lengths);
    let children = tree
        .node(h)
        .map_or_else(Vec::new, |n| n.children().to_vec());
    for c in children {
        swing(tree, c, dt);
    }
    (play_model(tree, h, dt, clips), over)
}

/// The time a `SpringBoneSimulator3D` has been moving, written by the runtime.
pub const SWING_CLOCK: &str = "spring_time";
/// The node that lets the bones of a model swing.
pub const SWING: &str = "SpringBoneSimulator3D";

fn swing(tree: &mut SceneTree, h: Handle<Node>, dt: f64) {
    if tree.node(h).is_some_and(|n| n.kind() == SWING) {
        let time = number(tree, h, SWING_CLOCK, 0.0) + dt;
        let _ = tree.set_property(h, SWING_CLOCK, Variant::Float(time));
    }
}

/// Notices a newly named animation and, with `model_blend`, lets it take over gradually: the one
/// before goes on from where it was while `model_fade` goes from `0` to `1`.
fn blend_clips(tree: &mut SceneTree, h: Handle<Node>, name: &str, dt: f64, speed: f64) {
    let shown = word(tree, h, "model_shown");
    let blend = number(tree, h, "model_blend", 0.0);
    let time = number(tree, h, "model_time", 0.0);
    // A script may have said where the new one starts.
    let moved = time != number(tree, h, "model_shown_time", time);
    if shown != name {
        let _ = tree.set_property(h, "model_shown", Variant::Str(name.to_string()));
        if blend > 0.0 && !shown.is_empty() {
            let _ = tree.set_property(h, "model_from", Variant::Str(shown.clone()));
            let _ = tree.set_property(
                h,
                "model_from_time",
                Variant::Float(number(tree, h, "model_shown_time", time)),
            );
            copy_mixes(tree, h, MIXED_SHOWN, MIXED_FROM);
            let _ = tree.set_property(h, "model_fade", Variant::Float(0.0));
        } else {
            let _ = tree.set_property(h, "model_fade", Variant::Float(1.0));
        }
        if !shown.is_empty() && !moved {
            let _ = tree.set_property(h, "model_time", Variant::Float(0.0));
        }
    }
    if blend > 0.0 {
        // What a change that comes next fades from.
        copy_mixes(tree, h, MIXED, MIXED_SHOWN);
    }
    let fade = number(tree, h, "model_fade", 1.0);
    if fade < 1.0 {
        let fade = if blend > 0.0 {
            (fade + dt / blend).min(1.0)
        } else {
            1.0
        };
        let before = number(tree, h, "model_from_time", 0.0) + dt * speed;
        let _ = tree.set_property(h, "model_fade", Variant::Float(fade));
        let _ = tree.set_property(h, "model_from_time", Variant::Float(before));
    }
}

/// The seconds a bar with no end takes to go from one side to the other.
const BUSY_TIME: f64 = 1.4;

/// Moves every sprite and follower of `tree` on by `dt` seconds, and says which finished, with the
/// function to call.
pub(crate) fn step(
    tree: &mut SceneTree,
    dt: f64,
    clips: &ModelClips,
    view: Option<(Vec2, Vec2)>,
    still: &std::collections::HashSet<Handle<Node>>,
) -> Vec<(Handle<Node>, &'static str)> {
    let mut finished = Vec::new();
    for h in tree.subtree(tree.root()) {
        // An enabler goes on while stopped, or it could not wake what it stopped.
        if still.contains(&h) && !matches!(tree.node(h).map(Node::kind), Some(ENABLER | ENABLER_3D))
        {
            continue;
        }
        let ended = match tree.node(h).map(Node::kind) {
            Some(SPRITE | SPRITE_3D) => animate(tree, h, dt).then_some("_animation_finished"),
            Some(FOLLOW) => follow(tree, h, dt).then_some("_path_finished"),
            Some(FOLLOW_3D) => follow_3d(tree, h, dt).then_some("_path_finished"),
            Some(MESH) => {
                if states::step(tree, h, dt, &clips.lengths) {
                    finished.push((h, "_state_changed"));
                }
                if play_over(tree, h, dt, &clips.lengths) {
                    finished.push((h, "_layer_finished"));
                }
                play_model(tree, h, dt, clips).then_some("_animation_finished")
            }
            Some(SWING) => {
                swing(tree, h, dt);
                None
            }
            Some("ProgressBar") => {
                if flag(tree, h, "indeterminate", false) {
                    let at = number(tree, h, "busy_at", 0.0) + dt / BUSY_TIME;
                    let _ = tree.set_property(h, "busy_at", Variant::Float(at.rem_euclid(1.0)));
                }
                None
            }
            Some(CAMERA) => {
                let half = view.map(|(least, most)| (most - least) * 0.5);
                smooth(tree, h, dt, half);
                None
            }
            Some(PARALLAX) => {
                scroll(tree, h, dt, view);
                None
            }
            Some("ParallaxLayer") => {
                backdrop(tree, h, view);
                None
            }
            Some(NOTIFIER) => noticed(tree, h, view),
            Some(ENABLER) => {
                let seen = noticed(tree, h, view);
                if view.is_some() {
                    enable(tree, h);
                }
                seen
            }
            Some(NOTIFIER_3D) => noticed_3d(tree, h, view),
            Some(ENABLER_3D) => {
                let seen = noticed_3d(tree, h, view);
                if view.is_some() {
                    enable(tree, h);
                }
                seen
            }
            _ => None,
        };
        finished.extend(ended.map(|function| (h, function)));
    }
    finished
}

/// Where a camera that may be dragged along wants to look: its anchor moves only when the node
/// leaves the box its margins make around it, each margin a part of half the view (`view`).
fn dragged(tree: &mut SceneTree, h: Handle<Node>, target: Vec2, view: Option<Vec2>) -> Vec2 {
    let x = flag(tree, h, "drag_horizontal_enabled", false);
    let y = flag(tree, h, "drag_vertical_enabled", false);
    // With no view yet there is nothing to measure the margins by.
    let Some(half) = view else {
        return target;
    };
    // Along an axis that does not drag, its offset leans the view to one of the margins.
    let leaned = |tree: &SceneTree, axis, low, high, half: f32| {
        let offset = number(tree, h, axis, 0.0).clamp(-1.0, 1.0) as f32;
        let side = if offset < 0.0 { high } else { low };
        offset * half * number(tree, h, side, 0.2).clamp(0.0, 1.0) as f32
    };
    let mut at = point(tree, h, "drag_center").unwrap_or(target);
    let margin =
        |tree: &SceneTree, key, half: f32| number(tree, h, key, 0.2).clamp(0.0, 1.0) as f32 * half;
    at.x = if x {
        let low = margin(tree, "drag_left_margin", half.x);
        let high = margin(tree, "drag_right_margin", half.x);
        at.x.clamp(target.x - high, target.x + low)
    } else {
        target.x
            + leaned(
                tree,
                "drag_horizontal_offset",
                "drag_left_margin",
                "drag_right_margin",
                half.x,
            )
    };
    at.y = if y {
        let low = margin(tree, "drag_top_margin", half.y);
        let high = margin(tree, "drag_bottom_margin", half.y);
        at.y.clamp(target.y - high, target.y + low)
    } else {
        target.y
            + leaned(
                tree,
                "drag_vertical_offset",
                "drag_top_margin",
                "drag_bottom_margin",
                half.y,
            )
    };
    let _ = tree.set_property(h, "drag_center", Variant::Vec2(at));
    at
}

fn point(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<Vec2> {
    match tree.property(h, key) {
        Some(Variant::Vec2(v)) if v.x.is_finite() && v.y.is_finite() => Some(*v),
        _ => None,
    }
}

/// Brings a camera that is smoothed or dragged to where it looks, and leaves the others where
/// they are.
fn smooth(tree: &mut SceneTree, h: Handle<Node>, dt: f64, view: Option<Vec2>) {
    let smoothed = flag(tree, h, "position_smoothing_enabled", false);
    let drags = flag(tree, h, "drag_horizontal_enabled", false)
        || flag(tree, h, "drag_vertical_enabled", false);
    let shifted = number(tree, h, "drag_horizontal_offset", 0.0) != 0.0
        || number(tree, h, "drag_vertical_offset", 0.0) != 0.0;
    // A camera that was moved once keeps following, so it returns when its offset is cleared.
    let world = orbe_collision::world_transform(tree, h);
    ease_turn(tree, h, dt, world.angle());
    if !smoothed && !drags && !shifted && point(tree, h, "screen_center").is_none() {
        return;
    }
    let origin = world.origin;
    let mut target = dragged(tree, h, origin, view);
    if smoothed && flag(tree, h, "limit_smoothed", false) {
        target = within_limits(tree, h, target, view);
    }
    let next = if smoothed {
        let speed = number(tree, h, "position_smoothing_speed", 5.0);
        let part = (speed * dt).clamp(0.0, 1.0) as f32;
        // It starts where the camera is, so the game does not open with a sweep.
        let at = point(tree, h, "screen_center").unwrap_or(target);
        at + (target - at) * part
    } else {
        target
    };
    let _ = tree.set_property(h, "screen_center", Variant::Vec2(next));
}

/// Brings a camera that turns with its node, and does so smoothly, to where it is turned.
fn ease_turn(tree: &mut SceneTree, h: Handle<Node>, dt: f64, target: f32) {
    let eased = flag(tree, h, "rotation_smoothing_enabled", false)
        && !flag(tree, h, "ignore_rotation", true);
    let before = tree.property(h, "screen_rotation").is_some();
    if !eased && !before || !target.is_finite() {
        return;
    }
    let target = f64::from(target);
    let at = number(tree, h, "screen_rotation", target);
    let next = if eased {
        let speed = number(tree, h, "rotation_smoothing_speed", 5.0);
        // The short way round.
        let left = (target - at + PI).rem_euclid(TAU) - PI;
        at + left * (speed * dt).clamp(0.0, 1.0)
    } else {
        target
    };
    let _ = tree.set_property(h, "screen_rotation", Variant::Float(next));
}

/// The nearest place to `at` where a view of `half` size keeps within the camera's limits.
fn within_limits(tree: &SceneTree, h: Handle<Node>, at: Vec2, half: Option<Vec2>) -> Vec2 {
    if !flag(tree, h, "limit_enabled", true) {
        return at;
    }
    let half = half.unwrap_or(Vec2::ZERO);
    let offset = point(tree, h, "offset").unwrap_or(Vec2::ZERO);
    let hold = |at: f32, low: &str, high: &str, half: f32, offset: f32| {
        let low = number(tree, h, low, f64::NEG_INFINITY) as f32 + half - offset;
        let high = number(tree, h, high, f64::INFINITY) as f32 - half - offset;
        if low <= high {
            at.clamp(low, high)
        } else {
            (low + high) / 2.0
        }
    };
    Vec2::new(
        hold(at.x, "limit_left", "limit_right", half.x, offset.x),
        hold(at.y, "limit_top", "limit_bottom", half.y, offset.y),
    )
}

/// Moves a parallax layer with the view: at a `scroll_scale` of 1 it stays with the world, at
/// 0 it stays with the screen. Its own position, as the scene had it, is where it starts. An
/// `autoscroll` carries it on by itself, and along an axis with a `repeat_size` it wraps round
/// and `repeat_copies` says how many more times what it holds is drawn to fill the view.
fn scroll(tree: &mut SceneTree, h: Handle<Node>, dt: f64, view: Option<(Vec2, Vec2)>) {
    let Some((least, most)) = view else {
        return;
    };
    let home = point(tree, h, "parallax_home")
        .or_else(|| point(tree, h, "position"))
        .unwrap_or(Vec2::ZERO);
    let _ = tree.set_property(h, "parallax_home", Variant::Vec2(home));
    let scale = point(tree, h, "scroll_scale").unwrap_or(Vec2::new(1.0, 1.0));
    let offset = point(tree, h, "scroll_offset").unwrap_or(Vec2::ZERO);
    let repeat = point(tree, h, "repeat_size").unwrap_or(Vec2::ZERO);
    let speed = point(tree, h, "autoscroll").unwrap_or(Vec2::ZERO);
    let mut drift = point(tree, h, "parallax_drift").unwrap_or(Vec2::ZERO) + speed * dt as f32;
    // A repeating axis comes round, so the way travelled never grows without end.
    let wrap = |v: f32, size: f32| if size >= 1.0 { v.rem_euclid(size) } else { v };
    drift = Vec2::new(wrap(drift.x, repeat.x), wrap(drift.y, repeat.y));
    if speed != Vec2::ZERO && drift.is_finite() {
        let _ = tree.set_property(h, "parallax_drift", Variant::Vec2(drift));
    }
    let at =
        home + offset + drift + Vec2::new(least.x * (1.0 - scale.x), least.y * (1.0 - scale.y));
    place_repeating(tree, h, at, repeat, (least, most));
}

/// Puts a layer at `at`, or, along an axis that repeats every `repeat`, just before the view
/// with `repeat_copies` saying how many more times to draw it to cover the view.
fn place_repeating(
    tree: &mut SceneTree,
    h: Handle<Node>,
    at: Vec2,
    repeat: Vec2,
    (least, most): (Vec2, Vec2),
) {
    // Starts within one repeat before the view, with as many copies after it as cover it.
    let fill = |at: f32, low: f32, high: f32, size: f32| {
        if size >= 1.0 {
            let start = low + (at - low).rem_euclid(size) - size;
            (start, ((high - low) / size).ceil().clamp(0.0, 32.0))
        } else {
            (at, 0.0)
        }
    };
    let (x, across) = fill(at.x, least.x, most.x, repeat.x);
    let (y, down) = fill(at.y, least.y, most.y, repeat.y);
    let at = Vec2::new(x, y);
    if repeat.x >= 1.0 || repeat.y >= 1.0 {
        let copies = Vec2::new(across, down);
        let _ = tree.set_property(h, "repeat_copies", Variant::Vec2(copies));
    }
    if at.is_finite() {
        let _ = tree.set_property(h, "position", Variant::Vec2(at));
    }
}

/// Moves a `ParallaxLayer` of a `ParallaxBackground`, which draws over the screen: the camera's
/// way (times the background's `scroll_base_scale`, plus its offsets) times the layer's
/// `motion_scale`, from its `motion_offset` and where the scene had it; along an axis with a
/// `motion_mirroring` it repeats to cover the screen.
fn backdrop(tree: &mut SceneTree, h: Handle<Node>, view: Option<(Vec2, Vec2)>) {
    let Some((least, most)) = view else {
        return;
    };
    let Some(back) = tree.node(h).and_then(|n| n.parent()).filter(|p| {
        tree.node(*p)
            .is_some_and(|n| n.kind() == "ParallaxBackground")
    }) else {
        return;
    };
    let home = point(tree, h, "parallax_home")
        .or_else(|| point(tree, h, "position"))
        .unwrap_or(Vec2::ZERO);
    let _ = tree.set_property(h, "parallax_home", Variant::Vec2(home));
    let one = Vec2::new(1.0, 1.0);
    let base = point(tree, back, "scroll_base_scale").unwrap_or(one);
    let shift = point(tree, back, "scroll_base_offset").unwrap_or(Vec2::ZERO)
        + point(tree, back, "scroll_offset").unwrap_or(Vec2::ZERO);
    // The scroll limits hold what the screen shows within them, on the axes where they are set.
    let begin = point(tree, back, "scroll_limit_begin").unwrap_or(Vec2::ZERO);
    let end = point(tree, back, "scroll_limit_end").unwrap_or(Vec2::ZERO);
    let held = |seen: f32, begin: f32, end: f32, screen: f32| {
        if begin >= end {
            seen
        } else if seen < begin {
            begin
        } else {
            seen.min(end - screen)
        }
    };
    let seen = Vec2::new(least.x * base.x - shift.x, least.y * base.y - shift.y);
    let screen = most - least;
    let way = -Vec2::new(
        held(seen.x, begin.x, end.x, screen.x),
        held(seen.y, begin.y, end.y, screen.y),
    );
    let scale = point(tree, h, "motion_scale").unwrap_or(one);
    let offset = point(tree, h, "motion_offset").unwrap_or(Vec2::ZERO);
    let at = home + offset + Vec2::new(way.x * scale.x, way.y * scale.y);
    let repeat = point(tree, h, "motion_mirroring").unwrap_or(Vec2::ZERO);
    place_repeating(tree, h, at, repeat, (Vec2::ZERO, most - least));
}

/// The corner and the size of a notifier's `rect`, as imported or as a list of four numbers.
fn noticed_rect(tree: &SceneTree, h: Handle<Node>) -> (Vec2, Vec2) {
    match tree.property(h, "rect").and_then(Variant::as_rect) {
        Some([x, y, w, height]) => (Vec2::new(x, y), Vec2::new(w, height)),
        None => (Vec2::new(-10.0, -10.0), Vec2::new(20.0, 20.0)),
    }
}

/// Whether the camera has come to see a 3D notifier's box (`aabb`), or stopped. The box is out
/// only when all of it is past one side of what the camera sees, so it may count as seen a little
/// early near a corner. Without a camera nothing is seen.
fn noticed_3d(
    tree: &mut SceneTree,
    h: Handle<Node>,
    view: Option<(Vec2, Vec2)>,
) -> Option<&'static str> {
    let (least, most) = view?;
    let size = most - least;
    let now = crate::sound::listener(tree).is_some_and(|camera| {
        let Some(into) = orbe_collision::space::world_transform(tree, camera).inverse() else {
            return false;
        };
        let fov = number(tree, camera, "fov", 70.0);
        let fov = if fov > 1.0 && fov < 179.0 { fov } else { 70.0 };
        let near = number(tree, camera, "near", 0.05).max(0.001) as f32;
        let far = number(tree, camera, "far", 4000.0) as f32;
        let tall = ((fov as f32).to_radians() / 2.0).tan();
        // A flat one sees as far to the sides wherever a thing stands.
        let flat = number(tree, camera, "projection", 0.0) == 1.0;
        let seen = number(tree, camera, "size", 10.0) as f32;
        let seen = if seen > 0.0 { seen } else { 10.0 };
        let (tall, still) = if flat { (seen / 2.0, 1.0) } else { (tall, 0.0) };
        let wide = tall * (size.x / size.y.max(1.0));
        let reach = |p: Vec3| still - p.z * (1.0 - still);
        let world = orbe_collision::space::world_transform(tree, h);
        let [x, y, z, w, height, d] = noticed_box(tree, h);
        let corners: [Vec3; 8] = std::array::from_fn(|i| {
            let at = |bit: usize, low: f32, long: f32| if i & bit == 0 { low } else { low + long };
            let corner = Vec3::new(at(1, x, w), at(2, y, height), at(4, z, d));
            into.transform_point(world.transform_point(corner))
        });
        // How far past each side a corner is; the camera looks down its own -Z.
        let sides: [&dyn Fn(Vec3) -> f32; 6] = [
            &|p| p.z + near,
            &|p| -p.z - far,
            &|p| p.x - reach(p) * wide,
            &|p| -p.x - reach(p) * wide,
            &|p| p.y - reach(p) * tall,
            &|p| -p.y - reach(p) * tall,
        ];
        !sides
            .iter()
            .any(|past| corners.iter().all(|c| past(*c) > 0.0))
    });
    seen_now(tree, h, now)
}

/// The box of a 3D notifier as its corner and size: `{"$aabb": [x, y, z, w, h, d]}`, or two
/// units around the node.
fn noticed_box(tree: &SceneTree, h: Handle<Node>) -> [f32; 6] {
    let usual = [-1.0, -1.0, -1.0, 2.0, 2.0, 2.0];
    let Some(Variant::Dict(d)) = tree.property(h, "aabb") else {
        return usual;
    };
    let Some(Variant::Array(items)) = d.get("$aabb") else {
        return usual;
    };
    let mut out = usual;
    for (to, from) in out.iter_mut().zip(items) {
        match from {
            Variant::Float(f) if f.is_finite() => *to = *f as f32,
            Variant::Int(i) => *to = *i as f32,
            _ => {}
        }
    }
    out
}

/// Whether a notifier's rectangle has come into the view or left it since the last update.
fn noticed(
    tree: &mut SceneTree,
    h: Handle<Node>,
    view: Option<(Vec2, Vec2)>,
) -> Option<&'static str> {
    let (least, most) = view?;
    let world = orbe_collision::world_transform(tree, h);
    let (at, size) = noticed_rect(tree, h);
    let corners = [
        Vec2::ZERO,
        Vec2::new(size.x, 0.0),
        Vec2::new(0.0, size.y),
        size,
    ]
    .map(|corner| world.apply(at + corner));
    let low = corners
        .iter()
        .fold(corners[0], |a, b| Vec2::new(a.x.min(b.x), a.y.min(b.y)));
    let high = corners
        .iter()
        .fold(corners[0], |a, b| Vec2::new(a.x.max(b.x), a.y.max(b.y)));
    let now = low.x < most.x && high.x > least.x && low.y < most.y && high.y > least.y;
    seen_now(tree, h, now)
}

/// Keeps whether a notifier is in view and says which way it went.
fn seen_now(tree: &mut SceneTree, h: Handle<Node>, now: bool) -> Option<&'static str> {
    let before = flag(tree, h, "on_screen", false);
    if now == before {
        return None;
    }
    let _ = tree.set_property(h, "on_screen", Variant::Bool(now));
    Some(if now {
        "_screen_entered"
    } else {
        "_screen_exited"
    })
}

/// Gives the node `enable_node_path` names the `process_mode` an enabler wants for it: disabled
/// out of view, and in view as `enable_mode` says (as its parent, always, or when paused).
fn enable(tree: &mut SceneTree, h: Handle<Node>) {
    let path = match tree.property(h, "enable_node_path") {
        Some(Variant::Str(path)) => path.as_str(),
        _ => "..",
    };
    let Some(target) = tree.find(h, path) else {
        return;
    };
    let mode = if !flag(tree, h, "on_screen", false) {
        4
    } else {
        match tree.property(h, "enable_mode") {
            Some(Variant::Int(1)) => 3,
            Some(Variant::Int(2)) => 2,
            _ => 0,
        }
    };
    if tree.property(target, "process_mode") != Some(&Variant::Int(mode)) {
        let _ = tree.set_property(target, "process_mode", Variant::Int(mode));
    }
}

/// The run `animation` names in `animations`, when both say so.
fn named_run(tree: &SceneTree, h: Handle<Node>) -> Option<(String, BTreeMap<String, Variant>)> {
    let Some(Variant::Str(name)) = tree.property(h, "animation") else {
        return None;
    };
    let Some(Variant::Dict(all)) = tree.property(h, "animations") else {
        return None;
    };
    match all.get(name) {
        Some(Variant::Dict(run)) => Some((name.clone(), run.clone())),
        _ => None,
    }
}

fn animate(tree: &mut SceneTree, h: Handle<Node>, dt: f64) -> bool {
    let run = named_run(tree, h);
    let changed = run.as_ref().is_some_and(|(name, _)| {
        tree.property(h, "frame_animation") != Some(&Variant::Str(name.clone()))
    });
    if let Some((name, _)) = run.as_ref().filter(|_| changed) {
        let first = run_number(tree, h, run.as_ref(), "first", "first_frame", 0.0);
        for (key, value) in [
            ("frame_animation", Variant::Str(name.clone())),
            ("frame", Variant::Int(first.max(0.0) as i64)),
            ("frame_time", Variant::Float(0.0)),
            ("playing", Variant::Bool(true)),
        ] {
            let _ = tree.set_property(h, key, value);
        }
    }
    // A run may list its own pictures instead of counting cells of the sheet.
    let shots = match run.as_ref().and_then(|(_, r)| r.get("frames")) {
        Some(Variant::Array(shots)) if !shots.is_empty() => Some(shots.as_slice()),
        _ => None,
    };
    if changed {
        show(tree, h, shots, number(tree, h, "frame", 0.0) as i64);
    }
    if !flag(tree, h, "playing", true) {
        return false;
    }
    let cells = |key| (number(tree, h, key, 1.0) as i64).clamp(1, 4096);
    let (first, last) = match shots {
        Some(shots) => (0, shots.len() as i64 - 1),
        None => {
            let end = cells("hframes") * cells("vframes") - 1;
            let first = (run_number(tree, h, run.as_ref(), "first", "first_frame", 0.0) as i64)
                .clamp(0, end);
            match run_number(tree, h, run.as_ref(), "last", "last_frame", -1.0) as i64 {
                n if n < 0 => (first, end),
                n => (first, n.clamp(first, end)),
            }
        }
    };
    let fps = run_number(tree, h, run.as_ref(), "fps", "fps", 10.0).clamp(0.0, 1000.0);
    let looping = match run.as_ref().and_then(|(_, r)| r.get("loop")) {
        Some(Variant::Bool(b)) => *b,
        _ => flag(tree, h, "loop", true),
    };
    if fps <= 0.0 {
        return false;
    }
    let mut frame = number(tree, h, "frame", 0.0) as i64;
    let mut waited = number(tree, h, "frame_time", 0.0).max(0.0) + dt;
    if frame < first || frame > last {
        frame = first;
    }
    // A listed picture may stay longer or shorter than the others.
    let wait_of = |frame: i64| {
        let time = shots.and_then(|s| s.get(usize::try_from(frame).ok()?));
        let time = match time {
            Some(Variant::Dict(shot)) => match shot.get("time") {
                Some(Variant::Float(f)) if f.is_finite() => f.clamp(0.01, 100.0),
                _ => 1.0,
            },
            _ => 1.0,
        };
        time / fps
    };
    let mut done = false;
    let mut steps = 0;
    let mut wait = wait_of(frame);
    while waited >= wait && steps < MAX_STEPS {
        waited -= wait;
        steps += 1;
        if frame < last {
            frame += 1;
        } else if looping {
            frame = first;
        } else {
            done = true;
            waited = 0.0;
            break;
        }
        wait = wait_of(frame);
    }
    show(tree, h, shots, frame);
    let _ = tree.set_property(h, "frame", Variant::Int(frame));
    let _ = tree.set_property(h, "frame_time", Variant::Float(waited.min(wait)));
    if done {
        let _ = tree.set_property(h, "playing", Variant::Bool(false));
    }
    done
}

/// Puts on the sprite the picture of a run that lists its own.
fn show(tree: &mut SceneTree, h: Handle<Node>, shots: Option<&[Variant]>, frame: i64) {
    let Some(shots) = shots else { return };
    let Some(Variant::Dict(shot)) = usize::try_from(frame).ok().and_then(|i| shots.get(i)) else {
        return;
    };
    if let Some(texture) = shot.get("texture") {
        let _ = tree.set_property(h, "texture", texture.clone());
    }
    let region = shot.get("region").filter(|r| r.as_rect().is_some());
    if let Some(region) = region {
        let _ = tree.set_property(h, "region_rect", region.clone());
    }
    let _ = tree.set_property(h, "region_enabled", Variant::Bool(region.is_some()));
}

/// A value of the named run, or the node's own property when the run does not say.
fn run_number(
    tree: &SceneTree,
    h: Handle<Node>,
    run: Option<&(String, BTreeMap<String, Variant>)>,
    in_run: &str,
    own: &str,
    default: f64,
) -> f64 {
    match run.and_then(|(_, r)| r.get(in_run)) {
        Some(Variant::Float(f)) if f.is_finite() => *f,
        Some(Variant::Int(i)) => *i as f64,
        _ => number(tree, h, own, default),
    }
}

/// The turns that point -Z along `way`, keeping upright.
fn facing(way: Vec3) -> Option<Vec3> {
    let back = -way;
    let side = Vec3::Y.cross(back).normalized().unwrap_or(Vec3::X);
    let up = back.cross(side);
    Quat::from_axes(side, up).map(Quat::to_euler)
}

fn follow_3d(tree: &mut SceneTree, h: Handle<Node>, dt: f64) -> bool {
    let Some(path) = tree
        .node(h)
        .and_then(Node::parent)
        .filter(|p| tree.node(*p).is_some_and(|n| n.kind() == PATH_3D))
    else {
        return false;
    };
    let points = route::whole(tree, path);
    let Some((now, done)) = advance_progress(tree, h, dt, length3(&points)) else {
        return false;
    };
    if let Some((point, way)) = along3(&points, now) {
        let (across, up) = beside(way);
        let shift = across * number(tree, h, "h_offset", 0.0) as f32
            + up * number(tree, h, "v_offset", 0.0) as f32;
        let _ = tree.set_property(h, "position", Variant::Vec3(point + shift));
        if flag(tree, h, "rotates", true) {
            if let Some(angles) = facing(way) {
                let _ = tree.set_property(h, "rotation", Variant::Vec3(angles));
            }
        }
    }
    done
}

/// To the right of the way a follower goes, and up from it.
fn beside(way: Vec3) -> (Vec3, Vec3) {
    // Straight up or down, any side will do.
    let across = way
        .cross(Vec3::new(0.0, 1.0, 0.0))
        .normalized()
        .unwrap_or(Vec3::new(1.0, 0.0, 0.0));
    let up = across.cross(way).normalized();
    (across, up.unwrap_or(Vec3::new(0.0, 1.0, 0.0)))
}

/// Moves a follower's `progress` along a path `length` long. Returns where it is now and whether
/// it just reached an end; `None` for a path with no length.
fn advance_progress(
    tree: &mut SceneTree,
    h: Handle<Node>,
    dt: f64,
    length: f64,
) -> Option<(f64, bool)> {
    if length <= 0.0 || !length.is_finite() {
        return None;
    }
    // Whoever wrote `progress_ratio` since the last step says where it is, as a part of the whole.
    let ratio = tree.property(h, "progress_ratio").cloned();
    let asked = match &ratio {
        Some(Variant::Float(v)) if v.is_finite() => Some(*v),
        Some(Variant::Int(v)) => Some(*v as f64),
        _ => None,
    }
    .filter(|_| tree.property(h, "progress_was") != ratio.as_ref());
    let before = asked.map_or_else(|| number(tree, h, "progress", 0.0), |part| part * length);
    let speed = number(tree, h, "speed", 0.0);
    let mut now = before + speed * dt;
    let mut done = false;
    if flag(tree, h, "loop", true) {
        let whole = now;
        now = now.rem_euclid(length);
        // All the way round is the end, not the start, so a move to it does not jump back.
        if now == 0.0 && whole > 0.0 {
            now = length;
        }
    } else {
        now = now.clamp(0.0, length);
        done = speed > 0.0 && now >= length && before < length
            || speed < 0.0 && now <= 0.0 && before > 0.0;
    }
    let _ = tree.set_property(h, "progress", Variant::Float(now));
    for key in ["progress_ratio", "progress_was"] {
        let _ = tree.set_property(h, key, Variant::Float(now / length));
    }
    Some((now, done))
}

fn follow(tree: &mut SceneTree, h: Handle<Node>, dt: f64) -> bool {
    let Some(path) = tree
        .node(h)
        .and_then(Node::parent)
        .filter(|p| tree.node(*p).is_some_and(|n| n.kind() == PATH))
    else {
        return false;
    };
    let points = route::whole(tree, path);
    let Some((now, done)) = advance_progress(tree, h, dt, length3(&points)) else {
        return false;
    };
    if let Some((point, way)) = along3(&points, now) {
        let (point, way) = (Vec2::new(point.x, point.y), way.y.atan2(way.x));
        let turns = flag(tree, h, "rotates", true);
        let mut shift = Vec2::new(
            number(tree, h, "h_offset", 0.0) as f32,
            number(tree, h, "v_offset", 0.0) as f32,
        );
        // Turning with the path, the offsets are along it and beside it.
        if turns {
            let (sin, cos) = way.sin_cos();
            shift = Vec2::new(shift.x * cos - shift.y * sin, shift.x * sin + shift.y * cos);
        }
        let _ = tree.set_property(h, "position", Variant::Vec2(point + shift));
        if turns {
            let _ = tree.set_property(h, "rotation", Variant::Float(f64::from(way)));
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_without_an_end_goes_round_and_others_stay() {
        let mut t = SceneTree::new("Root", "Control").unwrap();
        let root = t.root();
        let busy = t.add_child(root, "Busy", "ProgressBar").unwrap();
        let still = t.add_child(root, "Still", "ProgressBar").unwrap();
        set(&mut t, busy, "indeterminate", Variant::Bool(true));
        let mut game = crate::Game::new(t, orbe_input::InputMap::new());
        let mut wrapped = false;
        let mut last = 0.0;
        for _ in 0..40 {
            game.update(0.05);
            let Some(Variant::Float(at)) = game.tree().property(busy, "busy_at") else {
                panic!("it has not moved")
            };
            assert!((0.0..1.0).contains(at));
            wrapped |= *at < last;
            last = *at;
        }
        assert!(wrapped);
        assert_eq!(game.tree().property(still, "busy_at"), None);
    }

    fn set(t: &mut SceneTree, h: Handle<Node>, key: &str, v: Variant) {
        t.set_property(h, key, v).unwrap();
    }

    #[test]
    fn a_follower_of_a_smooth_path_leaves_the_straight_line() {
        let mut t = SceneTree::new("Root", "Node").unwrap();
        let root = t.root();
        let path = t.add_child(root, "Path", PATH).unwrap();
        let points = [0.0, 0.0, 10.0, 0.0, 10.0, 10.0]
            .map(Variant::Float)
            .to_vec();
        set(&mut t, path, "points", Variant::Array(points));
        set(&mut t, path, "smooth", Variant::Bool(true));
        let follower = t.add_child(path, "F", FOLLOW).unwrap();
        set(&mut t, follower, "progress", Variant::Float(5.0));
        let mut game = crate::Game::new(t, orbe_input::InputMap::new());
        game.update(0.016);
        let Some(Variant::Vec2(at)) = game.tree().property(follower, "position") else {
            panic!("it has not moved")
        };
        assert!(at.y < -0.3, "{at:?}");
    }

    #[test]
    fn hair_has_a_clock_that_goes_on_with_the_game() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let model = t.add_child(t.root(), "M", "MeshInstance3D").unwrap();
        let hair = t.add_child(model, "Hair", SWING).unwrap();
        let clock = |t: &SceneTree| number(t, hair, SWING_CLOCK, -1.0);
        step_with(&mut t, 0.25);
        assert!((clock(&t) - 0.25).abs() < 1e-9);
        // An editor moves the hair with its model.
        advance_model(&mut t, model, 0.25, &ModelClips::default());
        assert!((clock(&t) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn a_sprite_goes_through_its_frames_and_ends_once() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let s = t.add_child(root, "S", SPRITE).unwrap();
        set(&mut t, s, "hframes", Variant::Int(4));
        set(&mut t, s, "first_frame", Variant::Int(1));
        set(&mut t, s, "last_frame", Variant::Int(2));
        set(&mut t, s, "fps", Variant::Int(10));
        let frame = |t: &SceneTree| number(t, s, "frame", -1.0) as i64;
        assert!(step_with(&mut t, 0.0).is_empty());
        assert_eq!(frame(&t), 1);
        step_with(&mut t, 0.11);
        assert_eq!(frame(&t), 2);
        step_with(&mut t, 0.1);
        assert_eq!(frame(&t), 1);
        set(&mut t, s, "loop", Variant::Bool(false));
        assert_eq!(step_with(&mut t, 0.5), [(s, "_animation_finished")]);
        assert_eq!(frame(&t), 2);
        assert!(step_with(&mut t, 0.5).is_empty());
        assert!(!flag(&t, s, "playing", true));
    }

    fn step_with(t: &mut SceneTree, dt: f64) -> Vec<(Handle<Node>, &'static str)> {
        step(t, dt, &ModelClips::default(), None, &Default::default())
    }

    #[test]
    fn a_model_animation_that_does_not_loop_ends_once() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let m = t.add_child(t.root(), "M", MESH).unwrap();
        let mesh = "res://hero.glb";
        for (key, value) in [
            ("mesh", Variant::Str(mesh.into())),
            ("model_animation", Variant::Str("wave".into())),
            ("model_loop", Variant::Bool(false)),
        ] {
            t.set_property(m, key, value).unwrap();
        }
        let waves = BTreeMap::from([("wave".to_string(), 1.0)]);
        let clips = ModelClips::from(ClipLengths::from([(mesh.to_string(), waves)]));
        assert!(step(&mut t, 0.6, &clips, None, &Default::default()).is_empty());
        assert_eq!(
            step(&mut t, 0.6, &clips, None, &Default::default()),
            [(m, "_animation_finished")]
        );
        assert_eq!(t.property(m, "model_time"), Some(&Variant::Float(1.0)));
        assert!(step(&mut t, 0.6, &clips, None, &Default::default()).is_empty());
    }

    fn walker() -> (SceneTree, Handle<Node>, ModelClips) {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let m = t.add_child(t.root(), "M", MESH).unwrap();
        set(&mut t, m, "mesh", Variant::Str("hero.glb".into()));
        set(&mut t, m, "model_animation", Variant::Str("walk".into()));
        let lengths = [("walk", 1.0), ("run", 0.5), ("wave", 0.75)];
        let lengths = lengths.map(|(name, length)| (name.to_string(), length));
        let clips = ModelClips::from(ClipLengths::from([(
            "hero.glb".to_string(),
            BTreeMap::from(lengths),
        )]));
        (t, m, clips)
    }

    #[test]
    fn a_mix_goes_at_a_pace_between_its_animations() {
        let (mut t, m, clips) = walker();
        set(&mut t, m, "model_mix", Variant::Str("run".into()));
        play_model(&mut t, m, 0.25, &clips);
        assert_eq!(number(&t, m, "model_time", 0.0), 0.25, "all walk");
        set(&mut t, m, "model_mix_amount", Variant::Float(1.0));
        play_model(&mut t, m, 0.25, &clips);
        assert_eq!(number(&t, m, "model_time", 0.0), 0.75, "all run");
        set(&mut t, m, "model_mix_amount", Variant::Float(0.5));
        set(&mut t, m, "model_time", Variant::Float(0.0));
        play_model(&mut t, m, 0.75, &clips);
        assert_eq!(number(&t, m, "model_time", 0.0), 1.0, "a cycle of 0.75 s");
        // A change that fades starts from the mix that was shown.
        set(&mut t, m, "model_blend", Variant::Float(0.5));
        play_model(&mut t, m, 0.0, &clips);
        set(&mut t, m, "model_animation", Variant::Str("wave".into()));
        set(&mut t, m, "model_mix", Variant::Str(String::new()));
        play_model(&mut t, m, 0.0, &clips);
        assert_eq!(word(&t, m, "model_from_mix"), "run");
        assert_eq!(number(&t, m, "model_from_amount", 0.0), 0.5);
    }

    #[test]
    fn several_animations_share_the_pace_and_what_is_left_is_the_own() {
        let (mut t, m, clips) = walker();
        let share = |name: &str, much: f64| {
            Variant::Array(vec![Variant::Str(name.into()), Variant::Float(much)])
        };
        let list = Variant::Array(vec![share("run", 0.5), share("wave", 0.2)]);
        set(&mut t, m, "model_mixes", list.clone());
        // 0.3 of a second, 0.5 of a half and 0.2 of three quarters.
        play_model(&mut t, m, 0.7, &clips);
        assert!((number(&t, m, "model_time", 0.0) - 1.0).abs() < 1e-6);
        set(&mut t, m, "model_blend", Variant::Float(0.5));
        play_model(&mut t, m, 0.0, &clips);
        set(&mut t, m, "model_animation", Variant::Str("run".into()));
        set(&mut t, m, "model_mixes", Variant::Array(Vec::new()));
        play_model(&mut t, m, 0.0, &clips);
        assert_eq!(t.property(m, "model_from_mixes"), Some(&list));
        assert_eq!(mixes(&t, m, MIXED), []);
        // More than all of it is all of it, and what cannot be read is left out.
        let much = vec![share("run", 1.0), share("wave", 1.0), Variant::Int(3)];
        set(&mut t, m, "model_mixes", Variant::Array(much));
        let all = mixes(&t, m, MIXED);
        assert_eq!(all, [("run".to_string(), 0.5), ("wave".to_string(), 0.5)]);
    }

    #[test]
    fn an_animation_on_top_plays_once_and_comes_off() {
        let (mut t, m, clips) = walker();
        let go = |t: &mut SceneTree| step(t, 0.5, &clips, None, &Default::default());
        assert!(go(&mut t).is_empty());
        for _ in 0..2 {
            set(&mut t, m, "model_over", Variant::Str("wave".into()));
            assert!(go(&mut t).is_empty());
            assert_eq!(number(&t, m, "model_over_time", 0.0), 0.5);
            assert_eq!(go(&mut t), [(m, "_layer_finished")]);
            assert_eq!(word(&t, m, "model_over"), "");
        }
        assert_eq!(number(&t, m, "model_time", 0.0), 2.5, "it walks on");
        set(&mut t, m, "model_over_loop", Variant::Bool(true));
        set(&mut t, m, "model_over", Variant::Str("wave".into()));
        for _ in 0..4 {
            assert!(go(&mut t).is_empty());
        }
        // Another in its place starts from its beginning.
        set(&mut t, m, "model_over", Variant::Str("run".into()));
        go(&mut t);
        assert_eq!(number(&t, m, "model_over_time", 0.0), 0.5);
    }

    #[test]
    fn a_new_animation_takes_over_gradually_when_asked_to() {
        let mut t = SceneTree::new("Root", "Node").unwrap();
        let root = t.root();
        let m = t.add_child(root, "M", MESH).unwrap();
        set(&mut t, m, "model_blend", Variant::Float(0.5));
        set(&mut t, m, "model_animation", Variant::Str("walk".into()));
        let clips = ModelClips::default();
        play_model(&mut t, m, 1.0, &clips);
        assert_eq!(
            number(&t, m, "model_fade", 0.0),
            1.0,
            "nothing to fade from"
        );
        set(&mut t, m, "model_animation", Variant::Str("run".into()));
        play_model(&mut t, m, 0.25, &clips);
        assert_eq!(number(&t, m, "model_fade", 0.0), 0.5);
        assert_eq!(number(&t, m, "model_time", 0.0), 0.25);
        assert_eq!(number(&t, m, "model_from_time", 0.0), 1.25);
        play_model(&mut t, m, 1.0, &clips);
        assert_eq!(number(&t, m, "model_fade", 0.0), 1.0);
        // Without a fade a new one starts from its beginning too, or where a script says.
        set(&mut t, m, "model_blend", Variant::Float(0.0));
        set(&mut t, m, "model_animation", Variant::Str("walk".into()));
        play_model(&mut t, m, 0.25, &clips);
        assert_eq!(number(&t, m, "model_time", 0.0), 0.25);
        set(&mut t, m, "model_animation", Variant::Str("run".into()));
        set(&mut t, m, "model_time", Variant::Float(3.0));
        play_model(&mut t, m, 0.25, &clips);
        assert_eq!(number(&t, m, "model_time", 0.0), 3.25);
    }

    #[test]
    fn a_model_animation_keeps_time_while_it_plays() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let root = t.root();
        let m = t.add_child(root, "M", MESH).unwrap();
        step_with(&mut t, 0.5);
        assert_eq!(number(&t, m, "model_time", 0.0), 0.0, "nothing is named");
        set(&mut t, m, "model_animation", Variant::Str("walk".into()));
        set(&mut t, m, "model_speed", Variant::Float(2.0));
        step_with(&mut t, 0.5);
        assert_eq!(number(&t, m, "model_time", 0.0), 1.0);
        set(&mut t, m, "model_playing", Variant::Bool(false));
        step_with(&mut t, 0.5);
        assert_eq!(number(&t, m, "model_time", 0.0), 1.0);
    }

    #[test]
    fn a_follower_goes_along_its_path_and_turns_with_it() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let path = t.add_child(root, "Path", PATH).unwrap();
        let points = [0.0, 0.0, 10.0, 0.0, 10.0, 10.0];
        let points = points.map(Variant::Float).to_vec();
        set(&mut t, path, "points", Variant::Array(points));
        let f = t.add_child(path, "F", FOLLOW).unwrap();
        set(&mut t, f, "speed", Variant::Float(10.0));
        set(&mut t, f, "loop", Variant::Bool(false));
        let place = |t: &SceneTree| match t.property(f, "position") {
            Some(Variant::Vec2(v)) => *v,
            _ => Vec2::ZERO,
        };
        assert!(step_with(&mut t, 0.5).is_empty());
        assert_eq!(place(&t), Vec2::new(5.0, 0.0));
        assert!(step_with(&mut t, 1.0).is_empty());
        assert_eq!(place(&t), Vec2::new(10.0, 5.0));
        let turned = number(&t, f, "rotation", 0.0);
        assert!((turned - std::f64::consts::FRAC_PI_2).abs() < 1.0e-6);
        assert_eq!(step_with(&mut t, 5.0), [(f, "_path_finished")]);
        assert_eq!(place(&t), Vec2::new(10.0, 10.0));
        assert!(step_with(&mut t, 5.0).is_empty());
        set(&mut t, f, "loop", Variant::Bool(true));
        step_with(&mut t, 0.5);
        assert_eq!(place(&t), Vec2::new(5.0, 0.0));
    }

    #[test]
    fn a_dragged_camera_waits_until_the_node_leaves_its_margins() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let camera = t.add_child(root, "Cam", "Camera2D").unwrap();
        set(
            &mut t,
            camera,
            "drag_horizontal_enabled",
            Variant::Bool(true),
        );
        let view = Some((Vec2::new(-100.0, -50.0), Vec2::new(100.0, 50.0)));
        let look = |t: &mut SceneTree, x: f32| {
            set(t, camera, "position", Variant::Vec2(Vec2::new(x, 3.0)));
            step(t, 0.1, &ModelClips::default(), view, &Default::default());
            t.property(camera, "screen_center").cloned()
        };
        let at = |x: f32| Some(Variant::Vec2(Vec2::new(x, 3.0)));
        assert_eq!(look(&mut t, 0.0), at(0.0));
        // Within a fifth of half the view it stays; past it, it is pulled along.
        assert_eq!(look(&mut t, 15.0), at(0.0));
        assert_eq!(look(&mut t, 50.0), at(30.0));
        assert_eq!(look(&mut t, 0.0), at(20.0));
    }

    #[test]
    fn a_parallax_background_layer_moves_and_mirrors_over_the_screen() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let back = t.add_child(root, "Back", "ParallaxBackground").unwrap();
        let layer = t.add_child(back, "Far", "ParallaxLayer").unwrap();
        let set = |t: &mut SceneTree, k: &str, x: f32, y: f32| {
            t.set_property(layer, k, Variant::Vec2(Vec2::new(x, y)))
                .unwrap();
        };
        set(&mut t, "motion_scale", 0.5, 1.0);
        set(&mut t, "motion_mirroring", 80.0, 0.0);
        let view = Some((Vec2::new(100.0, 0.0), Vec2::new(300.0, 100.0)));
        step(
            &mut t,
            0.1,
            &ModelClips::default(),
            view,
            &Default::default(),
        );
        // Half of 100 behind, wrapped to start just before the screen.
        assert_eq!(
            t.property(layer, "position"),
            Some(&Variant::Vec2(Vec2::new(-50.0, 0.0)))
        );
        assert_eq!(
            t.property(layer, "repeat_copies"),
            Some(&Variant::Vec2(Vec2::new(3.0, 0.0)))
        );
    }

    #[test]
    fn the_scroll_limits_of_a_parallax_background_stop_its_layers() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let back = t.add_child(root, "Back", "ParallaxBackground").unwrap();
        let layer = t.add_child(back, "Far", "ParallaxLayer").unwrap();
        t.set_property(
            back,
            "scroll_limit_end",
            Variant::Vec2(Vec2::new(500.0, 0.0)),
        )
        .unwrap();
        let mut look = |least: f32| {
            let view = Some((Vec2::new(least, 0.0), Vec2::new(least + 200.0, 100.0)));
            step(
                &mut t,
                0.1,
                &ModelClips::default(),
                view,
                &Default::default(),
            );
            t.property(layer, "position").cloned()
        };
        let at = |x: f32| Some(Variant::Vec2(Vec2::new(x, 0.0)));
        assert_eq!(look(-50.0), at(0.0));
        assert_eq!(look(100.0), at(-100.0));
        assert_eq!(look(900.0), at(-300.0));
    }

    #[test]
    fn a_parallax_layer_scrolls_and_a_notifier_tells_when_it_is_seen() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let layer = t.add_child(root, "Far", "Parallax2D").unwrap();
        set(
            &mut t,
            layer,
            "scroll_scale",
            Variant::Vec2(Vec2::new(0.5, 1.0)),
        );
        set(
            &mut t,
            layer,
            "position",
            Variant::Vec2(Vec2::new(10.0, 0.0)),
        );
        let seen = t
            .add_child(root, "Seen", "VisibleOnScreenNotifier2D")
            .unwrap();
        set(
            &mut t,
            seen,
            "position",
            Variant::Vec2(Vec2::new(250.0, 50.0)),
        );
        let at = |t: &mut SceneTree, x: f32| {
            let view = Some((Vec2::new(x, 0.0), Vec2::new(x + 200.0, 100.0)));
            step(t, 0.1, &ModelClips::default(), view, &Default::default())
        };
        assert!(at(&mut t, 0.0).is_empty());
        assert_eq!(at(&mut t, 100.0), [(seen, "_screen_entered")]);
        assert_eq!(
            t.property(layer, "position"),
            Some(&Variant::Vec2(Vec2::new(60.0, 0.0)))
        );
        assert!(at(&mut t, 100.0).is_empty());
        assert_eq!(at(&mut t, 400.0), [(seen, "_screen_exited")]);
        // Carried along by itself and repeated every 80, it stays just before the view.
        set(
            &mut t,
            layer,
            "autoscroll",
            Variant::Vec2(Vec2::new(100.0, 0.0)),
        );
        set(
            &mut t,
            layer,
            "repeat_size",
            Variant::Vec2(Vec2::new(80.0, 0.0)),
        );
        at(&mut t, 0.0);
        let read = |t: &SceneTree, key: &str| t.property(layer, key).cloned();
        assert_eq!(
            read(&t, "position"),
            Some(Variant::Vec2(Vec2::new(-60.0, 0.0)))
        );
        assert_eq!(
            read(&t, "repeat_copies"),
            Some(Variant::Vec2(Vec2::new(3.0, 0.0)))
        );
    }

    #[test]
    fn a_smoothed_camera_catches_up_and_an_unsmoothed_one_is_left_alone() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let camera = t.add_child(root, "Cam", "Camera2D").unwrap();
        step_with(&mut t, 0.1);
        assert_eq!(t.property(camera, "screen_center"), None);
        t.set_property(camera, "position_smoothing_enabled", Variant::Bool(true))
            .unwrap();
        step_with(&mut t, 0.1);
        t.set_property(camera, "position", Variant::Vec2(Vec2::new(100.0, 0.0)))
            .unwrap();
        step_with(&mut t, 0.1);
        assert_eq!(
            t.property(camera, "screen_center"),
            Some(&Variant::Vec2(Vec2::new(50.0, 0.0)))
        );
        step_with(&mut t, 10.0);
        assert_eq!(
            t.property(camera, "screen_center"),
            Some(&Variant::Vec2(Vec2::new(100.0, 0.0)))
        );
    }

    #[test]
    fn a_camera_turns_little_by_little_and_the_short_way() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let camera = t.add_child(t.root(), "Cam", "Camera2D").unwrap();
        set(
            &mut t,
            camera,
            "rotation_smoothing_enabled",
            Variant::Bool(true),
        );
        set(&mut t, camera, "rotation", Variant::Float(3.0));
        step_with(&mut t, 0.1);
        // One that does not turn with its node has nothing to smooth.
        assert_eq!(t.property(camera, "screen_rotation"), None);
        set(&mut t, camera, "ignore_rotation", Variant::Bool(false));
        step_with(&mut t, 0.1);
        let turn = |t: &SceneTree| number(t, camera, "screen_rotation", 9.0);
        assert!((turn(&t) - 3.0).abs() < 1e-4);
        set(&mut t, camera, "rotation", Variant::Float(-3.0));
        step_with(&mut t, 0.1);
        let half = 3.0 + (TAU - 6.0) / 2.0;
        assert!((turn(&t) - half).abs() < 1e-4, "{}", turn(&t));
        set(
            &mut t,
            camera,
            "rotation_smoothing_enabled",
            Variant::Bool(false),
        );
        step_with(&mut t, 0.1);
        assert!((turn(&t) + 3.0).abs() < 1e-4);
    }

    #[test]
    fn a_smoothed_camera_may_ease_into_its_limits() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let camera = t.add_child(t.root(), "Cam", "Camera2D").unwrap();
        set(
            &mut t,
            camera,
            "position_smoothing_enabled",
            Variant::Bool(true),
        );
        set(&mut t, camera, "limit_right", Variant::Int(300));
        set(
            &mut t,
            camera,
            "position",
            Variant::Vec2(Vec2::new(900.0, 0.0)),
        );
        let view = Some((Vec2::new(0.0, 0.0), Vec2::new(200.0, 100.0)));
        let go = |t: &mut SceneTree| {
            step(t, 1.0, &ModelClips::default(), view, &Default::default());
            point(t, camera, "screen_center").unwrap().x
        };
        assert_eq!(go(&mut t), 900.0);
        set(&mut t, camera, "limit_smoothed", Variant::Bool(true));
        assert_eq!(go(&mut t), 200.0);
    }

    #[test]
    fn a_follower_goes_by_part_of_the_way_as_well_as_by_distance() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let path = t.add_child(t.root(), "P", "Path2D").unwrap();
        let line = [Vec2::new(0.0, 0.0), Vec2::new(200.0, 0.0)];
        let line = line.map(Variant::Vec2).to_vec();
        set(&mut t, path, "points", Variant::Array(line));
        let car = t.add_child(path, "Car", FOLLOW).unwrap();
        set(&mut t, car, "progress_ratio", Variant::Float(0.25));
        step_with(&mut t, 0.1);
        let x = |t: &SceneTree| point(t, car, "position").unwrap().x;
        assert_eq!(x(&t), 50.0);
        // The one that was written last says where it is.
        set(&mut t, car, "progress", Variant::Float(100.0));
        step_with(&mut t, 0.1);
        assert_eq!(x(&t), 100.0);
        assert_eq!(number(&t, car, "progress_ratio", 0.0), 0.5);
        set(&mut t, car, "speed", Variant::Float(100.0));
        step_with(&mut t, 0.5);
        assert_eq!(number(&t, car, "progress_ratio", 0.0), 0.75);
        // All the way is the end even when it loops.
        set(&mut t, car, "speed", Variant::Float(0.0));
        set(&mut t, car, "progress_ratio", Variant::Float(1.0));
        step_with(&mut t, 0.1);
        assert_eq!(x(&t), 200.0);
    }

    #[test]
    fn a_follower_and_a_camera_keep_their_offsets() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let path = t.add_child(t.root(), "P", "Path2D").unwrap();
        let line = [Vec2::new(0.0, 0.0), Vec2::new(0.0, 100.0)];
        let line = line.map(Variant::Vec2).to_vec();
        set(&mut t, path, "points", Variant::Array(line));
        let car = t.add_child(path, "Car", FOLLOW).unwrap();
        set(&mut t, car, "progress", Variant::Float(10.0));
        set(&mut t, car, "h_offset", Variant::Float(5.0));
        set(&mut t, car, "v_offset", Variant::Float(2.0));
        step_with(&mut t, 0.0);
        let at = point(&t, car, "position").unwrap();
        assert!(
            (at.x + 2.0).abs() < 1e-4 && (at.y - 15.0).abs() < 1e-4,
            "{at:?}"
        );

        let camera = t.add_child(t.root(), "Cam", "Camera2D").unwrap();
        set(
            &mut t,
            camera,
            "drag_horizontal_offset",
            Variant::Float(-0.5),
        );
        let view = Some((Vec2::new(0.0, 0.0), Vec2::new(200.0, 100.0)));
        step(
            &mut t,
            0.1,
            &ModelClips::default(),
            view,
            &Default::default(),
        );
        assert_eq!(
            point(&t, camera, "screen_center"),
            Some(Vec2::new(-10.0, 0.0))
        );
        set(
            &mut t,
            camera,
            "drag_horizontal_offset",
            Variant::Float(0.0),
        );
        step(
            &mut t,
            0.1,
            &ModelClips::default(),
            view,
            &Default::default(),
        );
        assert_eq!(point(&t, camera, "screen_center"), Some(Vec2::ZERO));
    }

    #[test]
    fn a_sprite_in_space_animates_like_a_flat_one() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let root = t.root();
        let s = t.add_child(root, "S", SPRITE_3D).unwrap();
        set(&mut t, s, "hframes", Variant::Int(4));
        step(
            &mut t,
            0.25,
            &ModelClips::default(),
            None,
            &Default::default(),
        );
        assert_eq!(t.property(s, "frame"), Some(&Variant::Int(2)));
    }

    #[test]
    fn a_named_run_plays_and_changing_it_starts_the_new_one() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let s = t.add_child(root, "S", SPRITE).unwrap();
        let run = |first, last, again| {
            Variant::Dict(BTreeMap::from([
                ("first".to_string(), Variant::Int(first)),
                ("last".to_string(), Variant::Int(last)),
                ("fps".to_string(), Variant::Float(10.0)),
                ("loop".to_string(), Variant::Bool(again)),
            ]))
        };
        set(&mut t, s, "hframes", Variant::Int(8));
        set(
            &mut t,
            s,
            "animations",
            Variant::Dict(BTreeMap::from([
                ("walk".to_string(), run(0, 3, true)),
                ("die".to_string(), run(4, 5, false)),
            ])),
        );
        set(&mut t, s, "animation", Variant::Str("walk".into()));
        animate(&mut t, s, 0.25);
        assert_eq!(t.property(s, "frame"), Some(&Variant::Int(2)));
        set(&mut t, s, "animation", Variant::Str("die".into()));
        animate(&mut t, s, 0.05);
        assert_eq!(t.property(s, "frame"), Some(&Variant::Int(4)));
        assert!(animate(&mut t, s, 1.0), "it ends");
        assert_eq!(t.property(s, "frame"), Some(&Variant::Int(5)));
        set(&mut t, s, "animation", Variant::Str("walk".into()));
        animate(&mut t, s, 0.0);
        assert_eq!(t.property(s, "playing"), Some(&Variant::Bool(true)));
        assert_eq!(t.property(s, "frame"), Some(&Variant::Int(0)));
    }

    #[test]
    fn a_follower_travels_a_path_in_space_facing_ahead() {
        let mut tree = SceneTree::new("Root", "Node3D").unwrap();
        let root = tree.root();
        let path = tree.add_child(root, "Way", "Path3D").unwrap();
        let points = [
            Vec3::ZERO,
            Vec3::new(4.0, 0.0, 0.0),
            Vec3::new(4.0, 0.0, 4.0),
        ];
        let points = points.map(Variant::Vec3).to_vec();
        tree.set_property(path, "points", Variant::Array(points))
            .unwrap();
        let car = tree.add_child(path, "Car", "PathFollow3D").unwrap();
        tree.set_property(car, "speed", Variant::Float(1.0))
            .unwrap();
        tree.set_property(car, "loop", Variant::Bool(false))
            .unwrap();
        assert!(!follow_3d(&mut tree, car, 2.0));
        let Some(Variant::Vec3(at)) = tree.property(car, "position") else {
            panic!("no place");
        };
        assert!((*at - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-4);
        let Some(Variant::Vec3(turn)) = tree.property(car, "rotation") else {
            panic!("no turn");
        };
        let ahead = Quat::from_euler(*turn).unwrap().rotate(-Vec3::Z);
        assert!((ahead - Vec3::X).length() < 1e-4, "{ahead:?}");
        assert!(follow_3d(&mut tree, car, 60.0));
        let Some(Variant::Vec3(at)) = tree.property(car, "position") else {
            panic!("no place");
        };
        assert!((*at - Vec3::new(4.0, 0.0, 4.0)).length() < 1e-4);
    }

    #[test]
    fn an_enabler_stops_its_node_out_of_view_and_wakes_it() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let enemy = t.add_child(root, "Enemy", "Node2D").unwrap();
        let seen = t
            .add_child(enemy, "Seen", "VisibleOnScreenEnabler2D")
            .unwrap();
        set(
            &mut t,
            enemy,
            "position",
            Variant::Vec2(Vec2::new(500.0, 0.0)),
        );
        let at = |t: &mut SceneTree, x: f32| {
            let view = Some((Vec2::new(x, 0.0), Vec2::new(x + 200.0, 100.0)));
            let still = crate::pause::stopped(t, false);
            step(t, 0.1, &ModelClips::default(), view, &still)
        };
        let mode = |t: &SceneTree| t.property(enemy, "process_mode").cloned();
        assert!(at(&mut t, 0.0).is_empty());
        assert_eq!(mode(&t), Some(Variant::Int(4)));
        assert_eq!(at(&mut t, 400.0), [(seen, "_screen_entered")]);
        assert_eq!(mode(&t), Some(Variant::Int(0)));
    }
}
