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
        Some(self.worlds(&self.posed(name, time, looping)?))
    }

    /// Part way from one clip to another: each node's move, turn and size between what the two
    /// say, `weight` of `0` being all of the first and `1` all of the second. Each clip is its
    /// name, the time in it and whether it loops.
    pub fn worlds_between(
        &self,
        from: (&str, f32, bool),
        to: (&str, f32, bool),
        weight: f32,
    ) -> Option<Vec<Mat4>> {
        let weight = if weight.is_finite() {
            weight.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let mut posed = self.posed(to.0, to.1, to.2)?;
        let Some(before) = self.posed(from.0, from.1, from.2) else {
            return Some(self.worlds(&posed));
        };
        for (node, old) in posed.iter_mut().zip(before) {
            node.translation = old.translation + (node.translation - old.translation) * weight;
            node.scale = old.scale + (node.scale - old.scale) * weight;
            node.rotation = old.rotation.slerp(node.rotation, weight);
        }
        Some(self.worlds(&posed))
    }

    /// Every node's own placement while the clip `name` is at `time`.
    fn posed(&self, name: &str, time: f32, looping: bool) -> Option<Vec<Rest>> {
        let clip = self.clip(name)?;
        let time = clip.moment(time, looping);
        let mut posed = self.rest.clone();
        for channel in &clip.channels {
            let (Some(value), Some(node)) = (channel.sample(time), posed.get_mut(channel.node))
            else {
                continue;
            };
            let [x, y, z, _] = value;
            match channel.path {
                Path::Translation => node.translation = Vec3::new(x, y, z),
                Path::Scale => node.scale = Vec3::new(x, y, z),
                Path::Rotation => node.rotation = quat(value),
            }
        }
        Some(posed)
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
