// SPDX-License-Identifier: MIT
//! Bones that go where something asks: a hand to what it holds, a foot to the ground, a head to
//! what it looks at. Each starts from the pose the animations gave and keeps the length of every
//! bone.
//!
//! All places and turns are in the space of the model.

use super::{part, Rig};
use orbe_math::{Mat4, Quat, Vec3};

/// The share of the length of a limb under which its bend is too small to tell which way it goes.
const STRAIGHT: f32 = 0.02;
/// How much of its whole length a limb may be stretched to; fully straight, the knee would jump.
const STRETCH: f32 = 0.9995;
/// Where something is so far behind that a head no longer turns to it, in radians.
const BEHIND: f32 = 2.9;

/// How the end of a limb is turned once it got there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    /// As the last bone of the limb carries it.
    Carried,
    /// As it was before, turned by this.
    Kept(Quat),
    /// Like this.
    Turned(Quat),
}

/// Where the end of a limb goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    /// The place; a limb that is too short points at it.
    pub to: Vec3,
    /// The knee or the elbow bends to the side of this place. It bends as it did without one.
    pub pole: Option<Vec3>,
    /// Which way the model faces, where a straight knee starts to bend and an elbow does not.
    pub front: Vec3,
    /// How the end is turned.
    pub end: End,
    /// How much of it is done, from `0` to `1`.
    pub amount: f32,
}

/// What a head looks at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    /// The place.
    pub at: Vec3,
    /// Which way it looks when the model is at rest.
    pub front: Vec3,
    /// The most it turns from where the animation has it look, in radians.
    pub limit: f32,
    /// How many bones share the turn: the head alone, the neck with it, and on down the spine.
    pub bones: usize,
    /// How much of it is done, from `0` to `1`.
    pub amount: f32,
}

fn arc(from: Vec3, to: Vec3) -> Quat {
    let axis = from.cross(to);
    let angle = axis.length().atan2(from.dot(to));
    Quat::from_axis_angle(axis, angle).unwrap_or(Quat::IDENTITY)
}

fn turn_of(world: &Mat4) -> Quat {
    let [x, y, ..] = world.axes();
    Quat::from_axes(x, y).unwrap_or(Quat::IDENTITY)
}

fn across(v: Vec3, along: Vec3) -> Vec3 {
    v - along * v.dot(along)
}

/// The turn from one bone to another way of lying, both with the plane its limb bends in.
fn between(from: (Vec3, Vec3), to: (Vec3, Vec3)) -> Quat {
    match (Quat::from_axes(from.0, from.1), Quat::from_axes(to.0, to.1)) {
        (Some(from), Some(to)) => to * from.conjugate(),
        _ => arc(from.0, to.0),
    }
}

/// What takes the point `from` to `to` and turns what is around it.
fn about(from: Vec3, turn: Quat, to: Vec3) -> Mat4 {
    Mat4::from_translation(to) * Mat4::from_quat(turn) * Mat4::from_translation(-from)
}

impl Rig {
    fn up(&self, n: usize) -> Option<usize> {
        self.parent.get(n).copied().flatten()
    }

    /// Carries the node `top` and all that hangs from it.
    fn carry(&self, worlds: &mut [Mat4], top: usize, by: Mat4) {
        let mut held = vec![false; worlds.len()];
        for &n in &self.order {
            let hangs = n == top || self.up(n).and_then(|p| held.get(p)).copied() == Some(true);
            if let (true, Some(held), Some(world)) = (hangs, held.get_mut(n), worlds.get_mut(n)) {
                *held = true;
                *world = by * *world;
            }
        }
    }

    /// Turns the node `n`, and all that hangs from it, from the way `from` to the way `to`.
    pub fn swing(&self, worlds: &mut [Mat4], n: usize, from: Vec3, to: Vec3) {
        if let Some(at) = worlds.get(n).map(|w| w.transform_point(Vec3::ZERO)) {
            self.carry(worlds, n, about(at, arc(from, to), at));
        }
    }

    /// The node `top` and all that hangs from it, each before what it carries, with where it ends
    /// in its own space: the middle of the bones it carries, or as far on as it is from the one
    /// that carries it.
    pub fn ends_from(&self, top: usize) -> Vec<(usize, Vec3)> {
        let rest = self.rest_worlds();
        let at = |n: usize| rest.get(n).map(|w| w.transform_point(Vec3::ZERO));
        let mut held = vec![false; rest.len()];
        let mut sums = vec![(Vec3::ZERO, 0.0_f32); rest.len()];
        let mut all = Vec::new();
        for &n in &self.order {
            let up = self.up(n);
            let hangs = up.and_then(|p| held.get(p)).copied() == Some(true);
            if let (true, Some(up), Some(at)) = (hangs, up, at(n)) {
                if let Some(sum) = sums.get_mut(up) {
                    *sum = (sum.0 + at, sum.1 + 1.0);
                }
            }
            if let (true, Some(held)) = (hangs || n == top, held.get_mut(n)) {
                *held = true;
                all.push(n);
            }
        }
        let end = |n: usize| {
            let own = at(n)?;
            let end = match sums.get(n) {
                Some((sum, count)) if *count > 0.0 => *sum * (1.0 / count),
                _ => own + own - at(self.up(n)?)?,
            };
            let end = rest.get(n)?.inverse()?.transform_point(end);
            (end.is_finite() && (end.length() > 1e-6)).then_some((n, end))
        };
        all.into_iter().filter_map(end).collect()
    }

    /// The bones that move `end`: the upper one, such as a thigh, and the lower one.
    fn limb(&self, end: usize) -> Option<(usize, usize)> {
        let lower = self.up(end)?;
        Some((self.up(lower)?, lower))
    }

    /// How long the limb that ends in `end` is when it is straight.
    pub fn limb_length(&self, worlds: &[Mat4], end: usize) -> Option<f32> {
        let (upper, lower) = self.limb(end)?;
        let at = |n: usize| Some(worlds.get(n)?.transform_point(Vec3::ZERO));
        let (a, b, c) = (at(upper)?, at(lower)?, at(end)?);
        Some((b - a).length() + (c - b).length())
    }

    /// Bends the limb that ends in the node `end`, by the two bones above it, until `end` is where
    /// `reach` says. False when there is no such limb, and nothing moves.
    pub fn reach(&self, worlds: &mut [Mat4], end: usize, reach: &Reach) -> bool {
        self.bend(worlds, end, reach).is_some()
    }

    fn bend(&self, worlds: &mut [Mat4], end: usize, reach: &Reach) -> Option<()> {
        let amount = part(reach.amount);
        let (upper, lower) = self.limb(end)?;
        let at = |n: usize| Some(worlds.get(n)?.transform_point(Vec3::ZERO));
        let (a, b, c) = (at(upper)?, at(lower)?, at(end)?);
        let to = c + (reach.to - c) * amount;
        let (first, second) = ((b - a).length(), (c - b).length());
        let whole = first + second;
        let old = (c - a).normalized()?;
        let new = (to - a).normalized().unwrap_or(old);
        if !(to.is_finite() && first > 1e-6 && second > 1e-6) {
            return None;
        }
        // Which way the knee goes, from the line between both ends. One that is all but straight
        // does not say, so it goes the way knees and elbows do.
        let rest = self.rest_worlds();
        let height = |n: usize| rest.get(n).map_or(0.0, |w| w.transform_point(Vec3::ZERO).y);
        let usual = if height(end) < height(upper) {
            reach.front
        } else {
            -reach.front
        };
        let side = across(b - a, old);
        let lacks = (1.0 - side.length() / (whole * STRAIGHT)).max(0.0);
        let side = side + across(usual, old) * (whole * STRAIGHT * lacks);
        let side = side
            .normalized()
            .or_else(|| old.cross(Vec3::X).normalized())?;
        let mut bent = arc(old, new).rotate(side);
        let pole = reach.pole.and_then(|p| across(p - a, new).normalized());
        if let Some(pole) = pole {
            let angle = new.dot(bent.cross(pole)).atan2(bent.dot(pole));
            bent = Quat::from_axis_angle(new, angle * amount)?.rotate(bent);
        }
        let bent = across(bent, new).normalized()?;
        let far = (to - a).length();
        let far = far.clamp(
            (first - second).abs() + whole * 1e-4,
            // A limb the animation holds straighter than that may stay so.
            (whole * STRETCH).max((c - a).length()),
        );
        let along = (first * first - second * second + far * far) / (2.0 * far);
        let out = (first * first - along * along).max(0.0).sqrt();
        let knee = a + new * along + bent * out;
        let foot = a + new * far;
        let (was, is) = (old.cross(side), new.cross(bent));
        let thigh = between((b - a, was), (knee - a, is));
        let shin = between((c - b, was), (foot - knee, is));
        let own = turn_of(worlds.get(end)?);
        let last = match reach.end {
            End::Carried => shin,
            End::Kept(by) => Quat::IDENTITY.slerp(by, amount),
            End::Turned(to) => shin.slerp(to * own.conjugate(), amount),
        };
        let last = about(c, last, foot);
        let shin = about(b, shin, knee);
        let thigh = about(a, thigh, a);
        // Each takes back what the one above it did to it.
        self.carry(worlds, upper, thigh);
        self.carry(worlds, lower, shin * thigh.inverse()?);
        self.carry(worlds, end, last * shin.inverse()?);
        Some(())
    }

    /// Turns the node `head`, and the bones above it that share the turn, so that what it had in
    /// front at rest faces `aim`. False when nothing moves.
    pub fn aim(&self, worlds: &mut [Mat4], head: usize, aim: &Aim) -> bool {
        self.turn_to(worlds, head, aim).is_some()
    }

    fn turn_to(&self, worlds: &mut [Mat4], head: usize, aim: &Aim) -> Option<()> {
        let rest = turn_of(self.rest_worlds().get(head)?);
        let see = |worlds: &[Mat4]| {
            let world = worlds.get(head)?;
            let ahead = (turn_of(world) * rest.conjugate()).rotate(aim.front);
            Some((world.transform_point(Vec3::ZERO), ahead))
        };
        let (eyes, ahead) = see(worlds)?;
        let to = (aim.at - eyes).normalized()?;
        let limit = if aim.limit.is_finite() {
            aim.limit.clamp(0.0, BEHIND)
        } else {
            BEHIND
        };
        let angle = ahead.cross(to).length().atan2(ahead.dot(to));
        // Past its limit it holds there, and gives up on what is behind it, so that it does not
        // jump from one shoulder to the other.
        let past = ((angle - limit) / (std::f32::consts::PI - limit)).clamp(0.0, 1.0);
        let angle = angle.min(limit) * (1.0 - past * past) * part(aim.amount);
        let look = Quat::from_axis_angle(ahead.cross(to), angle)?.rotate(ahead);
        let mut chain = vec![head];
        while chain.len() < aim.bones.clamp(1, 16) {
            let Some(up) = chain.last().and_then(|n| self.up(*n)) else {
                break;
            };
            chain.push(up);
        }
        let count = chain.len();
        for (i, n) in chain.into_iter().rev().enumerate() {
            let (_, ahead) = see(worlds)?;
            let share = 1.0 / (count - i) as f32;
            let turn = Quat::IDENTITY.slerp(arc(ahead, look), share);
            let at = worlds.get(n)?.transform_point(Vec3::ZERO);
            self.carry(worlds, n, about(at, turn, at));
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::Rest;
    use super::*;

    /// A body of two bones and an end on each limb, given where each starts.
    fn body(bones: &[(&str, Option<usize>, [f32; 3])]) -> Rig {
        let mut out = Rig::default();
        for (i, (name, up, at)) in bones.iter().enumerate() {
            let at = Vec3::new(at[0], at[1], at[2]);
            let from = up.map_or(Vec3::ZERO, |p| {
                let [x, y, z] = bones[p].2;
                Vec3::new(x, y, z)
            });
            out.names.push((*name).to_string());
            out.parent.push(*up);
            out.order.push(i);
            out.rest.push(Rest {
                translation: at - from,
                rotation: Quat::IDENTITY,
                scale: Vec3::ONE,
                matrix: None,
            });
        }
        out
    }

    fn leg() -> Rig {
        body(&[
            ("hips", None, [0.0, 1.0, 0.0]),
            ("thigh", Some(0), [0.0, 1.0, 0.0]),
            ("shin", Some(1), [0.0, 0.5, 0.05]),
            ("foot", Some(2), [0.0, 0.0, 0.0]),
            ("toe", Some(3), [0.0, 0.0, 0.2]),
        ])
    }

    fn at(worlds: &[Mat4], n: usize) -> Vec3 {
        worlds[n].transform_point(Vec3::ZERO)
    }

    fn near(a: Vec3, b: Vec3) {
        assert!((a - b).length() < 2e-4, "{a:?} {b:?}");
    }

    fn to(x: f32, y: f32, z: f32) -> Reach {
        Reach {
            to: Vec3::new(x, y, z),
            pole: None,
            front: Vec3::Z,
            end: End::Carried,
            amount: 1.0,
        }
    }

    #[test]
    fn a_limb_gets_there_with_bones_as_long_as_they_were() {
        let rig = leg();
        let rest = rig.rest_worlds();
        for goal in [
            to(0.0, 0.3, 0.1),
            to(0.4, 0.4, -0.3),
            to(0.0, 1.5, 0.2),
            to(0.0, 0.0, 0.0),
        ] {
            let mut now = rest.clone();
            assert!(rig.reach(&mut now, 3, &goal));
            near(at(&now, 3), goal.to);
            near(at(&now, 1), at(&rest, 1));
            for (a, b) in [(1, 2), (2, 3), (3, 4)] {
                let long = |w: &[Mat4]| (at(w, a) - at(w, b)).length();
                assert!((long(&now) - long(&rest)).abs() < 1e-4);
            }
        }
        // Where it already is, nothing moves.
        let mut now = rest.clone();
        rig.reach(&mut now, 3, &to(0.0, 0.0, 0.0));
        for n in 0..5 {
            near(at(&now, n), at(&rest, n));
        }
    }

    #[test]
    fn a_knee_goes_ahead_or_to_the_side_it_is_told() {
        let rig = body(&[
            ("thigh", None, [0.0, 1.0, 0.0]),
            ("shin", Some(0), [0.0, 0.5, 0.0]),
            ("foot", Some(1), [0.0, 0.0, 0.0]),
        ]);
        let mut now = rig.rest_worlds();
        rig.reach(&mut now, 2, &to(0.0, 0.2, 0.0));
        near(at(&now, 1), Vec3::new(0.0, 0.6, 0.3));
        let mut now = rig.rest_worlds();
        let aside = Reach {
            pole: Some(Vec3::new(5.0, 0.0, 0.0)),
            ..to(0.0, 0.2, 0.0)
        };
        rig.reach(&mut now, 2, &aside);
        near(at(&now, 1), Vec3::new(0.3, 0.6, 0.0));
    }

    #[test]
    fn one_that_is_too_short_points_at_it_and_half_an_amount_goes_half_way() {
        let rig = leg();
        let rest = rig.rest_worlds();
        let mut now = rest.clone();
        rig.reach(&mut now, 3, &to(9.0, 1.0, 0.0));
        let end = at(&now, 3);
        assert!(end.x > 0.99 && (end.y - 1.0).abs() < 1e-3, "{end:?}");
        let mut now = rest.clone();
        let half = Reach {
            amount: 0.5,
            ..to(0.0, 0.4, 0.0)
        };
        rig.reach(&mut now, 3, &half);
        near(at(&now, 3), Vec3::new(0.0, 0.2, 0.0));
        // No numbers from outside break it.
        for bad in [to(f32::NAN, 0.0, 0.0), to(f32::INFINITY, 0.0, 0.0)] {
            let mut now = rest.clone();
            assert!(!rig.reach(&mut now, 3, &bad));
            assert_eq!(now, rest);
        }
        assert!(!rig.reach(&mut rest.clone(), 1, &to(0.0, 0.0, 0.0)));
        assert!(!rig.reach(&mut rest.clone(), 99, &to(0.0, 0.0, 0.0)));
    }

    #[test]
    fn a_foot_stays_flat_or_leans_with_the_ground() {
        let rig = leg();
        let mut now = rig.rest_worlds();
        let flat = Reach {
            end: End::Kept(Quat::IDENTITY),
            ..to(0.0, 0.3, 0.0)
        };
        rig.reach(&mut now, 3, &flat);
        near(at(&now, 4), Vec3::new(0.0, 0.3, 0.2));
        let quarter = Quat::from_axis_angle(Vec3::X, -std::f32::consts::FRAC_PI_2).unwrap();
        for end in [End::Kept(quarter), End::Turned(quarter)] {
            let mut now = rig.rest_worlds();
            rig.reach(&mut now, 3, &Reach { end, ..flat });
            near(at(&now, 4), Vec3::new(0.0, 0.5, 0.0));
        }
    }

    fn neck() -> Rig {
        body(&[
            ("chest", None, [0.0, 1.0, 0.0]),
            ("neck", Some(0), [0.0, 1.4, 0.0]),
            ("head", Some(1), [0.0, 1.5, 0.0]),
            ("nose", Some(2), [0.0, 1.5, 0.1]),
        ])
    }

    #[test]
    fn a_head_turns_to_what_it_looks_at_up_to_its_limit() {
        let rig = neck();
        let aim = |x: f32, z: f32, bones| Aim {
            at: Vec3::new(x, 1.5, z),
            front: Vec3::Z,
            limit: 1.0,
            bones,
            amount: 1.0,
        };
        let faces = |aim: &Aim| {
            let mut now = rig.rest_worlds();
            assert!(rig.aim(&mut now, 2, aim));
            let v = at(&now, 3) - at(&now, 2);
            v.x.atan2(v.z)
        };
        for bones in [1, 2, 3, 50] {
            assert!((faces(&aim(1.0, 2.0, bones)) - 0.5_f32.atan()).abs() < 1e-3);
        }
        let most = faces(&aim(1.0, 0.0, 1));
        assert!(most > 0.8 && most <= 1.0, "{most}");
        // From one shoulder to the other there is no jump.
        let (left, right) = (faces(&aim(0.01, -1.0, 1)), faces(&aim(-0.01, -1.0, 1)));
        assert!((left - right).abs() < 0.05, "{left} {right}");
        // The neck takes its share.
        let mut now = rig.rest_worlds();
        rig.aim(&mut now, 2, &aim(1.0, 1.0, 2));
        let neck = turn_of(&now[1]).rotate(Vec3::Z);
        let share = neck.x.atan2(neck.z) / std::f32::consts::FRAC_PI_4;
        assert!((share - 0.5).abs() < 0.01, "{share}");
    }
}
