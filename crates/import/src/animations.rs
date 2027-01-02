// SPDX-License-Identifier: MIT
//! The animations an imported scene keeps as resources, as the `animations` of the player that
//! Orbe's runtime reads.
//!
//! Orbe has whole properties and three ways between two keys. What the original engine says in
//! another way is written out as keys: easing, bezier curves and turns in space become short
//! straight pieces, tracks of single components become one track of the whole value, and an
//! animation that goes back and forth becomes one that is twice as long.

use crate::bodies::{number, used, Resources};
use crate::import::SubResource;
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Quat, Vec2, Vec3};
use orbe_scene::{valid_property, Node, SceneTree};
use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};

type Dict = BTreeMap<String, Variant>;

/// Seconds between the keys of a curve that is written out.
const PIECE: f32 = 1.0 / 30.0;
/// Most keys one track may have, and most in all the animations of a scene.
const MAX_KEYS: usize = 50_000;
const MAX_ALL: usize = 2_000_000;
const MAX_TRACKS: usize = 10_000;

/// Way from one key to the next.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Step,
    /// A step that leaves the property as it is until its first key.
    Jump,
    Linear,
    Cubic,
}

/// The keys of one track, in order of time.
#[derive(Clone)]
struct Keys {
    way: Way,
    keys: Vec<Key>,
    ends: Ends,
}

/// What comes after the last key and before the first one.
#[derive(Clone, Copy, PartialEq)]
enum Ends {
    Nothing,
    /// The first and the last one: the animation starts again.
    Around,
    /// The same ones, the other way: it goes back.
    Back,
}

#[derive(Clone)]
struct Key {
    time: f32,
    value: Variant,
    /// How the way that starts here is eased: 1 is even.
    ease: f32,
    /// The handles of a bezier curve, before and after the key.
    handles: Option<[Vec2; 2]>,
}

/// What a track moves.
struct Target {
    node: String,
    property: String,
    /// One component of it.
    part: Option<usize>,
}

/// What is said and how much was written while a scene is converted.
pub(crate) struct Notes {
    pub said: Vec<String>,
    written: usize,
}

impl Notes {
    pub(crate) fn new() -> Notes {
        Notes {
            said: Vec::new(),
            written: 0,
        }
    }

    pub(crate) fn say(&mut self, note: String) {
        if !self.said.contains(&note) && self.said.len() < 1000 {
            self.said.push(note);
        }
    }
}

/// Turns the libraries of the player `h` into its `animations`.
pub(crate) fn player(
    tree: &mut SceneTree,
    h: Handle<Node>,
    resources: &Resources,
    notes: &mut Notes,
) {
    let Some(node) = tree.node(h) else { return };
    let mut found: Vec<(String, Variant)> = Vec::new();
    let mut gone = Vec::new();
    for (key, value) in node.properties() {
        if let Some(name) = key.strip_prefix("libraries/") {
            found.push((name.to_string(), value.clone()));
        } else if let (true, Variant::Dict(all)) = (key == "libraries", value) {
            found.extend(all.iter().map(|(k, v)| (k.clone(), v.clone())));
        } else {
            continue;
        }
        gone.push(key.clone());
    }
    let mut animations = Dict::new();
    for (name, value) in found {
        let Some(library) = used(&value, resources) else {
            notes.say(format!(
                "{}: the animation library `{name}` is in another file",
                node.name()
            ));
            continue;
        };
        for (own, animation) in members(library) {
            let whole = if name.is_empty() {
                own
            } else {
                format!("{name}/{own}")
            };
            match used(&animation, resources) {
                Some(a) => {
                    let made = animation_of(tree, h, &whole, a, notes);
                    animations.insert(whole, made);
                }
                None => notes.say(format!("the animation `{whole}` is in another file")),
            }
        }
    }
    for key in gone {
        tree.remove_property(h, &key);
    }
    if !animations.is_empty() {
        let _ = tree.set_property(h, "animations", Variant::Dict(animations));
    }
}

/// The animations of a library by their names.
fn members(library: &SubResource) -> Vec<(String, Variant)> {
    let mut out = Vec::new();
    for (key, value) in &library.properties {
        if let Some(name) = key.strip_prefix("_data/") {
            out.push((name.to_string(), value.clone()));
        } else if let (true, Variant::Dict(all)) = (key == "_data", value) {
            out.extend(all.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
    }
    out
}

fn float(v: &Variant) -> Option<f32> {
    number(v).map(|n| n as f32).filter(|n| n.is_finite())
}

/// The path from the parent of the player, where Orbe starts, to what `path` says from the
/// `root_node` of the player.
fn from_parent(tree: &SceneTree, player: Handle<Node>, path: &str) -> String {
    let root = match tree.property(player, "root_node") {
        Some(Variant::Str(s)) if !s.is_empty() => s.as_str(),
        _ => "..",
    };
    let own = tree.node(player).map(Node::name).unwrap_or_default();
    let base = match root.strip_prefix("..") {
        Some(rest) => rest.trim_start_matches('/').to_string(),
        None => format!("{own}/{root}"),
    };
    match (base.is_empty(), path.starts_with('/')) {
        (false, false) => format!("{base}/{path}"),
        _ => path.to_string(),
    }
}

fn animation_of(
    tree: &SceneTree,
    player: Handle<Node>,
    name: &str,
    source: &SubResource,
    notes: &mut Notes,
) -> Variant {
    let get = |key: &str| source.properties.get(key);
    let mut length = get("length").and_then(float).unwrap_or(1.0).max(0.001);
    let mode = get("loop_mode").and_then(number).unwrap_or(0.0) as i64;
    let mut tracks: Vec<(Target, Keys)> = Vec::new();
    let mut happening = Vec::new();
    for i in 0..MAX_TRACKS {
        let of = |what: &str| get(&format!("tracks/{i}/{what}"));
        let Some(Variant::Str(kind)) = of("type") else {
            break;
        };
        if of("enabled") == Some(&Variant::Bool(false)) {
            continue;
        }
        let path = match of("path") {
            Some(Variant::Dict(d)) => match d.get("$nodepath") {
                Some(Variant::Str(p)) => p.as_str(),
                _ => "",
            },
            Some(Variant::Str(p)) => p.as_str(),
            _ => "",
        };
        if matches!(kind.as_str(), "method" | "audio") {
            let node = from_parent(tree, player, path);
            let events = events_of(kind, of("keys"), (length, mode == 2), notes);
            notes.written += events.len();
            if !events.is_empty() && notes.written <= MAX_ALL {
                happening.push(Variant::Dict(Dict::from([
                    ("node".to_string(), Variant::Str(node)),
                    ("keys".to_string(), Variant::Array(events)),
                ])));
            }
            continue;
        }
        let Some(mut keys) = keys_of(kind, of("keys"), of("interp")) else {
            notes.say(format!(
                "animation `{name}`: the `{kind}` track of `{path}` was left out: Orbe cannot play it"
            ));
            continue;
        };
        // A key after the end is not a part of the animation, but a bezier curve still leads there.
        if kind != "bezier" {
            keys.keys.retain(|k| k.time <= length);
        }
        if keys.keys.is_empty() {
            continue;
        }
        if kind == "rotation_3d" && keys.way == Way::Cubic {
            notes.say(format!(
                "animation `{name}`: `{path}` turns evenly between its keys, not in a smooth curve"
            ));
        }
        let wraps = of("loop_wrap") != Some(&Variant::Bool(false));
        if kind != "bezier" && keys.way != Way::Jump && wraps {
            keys.ends = match mode {
                1 => Ends::Around,
                2 => Ends::Back,
                _ => Ends::Nothing,
            };
        }
        match target(tree, player, kind, path, &mut keys, length) {
            Ok(target) => tracks.push((target, keys)),
            Err(why) => notes.say(format!(
                "animation `{name}`: the track of `{path}` was left out: {why}"
            )),
        }
    }
    let mut out = Vec::new();
    for (target, keys) in together(tree, player, tracks, length) {
        let mut keys = fitted(keys, length);
        if mode == 2 {
            back_and_forth(&mut keys, length);
        }
        notes.written += keys.keys.len();
        if notes.written > MAX_ALL {
            notes.say(format!(
                "animation `{name}`: the scene has too many keys; the rest was left out"
            ));
            break;
        }
        out.push(written(target, keys));
    }
    out.append(&mut happening);
    if mode == 2 {
        length *= 2.0;
    }
    Variant::Dict(Dict::from([
        ("length".to_string(), Variant::Float(f64::from(length))),
        ("loop".to_string(), Variant::Bool(mode != 0)),
        ("tracks".to_string(), Variant::Array(out)),
    ]))
}

fn written(target: Target, keys: Keys) -> Variant {
    let way = match keys.way {
        Way::Step => "step",
        Way::Jump => "jump",
        Way::Linear => "linear",
        Way::Cubic => "cubic",
    };
    let list = keys.keys.into_iter().map(|k| {
        Variant::Dict(Dict::from([
            ("time".to_string(), Variant::Float(f64::from(k.time))),
            ("value".to_string(), k.value),
        ]))
    });
    Variant::Dict(Dict::from([
        ("node".to_string(), Variant::Str(target.node)),
        ("property".to_string(), Variant::Str(target.property)),
        ("interpolation".to_string(), Variant::Str(way.to_string())),
        ("keys".to_string(), Variant::Array(list.collect())),
    ]))
}

/// The keys of a track of calls or sounds, in an animation of `length` seconds that goes `back` or
/// not. Going back, it comes by all of them once more but those at its two ends.
fn events_of(
    kind: &str,
    given: Option<&Variant>,
    (length, back): (f32, bool),
    notes: &mut Notes,
) -> Vec<Variant> {
    let Some(Variant::Dict(d)) = given else {
        return Vec::new();
    };
    let times = floats(d.get("times")).unwrap_or_default();
    let list = d.get(if kind == "audio" { "clips" } else { "values" });
    let Some(Variant::Array(values)) = list else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (time, value) in times.into_iter().zip(values).take(MAX_KEYS) {
        let Variant::Dict(value) = value else {
            continue;
        };
        if !(0.0..=length).contains(&time) {
            continue;
        }
        let mut key = Dict::new();
        if kind == "audio" {
            let mut stream = value.get("stream").cloned().unwrap_or_default();
            plain(&mut stream);
            let Variant::Str(_) = stream else {
                notes.say("a sound of an animation is not a file; it was left out".to_string());
                continue;
            };
            let cut = |key: &str| value.get(key).and_then(number).unwrap_or(0.0) > 0.0;
            if cut("start_offset") || cut("end_offset") {
                notes.say("a sound of an animation is cut; in Orbe it plays whole".to_string());
            }
            key.insert("play".to_string(), stream);
        } else {
            let Some(name @ Variant::Str(_)) = value.get("method") else {
                continue;
            };
            let mut args = value.get("args").cloned().unwrap_or_default();
            if let Variant::Array(all) = &mut args {
                all.iter_mut().for_each(plain);
                key.insert("args".to_string(), args);
            }
            key.insert("call".to_string(), name.clone());
        }
        let twice = back && time > 0.0 && time < length;
        for time in [Some(time), twice.then_some(2.0 * length - time)] {
            let Some(time) = time else { continue };
            let mut key = key.clone();
            key.insert("time".to_string(), Variant::Float(f64::from(time)));
            out.push(Variant::Dict(key));
        }
    }
    out
}

fn floats(v: Option<&Variant>) -> Option<Vec<f32>> {
    match v {
        Some(Variant::Array(all)) => all.iter().map(float).collect(),
        _ => None,
    }
}

/// Reads the keys of a track of any kind Orbe can play. `None` when it cannot, or has no keys.
fn keys_of(kind: &str, given: Option<&Variant>, interp: Option<&Variant>) -> Option<Keys> {
    let interp = interp.and_then(number).unwrap_or(1.0) as i64;
    let mut way = match interp {
        0 => Way::Step,
        2 | 4 => Way::Cubic,
        _ => Way::Linear,
    };
    let key = |time: f32, value: Variant, ease: f32| Key {
        time,
        value,
        ease,
        handles: None,
    };
    let mut keys: Vec<Key> = match kind {
        "value" | "bezier" => {
            let Some(Variant::Dict(d)) = given else {
                return None;
            };
            let times = floats(d.get("times"))?;
            if kind == "bezier" {
                let points = floats(d.get("points"))?;
                if points.len() != times.len().checked_mul(5)? {
                    return None;
                }
                way = Way::Linear;
                let read = |(time, p): (&f32, &[f32])| match *p {
                    [value, bx, by, ax, ay] => Some(Key {
                        handles: Some([Vec2::new(bx, by), Vec2::new(ax, ay)]),
                        ..key(*time, Variant::Float(f64::from(value)), 1.0)
                    }),
                    _ => None,
                };
                let both = times.iter().zip(points.chunks(5));
                both.map(read).collect::<Option<_>>()?
            } else {
                let Some(Variant::Array(values)) = d.get("values") else {
                    return None;
                };
                if values.len() != times.len() {
                    return None;
                }
                if d.get("update").and_then(number) == Some(1.0) {
                    way = Way::Jump;
                }
                let eases = floats(d.get("transitions")).unwrap_or_default();
                let ease = |i: usize| eases.get(i).copied().unwrap_or(1.0);
                let both = times.iter().zip(values).enumerate();
                both.map(|(i, (t, v))| key(*t, v.clone(), ease(i)))
                    .collect()
            }
        }
        "position_3d" | "scale_3d" | "rotation_3d" => {
            let all = floats(given)?;
            let each = if kind == "rotation_3d" { 6 } else { 5 };
            if all.len() % each != 0 {
                return None;
            }
            let read = |p: &[f32]| match *p {
                [time, ease, x, y, z] => Some(key(time, Variant::Vec3(Vec3::new(x, y, z)), ease)),
                [time, ease, x, y, z, w] => {
                    let turn = [x, y, z, w].map(|n| Variant::Float(f64::from(n)));
                    let turn =
                        Dict::from([("$quaternion".to_string(), Variant::Array(turn.to_vec()))]);
                    Some(key(time, Variant::Dict(turn), ease))
                }
                _ => None,
            };
            all.chunks(each).map(read).collect::<Option<_>>()?
        }
        _ => return None,
    };
    keys.retain(|k| k.time >= 0.0);
    keys.sort_by(|a, b| a.time.total_cmp(&b.time));
    // Of two keys at one time the later one counts.
    keys.reverse();
    keys.dedup_by(|a, b| a.time == b.time);
    keys.reverse();
    if interp == 3 || interp == 4 {
        nearest_turns(&mut keys);
    }
    let whole = Keys {
        way,
        keys,
        ends: Ends::Nothing,
    };
    (!whole.keys.is_empty() && whole.keys.len() <= MAX_KEYS).then_some(whole)
}

/// Makes every angle the one nearest to the angle before it.
fn nearest_turns(keys: &mut [Key]) {
    let mut last: Option<f32> = None;
    for k in keys {
        let Some(angle) = float(&k.value) else { return };
        let near = last.map_or(angle, |l| near(angle, l));
        k.value = Variant::Float(f64::from(near));
        last = Some(near);
    }
}

fn near(angle: f32, to: f32) -> f32 {
    angle + ((to - angle) / TAU).round() * TAU
}

fn component(name: &str) -> Option<usize> {
    match name {
        "x" | "r" => Some(0),
        "y" | "g" => Some(1),
        "z" | "b" => Some(2),
        "a" => Some(3),
        _ => None,
    }
}

/// What the track at `path` moves in Orbe, with the values of `keys` as Orbe has them.
fn target(
    tree: &SceneTree,
    player: Handle<Node>,
    kind: &str,
    path: &str,
    keys: &mut Keys,
    length: f32,
) -> Result<Target, &'static str> {
    let mut names = path.split(':');
    let node = names.next().unwrap_or_default();
    let node = from_parent(tree, player, if node.is_empty() { "." } else { node });
    let mut names: Vec<&str> = names.collect();
    match kind {
        "position_3d" | "rotation_3d" | "scale_3d" if !names.is_empty() => {
            return Err("it moves a bone, and Orbe has no skeletons yet");
        }
        "position_3d" => names.push("position"),
        "rotation_3d" => names.push("quaternion"),
        "scale_3d" => names.push("scale"),
        _ => {}
    }
    let mut part = None;
    if names.len() > 1 {
        part = names.last().and_then(|n| component(n));
        if part.is_some() {
            names.pop();
        }
    }
    let parent = tree.node(player).and_then(Node::parent).unwrap_or(player);
    let there = tree.find(parent, &node).and_then(|h| tree.node(h));
    let light = there.is_some_and(|n| {
        matches!(
            n.kind(),
            "DirectionalLight3D" | "OmniLight3D" | "SpotLight3D" | "AreaLight3D"
        )
    });
    let own = match *names.as_slice() {
        ["rotation_degrees"] => {
            for k in &mut keys.keys {
                k.value = match &k.value {
                    Variant::Vec3(v) => Variant::Vec3(*v * (PI / 180.0)),
                    v => Variant::Float(number(v).ok_or("its values are not angles")?.to_radians()),
                };
                if let Some(handles) = &mut k.handles {
                    for h in handles {
                        h.y = h.y.to_radians();
                    }
                }
            }
            "rotation"
        }
        ["quaternion"] if part.is_none() => {
            turns(keys, length).ok_or("its values are not turns")?;
            "rotation"
        }
        ["light_energy"] if light => "energy",
        ["light_color"] if light && part.is_none() => {
            linear(keys);
            "color"
        }
        ["surface_material_override/0" | "material_override", "albedo_color"]
        | ["mesh", "material", "albedo_color"]
            if part.is_none() =>
        {
            linear(keys);
            "albedo"
        }
        ["surface_material_override/0" | "material_override", own @ ("metallic" | "roughness")]
        | ["mesh", "material", own @ ("metallic" | "roughness")]
        | ["shape", own @ ("size" | "radius" | "height")] => own,
        ["transform" | "global_transform" | "basis"] => {
            return Err("it moves a whole transform");
        }
        [own] if valid_property(own) => own,
        _ => return Err("Orbe has no such property"),
    };
    for k in &mut keys.keys {
        plain(&mut k.value);
    }
    Ok(Target {
        node,
        property: own.to_string(),
        part,
    })
}

/// A file and a path to a node are plain text in Orbe.
fn plain(value: &mut Variant) {
    let text = match value {
        Variant::Dict(d) if d.len() == 1 => match (d.get("$ext"), d.get("$nodepath")) {
            (Some(Variant::Str(s)), _) | (_, Some(Variant::Str(s))) => s.clone(),
            _ => return,
        },
        _ => return,
    };
    *value = Variant::Str(text);
}

fn linear(keys: &mut Keys) {
    for k in &mut keys.keys {
        if let Variant::Color(c) = &k.value {
            k.value = Variant::Color(c.to_linear());
        }
    }
}

/// Turns quaternions into angles, often enough that they go the way the quaternions go.
fn turns(keys: &mut Keys, length: f32) -> Option<()> {
    let quat = |v: &Variant| match v {
        Variant::Dict(d) => match floats(d.get("$quaternion"))?.as_slice() {
            [x, y, z, w] => Quat {
                x: *x,
                y: *y,
                z: *z,
                w: *w,
            }
            .normalized(),
            _ => None,
        },
        _ => None,
    };
    let given = keys
        .keys
        .iter()
        .map(|k| Some((k.time, k.ease, quat(&k.value)?)));
    let given = given.collect::<Option<Vec<_>>>()?;
    let mut last: Option<Vec3> = None;
    let mut out = Vec::new();
    let mut add = |time: f32, q: Quat| {
        let e = q.to_euler();
        // Each turn has two sets of angles: the one that carries on from the last is wanted.
        let other = Vec3::new(PI - e.x, e.y + PI, e.z + PI);
        let angles = last.map_or(e, |l| {
            let by = |a: Vec3| Vec3::new(near(a.x, l.x), near(a.y, l.y), near(a.z, l.z));
            let (one, two) = (by(e), by(other));
            if (one - l).length() <= (two - l).length() {
                one
            } else {
                two
            }
        });
        last = Some(angles);
        out.push(Key {
            time,
            value: Variant::Vec3(angles),
            ease: 1.0,
            handles: None,
        });
    };
    let piece = piece(length);
    let holds = keys.holds();
    let mut late: Vec<(f32, Quat)> = Vec::new();
    let mut early: Vec<(f32, Quat)> = Vec::new();
    if let (true, Some(first), Some(last)) =
        (keys.ends == Ends::Around, given.first(), given.last())
    {
        // The way round through the end, cut in two there.
        let end = first.0 + length;
        let at = |t: f32| {
            let part = eased((t - last.0) / (end - last.0), last.1);
            between_turns(last.2, first.2, if holds { 0.0 } else { part })
        };
        if first.0 > 0.0 {
            early.push((0.0, at(length)?));
        }
        for t in between(last.0, end, piece).filter(|_| !holds) {
            if t < length {
                late.push((t, at(t)?));
            } else if t > length {
                early.push((t - length, at(t)?));
            }
        }
        if last.0 < length {
            late.push((length, at(length)?));
        }
        keys.ends = Ends::Nothing;
    }
    let mut next = given.iter().skip(1);
    for (time, q) in early {
        add(time, q);
    }
    for (time, ease, q) in &given {
        add(*time, *q);
        let Some((end, _, to)) = next.next().filter(|_| !holds) else {
            continue;
        };
        for t in between(*time, *end, piece) {
            let part = eased((t - time) / (end - time), *ease);
            add(t, between_turns(*q, *to, part)?);
        }
    }
    for (time, q) in late {
        add(time, q);
    }
    keys.keys = out;
    if keys.way == Way::Cubic {
        keys.way = Way::Linear;
    }
    Some(())
}

/// The turn `part` of the way from `a` to `b`, the short way round.
fn between_turns(a: Quat, b: Quat, part: f32) -> Option<Quat> {
    let dot = a.x * b.x + a.y * b.y + a.z * b.z + a.w * b.w;
    let (dot, side) = (dot.abs().min(1.0), if dot < 0.0 { -1.0 } else { 1.0 });
    let angle = dot.acos();
    let (p, q) = if angle < 1e-3 {
        (1.0 - part, part)
    } else {
        let s = angle.sin();
        (((1.0 - part) * angle).sin() / s, (part * angle).sin() / s)
    };
    let q = q * side;
    Quat {
        x: a.x * p + b.x * q,
        y: a.y * p + b.y * q,
        z: a.z * p + b.z * q,
        w: a.w * p + b.w * q,
    }
    .normalized()
}

/// The seconds between two keys of a curve written out over `length` seconds.
fn piece(length: f32) -> f32 {
    PIECE.max(length / (MAX_KEYS as f32 / 2.0))
}

/// The times between two others, without them.
fn between(from: f32, to: f32, piece: f32) -> impl Iterator<Item = f32> {
    let count = ((to - from) / piece).ceil().clamp(1.0, MAX_KEYS as f32) as usize;
    (1..count).map(move |i| from + (to - from) * (i as f32 / count as f32))
}

/// How far along something is after `part` of its time: above 1 it starts slowly, below 1 it ends
/// slowly, and below 0 it does both.
fn eased(part: f32, ease: f32) -> f32 {
    let x = part.clamp(0.0, 1.0);
    if ease == 0.0 {
        0.0
    } else if ease >= 1.0 {
        x.powf(ease)
    } else if ease > 0.0 {
        1.0 - (1.0 - x).powf(1.0 / ease)
    } else if x < 0.5 {
        0.5 * (2.0 * x).powf(-ease)
    } else {
        1.0 - 0.5 * (2.0 - 2.0 * x).powf(-ease)
    }
}

/// The value `part` of the way between two, where there is one.
fn mix(a: &Variant, b: &Variant, part: f32) -> Option<Variant> {
    Some(match (a, b) {
        (Variant::Vec2(a), Variant::Vec2(b)) => Variant::Vec2(*a + (*b - *a) * part),
        (Variant::Vec3(a), Variant::Vec3(b)) => Variant::Vec3(*a + (*b - *a) * part),
        (Variant::Color(a), Variant::Color(b)) => {
            let of = |a: f32, b: f32| a + (b - a) * part;
            Variant::Color(Color::new(
                of(a.r, b.r),
                of(a.g, b.g),
                of(a.b, b.b),
                of(a.a, b.a),
            ))
        }
        _ => {
            let (a, b) = (number(a)?, number(b)?);
            Variant::Float(a + (b - a) * f64::from(part))
        }
    })
}

/// The value `t` seconds in, on the way from the second to the third of the keys `around` it.
fn on_the_way(way: Way, around: [&Key; 4], t: f32) -> Variant {
    let [before, a, b, next] = around;
    let span = b.time - a.time;
    if matches!(way, Way::Step | Way::Jump) || span <= 0.0 {
        return a.value.clone();
    }
    if let (Some([_, after]), Some([to, _])) = (a.handles, b.handles) {
        if let (Some(from), Some(end)) = (float(&a.value), float(&b.value)) {
            let up = bezier(after, to, Vec2::new(span, end - from), t - a.time);
            return Variant::Float(f64::from(from + up));
        }
    }
    let part = eased((t - a.time) / span, a.ease);
    let part = if part.is_finite() { part } else { 1.0 };
    let value = if way == Way::Cubic {
        curve([before, a, b, next], part)
    } else {
        mix(&a.value, &b.value, part)
    };
    value.unwrap_or_else(|| a.value.clone())
}

/// How high a bezier curve from nothing to `end` is at `x`. Its handles are `after` its start and
/// `before` its end.
fn bezier(after: Vec2, before: Vec2, end: Vec2, x: f32) -> f32 {
    // Handles that reach past the other key would make it go back in time.
    let (x1, x2) = (
        after.x.clamp(0.0, end.x),
        end.x + before.x.clamp(-end.x, 0.0),
    );
    let at = |s: f32, p1: f32, p2: f32, p3: f32| {
        let r = 1.0 - s;
        3.0 * r * r * s * p1 + 3.0 * r * s * s * p2 + s * s * s * p3
    };
    let (mut low, mut high) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let middle = (low + high) / 2.0;
        if at(middle, x1, x2, end.x) < x {
            low = middle;
        } else {
            high = middle;
        }
    }
    at(low, after.y, end.y + before.y, end.y)
}

/// The point `part` of the way from `a` to `b` on the Catmull-Rom curve through all four, spaced as
/// their times are.
fn curve([before, a, b, next]: [&Key; 4], part: f32) -> Option<Variant> {
    let t = a.time + (b.time - a.time) * part;
    let line = |from: &Key, to: &Key| {
        let span = to.time - from.time;
        let part = if span > 0.0 {
            (t - from.time) / span
        } else {
            0.0
        };
        mix(&from.value, &to.value, part)
    };
    let middle = mix(&a.value, &b.value, part)?;
    let across = |from: &Key, to: &Key| (t - from.time) / (to.time - from.time);
    let low = mix(&line(before, a)?, &middle, across(before, b))?;
    let high = mix(&middle, &line(b, next)?, across(a, next))?;
    mix(&low, &high, part)
}

impl Keys {
    /// The value at `t`, from keys that go on round the end when it repeats.
    fn at(&self, t: f32, length: f32) -> Option<Variant> {
        let count = self.keys.len();
        let after = self.keys.partition_point(|k| k.time <= t);
        // The key `i` places after the first one, over the end and before the start.
        let key = |i: isize| -> Option<Key> {
            let place = i.checked_rem_euclid(count as isize)?;
            let laps = i.div_euclid(count as isize);
            if laps != 0 && self.ends == Ends::Nothing {
                return None;
            }
            let back = self.ends == Ends::Back && laps % 2 != 0;
            let place = if back {
                count as isize - 1 - place
            } else {
                place
            };
            let k = self.keys.get(place as usize)?;
            let time = if back {
                (laps + 1) as f32 * length - k.time
            } else {
                laps as f32 * length + k.time
            };
            Some(Key { time, ..k.clone() })
        };
        let after = after as isize;
        match (key(after - 1), key(after)) {
            (Some(a), Some(b)) => {
                let before = key(after - 2);
                let next = key(after + 1);
                let four = [
                    before.as_ref().unwrap_or(&a),
                    &a,
                    &b,
                    next.as_ref().unwrap_or(&b),
                ];
                Some(on_the_way(self.way, four, t))
            }
            (Some(k), None) | (None, Some(k)) => Some(k.value),
            (None, None) => None,
        }
    }

    fn holds(&self) -> bool {
        matches!(self.way, Way::Step | Way::Jump)
    }

    /// Whether the way from this key to the next has to be written out.
    fn bent(&self, k: &Key) -> bool {
        match self.way {
            Way::Step | Way::Jump => false,
            Way::Linear => k.ease != 1.0 || k.handles.is_some(),
            Way::Cubic => self.ends != Ends::Nothing || self.keys.iter().any(|k| k.ease != 1.0),
        }
    }
}

/// The keys with every curve that Orbe does not have written out.
fn fitted(mut keys: Keys, length: f32) -> Keys {
    let (Some(first), Some(last)) = (keys.keys.first(), keys.keys.last()) else {
        return keys;
    };
    let mut times: Vec<f32> = keys.keys.iter().map(|k| k.time).collect();
    let piece = piece(length);
    let mut written = false;
    for pair in keys.keys.windows(2) {
        if let [a, b] = pair {
            if keys.bent(a) {
                written = true;
                times.extend(between(a.time, b.time, piece));
            }
        }
    }
    if keys.ends == Ends::Back && keys.bent(last) {
        times.extend([0.0, length]);
        times.extend(between(0.0, first.time, piece));
        times.extend(between(last.time, length, piece));
    }
    if keys.ends == Ends::Around {
        // Where it starts again, and the way there.
        let end = first.time + length;
        times.extend([0.0, length]);
        if keys.bent(last) {
            written = true;
            let ways = between(last.time, end, piece);
            times.extend(ways.map(|t| if t > length { t - length } else { t }));
        }
    }
    if last.time > length {
        times.retain(|t| *t < length);
        times.push(length);
    }
    times.sort_by(f32::total_cmp);
    times.dedup();
    let made = times.iter().filter_map(|t| {
        // At the very end of a lap it is still that lap.
        let value = keys.at(*t, length)?;
        Some(Key {
            time: *t,
            value,
            ease: 1.0,
            handles: None,
        })
    });
    let made = made.collect();
    if written && keys.way == Way::Cubic {
        keys.way = Way::Linear;
    }
    keys.keys = made;
    keys.ends = Ends::Nothing;
    keys
}

/// Adds the way back to the start.
fn back_and_forth(keys: &mut Keys, length: f32) {
    let last = keys.keys.last().map_or(0.0, |k| k.time);
    // Going back, what holds from a key on is what held before it. One that jumps says the value of
    // the key it comes by.
    let before = keys
        .keys
        .iter()
        .rev()
        .skip(usize::from(keys.way == Way::Step));
    let back: Vec<Key> = keys
        .keys
        .iter()
        .rev()
        .zip(before)
        .map(|(k, held)| Key {
            time: 2.0 * length - k.time,
            ..held.clone()
        })
        .filter(|k| k.time > last)
        .collect();
    keys.keys.extend(back);
}

/// Joins the tracks of single components into one of the whole value.
fn together(
    tree: &SceneTree,
    player: Handle<Node>,
    tracks: Vec<(Target, Keys)>,
    length: f32,
) -> Vec<(Target, Keys)> {
    let mut out: Vec<(Target, Keys)> = Vec::new();
    let mut parts: Vec<(Target, Vec<(usize, Keys)>)> = Vec::new();
    for (target, keys) in tracks {
        let Some(part) = target.part else {
            out.push((target, keys));
            continue;
        };
        let same = |t: &Target| t.node == target.node && t.property == target.property;
        match parts.iter_mut().find(|(t, _)| same(t)) {
            Some((_, all)) => all.push((part, keys)),
            None => parts.push((target, vec![(part, keys)])),
        }
    }
    for (target, all) in parts {
        let base = resting(tree, player, &target, &all);
        let all: Vec<(usize, Keys)> = all
            .into_iter()
            .map(|(i, k)| (i, fitted(k, length)))
            .collect();
        let mut times: Vec<f32> = Vec::new();
        for (_, k) in &all {
            times.extend(k.keys.iter().map(|k| k.time));
        }
        times.sort_by(f32::total_cmp);
        times.dedup();
        times.truncate(MAX_KEYS);
        let way = all.first().map_or(Way::Linear, |(_, k)| k.way);
        let alike = all
            .iter()
            .all(|(_, k)| k.way == way && k.keys.len() == times.len());
        let steps = all.iter().all(|(_, k)| k.holds());
        // One that jumps among others that glide needs a key just before each jump.
        if !steps && all.iter().any(|(_, k)| k.holds()) {
            let jumps = all.iter().filter(|(_, k)| k.holds());
            let before: Vec<f32> = jumps
                .flat_map(|(_, k)| k.keys.iter().skip(1).map(|k| k.time - 1e-4))
                .collect();
            times.extend(before.into_iter().filter(|t| *t > 0.0));
            times.sort_by(f32::total_cmp);
            times.dedup();
        }
        let keys = times.into_iter().map(|time| {
            let mut value = base.clone();
            for (i, k) in &all {
                if let Some(v) = k.at(time, length).as_ref().and_then(float) {
                    put(&mut value, *i, v);
                }
            }
            Key {
                time,
                value,
                ease: 1.0,
                handles: None,
            }
        });
        let keys = Keys {
            keys: keys.collect(),
            way: match (alike, steps) {
                (true, _) => way,
                (_, true) => Way::Step,
                _ => Way::Linear,
            },
            ends: Ends::Nothing,
        };
        let target = Target {
            part: None,
            ..target
        };
        out.push((target, keys));
    }
    out
}

fn put(value: &mut Variant, part: usize, v: f32) {
    match (value, part) {
        (Variant::Vec2(a), 0) => a.x = v,
        (Variant::Vec2(a), 1) => a.y = v,
        (Variant::Vec3(a), 0) => a.x = v,
        (Variant::Vec3(a), 1) => a.y = v,
        (Variant::Vec3(a), 2) => a.z = v,
        (Variant::Color(a), 0) => a.r = v,
        (Variant::Color(a), 1) => a.g = v,
        (Variant::Color(a), 2) => a.b = v,
        (Variant::Color(a), 3) => a.a = v,
        _ => {}
    }
}

/// What the property is while nothing moves it, which the components without a track keep.
fn resting(
    tree: &SceneTree,
    player: Handle<Node>,
    target: &Target,
    parts: &[(usize, Keys)],
) -> Variant {
    let parent = tree.node(player).and_then(Node::parent).unwrap_or(player);
    let node = tree.find(parent, &target.node);
    let own = node.and_then(|h| tree.property(h, &target.property));
    if let Some(v @ (Variant::Vec2(_) | Variant::Vec3(_) | Variant::Color(_))) = own {
        return v.clone();
    }
    let kind = node.and_then(|h| tree.node(h)).map_or("", Node::kind);
    let one = if target.property == "scale" { 1.0 } else { 0.0 };
    let property = target.property.as_str();
    if property.contains("color") || property.contains("modulate") {
        Variant::Color(Color::new(1.0, 1.0, 1.0, 1.0))
    } else if kind.ends_with("3D") || parts.iter().any(|(i, _)| *i > 1) {
        Variant::Vec3(Vec3::ONE * one)
    } else {
        Variant::Vec2(Vec2::new(one, one))
    }
}
