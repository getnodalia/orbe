// SPDX-License-Identifier: MIT
//! Joints: what ties bodies together.

use crate::shape::MAX_EXTENT;
use crate::world::{cross_sv, finite_vec, Body, BodyId};
use orbe_core::Handle;
use orbe_math::Vec2;

/// Identifies a joint in a [`crate::World`].
pub type JointId = Handle<Joint>;

/// Share of a joint's error put right per step.
const PULL: f32 = 0.2;
/// Most conditions one joint sets.
const MAX_ROWS: usize = 4;

/// What a joint lets the bodies do. Places are in the world, as the bodies stand when it is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JointKind {
    /// Both hold on to one point and turn around it.
    Pin {
        /// The point.
        at: Vec2,
        /// How much it gives, 0 for not at all: units per second it yields for each unit of force.
        softness: f32,
        /// The least and the most the second body may be turned from the first, in radians.
        limits: Option<(f32, f32)>,
        /// How fast the second body is made to turn from the first, in radians per second.
        motor: Option<f32>,
    },
    /// A spring between a point of each body.
    Spring {
        /// Where it holds the first body.
        from: Vec2,
        /// Where it holds the second.
        to: Vec2,
        /// The length at which it neither pulls nor pushes.
        rest: f32,
        /// Force per unit of length it is stretched.
        stiffness: f32,
        /// Force per unit of speed it is stretched at.
        damping: f32,
    },
    /// A point of the second body slides along a line of the first.
    Groove {
        /// One end of the line.
        from: Vec2,
        /// The other end.
        to: Vec2,
        /// The point that slides.
        at: Vec2,
    },
}

/// How to create a joint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointDef {
    /// What it lets the bodies do.
    pub kind: JointKind,
    /// The first body; `None` for the world itself.
    pub a: Option<BodyId>,
    /// The second body; `None` for the world itself.
    pub b: Option<BodyId>,
    /// Whether the two still collide with each other.
    pub collide: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    Pin {
        a: Vec2,
        b: Vec2,
        softness: f32,
        limits: Option<(f32, f32)>,
        motor: Option<f32>,
        turned: f32,
    },
    Spring {
        a: Vec2,
        b: Vec2,
        rest: f32,
        stiffness: f32,
        damping: f32,
    },
    Groove {
        from: Vec2,
        to: Vec2,
        b: Vec2,
    },
}

/// A joint in a world. Its places are kept in each body's own space, from the centre of mass.
#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    pub(crate) a: Option<BodyId>,
    pub(crate) b: Option<BodyId>,
    pub(crate) collide: bool,
    held: Held,
    /// What each condition took last step.
    totals: [f32; MAX_ROWS],
}

/// One condition on the bodies' speeds: along a direction at an arm from each centre, or on how
/// they turn when `turning`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Row {
    slot: usize,
    turning: bool,
    dir: Vec2,
    ra: Vec2,
    rb: Vec2,
    /// The speed to reach.
    target: f32,
    /// How much the condition gives way for what it already took.
    give: f32,
    mass: f32,
    least: f32,
    most: f32,
    pub(crate) total: f32,
}

/// Where a point given from a body's centre is: the arm to it and the place itself.
fn reach(body: Option<&Body>, local: Vec2) -> (Vec2, Vec2) {
    match body {
        Some(b) => {
            let arm = local.rotated(b.angle());
            (arm, b.centre() + arm)
        }
        None => (Vec2::ZERO, local),
    }
}

/// The other way round: a place in the world, from the body's centre.
fn local(body: Option<&Body>, world: Vec2) -> Vec2 {
    body.map_or(world, |b| (world - b.centre()).rotated(-b.angle()))
}

fn angle(body: Option<&Body>) -> f32 {
    body.map_or(0.0, Body::angle)
}

impl Joint {
    pub(crate) fn new(def: &JointDef, a: Option<&Body>, b: Option<&Body>) -> Option<Joint> {
        let sized = |v: f32| v.is_finite() && (0.0..=MAX_EXTENT).contains(&v);
        let held = match def.kind {
            JointKind::Pin {
                at,
                softness,
                limits,
                motor,
            } => {
                let limits_ok =
                    limits.is_none_or(|(l, u)| l.is_finite() && u.is_finite() && l <= u);
                let ok = finite_vec(at)
                    && sized(softness)
                    && limits_ok
                    && motor.is_none_or(f32::is_finite);
                ok.then(|| Held::Pin {
                    a: local(a, at),
                    b: local(b, at),
                    softness,
                    limits,
                    motor,
                    turned: angle(b) - angle(a),
                })
            }
            JointKind::Spring {
                from,
                to,
                rest,
                stiffness,
                damping,
            } => {
                let ok = finite_vec(from)
                    && finite_vec(to)
                    && sized(rest)
                    && stiffness.is_finite()
                    && stiffness >= 0.0
                    && damping.is_finite()
                    && damping >= 0.0;
                ok.then(|| Held::Spring {
                    a: local(a, from),
                    b: local(b, to),
                    rest,
                    stiffness,
                    damping,
                })
            }
            JointKind::Groove { from, to, at } => {
                let ok = finite_vec(from)
                    && finite_vec(to)
                    && finite_vec(at)
                    && (to - from).normalized().is_some();
                ok.then(|| Held::Groove {
                    from: local(a, from),
                    to: local(a, to),
                    b: local(b, at),
                })
            }
        }?;
        Some(Joint {
            a: def.a,
            b: def.b,
            collide: def.collide,
            held,
            totals: [0.0; MAX_ROWS],
        })
    }

    pub(crate) fn holds(&self, id: BodyId) -> bool {
        self.a == Some(id) || self.b == Some(id)
    }

    /// Keeps it where it is on body `id`, whose centre of mass moved by minus `shift`.
    pub(crate) fn recentre(&mut self, id: BodyId, shift: Vec2) {
        let (first, second) = (self.a == Some(id), self.b == Some(id));
        let (on_a, on_b): (Vec<&mut Vec2>, &mut Vec2) = match &mut self.held {
            Held::Pin { a, b, .. } | Held::Spring { a, b, .. } => (vec![a], b),
            Held::Groove { from, to, b } => (vec![from, to], b),
        };
        if first {
            for p in on_a {
                *p = *p + shift;
            }
        }
        if second {
            *on_b = *on_b + shift;
        }
    }

    /// Whether a motor keeps it going.
    pub(crate) fn driven(&self) -> bool {
        matches!(self.held, Held::Pin { motor: Some(speed), .. } if speed != 0.0)
    }

    /// Sets a pin's motor. Returns whether this is a pin.
    pub(crate) fn drive(&mut self, to: Option<f32>) -> bool {
        match &mut self.held {
            Held::Pin { motor, .. } => {
                *motor = to;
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

    /// The conditions for the next step of `dt` seconds. Conditions that do not apply now forget
    /// what they took.
    pub(crate) fn rows(&self, a: Option<&Body>, b: Option<&Body>, dt: f32) -> Vec<Row> {
        let inverse = |body: Option<&Body>| body.map_or((0.0, 0.0), Body::inverse_mass);
        let ((ima, iia), (imb, iib)) = (inverse(a), inverse(b));
        let mut rows = Vec::with_capacity(MAX_ROWS);
        let mut add = |slot: usize, row: Row| {
            let k = if row.turning {
                iia + iib
            } else {
                let (x, y) = (row.ra.cross(row.dir), row.rb.cross(row.dir));
                ima + imb + iia * x * x + iib * y * y
            } + row.give;
            let total = self.totals.get(slot).copied().unwrap_or(0.0);
            if k > 0.0 && k.is_finite() && row.target.is_finite() {
                rows.push(Row {
                    slot,
                    mass: 1.0 / k,
                    total: total.clamp(row.least, row.most),
                    ..row
                });
            }
        };
        let along = |dir: Vec2, ra: Vec2, rb: Vec2, target: f32| Row {
            slot: 0,
            turning: false,
            dir,
            ra,
            rb,
            target,
            give: 0.0,
            mass: 0.0,
            least: f32::NEG_INFINITY,
            most: f32::INFINITY,
            total: 0.0,
        };
        let turning = |target: f32| Row {
            turning: true,
            ..along(Vec2::ZERO, Vec2::ZERO, Vec2::ZERO, target)
        };
        match self.held {
            Held::Pin {
                a: la,
                b: lb,
                softness,
                limits,
                motor,
                turned,
            } => {
                let ((ra, pa), (rb, pb)) = (reach(a, la), reach(b, lb));
                let off = pb - pa;
                for (slot, dir) in [Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0)]
                    .into_iter()
                    .enumerate()
                {
                    add(
                        slot,
                        Row {
                            give: softness / dt,
                            ..along(dir, ra, rb, -off.dot(dir) * PULL / dt)
                        },
                    );
                }
                let turn = angle(b) - angle(a) - turned;
                if let Some((least, most)) = limits {
                    if turn <= least {
                        let row = turning((least - turn) * PULL / dt);
                        add(2, Row { least: 0.0, ..row });
                    } else if turn >= most {
                        let row = turning((most - turn) * PULL / dt);
                        add(2, Row { most: 0.0, ..row });
                    }
                }
                let stopped = limits.is_some_and(|(least, most)| match motor {
                    Some(speed) => (speed < 0.0 && turn <= least) || (speed > 0.0 && turn >= most),
                    None => true,
                });
                if let Some(speed) = motor.filter(|_| !stopped) {
                    add(3, turning(speed));
                }
            }
            Held::Spring {
                a: la,
                b: lb,
                rest,
                stiffness,
                damping,
            } => {
                let ((ra, pa), (rb, pb)) = (reach(a, la), reach(b, lb));
                let long = (pb - pa).length();
                // The force the spring will have at the end of the step, which keeps even the
                // stiffest one from shaking.
                let soft = dt * (damping + dt * stiffness);
                if let Some(dir) = (pb - pa).normalized().filter(|_| soft > 0.0) {
                    let give = 1.0 / soft;
                    let target = -(long - rest) * dt * stiffness * give;
                    add(
                        0,
                        Row {
                            give,
                            ..along(dir, ra, rb, target)
                        },
                    );
                }
            }
            Held::Groove { from, to, b: lb } => {
                let ((_, start), (_, end)) = (reach(a, from), reach(a, to));
                let (rb, at) = reach(b, lb);
                let ra = a.map_or(Vec2::ZERO, |a| at - a.centre());
                if let Some(dir) = (end - start).normalized() {
                    let across = Vec2::new(-dir.y, dir.x);
                    let off = (at - start).dot(across);
                    add(0, along(across, ra, rb, -off * PULL / dt));
                    let gone = (at - start).dot(dir);
                    let long = (end - start).length();
                    if gone <= 0.0 {
                        let row = along(dir, ra, rb, -gone * PULL / dt);
                        add(1, Row { least: 0.0, ..row });
                    } else if gone >= long {
                        let row = along(dir, ra, rb, (long - gone) * PULL / dt);
                        add(1, Row { most: 0.0, ..row });
                    }
                }
            }
        }
        rows
    }
}

impl Row {
    fn speed(&self, body: Option<&Body>, arm: Vec2) -> f32 {
        body.map_or(0.0, |b| {
            if self.turning {
                b.angular_velocity()
            } else {
                (b.linear_velocity() + cross_sv(b.angular_velocity(), arm)).dot(self.dir)
            }
        })
    }

    pub(crate) fn apply(&self, work: &mut [Body], a: Option<usize>, b: Option<usize>, by: f32) {
        for (i, arm, by) in [(a, self.ra, -by), (b, self.rb, by)] {
            if let Some(body) = i.and_then(|i| work.get_mut(i)) {
                if self.turning {
                    body.twist(by);
                } else {
                    body.push(self.dir * by, arm);
                }
            }
        }
    }

    pub(crate) fn solve(&mut self, work: &mut [Body], a: Option<usize>, b: Option<usize>) {
        let speed = self.speed(b.and_then(|i| work.get(i)), self.rb)
            - self.speed(a.and_then(|i| work.get(i)), self.ra);
        let wanted = self.mass * (self.target - speed - self.give * self.total);
        let total = (self.total + wanted).clamp(self.least, self.most);
        let by = total - self.total;
        self.total = total;
        self.apply(work, a, b, by);
    }
}
