// SPDX-License-Identifier: MIT
//! Animations made for one model, played by another whose bones have other names, lengths and
//! rests.
//!
//! The bones of both are matched by what they are (a left thigh is `mixamorig:LeftUpLeg`,
//! `thigh_l`, `DEF-thigh.L` or `Bip01 L Thigh`), and those that are no part of a body by name.
//! What is carried over is how each bone has turned in the world since its own model was at rest,
//! so it does not matter which way the bones point inside; arms and legs also take the direction
//! they had, so that a model that rests with its arms out and one that rests with them down strike
//! the same pose. Only the hips move from their place, by as much as the size of the model asks.

use super::{Between, Channel, Clip, Path, Rest, Rig, MAX_CHANNELS, MAX_KEYS};
use orbe_math::{Mat4, Quat, Vec3};
use std::collections::{BTreeMap, BTreeSet};

/// How often the animation of another model is read, in moments per second.
const RATE: f32 = 30.0;
/// Two models that rest this much turned from each other face different ways.
const TURNED: f32 = 0.1;

/// What came of taking the animations of another model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Borrowed {
    /// How many animations were taken.
    pub clips: usize,
    /// How many bones of this model follow one of the other.
    pub bones: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    Left,
    Right,
}

/// What a bone is in a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Role {
    Hips,
    Spine,
    Neck,
    Head,
    Shoulder(Side),
    UpperArm(Side),
    LowerArm(Side),
    Hand(Side),
    Thigh(Side),
    Shin(Side),
    Foot(Side),
    Toe(Side),
    /// The thumb is 0.
    Finger(Side, u8),
}

/// The words of a name: `mixamorig:LeftUpLeg` is `left`, `up` and `leg`.
fn words(name: &str) -> Vec<String> {
    let name = name.rsplit([':', '|']).next().unwrap_or(name);
    let mut out: Vec<String> = Vec::new();
    let mut last = ' ';
    for c in name.chars() {
        if c.is_alphanumeric() {
            let new = !last.is_alphanumeric()
                || (c.is_uppercase() && last.is_lowercase())
                || c.is_numeric() != last.is_numeric();
            match out.last_mut().filter(|_| !new) {
                Some(word) => word.extend(c.to_lowercase()),
                None => out.push(c.to_lowercase().collect()),
            }
        }
        last = c;
    }
    out
}

/// What the bone called `name` is, when its name says so.
fn role(name: &str) -> Option<Role> {
    let mut side = None;
    let mut rest = String::new();
    for word in words(name) {
        let mut word = word.as_str();
        for (start, short, own) in [("left", "l", Side::Left), ("right", "r", Side::Right)] {
            if word == short {
                (side, word) = (Some(own), "");
            } else if let Some(after) = word.strip_prefix(start) {
                (side, word) = (Some(own), after);
            }
        }
        match word {
            // What only helps another bone, or marks where one ends.
            "twist" | "roll" | "ik" | "pole" | "end" | "nub" | "target" | "mch" | "ctrl"
            | "metacarpal" => return None,
            "def" | "org" | "bip" | "mixamorig" | "bone" | "jnt" | "joint" | "j" | "b" | "bn"
            | "sk" | "f" | "c" | "finger" => {}
            _ => rest.extend(word.chars().filter(|c| c.is_alphabetic())),
        }
    }
    let Some(side) = side else {
        return Some(match rest.as_str() {
            "hips" | "hip" | "pelvis" => Role::Hips,
            "spine" | "chest" | "upperchest" | "torso" | "abdomen" | "spinelower"
            | "spineupper" => Role::Spine,
            "neck" => Role::Neck,
            "head" => Role::Head,
            _ => return None,
        });
    };
    let fingers = ["thumb", "index", "middle", "ring", "pinky"];
    let finger = rest.strip_prefix("hand").unwrap_or(&rest);
    let finger = if finger.starts_with("little") {
        "pinky"
    } else {
        finger
    };
    if let Some(n) = fingers.iter().position(|f| finger.starts_with(f)) {
        return Some(Role::Finger(side, n as u8));
    }
    Some(match rest.as_str() {
        "shoulder" | "clavicle" | "collar" | "collarbone" => Role::Shoulder(side),
        "arm" | "upperarm" | "uparm" | "armupper" => Role::UpperArm(side),
        "forearm" | "lowerarm" | "loarm" | "armlower" | "elbow" => Role::LowerArm(side),
        "hand" | "wrist" => Role::Hand(side),
        "upleg" | "thigh" | "upperleg" | "legupper" | "hip" => Role::Thigh(side),
        "leg" | "shin" | "calf" | "lowerleg" | "leglower" | "knee" => Role::Shin(side),
        "foot" | "ankle" => Role::Foot(side),
        "toe" | "toes" | "toebase" | "ball" => Role::Toe(side),
        _ => return None,
    })
}

type Body = BTreeMap<Role, Vec<usize>>;

/// The bones of a body, those nearer the hips first.
fn body(rig: &Rig) -> Body {
    let mut out = Body::new();
    for &n in &rig.order {
        if let Some(role) = rig.names.get(n).and_then(|name| role(name)) {
            out.entry(role).or_default().push(n);
        }
    }
    for side in [Side::Left, Side::Right] {
        // With a leg and a knee, or a shoulder and an elbow, the first is the upper one.
        if !out.contains_key(&Role::Thigh(side)) {
            let shins = out.get_mut(&Role::Shin(side)).filter(|l| l.len() > 1);
            if let Some(first) = shins.map(|l| l.remove(0)) {
                out.insert(Role::Thigh(side), vec![first]);
            }
        }
        if !out.contains_key(&Role::UpperArm(side)) {
            if let Some(mut found) = out.remove(&Role::Shoulder(side)) {
                let upper = found.split_off(found.len() - 1);
                out.insert(Role::UpperArm(side), upper);
                if !found.is_empty() {
                    out.insert(Role::Shoulder(side), found);
                }
            }
        }
    }
    // Hips that are called otherwise are what both legs hang from.
    if !out.contains_key(&Role::Hips) {
        let hangs = |side| {
            let thigh = out.get(&Role::Thigh(side))?.first()?;
            rig.parent.get(*thigh).copied().flatten()
        };
        let hips = hangs(Side::Left).filter(|n| hangs(Side::Right) == Some(*n));
        if let Some(hips) = hips {
            for list in out.values_mut() {
                list.retain(|n| *n != hips);
            }
            out.retain(|_, list| !list.is_empty());
            out.insert(Role::Hips, vec![hips]);
        }
    }
    out
}

/// A bone of this model and the one of the other that it follows.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pair {
    own: usize,
    other: usize,
    /// What it is; nothing for one matched by its name.
    role: Option<Role>,
}

/// The bones of `own` that follow one of `other`, each once.
fn pairs(own: &Rig, other: &Rig) -> Vec<Pair> {
    let (mine, theirs) = (body(own), body(other));
    let mut out: Vec<Pair> = Vec::new();
    for (role, mine) in &mine {
        let Some(theirs) = theirs.get(role) else {
            continue;
        };
        let count = match role {
            Role::Spine | Role::Finger(..) => mine.len(),
            _ => 1,
        };
        for (i, &bone) in mine.iter().take(count).enumerate() {
            // The first of a spine follows the first and the last the last, however many there are.
            let at = match role {
                Role::Spine if mine.len() > 1 => {
                    let (last, ends) = (mine.len() - 1, theirs.len().saturating_sub(1));
                    (i * ends + last / 2) / last
                }
                Role::Spine => theirs.len().saturating_sub(1),
                _ => i,
            };
            if let Some(&other) = theirs.get(at) {
                out.push(Pair {
                    own: bone,
                    other,
                    role: Some(*role),
                });
            }
        }
    }
    let plain = |name: &str| words(name).concat();
    let followed: BTreeSet<usize> = out.iter().map(|p| p.other).collect();
    let following: BTreeSet<usize> = out.iter().map(|p| p.own).collect();
    let mut named: BTreeMap<String, usize> = BTreeMap::new();
    for (n, name) in other.names.iter().enumerate() {
        if !name.is_empty() && !followed.contains(&n) {
            named.entry(plain(name)).or_insert(n);
        }
    }
    for (n, name) in own.names.iter().enumerate() {
        if following.contains(&n) {
            continue;
        }
        if let Some(other) = named.remove(&plain(name)) {
            out.push(Pair {
                own: n,
                other,
                role: None,
            });
        }
    }
    out
}

/// The turn that takes one direction to another by the shortest way.
fn arc(from: Vec3, to: Vec3) -> Quat {
    let axis = from.cross(to);
    let angle = axis.length().atan2(from.dot(to));
    Quat::from_axis_angle(axis, angle).unwrap_or(Quat::IDENTITY)
}

fn turn_of(rest: &Rest) -> Quat {
    match &rest.matrix {
        Some(matrix) => {
            let [x, y, ..] = matrix.axes();
            Quat::from_axes(x, y).unwrap_or(Quat::IDENTITY)
        }
        None => rest.rotation,
    }
}

fn whole(turn: Quat) -> Quat {
    turn.normalized().unwrap_or(Quat::IDENTITY)
}

/// How every node is turned in the world.
fn turns(rig: &Rig, posed: &[Rest]) -> Vec<Quat> {
    let mut out = vec![Quat::IDENTITY; posed.len()];
    for &n in &rig.order {
        let Some(rest) = posed.get(n) else { continue };
        let up = rig.parent.get(n).copied().flatten();
        let up = up.and_then(|p| out.get(p).copied());
        let turn = whole(up.unwrap_or(Quat::IDENTITY) * turn_of(rest));
        if let Some(slot) = out.get_mut(n) {
            *slot = turn;
        }
    }
    out
}

fn places(worlds: &[Mat4]) -> Vec<Vec3> {
    let at = |m: &Mat4| m.transform_point(Vec3::ZERO);
    worlds.iter().map(at).collect()
}

/// A model at rest, as the two are compared.
struct Stand {
    turns: Vec<Quat>,
    worlds: Vec<Mat4>,
    at: Vec<Vec3>,
}

impl Stand {
    fn of(rig: &Rig) -> Stand {
        let worlds = rig.rest_worlds();
        Stand {
            turns: turns(rig, &rig.rest),
            at: places(&worlds),
            worlds,
        }
    }

    fn place(&self, n: usize) -> Vec3 {
        self.at.get(n).copied().unwrap_or(Vec3::ZERO)
    }
}

/// What it takes to go from the other model to this one.
struct Fit {
    pairs: Vec<Pair>,
    /// How this one faces, seen from the other.
    faces: Quat,
    /// How much larger it is.
    size: f32,
    /// By pair, the turn that lays the limb as the other's was at rest.
    laid: Vec<Quat>,
}

impl Fit {
    fn new(own: &Stand, other: &Stand, pairs: Vec<Pair>) -> Fit {
        let find = |role| pairs.iter().find(|p: &&Pair| p.role == Some(role));
        // From the right to the left of each.
        let across = [Role::Thigh, Role::UpperArm, Role::Shoulder]
            .into_iter()
            .find_map(|part| {
                let (l, r) = (find(part(Side::Left))?, find(part(Side::Right))?);
                let wide = |s: &Stand, l, r| {
                    let v = s.place(l) - s.place(r);
                    let flat = Vec3::new(v.x, 0.0, v.z);
                    (flat.length() > 1e-6).then_some(flat)
                };
                Some((wide(other, l.other, r.other)?, wide(own, l.own, r.own)?))
            });
        let faces = across
            .map(|(from, to)| to.x.atan2(to.z) - from.x.atan2(from.z))
            .map(|by| by.sin().atan2(by.cos()))
            .filter(|by| by.abs() > TURNED)
            .and_then(|by| Quat::from_axis_angle(Vec3::Y, by))
            .unwrap_or(Quat::IDENTITY);
        let tall = |stand: &Stand, bone: fn(&Pair) -> usize| {
            let ys = || pairs.iter().map(|p| stand.place(bone(p)).y);
            let low = ys().fold(f32::INFINITY, f32::min);
            let high = find(Role::Hips).map(|p| stand.place(bone(p)).y);
            high.unwrap_or_else(|| ys().fold(f32::NEG_INFINITY, f32::max)) - low
        };
        let size = tall(own, |p| p.own) / tall(other, |p| p.other);
        let size = if size.is_finite() && (1e-4..1e4).contains(&size) {
            size
        } else {
            1.0
        };
        let limb = |part: Role, next: Role| {
            let (part, next) = (find(part)?, find(next)?);
            let to = faces.rotate(other.place(next.other) - other.place(part.other));
            let from = own.place(next.own) - own.place(part.own);
            Some(arc(from, to))
        };
        let laid = |pair: &Pair| {
            let upper = |side| limb(Role::UpperArm(side), Role::LowerArm(side));
            let thigh = |side| limb(Role::Thigh(side), Role::Shin(side));
            // What ends in no known bone goes on as what it hangs from.
            let lower = |side| limb(Role::LowerArm(side), Role::Hand(side)).or_else(|| upper(side));
            match pair.role? {
                Role::UpperArm(side) => upper(side),
                Role::LowerArm(side) | Role::Hand(side) | Role::Finger(side, _) => lower(side),
                Role::Thigh(side) => thigh(side),
                Role::Shin(side) => {
                    limb(Role::Shin(side), Role::Foot(side)).or_else(|| thigh(side))
                }
                _ => None,
            }
        };
        let laid = pairs.iter().map(|p| laid(p).unwrap_or(Quat::IDENTITY));
        let laid = laid.collect();
        Fit {
            faces,
            size,
            laid,
            pairs,
        }
    }
}

/// Whether the bones `clip` moves rest alike in both, so that it moves the ones as the others. `to`
/// gives the node of this model that follows each of the other.
fn alike(own: &Rig, other: &Rig, to: &BTreeMap<usize, usize>, clip: &Clip) -> bool {
    clip.channels.iter().all(|channel| {
        let n = to.get(&channel.node).copied();
        let rests = n.and_then(|n| Some((own.rest.get(n)?, other.rest.get(channel.node)?)));
        let (Some(n), Some((a, b))) = (n, rests) else {
            return false;
        };
        let up = |rig: &Rig, n: usize| rig.parent.get(n).copied().flatten();
        let together = match (up(own, n), up(other, channel.node)) {
            (Some(a), Some(b)) => to.get(&b) == Some(&a),
            (None, None) => true,
            _ => false,
        };
        let turn = a.rotation.conjugate() * b.rotation;
        let near = |a: Vec3, b: Vec3| (a - b).length() <= 1e-3 * (a.length() + b.length()) + 1e-6;
        together
            && a.matrix.is_none()
            && b.matrix.is_none()
            && turn.w.abs() > 0.99999
            && near(a.translation, b.translation)
            && near(a.scale, b.scale)
    })
}

/// The animation of the other model as this one does it.
fn carried_over(
    own: (&Rig, &Stand),
    other: (&Rig, &Stand),
    fit: &Fit,
    clip: &Clip,
) -> Vec<Channel> {
    let ((own, stand), (other, theirs)) = (own, other);
    let moving = |path: Path| -> BTreeSet<usize> {
        let of = clip.channels.iter().filter(|c| c.path == path);
        of.map(|c| c.node).collect()
    };
    let (turning, going) = (moving(Path::Rotation), moving(Path::Translation));
    let followed: BTreeSet<usize> = fit.pairs.iter().map(|p| p.other).collect();
    // The nearest node over one of the other model that some bone of this one follows, and whether
    // what is between them turns or moves too.
    let over = |n: usize| {
        let (mut at, mut turned) = (n, turning.contains(&n));
        let mut placed = going.contains(&n);
        for _ in 0..other.parent.len() {
            let Some(up) = other.parent.get(at).copied().flatten() else {
                return (None, turned, placed);
            };
            if followed.contains(&up) {
                return (Some(up), turned, placed);
            }
            at = up;
            turned |= turning.contains(&at);
            placed |= going.contains(&at) || turning.contains(&at);
        }
        (None, turned, placed)
    };
    // By node of this model: what it follows.
    let mut follows = vec![None; own.rest.len()];
    let mut any = false;
    let unlike = fit.laid.iter().any(|laid| laid.w.abs() < 0.9999);
    for (pair, laid) in fit.pairs.iter().zip(&fit.laid) {
        let (up, turned, placed) = over(pair.other);
        let placed = placed && matches!(pair.role, None | Some(Role::Hips));
        any |= turned || placed;
        // An arm that rests out hangs by the body when the other's does, moved or not.
        let limb = matches!(
            pair.role,
            Some(Role::UpperArm(_) | Role::LowerArm(_) | Role::Thigh(_) | Role::Shin(_))
        );
        let turned = turned || limb && unlike;
        if let Some(slot) = follows.get_mut(pair.own).filter(|_| turned || placed) {
            *slot = Some((pair.other, up, turned, placed, *laid));
        }
    }
    if !any {
        return Vec::new();
    }
    let count = (clip.duration * RATE).ceil().max(1.0) as usize;
    let times: Vec<f32> = (0..=count)
        .map(|i| clip.duration * i as f32 / count as f32)
        .collect();
    let mut turned = vec![Vec::new(); own.rest.len()];
    let mut placed = vec![Vec::new(); own.rest.len()];
    for time in &times {
        let mut posed = other.rest.clone();
        clip.apply(&mut posed, *time, 1.0, |_| true);
        let now = turns(other, &posed);
        let worlds = other.worlds(&posed);
        let at = places(&worlds);
        let mut own_turns = vec![Quat::IDENTITY; own.rest.len()];
        let mut own_worlds = vec![Mat4::IDENTITY; own.rest.len()];
        for &n in &own.order {
            let Some(mut rest) = own.rest.get(n).copied() else {
                continue;
            };
            let up = own.parent.get(n).copied().flatten();
            let up_turn = up.and_then(|p| own_turns.get(p).copied());
            let up_turn = up_turn.unwrap_or(Quat::IDENTITY);
            let up_world = up.and_then(|p| own_worlds.get(p).copied());
            let up_world = up_world.unwrap_or(Mat4::IDENTITY);
            let mut turn = whole(up_turn * turn_of(&rest));
            if let Some((from, above, turns_too, moves_too, laid)) = follows
                .get(n)
                .copied()
                .flatten()
                .filter(|_| rest.matrix.is_none())
            {
                if turns_too {
                    let was = theirs.turns.get(from).copied().unwrap_or(Quat::IDENTITY);
                    let is = now.get(from).copied().unwrap_or(Quat::IDENTITY);
                    let by = fit.faces * is * was.conjugate() * fit.faces.conjugate();
                    let own_rest = stand.turns.get(n).copied().unwrap_or(Quat::IDENTITY);
                    turn = whole(by * laid * own_rest);
                    rest.rotation = whole(up_turn.conjugate() * turn);
                    let Quat { x, y, z, w } = rest.rotation;
                    if let Some(list) = turned.get_mut(n) {
                        list.push([x, y, z, w]);
                    }
                }
                if moves_too {
                    // How far it is from where what is over it alone would have it.
                    let still = above.and_then(|up: usize| {
                        let back = theirs.worlds.get(up)?.inverse()?;
                        let there = back.transform_point(theirs.place(from));
                        Some(worlds.get(up)?.transform_point(there))
                    });
                    let still = still.unwrap_or(theirs.place(from));
                    let went = at.get(from).copied().unwrap_or(still) - still;
                    let by = fit.faces.rotate(went) * fit.size;
                    let to = up_world.transform_point(rest.translation) + by;
                    if let Some(back) = up_world.inverse() {
                        rest.translation = back.transform_point(to);
                    }
                    let Vec3 { x, y, z } = rest.translation;
                    if let Some(list) = placed.get_mut(n) {
                        list.push([x, y, z, 0.0]);
                    }
                }
            }
            if let Some(slot) = own_turns.get_mut(n) {
                *slot = turn;
            }
            if let Some(slot) = own_worlds.get_mut(n) {
                *slot = up_world * rest.local();
            }
        }
    }
    let all = [(Path::Rotation, turned), (Path::Translation, placed)];
    all.into_iter()
        .flat_map(|(path, lists)| {
            let times = &times;
            let lists = lists.into_iter().enumerate();
            lists
                .filter(|(_, v)| v.len() == times.len())
                .map(move |(node, mut values)| {
                    let mut times = times.clone();
                    // What holds still takes one key.
                    let still = |a: &[f32; 4], b: &[f32; 4]| {
                        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
                    };
                    if values
                        .first()
                        .is_some_and(|v| values.iter().all(|w| still(v, w)))
                    {
                        times.truncate(1);
                        values.truncate(1);
                    }
                    Channel {
                        node,
                        path,
                        between: Between::Linear,
                        times,
                        values,
                    }
                })
        })
        .collect()
}

impl Rig {
    /// Which way the model faces at rest, going by where its left and its right are; its own +Z
    /// when its bones do not say.
    pub fn front(&self) -> Vec3 {
        let body = body(self);
        let worlds = self.rest_worlds();
        let at = |role| {
            let n = body.get(&role)?.first()?;
            Some(worlds.get(*n)?.transform_point(Vec3::ZERO))
        };
        [Role::Thigh, Role::UpperArm, Role::Shoulder]
            .into_iter()
            .find_map(|part| {
                let across = at(part(Side::Left))? - at(part(Side::Right))?;
                across.cross(Vec3::Y).normalized()
            })
            .unwrap_or(Vec3::Z)
    }

    /// The feet of a body, the left one first: those that hang from a leg of two bones.
    pub fn feet(&self) -> Vec<&str> {
        let body = body(self);
        let foot = |side| {
            let n = *body.get(&Role::Foot(side))?.first()?;
            let shin = self.parent.get(n).copied().flatten()?;
            self.parent.get(shin).copied().flatten()?;
            self.names.get(n).map(String::as_str)
        };
        let both = [Side::Left, Side::Right].into_iter();
        both.filter_map(foot).collect()
    }

    /// Takes the animations of `other` too, fitted to the bones of this model. One that is alone
    /// in its file is called as the file, `file`; the others keep their names, with that of the
    /// file before them when this model already has one called so.
    pub fn borrow(&mut self, other: &Rig, file: &str) -> Borrowed {
        let pairs = pairs(self, other);
        let mut out = Borrowed {
            clips: 0,
            bones: pairs.len(),
        };
        let (own_stand, other_stand) = (Stand::of(self), Stand::of(other));
        let fit = Fit::new(&own_stand, &other_stand, pairs);
        // Where two follow the same one, the first is the one it stands for.
        let to = fit.pairs.iter().rev().map(|p| (p.other, p.own));
        let to: BTreeMap<usize, usize> = to.collect();
        let keys = |clip: &Clip| clip.channels.iter().map(|c| c.times.len()).sum::<usize>();
        let mut room = (
            MAX_CHANNELS.saturating_sub(self.clips.iter().map(|c| c.channels.len()).sum()),
            MAX_KEYS.saturating_sub(self.clips.iter().map(&keys).sum()),
        );
        for clip in &other.clips {
            let fits = clip.duration.is_finite()
                && clip.duration * RATE * (fit.pairs.len() as f32) < room.1 as f32;
            if !fits {
                continue;
            }
            let as_it_is = alike(self, other, &to, clip);
            let channels = if as_it_is {
                let own = clip.channels.iter().filter_map(|c| {
                    Some(Channel {
                        node: *to.get(&c.node)?,
                        ..c.clone()
                    })
                });
                own.collect()
            } else {
                carried_over((self, &own_stand), (other, &other_stand), &fit, clip)
            };
            let shapes = clip.shapes.iter().filter(|_| as_it_is).filter_map(|s| {
                let mut own = s.clone();
                own.node = *to.get(&s.node)?;
                Some(own)
            });
            let mut taken = Clip {
                name: self.free_name(clip, other.clips.len() == 1, file),
                duration: clip.duration,
                channels,
                shapes: shapes.collect(),
            };
            let used = (taken.channels.len(), keys(&taken));
            if taken.channels.is_empty() && taken.shapes.is_empty()
                || used.0 > room.0
                || used.1 > room.1
            {
                continue;
            }
            taken.channels.shrink_to_fit();
            room = (room.0 - used.0, room.1 - used.1);
            self.clips.push(taken);
            out.clips += 1;
        }
        out
    }

    fn free_name(&self, clip: &Clip, alone: bool, file: &str) -> String {
        let first = if alone { file } else { &clip.name };
        let mut name = first.to_string();
        if self.clip(&name).is_some() {
            name = format!("{file} {}", clip.name);
        }
        let mut n = 2;
        while self.clip(&name).is_some() {
            name = format!("{file} {} {n}", clip.name);
            n += 1;
        }
        name
    }
}

#[cfg(test)]
#[path = "borrow_tests.rs"]
mod tests;
