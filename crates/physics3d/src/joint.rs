// SPDX-License-Identifier: MIT
//! Joints: what ties bodies together.

use crate::shape::MAX_EXTENT;
use crate::world::{finite_vec, Body, BodyId, Line, Motion};
use orbe_core::Handle;
use orbe_math::{Quat, Vec3};
use std::f32::consts::PI;

/// Identifies a joint in a [`crate::World`].
pub type JointId = Handle<Joint>;

/// Share of a joint's error put right per step.
const PULL: f32 = 0.2;
/// Most conditions one joint sets: for each of six axes its limits, its motor and its spring, and
/// the cone.
const MAX_ROWS: usize = 25;
const MOTORS: usize = 6;
const SPRINGS: usize = 12;
const CONE: usize = 18;
const UPPER: usize = 19;

/// How far a joint lets the bodies go along or around one of its axes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Travel {
    /// Not at all.
    #[default]
    Locked,
    /// As far as they like.
    Free,
    /// From the first to the second, in units or radians from how they stand when it is made.
    Between(f32, f32),
}

/// What moves the second body from the first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motor {
    /// The speed to reach, in units or radians per second.
    pub speed: f32,
    /// The most force or torque it takes to get there.
    pub strength: f32,
}

/// What pulls the second body back to one place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    /// Where it neither pulls nor pushes.
    pub rest: f32,
    /// Force or torque for each unit or radian away from there.
    pub stiffness: f32,
    /// Force or torque for each unit of speed.
    pub damping: f32,
}

/// What a joint does along or around one of its axes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Axis {
    /// How far it lets them go.
    pub travel: Travel,
    /// What moves them.
    pub motor: Option<Motor>,
    /// What pulls them back.
    pub spring: Option<Spring>,
}

impl Axis {
    /// One that lets the bodies go as far as they like.
    pub const FREE: Axis = Axis {
        travel: Travel::Free,
        motor: None,
        spring: None,
    };

    /// One that lets them go from `least` to `most`.
    pub fn between(least: f32, most: f32) -> Axis {
        Axis {
            travel: Travel::Between(least, most),
            ..Axis::FREE
        }
    }

    fn valid(&self) -> bool {
        let sized = |v: f32| v.is_finite() && v >= 0.0;
        let travel = match self.travel {
            Travel::Between(l, u) => l.is_finite() && u.is_finite() && l <= u,
            _ => true,
        };
        travel
            && self.motor.is_none_or(|m| m.valid())
            && self
                .spring
                .is_none_or(|s| s.rest.is_finite() && sized(s.stiffness) && sized(s.damping))
    }

    fn locked(&self) -> bool {
        match self.travel {
            Travel::Locked => true,
            Travel::Free => false,
            Travel::Between(l, u) => l == u && l == 0.0,
        }
    }
}

impl Motor {
    fn valid(&self) -> bool {
        self.speed.is_finite() && self.strength >= 0.0
    }
}

/// How to create a joint: a frame of three axes that both bodies hold on to, and what the second
/// one can do in it from the first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointDef {
    /// The first body; `None` for the world itself.
    pub a: Option<BodyId>,
    /// The second body; `None` for the world itself.
    pub b: Option<BodyId>,
    /// Where the frame is, in the world as the bodies stand when the joint is made.
    pub at: Vec3,
    /// How the frame is turned.
    pub turn: Quat,
    /// Moving along x, y and z.
    pub linear: [Axis; 3],
    /// Turning around x, y and z. When more than one of them is not locked, x is the twist and the
    /// other two the swing.
    pub angular: [Axis; 3],
    /// How far the second body's x axis can swing from the first's any way round, in radians.
    pub cone: Option<f32>,
    /// Whether the two still collide with each other.
    pub collide: bool,
}

impl JointDef {
    /// One that holds two bodies together as if they were one.
    pub fn weld(a: Option<BodyId>, b: Option<BodyId>, at: Vec3) -> JointDef {
        JointDef {
            a,
            b,
            at,
            turn: Quat::IDENTITY,
            linear: [Axis::default(); 3],
            angular: [Axis::default(); 3],
            cone: None,
            collide: false,
        }
    }

    /// One around whose point they turn every way.
    pub fn pin(a: Option<BodyId>, b: Option<BodyId>, at: Vec3) -> JointDef {
        JointDef {
            angular: [Axis::FREE; 3],
            ..JointDef::weld(a, b, at)
        }
    }

    /// One that turns around the z axis of `turn` only.
    pub fn hinge(a: Option<BodyId>, b: Option<BodyId>, at: Vec3, turn: Quat) -> JointDef {
        JointDef {
            turn,
            angular: [Axis::default(), Axis::default(), Axis::FREE],
            ..JointDef::weld(a, b, at)
        }
    }

    /// One that slides along the x axis of `turn` only.
    pub fn slider(a: Option<BodyId>, b: Option<BodyId>, at: Vec3, turn: Quat) -> JointDef {
        JointDef {
            turn,
            linear: [Axis::FREE, Axis::default(), Axis::default()],
            ..JointDef::weld(a, b, at)
        }
    }

    /// One that swings within a cone around the x axis of `turn` and twists up to `twist` both ways.
    pub fn cone(
        a: Option<BodyId>,
        b: Option<BodyId>,
        at: Vec3,
        turn: Quat,
        swing: f32,
        twist: f32,
    ) -> JointDef {
        JointDef {
            turn,
            angular: [Axis::between(-twist, twist), Axis::FREE, Axis::FREE],
            cone: Some(swing),
            ..JointDef::weld(a, b, at)
        }
    }
}

/// Where a body holds the frame, in its own space from the centre of mass.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hold {
    at: Vec3,
    turn: Quat,
}

impl Hold {
    fn new(body: Option<&Body>, at: Vec3, turn: Quat) -> Hold {
        match body {
            Some(b) => {
                let back = b.rotation().conjugate();
                Hold {
                    at: back.rotate(at - b.centre()),
                    turn: back * turn,
                }
            }
            None => Hold { at, turn },
        }
    }

    fn in_world(&self, body: Option<&Body>) -> (Vec3, Quat) {
        match body {
            Some(b) => (
                b.centre() + b.rotation().rotate(self.at),
                b.rotation() * self.turn,
            ),
            None => (self.at, self.turn),
        }
    }
}

/// A joint in a world.
#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    pub(crate) a: Option<BodyId>,
    pub(crate) b: Option<BodyId>,
    pub(crate) collide: bool,
    on_a: Hold,
    on_b: Hold,
    axes: [Axis; 6],
    cone: Option<f32>,
    /// What each condition took last step.
    totals: [f32; MAX_ROWS],
}

/// One condition on the bodies' speeds.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Row {
    slot: usize,
    pub(crate) line: Line,
    /// The speed to reach.
    target: f32,
    /// More speed than that, only to put right what is not where it has to be.
    mend: f32,
    /// How much the condition gives way for what it already took.
    give: f32,
    least: f32,
    most: f32,
    pub(crate) total: f32,
}

/// The turn as an axis times an angle of at most half a turn.
pub(crate) fn bend(q: Quat) -> Vec3 {
    let q = if q.w < 0.0 { negative(q) } else { q };
    let v = Vec3::new(q.x, q.y, q.z);
    let s = v.length();
    if s < 1e-6 {
        v * 2.0
    } else {
        v * (2.0 * s.atan2(q.w) / s)
    }
}

fn negative(q: Quat) -> Quat {
    Quat {
        x: -q.x,
        y: -q.y,
        z: -q.z,
        w: -q.w,
    }
}

/// How far around one axis a turn goes, from minus to plus half a turn.
fn twist(along: f32, w: f32) -> f32 {
    let t = 2.0 * along.atan2(w);
    if t > PI {
        t - 2.0 * PI
    } else if t < -PI {
        t + 2.0 * PI
    } else {
        t
    }
}

impl Joint {
    pub(crate) fn new(def: &JointDef, a: Option<&Body>, b: Option<&Body>) -> Option<Joint> {
        let turn = def.turn.normalized()?;
        let ok = finite_vec(def.at)
            && def.linear.iter().chain(&def.angular).all(Axis::valid)
            && def.cone.is_none_or(|c| (0.0..=MAX_EXTENT).contains(&c));
        let ([x, y, z], [u, v, w]) = (def.linear, def.angular);
        ok.then(|| Joint {
            a: def.a,
            b: def.b,
            collide: def.collide,
            on_a: Hold::new(a, def.at, turn),
            on_b: Hold::new(b, def.at, turn),
            axes: [x, y, z, u, v, w],
            cone: def.cone,
            totals: [0.0; MAX_ROWS],
        })
    }

    pub(crate) fn holds(&self, id: BodyId) -> bool {
        self.a == Some(id) || self.b == Some(id)
    }

    /// Keeps it where it is on body `id`, whose centre of mass moved by minus `shift`.
    pub(crate) fn recentre(&mut self, id: BodyId, shift: Vec3) {
        if self.a == Some(id) {
            self.on_a.at = self.on_a.at + shift;
        }
        if self.b == Some(id) {
            self.on_b.at = self.on_b.at + shift;
        }
    }

    /// Whether a motor keeps it going.
    pub(crate) fn driven(&self) -> bool {
        let goes = |a: &Axis| a.motor.is_some_and(|m| m.speed != 0.0 && m.strength > 0.0);
        self.axes.iter().any(goes)
    }

    /// Sets the motor of one of the six axes: x, y and z along, then around. Returns whether it
    /// was applied.
    pub(crate) fn drive(&mut self, axis: usize, motor: Option<Motor>) -> bool {
        match self.axes.get_mut(axis) {
            Some(a) if motor.is_none_or(|m| m.valid()) => {
                a.motor = motor;
                true
            }
            _ => false,
        }
    }

    pub(crate) fn remember(&mut self, row: &Row) {
        if let Some(t) = self.totals.get_mut(row.slot) {
            *t = if row.total.is_finite() {
                row.total
            } else {
                0.0
            };
        }
    }

    /// The conditions for the next step of `dt` seconds.
    pub(crate) fn rows(&self, a: Option<&Body>, b: Option<&Body>, dt: f32) -> Vec<Row> {
        let ((pa, ta), (pb, tb)) = (self.on_a.in_world(a), self.on_b.in_world(b));
        let units = [Vec3::X, Vec3::Y, Vec3::Z];
        let [own, other] = [ta, tb].map(|t| units.map(|u| t.rotate(u)));
        let mut rows = Rows {
            joint: self,
            dt,
            out: Vec::with_capacity(6),
        };
        let away = pb - pa;
        for (i, (dir, axis)) in own.into_iter().zip(self.axes).enumerate() {
            rows.axis(i, &axis, Line::along(a, b, dir, pb), away.dot(dir));
        }

        let between = ta.conjugate() * tb;
        let angular = self.axes.iter().skip(3);
        let loose: Vec<usize> = angular
            .clone()
            .enumerate()
            .filter(|(_, axis)| !axis.locked())
            .map(|(i, _)| i)
            .collect();
        // How far around each axis, and the axis itself.
        let turned: [(f32, Vec3); 3] = match (loose.as_slice(), own, other) {
            ([], [x, y, z], _) => {
                let e = bend(between);
                [(e.x, x), (e.y, y), (e.z, z)]
            }
            ([only], [x, y, z], [bx, by, bz]) => {
                // The free axis of both has to point the same way; around it they turn.
                let (off, along) = match only {
                    0 => (x.cross(bx), between.x),
                    1 => (y.cross(by), between.y),
                    _ => (z.cross(bz), between.z),
                };
                let mut each = [(off.dot(x), x), (off.dot(y), y), (off.dot(z), z)];
                if let Some(slot) = each.get_mut(*only) {
                    slot.0 = twist(along, between.w);
                }
                each
            }
            (_, [x, y, z], [bx, ..]) => {
                let around = twist(between.x, between.w);
                let back = Quat::from_axis_angle(Vec3::X, -around).unwrap_or_default();
                let swing = bend(between * back);
                let middle = (x + bx).normalized().unwrap_or(x);
                [(around, middle), (swing.y, y), (swing.z, z)]
            }
        };
        for (i, ((far, dir), axis)) in turned.into_iter().zip(angular).enumerate() {
            rows.axis(i + 3, axis, Line::around(a, b, dir), far);
        }
        let ([x, ..], [bx, ..]) = (own, other);
        if let Some((most, dir)) = self.cone.zip(x.cross(bx).normalized()) {
            let open = x.dot(bx).clamp(-1.0, 1.0).acos();
            let way = most - open;
            let to = if way < 0.0 {
                (0.0, way * PULL / dt)
            } else {
                (way / dt, 0.0)
            };
            let line = Line::around(a, b, dir);
            rows.add(CONE, line, to, (f32::NEG_INFINITY, 0.0));
        }
        rows.out
    }
}

/// The conditions of one joint as they are put together.
struct Rows<'a> {
    joint: &'a Joint,
    dt: f32,
    out: Vec<Row>,
}

impl Rows<'_> {
    fn add(&mut self, slot: usize, line: Line, (target, mend): (f32, f32), limits: (f32, f32)) {
        self.soft(slot, line, (target, mend), 0.0, limits);
    }

    fn soft(
        &mut self,
        slot: usize,
        line: Line,
        (target, mend): (f32, f32),
        give: f32,
        limits: (f32, f32),
    ) {
        let k = line.weight() + give;
        let total = self.joint.totals.get(slot).copied().unwrap_or(0.0);
        if k > 0.0 && k.is_finite() && target.is_finite() && mend.is_finite() {
            self.out.push(Row {
                slot,
                line,
                target,
                mend,
                give,
                least: limits.0,
                most: limits.1,
                total: total.clamp(limits.0, limits.1),
            });
        }
    }

    /// What the joint does on one axis, on which the second body is `far` from the first.
    fn axis(&mut self, i: usize, axis: &Axis, line: Line, far: f32) {
        let pull = PULL / self.dt;
        let any = (f32::NEG_INFINITY, f32::INFINITY);
        // Short of a stop it may go as fast as takes it there and no faster.
        let step = 1.0 / self.dt;
        let to = |stop: f32, past: bool| {
            let way = stop - far;
            if past {
                (0.0, way * pull)
            } else {
                (way * step, 0.0)
            }
        };
        let stops = match axis.travel {
            Travel::Locked => {
                self.add(i, line, (0.0, -far * pull), any);
                return;
            }
            Travel::Between(l, u) if l == u => {
                self.add(i, line, (0.0, (l - far) * pull), any);
                return;
            }
            Travel::Between(l, u) => Some((to(l, far < l), to(u, far > u))),
            Travel::Free => None,
        };
        if let Some(s) = axis.spring {
            // The force the spring will have at the end of the step, which keeps even the
            // stiffest one from shaking.
            let soft = self.dt * (s.damping + self.dt * s.stiffness);
            if soft > 0.0 {
                let give = 1.0 / soft;
                let target = -(far - s.rest) * self.dt * s.stiffness * give;
                self.soft(SPRINGS + i, line, (target, 0.0), give, any);
            }
        }
        if let Some(m) = axis.motor {
            let most = m.strength * self.dt;
            self.add(MOTORS + i, line, (m.speed, 0.0), (-most, most));
        }
        // The stops have the last word.
        if let Some((least, most)) = stops {
            self.add(i, line, least, (0.0, any.1));
            self.add(UPPER + i, line, most, (any.0, 0.0));
        }
    }
}

/// Most conditions of one joint that hold both ways: one for each axis.
const BLOCK: usize = 6;

/// The conditions of a joint for one step. Those that hold both ways are solved all at once, which
/// is what keeps a door on its hinge; the others one by one.
pub(crate) struct Ties {
    pub(crate) joint: JointId,
    a: Option<usize>,
    b: Option<usize>,
    block: Vec<Row>,
    /// What the block's conditions do to each other, the other way round.
    inverse: [[f32; BLOCK]; BLOCK],
    rest: Vec<(Row, Answer)>,
}

/// What the block does when a condition outside it pushes, so that a stop far from the hinge it
/// belongs to stops the body at once instead of bouncing it.
struct Answer {
    /// What each condition of the block takes for one unit of push.
    block: [f32; BLOCK],
    /// How much speed one unit of push still gives then; 0 when the block allows none.
    weight: f32,
}

impl Ties {
    pub(crate) fn new(joint: JointId, rows: Vec<Row>, a: Option<usize>, b: Option<usize>) -> Ties {
        let both = |r: &Row| r.least == f32::NEG_INFINITY && r.most == f32::INFINITY;
        let (block, rest): (Vec<Row>, Vec<Row>) = rows.into_iter().partition(both);
        let mut each = [[0.0; BLOCK]; BLOCK];
        for (i, (line, r)) in each.iter_mut().zip(&block).enumerate() {
            for (j, (to, s)) in line.iter_mut().zip(&block).enumerate() {
                *to = r.line.shared(&s.line) + if i == j { r.give } else { 0.0 };
            }
        }
        let inverse = inverse(each);
        let rest = rest.into_iter().map(|r| {
            let mut felt = [0.0; BLOCK];
            for (f, s) in felt.iter_mut().zip(&block) {
                *f = s.line.shared(&r.line);
            }
            let dot = |l: &[f32; BLOCK]| -> f32 { l.iter().zip(&felt).map(|(m, f)| m * f).sum() };
            let answers = inverse.map(|line| -dot(&line));
            let (alone, weight) = (r.line.weight(), r.line.weight() + dot(&answers));
            let answer = Answer {
                block: answers,
                weight: if weight > alone * 1e-5 { weight } else { 0.0 },
            };
            (r, answer)
        });
        let rest = rest.collect();
        Ties {
            joint,
            a,
            b,
            block,
            inverse,
            rest,
        }
    }

    pub(crate) fn rows(&self) -> impl Iterator<Item = &Row> {
        self.block.iter().chain(self.rest.iter().map(|(r, _)| r))
    }

    /// Pushes with what the conditions start from.
    pub(crate) fn start(&self, speeds: &mut [Motion]) {
        for row in self.rows() {
            row.line.push(speeds, self.a, self.b, row.total);
        }
    }

    /// One round; `mend` says whether to put right what is not in its place, too.
    pub(crate) fn solve(&mut self, speeds: &mut [Motion], mend: bool) {
        let mut wanted = [0.0; BLOCK];
        for (w, r) in wanted.iter_mut().zip(&self.block) {
            *w = r.wanted(speeds, self.a, self.b, mend);
        }
        for (r, line) in self.block.iter_mut().zip(&self.inverse) {
            let by: f32 = line.iter().zip(&wanted).map(|(m, w)| m * w).sum();
            r.line.push(speeds, self.a, self.b, by);
            r.total += by;
        }
        for (r, answer) in &mut self.rest {
            if answer.weight <= 0.0 {
                continue;
            }
            let wanted = r.wanted(speeds, self.a, self.b, mend) / answer.weight;
            let total = (r.total + wanted).clamp(r.least, r.most);
            let by = total - r.total;
            r.total = total;
            r.line.push(speeds, self.a, self.b, by);
            for (held, part) in self.block.iter_mut().zip(answer.block) {
                held.line.push(speeds, self.a, self.b, part * by);
                held.total += part * by;
            }
        }
    }
}

impl Row {
    /// The change of speed still missing.
    fn wanted(&self, speeds: &[Motion], a: Option<usize>, b: Option<usize>, mend: bool) -> f32 {
        let target = self.target + if mend { self.mend } else { 0.0 };
        target - self.line.speed(speeds, a, b) - self.give * self.total
    }
}

/// The inverse of a symmetric matrix. A condition that others already cover is left out.
fn inverse(mut m: [[f32; BLOCK]; BLOCK]) -> [[f32; BLOCK]; BLOCK] {
    let mut out = [[0.0; BLOCK]; BLOCK];
    for (i, line) in out.iter_mut().enumerate() {
        if let Some(d) = line.get_mut(i) {
            *d = 1.0;
        }
    }
    let diagonal: Vec<f32> = m
        .iter()
        .enumerate()
        .map(|(i, l)| l.get(i).copied().unwrap_or(0.0))
        .collect();
    let at = |line: &[f32; BLOCK], i: usize| line.get(i).copied().unwrap_or(0.0);
    for (p, was) in diagonal.into_iter().enumerate() {
        let (Some(row), Some(done)) = (m.get(p).copied(), out.get(p).copied()) else {
            continue;
        };
        let d = at(&row, p);
        let by = if d > was * 1e-5 && d > 0.0 {
            1.0 / d
        } else {
            0.0
        };
        let (row, done) = (row.map(|v| v * by), done.map(|v| v * by));
        for (i, (line, other)) in m.iter_mut().zip(&mut out).enumerate() {
            if i == p {
                (*line, *other) = (row, done);
                continue;
            }
            let f = at(line, p);
            for (x, y) in line.iter_mut().zip(row) {
                *x -= f * y;
            }
            for (x, y) in other.iter_mut().zip(done) {
                *x -= f * y;
            }
            if by == 0.0 {
                // Nothing passes through a condition that is left out.
                if let Some(x) = line.get_mut(p) {
                    *x = 0.0;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BodyDef, BodyKind, PhysicsError, Piece, Shape, World};
    use std::f32::consts::FRAC_PI_2;

    const DT: f32 = 1.0 / 60.0;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn cube(world: &mut World, at: Vec3) -> BodyId {
        let half = v(0.25, 0.25, 0.25);
        let piece = Piece::new(Shape::Box { half }).unwrap();
        world
            .add_body(BodyDef::new(BodyKind::Dynamic, vec![piece], at))
            .unwrap()
    }

    fn run(world: &mut World, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            world.step(DT);
        }
    }

    fn at(world: &World, id: BodyId) -> Vec3 {
        world.body(id).unwrap().position()
    }

    #[test]
    fn a_chain_hangs_without_stretching() {
        let mut w = World::new(v(0.0, -10.0, 0.0));
        let mut last = None;
        let mut links = Vec::new();
        for i in 0..10 {
            let link = cube(&mut w, v(0.5 + i as f32, 0.0, 0.0));
            let pin = JointDef::pin(last, Some(link), v(i as f32, 0.0, 0.0));
            w.add_joint(pin).unwrap();
            links.push(link);
            last = Some(link);
        }
        let mut worst = 0.0f32;
        for _ in 0..1200 {
            w.step(DT);
            let mut hook = Vec3::ZERO;
            for l in &links {
                let b = w.body(*l).unwrap();
                let half = b.rotation().rotate(v(0.5, 0.0, 0.0));
                worst = worst.max((b.position() - half - hook).length());
                hook = b.position() + half;
            }
        }
        assert!(worst < 0.15, "{worst}");
    }

    #[test]
    fn a_hinge_turns_around_its_axis_only() {
        let mut w = World::new(v(0.0, -10.0, 0.0));
        let door = cube(&mut w, v(1.0, 0.0, 0.0));
        w.add_joint(JointDef::hinge(
            None,
            Some(door),
            Vec3::ZERO,
            Quat::IDENTITY,
        ))
        .unwrap();
        w.apply_impulse_at(door, v(0.0, 0.0, 0.3), v(1.2, 0.3, 0.0));
        let mut lowest = 0.0f32;
        for _ in 0..600 {
            w.step(DT);
            let b = w.body(door).unwrap();
            assert!(b.position().z.abs() < 0.02, "{:?}", b.position());
            assert!((b.position().length() - 1.0).abs() < 0.02);
            assert!(b.rotation().rotate(Vec3::Z).z > 0.999);
            lowest = lowest.min(b.position().y);
        }
        assert!(lowest < -0.98);
    }

    #[test]
    fn a_heavy_door_does_not_bounce_off_its_stop() {
        let mut w = World::new(v(0.0, -10.0, 0.0));
        let door = cube(&mut w, v(3.0, 0.0, 0.0));
        let mut def = JointDef::hinge(None, Some(door), Vec3::ZERO, Quat::IDENTITY);
        def.angular[2] = Axis::between(-0.4, 0.4);
        w.add_joint(def).unwrap();
        run(&mut w, 2.0);
        for _ in 0..120 {
            w.step(DT);
            let angle = at(&w, door).y.atan2(at(&w, door).x);
            assert!((angle + 0.4).abs() < 0.01, "{angle}");
            assert!((at(&w, door).length() - 3.0).abs() < 0.01);
        }
    }

    #[test]
    fn a_hinge_stops_at_its_limits_and_a_motor_holds_its_speed() {
        // Around an axis that is not one of the world's.
        let turn = Quat::from_axis_angle(v(1.0, 2.0, -0.5), 1.1).unwrap();
        let mut w = World::new(Vec3::ZERO);
        let wheel = cube(&mut w, Vec3::ZERO);
        let mut def = JointDef::hinge(None, Some(wheel), Vec3::ZERO, turn);
        def.angular[2].motor = Some(Motor {
            speed: 2.0,
            strength: 50.0,
        });
        let hinge = w.add_joint(def).unwrap();
        run(&mut w, 1.0);
        let axis = turn.rotate(Vec3::Z);
        let spin = w.body(wheel).unwrap().angular_velocity();
        assert!((spin - axis * 2.0).length() < 0.01, "{spin:?}");
        // The other way, with limits.
        assert!(w.remove_joint(hinge));
        assert!(!w.drive(hinge, 5, None));
        w.place(wheel, Vec3::ZERO, Quat::IDENTITY);
        def.angular[2] = Axis::between(-0.5, 1.0);
        let hinge = w.add_joint(def).unwrap();
        for (speed, angle) in [(-3.0, -0.5), (3.0, 1.0)] {
            let motor = Motor {
                speed,
                strength: 50.0,
            };
            assert!(w.drive(hinge, 5, Some(motor)));
            run(&mut w, 2.0);
            let want = Quat::from_axis_angle(axis, angle).unwrap();
            let off = bend(want.conjugate() * w.body(wheel).unwrap().rotation());
            assert!(off.length() < 0.02, "{speed} {off:?}");
        }
        assert!(!w.drive(hinge, 6, None));
        let bad = Motor {
            speed: f32::NAN,
            strength: 1.0,
        };
        assert!(!w.drive(hinge, 5, Some(bad)));
    }

    #[test]
    fn a_condition_said_twice_does_not_break_the_others() {
        let mut m = [[0.0; BLOCK]; BLOCK];
        // The second is the same as the first.
        m[0] = [2.0, 2.0, 1.0, 0.0, 0.0, 0.0];
        m[1] = [2.0, 2.0, 1.0, 0.0, 0.0, 0.0];
        m[2] = [1.0, 1.0, 3.0, 0.0, 0.0, 0.0];
        let out = inverse(m);
        let wanted = [1.0, 1.0, -2.0];
        let got: Vec<f32> = (0..3)
            .map(|i| (0..3).map(|j| out[i][j] * wanted[j]).sum())
            .collect();
        for i in 0..3 {
            let back: f32 = (0..3).map(|j| m[i][j] * got[j]).sum();
            assert!((back - wanted[i]).abs() < 1e-4, "{got:?}");
        }
    }

    #[test]
    fn a_hinge_can_turn_more_than_once_around() {
        let mut w = World::new(Vec3::ZERO);
        let wheel = cube(&mut w, Vec3::ZERO);
        w.add_joint(JointDef::hinge(
            None,
            Some(wheel),
            Vec3::ZERO,
            Quat::IDENTITY,
        ))
        .unwrap();
        w.set_angular_velocity(wheel, Vec3::Z * 7.0);
        run(&mut w, 5.0);
        let spin = w.body(wheel).unwrap().angular_velocity();
        assert!((spin - Vec3::Z * 7.0).length() < 0.01, "{spin:?}");
    }

    #[test]
    fn a_slider_moves_along_its_axis_between_its_stops() {
        let turn = Quat::from_axis_angle(Vec3::Z, FRAC_PI_2).unwrap();
        let mut w = World::new(v(3.0, -10.0, 1.0));
        let lift = cube(&mut w, Vec3::ZERO);
        let mut def = JointDef::slider(None, Some(lift), Vec3::ZERO, turn);
        def.linear[0] = Axis::between(-2.0, 1.0);
        let rail = w.add_joint(def).unwrap();
        run(&mut w, 3.0);
        assert!((at(&w, lift) - v(0.0, -2.0, 0.0)).length() < 0.02);
        let motor = Motor {
            speed: 1.0,
            strength: 1000.0,
        };
        w.drive(rail, 0, Some(motor));
        run(&mut w, 1.0);
        assert!((at(&w, lift) - v(0.0, -1.0, 0.0)).length() < 0.04);
        run(&mut w, 4.0);
        assert!((at(&w, lift) - v(0.0, 1.0, 0.0)).length() < 0.03);
        assert!(bend(w.body(lift).unwrap().rotation()).length() < 0.01);
    }

    #[test]
    fn a_weld_carries_a_body_as_part_of_another() {
        let mut w = World::new(Vec3::ZERO);
        let (a, b) = (cube(&mut w, Vec3::ZERO), cube(&mut w, v(1.0, 0.0, 0.0)));
        w.add_joint(JointDef::weld(Some(a), Some(b), v(0.5, 0.0, 0.0)))
            .unwrap();
        w.apply_twist(a, v(0.02, 0.05, 0.03));
        run(&mut w, 5.0);
        let (a, b) = (w.body(a).unwrap(), w.body(b).unwrap());
        assert!(a.angular_velocity().length() > 0.1);
        assert!(bend(a.rotation().conjugate() * b.rotation()).length() < 0.02);
        let there = a.position() + a.rotation().rotate(Vec3::X);
        assert!((there - b.position()).length() < 0.02);
    }

    #[test]
    fn a_cone_keeps_an_arm_from_swinging_too_far() {
        let mut w = World::new(Vec3::ZERO);
        let arm = cube(&mut w, v(1.0, 0.0, 0.0));
        let def = JointDef::cone(None, Some(arm), Vec3::ZERO, Quat::IDENTITY, 0.6, 0.3);
        w.add_joint(def).unwrap();
        for push in [Vec3::Y, Vec3::Z, v(0.0, -1.0, 1.0)] {
            for _ in 0..240 {
                w.apply_impulse(arm, push * 0.01);
                w.apply_twist(arm, w.body(arm).unwrap().rotation().rotate(Vec3::X) * 0.002);
                w.step(DT);
            }
            let q = w.body(arm).unwrap().rotation();
            let open = q.rotate(Vec3::X).x.acos();
            assert!((open - 0.6).abs() < 0.03, "{push:?} {open}");
            let around = twist(q.x, q.w);
            assert!((around - 0.3).abs() < 0.03, "{push:?} {around}");
        }
    }

    #[test]
    fn a_spring_holds_a_weight_where_its_force_equals_it() {
        for stiffness in [20.0, 1.0e6] {
            let mut w = World::new(v(0.0, -10.0, 0.0));
            let b = cube(&mut w, Vec3::ZERO);
            let mass = w.body(b).unwrap().mass();
            let mut def = JointDef::weld(None, Some(b), Vec3::ZERO);
            def.linear[1] = Axis {
                spring: Some(Spring {
                    rest: 0.0,
                    stiffness,
                    damping: 1.0,
                }),
                ..Axis::FREE
            };
            w.add_joint(def).unwrap();
            run(&mut w, 10.0);
            let want = -10.0 * mass / stiffness;
            assert!(
                (at(&w, b).y - want).abs() < 1e-3,
                "{stiffness} {:?}",
                at(&w, b)
            );
        }
    }

    #[test]
    fn joints_that_make_no_sense_are_refused() {
        let mut w = World::new(Vec3::ZERO);
        let (a, b) = (cube(&mut w, Vec3::ZERO), cube(&mut w, Vec3::X));
        let good = JointDef::weld(Some(a), Some(b), Vec3::ZERO);
        let mut bad = vec![
            JointDef { b: Some(a), ..good },
            JointDef {
                a: None,
                b: None,
                ..good
            },
            JointDef {
                at: v(f32::NAN, 0.0, 0.0),
                ..good
            },
            JointDef {
                cone: Some(-1.0),
                ..good
            },
        ];
        let mut def = good;
        def.linear[1] = Axis::between(1.0, -1.0);
        bad.push(def);
        for def in bad {
            assert_eq!(w.add_joint(def), Err(PhysicsError::InvalidJoint));
        }
        // It goes with either of its bodies.
        let j = w.add_joint(good).unwrap();
        w.remove_body(b);
        assert!(w.joint(j).is_none());
        assert_eq!(w.add_joint(good), Err(PhysicsError::InvalidJoint));
    }

    #[test]
    fn a_body_made_anew_keeps_hanging_from_the_same_place() {
        let mut w = World::new(Vec3::ZERO);
        let b = cube(&mut w, Vec3::ZERO);
        w.add_joint(JointDef::pin(None, Some(b), v(0.0, 1.0, 0.0)))
            .unwrap();
        let half = v(0.25, 0.25, 0.25);
        let piece = Piece::at(Shape::Box { half }, v(2.0, 0.0, 0.0), Quat::IDENTITY);
        let def = BodyDef::new(BodyKind::Dynamic, vec![piece.unwrap()], Vec3::ZERO);
        w.remake(b, def).unwrap();
        run(&mut w, 1.0);
        assert!(at(&w, b).length() < 1e-3, "{:?}", at(&w, b));
    }
}
