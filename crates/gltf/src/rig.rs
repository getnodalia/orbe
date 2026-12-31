// SPDX-License-Identifier: MIT
//! The model's node tree and its animations: how each part moves away from its rest pose.
//!
//! The geometry of a [`crate::Part`] is placed where the node tree rests. To show a moment of an
//! animation, [`Rig::pose`] gives for every node the transform that carries its rest placement to
//! its animated one, to be applied on top of the part.

use crate::access::{index, numbers};
use crate::GltfError;
use orbe_math::{Mat4, Quat, Vec3};
use serde_json::Value;

mod borrow;
mod reach;
pub use borrow::Borrowed;
pub use reach::{Aim, End, Reach};

/// Most channels all the animations of a model may have together.
const MAX_CHANNELS: usize = 16_384;
/// Most keys all the channels may have together.
const MAX_KEYS: usize = 1 << 21;

/// Where a node rests, relative to its parent.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rest {
    translation: Vec3,
    rotation: Quat,
    scale: Vec3,
    /// A node given as a matrix, which the format does not allow to be animated.
    matrix: Option<Mat4>,
}

impl Rest {
    fn local(&self) -> Mat4 {
        self.matrix.unwrap_or_else(|| {
            Mat4::from_translation(self.translation)
                * Mat4::from_quat(self.rotation)
                * Mat4::from_scale(self.scale)
        })
    }

    /// A `share` of the way to another placement.
    fn toward(&self, to: &Rest, share: f32) -> Rest {
        Rest {
            translation: towards(self.translation, to.translation, share),
            scale: towards(self.scale, to.scale, share),
            rotation: self.rotation.slerp(to.rotation, share),
            matrix: self.matrix,
        }
    }

    /// Moved, turned and sized a `share` of what it takes to go from one placement to another, all
    /// of it as its parent sees it.
    fn with(&self, from: &Rest, to: &Rest, share: f32) -> Rest {
        let turn = to.rotation * from.rotation.conjugate();
        let turn = Quat::IDENTITY.slerp(turn, share);
        let sized = |now: f32, from: f32, to: f32| {
            let times = to / from;
            if times.is_finite() {
                now * (1.0 + (times - 1.0) * share)
            } else {
                now
            }
        };
        let (now, a, b) = (self.scale, from.scale, to.scale);
        let rotation = turn * self.rotation;
        Rest {
            translation: self.translation + (to.translation - from.translation) * share,
            scale: Vec3::new(
                sized(now.x, a.x, b.x),
                sized(now.y, a.y, b.y),
                sized(now.z, a.z, b.z),
            ),
            rotation: rotation.normalized().unwrap_or(self.rotation),
            matrix: self.matrix,
        }
    }
}

/// Which part of a node's transform a channel moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Path {
    Translation,
    Rotation,
    Scale,
}

/// How values between two keys are found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Between {
    Step,
    Linear,
    /// Each key holds three values: incoming tangent, value, outgoing tangent.
    Cubic,
}

#[derive(Clone, Debug, PartialEq)]
struct Channel {
    node: usize,
    path: Path,
    between: Between,
    times: Vec<f32>,
    values: Vec<[f32; 4]>,
}

/// One animation of a model.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// Its name in the file, or `animation N` when it has none.
    pub name: String,
    /// Time of its last key, in seconds.
    pub duration: f32,
    channels: Vec<Channel>,
    shapes: Vec<Shapes>,
}

/// How the weights of one node's shape keys change.
#[derive(Clone, Debug, PartialEq)]
struct Shapes {
    node: usize,
    between: Between,
    times: Vec<f32>,
    /// `width` weights for each key, three times that for a spline.
    values: Vec<f32>,
    width: usize,
}

impl Shapes {
    /// The weights at `time`: the first key before it starts, the last after it ends.
    fn sample(&self, time: f32) -> Vec<f32> {
        let stride = if self.between == Between::Cubic { 3 } else { 1 };
        let middle = usize::from(self.between == Between::Cubic);
        let value = |key: usize, part: usize, i: usize| {
            self.values
                .get((key * stride + part) * self.width + i)
                .copied()
                .unwrap_or(0.0)
        };
        let after = self.times.partition_point(|&t| t <= time);
        let key = after.saturating_sub(1);
        let span = self.times.get(key).zip(self.times.get(after));
        (0..self.width)
            .map(|i| {
                let a = value(key, middle, i);
                let (Some((&start, &end)), true) = (span, after > 0) else {
                    return a;
                };
                let gap = end - start;
                let at = if gap > 0.0 { (time - start) / gap } else { 0.0 };
                let b = value(after, middle, i);
                match self.between {
                    Between::Step => a,
                    Between::Linear => a + (b - a) * at,
                    Between::Cubic => {
                        let [wa, wo, wb, wi] = weights(at);
                        wa * a
                            + wo * gap * value(key, 2, i)
                            + wb * b
                            + wi * gap * value(after, 0, i)
                    }
                }
            })
            .collect()
    }
}

/// The node tree of a model and what moves it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rig {
    rest: Vec<Rest>,
    names: Vec<String>,
    parent: Vec<Option<usize>>,
    /// Every node after its parent.
    order: Vec<usize>,
    /// The animations.
    pub clips: Vec<Clip>,
}

fn weights(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        2.0 * t3 - 3.0 * t2 + 1.0,
        t3 - 2.0 * t2 + t,
        -2.0 * t3 + 3.0 * t2,
        t3 - t2,
    ]
}

fn quat(v: [f32; 4]) -> Quat {
    let [x, y, z, w] = v;
    Quat { x, y, z, w }.normalized().unwrap_or(Quat::IDENTITY)
}

impl Clip {
    /// Where in the clip `time` falls.
    fn moment(&self, time: f32, looping: bool) -> f32 {
        if !time.is_finite() {
            0.0
        } else if looping && self.duration > 0.0 {
            time.rem_euclid(self.duration)
        } else {
            time.clamp(0.0, self.duration.max(0.0))
        }
    }

    /// Takes the nodes `moves` picks `share` of the way from where they are to where the clip has
    /// them at `time`. What the clip does not move stays.
    fn apply(&self, posed: &mut [Rest], time: f32, share: f32, moves: impl Fn(usize) -> bool) {
        for channel in self.channels.iter().filter(|c| moves(c.node)) {
            let (Some(value), Some(node)) = (channel.sample(time), posed.get_mut(channel.node))
            else {
                continue;
            };
            let [x, y, z, _] = value;
            let to = Vec3::new(x, y, z);
            match channel.path {
                Path::Translation => node.translation = towards(node.translation, to, share),
                Path::Scale => node.scale = towards(node.scale, to, share),
                Path::Rotation if share >= 1.0 => node.rotation = quat(value),
                Path::Rotation => node.rotation = node.rotation.slerp(quat(value), share),
            }
        }
    }
}

/// What a model plays: a clip, and perhaps others mixed in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Play<'a> {
    /// The clip.
    pub name: &'a str,
    /// Seconds into it.
    pub time: f32,
    /// Whether it starts again after its end.
    pub looping: bool,
    /// Other clips and how much of each shows, from `0` to `1`; the first has what they leave. They
    /// go through their animations together, however long each is, so the feet of a walk and a run
    /// meet the ground at once.
    pub with: &'a [(&'a str, f32)],
}

/// A clip on top of what a model plays, such as a wave of the arm while it walks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Over<'a> {
    /// The clip.
    pub name: &'a str,
    /// Seconds into it.
    pub time: f32,
    /// Whether it starts again after its end.
    pub looping: bool,
    /// How much of it shows, from `0` to `1`.
    pub weight: f32,
    /// The node it moves, with all that hangs from it; the whole model without one.
    pub from: Option<&'a str>,
    /// Counted from here, its movement is added to what the model does, such as a breath or a lean
    /// that a walk keeps under it. Without one it takes the place of what the model does.
    pub adds: Option<Since>,
}

/// Where the movement of a clip that is added to others is counted from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Since {
    /// How the clip itself begins, for one that moves, such as a breath.
    Start,
    /// How the model stands with no animation, for one that holds a pose, such as a lean.
    Rest,
}

/// The node whose way over the ground is not shown, as it is what carries the whole model along.
/// Its ups and downs still show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Root<'a> {
    /// The node, often a bone called `root` or `hips`.
    pub name: &'a str,
    /// Whether the way it turns carries the model too.
    pub turns: bool,
}

/// How a model looks at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// Where every node is.
    pub worlds: Vec<Mat4>,
    /// The shape key weights that are set, by node. The others keep those of the file.
    pub weights: Vec<(usize, Vec<f32>)>,
}

fn part(share: f32) -> f32 {
    if share.is_finite() {
        share.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

fn towards(from: Vec3, to: Vec3, share: f32) -> Vec3 {
    if share >= 1.0 {
        to
    } else {
        from + (to - from) * share
    }
}

fn between_rests(mut from: Vec<Rest>, to: &[Rest], share: f32) -> Vec<Rest> {
    for (node, to) in from.iter_mut().zip(to) {
        *node = node.toward(to, share);
    }
    from
}

type Weights = Vec<(usize, Vec<f32>)>;

/// The weights part way from one set to the other. A node only one of them sets fades with it.
fn between_weights(from: Weights, to: Weights, share: f32) -> Weights {
    let mut out: Weights = from
        .into_iter()
        .map(|(node, mut keys)| {
            if !to.iter().any(|(n, _)| *n == node) {
                keys.iter_mut().for_each(|k| *k *= 1.0 - share);
            }
            (node, keys)
        })
        .collect();
    for (node, keys) in &to {
        lay_weights(&mut out, *node, keys, share);
    }
    out
}

/// Takes the weights of `node` in `all` a `share` of the way to `keys`, from nothing when it has
/// none there.
fn lay_weights(all: &mut Weights, node: usize, keys: &[f32], share: f32) {
    let at = match all.iter().position(|(n, _)| *n == node) {
        Some(at) => at,
        None => {
            all.push((node, vec![0.0; keys.len()]));
            all.len() - 1
        }
    };
    if let Some((_, now)) = all.get_mut(at) {
        for (now, to) in now.iter_mut().zip(keys) {
            *now += (to - *now) * share;
        }
    }
}

impl Channel {
    /// The value at `time`: the first key before it starts, the last after it ends.
    fn sample(&self, time: f32) -> Option<[f32; 4]> {
        let stride = if self.between == Between::Cubic { 3 } else { 1 };
        let middle = usize::from(self.between == Between::Cubic);
        let value = |key: usize, part: usize| self.values.get(key * stride + part).copied();
        let after = self.times.partition_point(|&t| t <= time);
        if after == 0 {
            return value(0, middle);
        }
        let key = after - 1;
        let (Some(&start), Some(&end)) = (self.times.get(key), self.times.get(after)) else {
            return value(key, middle);
        };
        let gap = end - start;
        let at = if gap > 0.0 { (time - start) / gap } else { 0.0 };
        let (a, b) = (value(key, middle)?, value(after, middle)?);
        Some(match self.between {
            Between::Step => a,
            Between::Linear if self.path == Path::Rotation => {
                let q = quat(a).slerp(quat(b), at);
                [q.x, q.y, q.z, q.w]
            }
            Between::Linear => std::array::from_fn(|i| {
                let (a, b) = (
                    a.get(i).copied().unwrap_or(0.0),
                    b.get(i).copied().unwrap_or(0.0),
                );
                a + (b - a) * at
            }),
            Between::Cubic => {
                let (out, into) = (value(key, 2)?, value(after, 0)?);
                let [wa, wo, wb, wi] = weights(at);
                std::array::from_fn(|i| {
                    let get = |v: &[f32; 4]| v.get(i).copied().unwrap_or(0.0);
                    wa * get(&a) + wo * gap * get(&out) + wb * get(&b) + wi * gap * get(&into)
                })
            }
        })
    }
}

impl Rig {
    /// The first node the file calls `name`, which is how a bone is asked for.
    pub fn node_named(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    /// The names of its nodes, bones included, as the file gives them.
    pub fn node_names(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(String::as_str)
    }

    /// The animation called `name`.
    pub fn clip(&self, name: &str) -> Option<&Clip> {
        self.clips.iter().find(|c| c.name == name)
    }

    fn worlds(&self, rest: &[Rest]) -> Vec<Mat4> {
        let mut out = vec![Mat4::IDENTITY; rest.len()];
        for &n in &self.order {
            let Some(r) = rest.get(n) else { continue };
            let parent = self
                .parent
                .get(n)
                .copied()
                .flatten()
                .and_then(|p| out.get(p).copied())
                .unwrap_or(Mat4::IDENTITY);
            if let Some(slot) = out.get_mut(n) {
                *slot = parent * r.local();
            }
        }
        out
    }

    /// Where every node is at rest.
    pub fn rest_worlds(&self) -> Vec<Mat4> {
        self.worlds(&self.rest)
    }

    /// Where every node is when the clip `name` is at `time` seconds. A looping clip starts again
    /// after its end; another holds its last key. `None` when there is no such clip.
    pub fn worlds_at(&self, name: &str, time: f32, looping: bool) -> Option<Vec<Mat4>> {
        Some(self.worlds(&self.posed(name, time, looping, None)?))
    }

    /// How the model looks while `now` plays: `before` is what it is still changing from and how
    /// far the change has got (`0` to `1`), and `over` moves some of it on top of all that.
    /// With a `root` the model stays where it is while its animations walk. `None` when nothing
    /// named is in the model.
    pub fn look(
        &self,
        now: &Play<'_>,
        before: Option<(&Play<'_>, f32)>,
        over: Option<&Over<'_>>,
        root: Option<&Root<'_>>,
    ) -> Option<Look> {
        let root = root.and_then(|r| Some((self.node_named(r.name)?, r.turns)));
        let over = over.and_then(|o| Some((o, self.clip(o.name)?)));
        let (mut posed, mut weights) = match self.mixed(now, root) {
            Some(mixed) => mixed,
            None => {
                over?;
                (self.rest.clone(), Vec::new())
            }
        };
        if let Some((before, share)) = before {
            if let Some((old, old_weights)) = self.mixed(before, root) {
                posed = between_rests(old, &posed, part(share));
                weights = between_weights(old_weights, weights, part(share));
            }
        }
        if let Some((over, clip)) = over {
            let share = part(over.weight);
            let time = clip.moment(over.time, over.looping);
            let moves = self.under(over.from);
            let moves = |n: usize| moves.get(n).copied().unwrap_or(false);
            if let Some(since) = over.adds {
                self.add(&mut posed, &mut weights, over, since, root, moves);
                return Some(Look {
                    worlds: self.worlds(&posed),
                    weights,
                });
            }
            // What carries the model goes to where the clip has it once its own way is taken off.
            let held = root
                .map(|(n, _)| n)
                .filter(|&n| moves(n) && clip.channels.iter().any(|c| c.node == n))
                .and_then(|n| {
                    let there = *self
                        .posed(over.name, over.time, over.looping, root)?
                        .get(n)?;
                    Some((n, posed.get(n)?.toward(&there, share)))
                });
            clip.apply(&mut posed, time, share, moves);
            if let Some((n, held)) = held {
                if let Some(node) = posed.get_mut(n) {
                    *node = held;
                }
            }
            for shapes in &clip.shapes {
                if share > 0.0 && moves(shapes.node) {
                    lay_weights(&mut weights, shapes.node, &shapes.sample(time), share);
                }
            }
        }
        Some(Look {
            worlds: self.worlds(&posed),
            weights,
        })
    }

    /// Adds how far the clip of `over` has gone since it began, or from the model at rest, to the
    /// nodes and shape keys it moves.
    fn add(
        &self,
        posed: &mut [Rest],
        weights: &mut Weights,
        over: &Over<'_>,
        since: Since,
        root: Option<(usize, bool)>,
        moves: impl Fn(usize) -> bool,
    ) {
        let (Some(clip), share) = (self.clip(over.name), part(over.weight)) else {
            return;
        };
        let Some(now) = self.posed(over.name, over.time, over.looping, root) else {
            return;
        };
        let start = match since {
            Since::Start => self.posed(over.name, 0.0, false, root),
            Since::Rest => None,
        };
        let start = start.as_ref().unwrap_or(&self.rest);
        // A node may have a channel for each of its place, turn and size, and is moved once.
        let mut moved = vec![false; posed.len()];
        for channel in clip.channels.iter().filter(|c| moves(c.node)) {
            if let Some(slot) = moved.get_mut(channel.node) {
                *slot = true;
            }
        }
        let ends = start.iter().zip(&now).zip(moved);
        for (node, ((from, to), _)) in posed.iter_mut().zip(ends).filter(|(_, (_, m))| *m) {
            *node = node.with(from, to, share);
        }
        let time = clip.moment(over.time, over.looping);
        for shapes in clip.shapes.iter().filter(|s| moves(s.node)) {
            let mut keys = shapes.sample(time);
            if since == Since::Start {
                for (key, first) in keys.iter_mut().zip(shapes.sample(0.0)) {
                    *key -= first;
                }
            }
            let set = weights.iter().find(|(n, _)| *n == shapes.node);
            if let Some((_, set)) = set {
                for (key, set) in keys.iter_mut().zip(set) {
                    *key += set;
                }
            }
            if share > 0.0 {
                lay_weights(weights, shapes.node, &keys, share);
            }
        }
    }

    /// Which nodes hang from the one called `from`, itself included: every one without a name, and
    /// none when the model has no such node.
    fn under(&self, from: Option<&str>) -> Vec<bool> {
        let Some(name) = from.filter(|name| !name.is_empty()) else {
            return vec![true; self.rest.len()];
        };
        let mut out = vec![false; self.rest.len()];
        let top = self.node_named(name);
        for &n in &self.order {
            let parent = self.parent.get(n).copied().flatten();
            let held = parent.and_then(|p| out.get(p)).copied().unwrap_or(false);
            if let Some(slot) = out.get_mut(n) {
                *slot = held || Some(n) == top;
            }
        }
        out
    }

    /// The nodes and shape keys while `play` plays, all of its clips in step.
    fn mixed(&self, play: &Play<'_>, root: Option<(usize, bool)>) -> Option<(Vec<Rest>, Weights)> {
        let clip = self.clip(play.name)?;
        let mut posed = self.posed(play.name, play.time, play.looping, root)?;
        let mut weights = self.weights_at(play.name, play.time, play.looping);
        let others = || {
            let heard = play.with.iter().map(|(name, share)| (name, part(*share)));
            heard
                .filter(|(_, share)| *share > 0.0)
                .filter_map(|(name, share)| Some((self.clip(name)?, share)))
        };
        // Each comes in over all those before it, by its part of what they are together.
        let mut so_far = (1.0 - others().map(|(_, share)| share).sum::<f32>()).max(0.0);
        for (other, share) in others() {
            so_far += share;
            let share = part(share / so_far);
            let time = if clip.duration > 0.0 {
                clip.moment(play.time, play.looping) / clip.duration * other.duration
            } else {
                play.time
            };
            let there = self.posed(&other.name, time, false, root)?;
            let there_weights = self.weights_at(&other.name, time, false);
            posed = between_rests(posed, &there, share);
            weights = between_weights(weights, there_weights, share);
        }
        Some((posed, weights))
    }

    /// Every node's own placement while the clip `name` is at `time`, without the way the node
    /// `root` has gone since the clip began, nor how it has turned when that counts too.
    fn posed(
        &self,
        name: &str,
        time: f32,
        looping: bool,
        root: Option<(usize, bool)>,
    ) -> Option<Vec<Rest>> {
        let clip = self.clip(name)?;
        let time = clip.moment(time, looping);
        let mut posed = self.rest.clone();
        clip.apply(&mut posed, time, 1.0, |_| true);
        if let Some((n, turns)) = root {
            self.hold(&mut posed, clip, n, turns);
        }
        Some(posed)
    }

    /// Takes the node `n` of `posed` back to where it was over the ground when `clip` began.
    fn hold(&self, posed: &mut [Rest], clip: &Clip, n: usize, turns: bool) {
        let worlds = self.worlds(posed);
        let carried = self.carried_by(clip, n, turns, &worlds);
        let parent = self
            .parent
            .get(n)
            .copied()
            .flatten()
            .and_then(|p| worlds.get(p).copied())
            .unwrap_or(Mat4::IDENTITY);
        let (Some(back), Some(up), Some(node)) = (
            carried.and_then(|c| c.inverse()),
            parent.inverse(),
            posed.get_mut(n),
        ) else {
            return;
        };
        let place = back.transform_point(parent.transform_point(node.translation));
        node.translation = up.transform_point(place);
        let [x, y, ..] = parent.axes();
        if let (true, Some(under), Some(turn)) = (
            turns,
            Quat::from_axes(x, y),
            Quat::from_axes(back.transform_vector(Vec3::X), Vec3::Y),
        ) {
            node.rotation = under.conjugate() * turn * under * node.rotation;
        }
    }

    /// How the node `root` has been carried over the ground (along x and z, and around y when it
    /// turns) from the start of the clip `name` to `time` seconds into it, in the space of the
    /// model. `None` when either is not in it.
    pub fn carried(&self, name: &str, root: &Root<'_>, time: f32) -> Option<Mat4> {
        let (clip, n) = (self.clip(name)?, self.node_named(root.name)?);
        let now = self.worlds(&self.posed(name, time, false, None)?);
        self.carried_by(clip, n, root.turns, &now)
    }

    fn carried_by(&self, clip: &Clip, n: usize, turns: bool, now: &[Mat4]) -> Option<Mat4> {
        let mut first = self.rest.clone();
        clip.apply(&mut first, 0.0, 1.0, |_| true);
        let first = *self.worlds(&first).get(n)?;
        let now = *now.get(n)?;
        let ground = |m: &Mat4| {
            let at = m.transform_point(Vec3::ZERO);
            Vec3::new(at.x, 0.0, at.z)
        };
        let ahead = first
            .inverse()
            .filter(|_| turns)
            .map(|back| (now * back).transform_vector(Vec3::Z));
        let turn = ahead
            .and_then(|z| Quat::from_axis_angle(Vec3::Y, z.x.atan2(z.z)))
            .unwrap_or(Quat::IDENTITY);
        Some(
            Mat4::from_translation(ground(&now))
                * Mat4::from_quat(turn)
                * Mat4::from_translation(ground(&first) * -1.0),
        )
    }

    /// The shape key weights the clip `name` sets at `time` seconds, by node. Nodes the clip
    /// does not move keep the weights of the file.
    pub fn weights_at(&self, name: &str, time: f32, looping: bool) -> Vec<(usize, Vec<f32>)> {
        let Some(clip) = self.clip(name) else {
            return Vec::new();
        };
        let time = clip.moment(time, looping);
        clip.shapes
            .iter()
            .map(|s| (s.node, s.sample(time)))
            .collect()
    }

    /// For every node, the transform from its rest placement to where [`Rig::worlds_at`] has it.
    pub fn pose(&self, name: &str, time: f32, looping: bool) -> Option<Vec<Mat4>> {
        Some(self.moved_from(self.worlds_at(name, time, looping)?))
    }

    /// For every node, the transform from its rest placement to where `now` has it.
    pub fn moved_from(&self, now: Vec<Mat4>) -> Vec<Mat4> {
        self.rest_worlds()
            .iter()
            .zip(now)
            .map(|(rest, now)| rest.inverse().map_or(Mat4::IDENTITY, |back| now * back))
            .collect()
    }
}

fn floats<const N: usize>(v: &Value, key: &str) -> Option<[f32; N]> {
    let list = v.get(key)?.as_array()?;
    if list.len() != N {
        return None;
    }
    let mut out = [0.0; N];
    for (to, from) in out.iter_mut().zip(list) {
        *to = from.as_f64().filter(|v| v.is_finite())? as f32;
    }
    Some(out)
}

fn rest(node: &Value) -> Rest {
    let matrix = floats::<16>(node, "matrix").map(|m| {
        let mut out = Mat4::IDENTITY;
        for (col, from) in out.cols.iter_mut().zip(m.as_chunks::<4>().0) {
            for (to, v) in col.iter_mut().zip(from) {
                *to = *v;
            }
        }
        out
    });
    let [tx, ty, tz] = floats::<3>(node, "translation").unwrap_or([0.0; 3]);
    let [sx, sy, sz] = floats::<3>(node, "scale").unwrap_or([1.0; 3]);
    Rest {
        translation: Vec3::new(tx, ty, tz),
        rotation: quat(floats::<4>(node, "rotation").unwrap_or([0.0, 0.0, 0.0, 1.0])),
        scale: Vec3::new(sx, sy, sz),
        matrix,
    }
}

/// Reads one channel, or says why it is left out.
fn channel(
    doc: &Value,
    buffers: &[Vec<u8>],
    animation: &Value,
    channel: &Value,
    nodes: usize,
) -> Result<Option<Channel>, GltfError> {
    let Some(target) = channel.get("target") else {
        return Ok(None);
    };
    let Some(node) = index(target, "node").filter(|&n| n < nodes) else {
        return Ok(None);
    };
    let (path, width) = match target.get("path").and_then(Value::as_str) {
        Some("translation") => (Path::Translation, 3),
        Some("rotation") => (Path::Rotation, 4),
        Some("scale") => (Path::Scale, 3),
        _ => return Ok(None),
    };
    let Some(sampler) = index(channel, "sampler").and_then(|i| animation.get("samplers")?.get(i))
    else {
        return Ok(None);
    };
    let between = between(sampler);
    let (Some(input), Some(output)) = (index(sampler, "input"), index(sampler, "output")) else {
        return Ok(None);
    };
    let times = key_times(doc, buffers, input)?;
    let values: Vec<[f32; 4]> = numbers(doc, buffers, output, width)?
        .chunks_exact(width)
        .map(|c| std::array::from_fn(|i| c.get(i).map_or(0.0, |v| *v as f32)))
        .collect();
    let each = if between == Between::Cubic { 3 } else { 1 };
    if times.is_empty()
        || Some(values.len()) != times.len().checked_mul(each)
        || !values.iter().flatten().all(|v| v.is_finite())
    {
        return Ok(None);
    }
    Ok(Some(Channel {
        node,
        path,
        between,
        times,
        values,
    }))
}

/// Reads one channel of shape key weights, or says why it is left out.
fn shapes(
    doc: &Value,
    buffers: &[Vec<u8>],
    animation: &Value,
    channel: &Value,
    nodes: usize,
) -> Result<Option<Shapes>, GltfError> {
    let target = channel.get("target");
    if target.and_then(|t| t.get("path")?.as_str()) != Some("weights") {
        return Ok(None);
    }
    let Some(node) = target.and_then(|t| index(t, "node")).filter(|&n| n < nodes) else {
        return Ok(None);
    };
    let Some(sampler) = index(channel, "sampler").and_then(|i| animation.get("samplers")?.get(i))
    else {
        return Ok(None);
    };
    let between = between(sampler);
    let (Some(input), Some(output)) = (index(sampler, "input"), index(sampler, "output")) else {
        return Ok(None);
    };
    let times = key_times(doc, buffers, input)?;
    let values: Vec<f32> = numbers(doc, buffers, output, 1)?
        .into_iter()
        .map(|v| v as f32)
        .collect();
    let each = if between == Between::Cubic { 3 } else { 1 };
    let per_key = times.len().checked_mul(each).filter(|n| *n > 0);
    let Some(width) = per_key
        .filter(|n| values.len().is_multiple_of(*n))
        .map(|n| values.len() / n)
        .filter(|w| (1..=crate::MAX_SHAPES).contains(w))
    else {
        return Ok(None);
    };
    if !values.iter().all(|v| v.is_finite()) {
        return Ok(None);
    }
    Ok(Some(Shapes {
        node,
        between,
        times,
        values,
        width,
    }))
}

fn between(sampler: &Value) -> Between {
    match sampler.get("interpolation").and_then(Value::as_str) {
        Some("STEP") => Between::Step,
        Some("CUBICSPLINE") => Between::Cubic,
        _ => Between::Linear,
    }
}

/// The times of a channel's keys, or none when they are not in order.
fn key_times(doc: &Value, buffers: &[Vec<u8>], input: usize) -> Result<Vec<f32>, GltfError> {
    let times: Vec<f32> = numbers(doc, buffers, input, 1)?
        .into_iter()
        .map(|t| t as f32)
        .collect();
    let ordered = times.iter().all(|t| t.is_finite() && *t >= 0.0)
        && times.windows(2).all(|w| matches!(w, [a, b] if a <= b));
    Ok(if ordered { times } else { Vec::new() })
}

/// Reads the node tree and the animations; `warn` is told what was left out.
pub(crate) fn read(doc: &Value, buffers: &[Vec<u8>], warn: &mut dyn FnMut(String)) -> Rig {
    let animations: &[Value] = doc
        .get("animations")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice);
    if animations.is_empty() && doc.get("skins").is_none() {
        return Rig::default();
    }
    let nodes: &[Value] = doc
        .get("nodes")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice);
    let rests: Vec<Rest> = nodes.iter().map(rest).collect();
    let mut parent = vec![None; nodes.len()];
    let children = |n: usize| {
        nodes
            .get(n)
            .and_then(|node| node.get("children"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_u64)
            .filter_map(|c| usize::try_from(c).ok())
    };
    for n in 0..nodes.len() {
        for child in children(n) {
            if let Some(slot) = parent.get_mut(child) {
                slot.get_or_insert(n);
            }
        }
    }
    let mut order: Vec<usize> = (0..nodes.len())
        .filter(|&n| parent.get(n).is_some_and(Option::is_none))
        .collect();
    let mut next = 0;
    while let Some(&n) = order.get(next) {
        next += 1;
        order.extend(children(n).filter(|&c| parent.get(c) == Some(&Some(n))));
        // A file that lists a child twice must not grow the order without end.
        if order.len() > nodes.len() {
            break;
        }
    }
    let mut clips = Vec::new();
    let (mut channels, mut keys, mut broken) = (0usize, 0usize, false);
    for (i, animation) in animations.iter().enumerate() {
        let mut clip = Clip {
            name: animation
                .get("name")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty())
                .map_or_else(|| format!("animation {i}"), str::to_string),
            duration: 0.0,
            channels: Vec::new(),
            shapes: Vec::new(),
        };
        let list = animation.get("channels").and_then(Value::as_array);
        for c in list.into_iter().flatten() {
            if channels >= MAX_CHANNELS || keys >= MAX_KEYS {
                broken = true;
                break;
            }
            match channel(doc, buffers, animation, c, nodes.len()) {
                Ok(Some(c)) => {
                    channels += 1;
                    keys = keys.saturating_add(c.times.len());
                    clip.duration = clip.duration.max(c.times.last().copied().unwrap_or(0.0));
                    clip.channels.push(c);
                }
                Ok(None) => match shapes(doc, buffers, animation, c, nodes.len()) {
                    Ok(Some(s)) => {
                        channels += 1;
                        keys = keys.saturating_add(s.values.len());
                        clip.duration = clip.duration.max(s.times.last().copied().unwrap_or(0.0));
                        clip.shapes.push(s);
                    }
                    Ok(None) => {}
                    Err(_) => broken = true,
                },
                Err(_) => broken = true,
            }
        }
        if !clip.channels.is_empty() || !clip.shapes.is_empty() {
            clips.push(clip);
        }
    }
    if broken {
        warn("some animation channels could not be read".to_string());
    }
    Rig {
        names: nodes
            .iter()
            .map(|n| {
                n.get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            })
            .collect(),
        rest: rests,
        parent,
        order,
        clips,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_is_added_about_the_axes_of_the_parent() {
        let rest = Rest {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::new(1.0, 1.0, 0.0),
            matrix: None,
        };
        let turned = |axis, by| Quat::from_axis_angle(axis, by).unwrap();
        let quarter = std::f32::consts::FRAC_PI_2;
        // Something turned aside leans the same way as one that is not.
        let aside = Rest {
            rotation: turned(Vec3::Y, quarter),
            scale: Vec3::new(2.0, 2.0, 2.0),
            ..rest
        };
        let lean = Rest {
            rotation: turned(Vec3::X, quarter),
            scale: Vec3::new(3.0, 1.0, 1.0),
            ..rest
        };
        let both = aside.with(&rest, &lean, 1.0);
        let same = |a: Vec3, b: Vec3| assert!((a - b).length() < 1e-5, "{a:?} {b:?}");
        same(both.rotation.rotate(Vec3::Z), Vec3::X);
        same(both.rotation.rotate(Vec3::Y), Vec3::Z);
        // What had no size keeps the one it has instead of growing without end.
        same(both.scale, Vec3::new(6.0, 2.0, 2.0));
        let half = aside.with(&rest, &lean, 0.5);
        same(half.scale, Vec3::new(4.0, 2.0, 2.0));
        let eighth = std::f32::consts::FRAC_1_SQRT_2;
        same(
            half.rotation.rotate(Vec3::Y),
            Vec3::new(0.0, eighth, eighth),
        );
        let none = aside.with(&rest, &lean, 0.0);
        same(none.rotation.rotate(Vec3::Z), Vec3::X);
        assert_eq!(none.scale, aside.scale);
    }
}
