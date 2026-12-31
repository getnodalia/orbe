// SPDX-License-Identifier: MIT
//! How a particle moves after it is launched. With only gravity, or only steady braking, its
//! place is a formula; with anything else it is followed from its birth in equal steps, always the same ones,
//! so the same age gives the same place.

use orbe_math::{Vec2, Vec3};
use orbe_physics::Still;

use crate::emitter::Varied;
use crate::swirl::Swirl;
use crate::Surroundings;

/// The step a flight is followed with, in seconds.
const STEP: f32 = 1.0 / 60.0;
/// Most steps in a whole life; a long one takes larger steps.
const MAX_STEPS: f32 = 240.0;
/// Most things a flat particle meets in one step.
const MOST_BUMPS: usize = 3;

/// The forces on an emitter's particles and what they do when they touch something.
#[derive(Clone, Debug)]
pub(crate) struct Flight {
    pub(crate) flat: bool,
    pub(crate) gravity: Vec3,
    pub(crate) damping: Varied,
    pub(crate) linear: Varied,
    pub(crate) radial: Varied,
    pub(crate) tangential: Varied,
    /// Turns a second about the emitter, for a flat one.
    pub(crate) orbit: Varied,
    /// 1 bounces, 2 vanishes on contact, anything else goes through.
    pub(crate) collision: i64,
    pub(crate) friction: f32,
    pub(crate) bounce: f32,
    pub(crate) size: f32,
    pub(crate) attracted: bool,
    pub(crate) swirl: Option<Swirl>,
}

/// How one particle sets off, in the scene's space.
pub(crate) struct Launch {
    pub(crate) start: Vec3,
    /// Where its emitter was.
    pub(crate) centre: Vec3,
    /// Its direction, as long as one unit of its emitter's space.
    pub(crate) way: Vec3,
    pub(crate) speed: f32,
    /// A velocity it has besides, in the scene's space.
    pub(crate) carried: Vec3,
    /// When it was born, for what changes with time.
    pub(crate) born: f64,
    pub(crate) gravity: Vec3,
    /// What it drew for the braking, the three pushes and the orbit.
    pub(crate) picks: [f32; 5],
    pub(crate) life: f32,
}

/// Where a flight has got to.
pub(crate) struct Flown {
    pub(crate) position: Vec3,
    pub(crate) velocity: Vec3,
    /// Its places at the earlier ages asked for.
    pub(crate) before: Vec<Vec3>,
    /// The age at which it touched what it vanishes on; it got no further.
    pub(crate) gone: Option<f32>,
}

/// `v` made shorter by `by`, down to nothing.
fn braked(v: Vec3, by: f32) -> Vec3 {
    let long = v.length();
    if long > by {
        v * ((long - by) / long)
    } else {
        Vec3::ZERO
    }
}

impl Flight {
    fn is_simple(&self, launch: &Launch, around: &Surroundings) -> bool {
        self.swirl.is_none()
            && self.linear.is_zero()
            && self.radial.is_zero()
            && self.tangential.is_zero()
            && (self.orbit.is_zero() || !self.flat)
            && (self.damping.is_zero()
                || (self.damping.is_steady()
                    && launch.gravity == Vec3::ZERO
                    && launch.carried == Vec3::ZERO))
            && !self.collides(around)
            && (self.flat || !self.attracted || around.pulls.is_empty())
    }

    /// Whether there is something it does not go through.
    fn collides(&self, around: &Surroundings) -> bool {
        let nothing = if self.flat {
            around.ground.is_none()
        } else {
            around.solids.is_empty()
        };
        !nothing && matches!(self.collision, 1 | 2)
    }

    /// The speed left of `v` after touching something that faces `normal`.
    fn turned_back(&self, v: Vec3, normal: Vec3) -> Vec3 {
        let into = v.dot(normal);
        if into >= 0.0 {
            return v;
        }
        let across = (v - normal * into) * (1.0 - self.friction);
        across - normal * (into * self.bounce)
    }

    /// Takes a flat particle from `from` to `p`, or as far as the ground lets it, turning `v`
    /// back. True when it touched something.
    fn land(&self, ground: &Still, from: Vec3, p: &mut Vec3, v: &mut Vec3, dt: f32) -> bool {
        let (mut at, mut to) = (Vec2::new(from.x, from.y), Vec2::new(p.x, p.y));
        let (mut left, mut touched) = (1.0_f32, false);
        for _ in 0..MOST_BUMPS {
            let Some(bump) = ground.bump(at, to, self.size * 0.5) else {
                at = to;
                break;
            };
            if self.collision == 2 {
                *p = Vec3::new(bump.at.x, bump.at.y, p.z);
                return true;
            }
            touched = true;
            *v = self.turned_back(*v, Vec3::new(bump.normal.x, bump.normal.y, 0.0));
            // The rest of the step goes the new way.
            left *= 1.0 - bump.fraction;
            at = bump.at;
            to = at + Vec2::new(v.x, v.y) * (left * dt);
        }
        *p = Vec3::new(at.x, at.y, p.z);
        touched
    }

    /// Where the particle is at `age`, and was at the earlier `ages`, newest first (those before
    /// its birth are left out). `None` when that is no place.
    pub(crate) fn fly(
        &self,
        launch: &Launch,
        age: f32,
        ages: &[f32],
        around: &Surroundings,
    ) -> Option<Flown> {
        let mut ages: Vec<f32> = ages.to_vec();
        // The trail begins where the particle was born.
        let born = ages.iter().position(|a| *a <= 0.0);
        if let Some(first) = born {
            ages.truncate(first);
            ages.push(0.0);
        }
        if self.is_simple(launch, around) {
            let (position, velocity) = self.formula(launch, age);
            return Some(Flown {
                position,
                velocity,
                before: ages.iter().map(|a| self.formula(launch, *a).0).collect(),
                gone: None,
            });
        }
        self.follow(launch, age, &ages, around)
    }

    fn formula(&self, l: &Launch, age: f32) -> (Vec3, Vec3) {
        let brake = self.damping.at(l.picks[0], 0.0).max(0.0);
        let speed = l.speed.abs();
        let t = if brake > 0.0 {
            age.min(speed / brake)
        } else {
            age
        };
        let travel = (speed * t - 0.5 * brake * t * t).copysign(l.speed);
        let left = (speed - brake * t).max(0.0).copysign(l.speed);
        (
            l.start + l.way * travel + l.carried * age + l.gravity * (0.5 * age * age),
            l.way * left + l.carried + l.gravity * age,
        )
    }

    fn follow(&self, l: &Launch, age: f32, ages: &[f32], around: &Surroundings) -> Option<Flown> {
        let step = STEP.max(l.life / MAX_STEPS);
        let unit = l.way.length();
        let [brake, linear, radial, tangential, orbit] = l.picks;
        let (mut p, mut v, mut t) = (l.start, l.way * l.speed + l.carried, 0.0_f32);
        let mut places = vec![(0.0, p)];
        let mut gone = None;
        let collides = self.collides(around);
        while age - t > 1.0e-6 && gone.is_none() {
            let dt = step.min(age - t);
            let lived = t / l.life;
            let out = (p - l.centre).normalized().unwrap_or(Vec3::ZERO);
            let round = if self.flat { Vec3::Z } else { l.gravity };
            let round = out.cross(round).normalized().unwrap_or(Vec3::ZERO);
            let mut push = l.gravity
                + (v.normalized().unwrap_or(Vec3::ZERO) * self.linear.at(linear, lived)
                    + out * self.radial.at(radial, lived)
                    + round * -self.tangential.at(tangential, lived))
                    * unit;
            if self.attracted && !self.flat {
                for pull in &around.pulls {
                    push = push + pull.at(p);
                }
            }
            if let Some(swirl) = &self.swirl {
                push = push + swirl.at(p, l.born + f64::from(t));
            }
            v = braked(
                v + push * dt,
                self.damping.at(brake, lived).max(0.0) * unit * dt,
            );
            let from = p;
            p = p + v * dt;
            if self.flat && !self.orbit.is_zero() {
                let turn = self.orbit.at(orbit, lived) * std::f32::consts::TAU * dt;
                let (sin, cos) = turn.sin_cos();
                let d = p - l.centre;
                p = l.centre + Vec3::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos, 0.0);
            }
            let ground = around.ground.as_ref().filter(|_| self.flat && collides);
            if let Some(ground) = ground {
                if self.land(ground, from, &mut p, &mut v, dt) && self.collision == 2 {
                    gone = Some(t + dt);
                }
            }
            if !self.flat && collides {
                for solid in &around.solids {
                    let Some((depth, normal)) = solid.touch(p, self.size * 0.5) else {
                        continue;
                    };
                    if self.collision == 2 {
                        gone = Some(t + dt);
                        break;
                    }
                    p = p + normal * depth;
                    v = self.turned_back(v, normal);
                }
            }
            t += dt;
            if !ages.is_empty() {
                places.push((t, p));
            }
            if !p.is_finite() || !v.is_finite() {
                return None;
            }
        }
        Some(Flown {
            position: p,
            velocity: v,
            before: ages.iter().filter_map(|a| place_at(&places, *a)).collect(),
            gone,
        })
    }
}

/// The place at `t` among `places` in order of time.
fn place_at(places: &[(f32, Vec3)], t: f32) -> Option<Vec3> {
    let after = places.partition_point(|(at, _)| *at <= t);
    let (from, a) = *places.get(after.checked_sub(1)?)?;
    Some(match places.get(after) {
        Some(&(to, b)) => a.lerp(b, (t - from) / (to - from)),
        None => a,
    })
}
