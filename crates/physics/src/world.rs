// SPDX-License-Identifier: MIT
//! The physics world and its solver.

use crate::collide::{touch, Manifold};
use crate::fast::Met;
use crate::joint::{Joint, JointDef, JointId, Row};
use crate::rest::Rest;
use crate::shape::{Piece, Placed, Shape, MAX_EXTENT, MAX_PIECES};
use orbe_core::{Arena, Handle};
use orbe_math::Vec2;
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

/// Most bodies a world holds.
pub const MAX_BODIES: usize = 100_000;
/// Most joints a world holds.
pub const MAX_JOINTS: usize = 20_000;
/// Most contact manifolds one step keeps; further pairs are ignored for that step.
pub const MAX_CONTACTS: usize = 1_000_000;
/// Longest time step; longer ones are cut to this.
pub const MAX_STEP: f32 = 0.1;
/// Fastest a body may move or turn; faster ones are clamped.
pub const MAX_SPEED: f32 = 1.0e5;

/// Solver iterations per step.
const ITERATIONS: usize = 20;
/// Overlap that is tolerated so resting contacts stay stable.
const SLOP: f32 = 0.005;
/// Share of the remaining overlap removed per step.
const CORRECTION: f32 = 0.4;
/// Impact speed below which restitution is ignored.
const BOUNCE_THRESHOLD: f32 = 1.0;

/// Whether a body moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    /// Never moves; has infinite mass. A velocity given to it carries what rests on it along, like
    /// a conveyor belt.
    Static,
    /// Moves only when told to with [`World::move_to`] or [`World::walk`], and pushes what is in
    /// its way.
    Kinematic,
    /// Moves under gravity and collisions.
    Dynamic,
}

/// What can be changed about a body at any time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Traits {
    /// Bounciness, from 0 to 1.
    pub restitution: f32,
    /// Friction coefficient, 0 or more.
    pub friction: f32,
    /// How much of the world's gravity it feels.
    pub gravity_scale: f32,
    /// How fast it loses speed, per second.
    pub linear_damp: f32,
    /// How fast it stops turning, per second.
    pub angular_damp: f32,
    /// A force that always pushes it, through its centre.
    pub force: Vec2,
    /// A torque that always turns it.
    pub torque: f32,
    /// Whether it may fall asleep once it is at rest.
    pub sleeps: bool,
    /// The layers it is on, one per bit.
    pub layer: u32,
    /// The layers whose bodies stop it.
    pub mask: u32,
}

impl Default for Traits {
    fn default() -> Traits {
        Traits {
            restitution: 0.0,
            friction: 0.4,
            gravity_scale: 1.0,
            linear_damp: 0.0,
            angular_damp: 0.0,
            force: Vec2::ZERO,
            torque: 0.0,
            sleeps: true,
            layer: 1,
            mask: 1,
        }
    }
}

impl Traits {
    fn valid(&self) -> bool {
        let damp = |v: f32| v.is_finite() && v >= 0.0;
        (0.0..=1.0).contains(&self.restitution)
            && damp(self.friction)
            && damp(self.linear_damp)
            && damp(self.angular_damp)
            && self.gravity_scale.is_finite()
            && self.force.is_finite()
            && self.torque.is_finite()
    }
}

/// How to create a body.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyDef {
    /// Static, kinematic or dynamic.
    pub kind: BodyKind,
    /// What it is made of: up to [`MAX_PIECES`] shapes. A body without any falls and touches
    /// nothing.
    pub pieces: Vec<Piece>,
    /// Position of its origin.
    pub position: Vec2,
    /// Rotation in radians.
    pub angle: f32,
    /// Mass per unit of area (dynamic bodies).
    pub density: f32,
    /// Its whole mass, instead of what `density` gives.
    pub mass: Option<f32>,
    /// Where its centre of mass is, from its origin, instead of where its shapes put it.
    pub middle: Option<Vec2>,
    /// Whether it never turns.
    pub upright: bool,
    /// Starting linear velocity.
    pub linear_velocity: Vec2,
    /// Starting angular velocity in radians per second.
    pub angular_velocity: f32,
    /// What can be changed later.
    pub traits: Traits,
}

impl BodyDef {
    /// A body of this kind and shape at `position` with density 1, friction 0.4 and no bounce.
    pub fn new(kind: BodyKind, shape: Shape, position: Vec2) -> BodyDef {
        BodyDef::of(kind, vec![Piece::from(shape)], position)
    }

    /// The same for a body made of several shapes.
    pub fn of(kind: BodyKind, pieces: Vec<Piece>, position: Vec2) -> BodyDef {
        BodyDef {
            kind,
            pieces,
            position,
            angle: 0.0,
            density: 1.0,
            mass: None,
            middle: None,
            upright: false,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.0,
            traits: Traits::default(),
        }
    }
}

/// Why a body or a joint could not be added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysicsError {
    /// A number in the definition is not finite or is out of range.
    InvalidBody,
    /// The world already holds [`MAX_BODIES`] bodies.
    TooManyBodies,
    /// The joint has a number out of range, or ties a body to itself or to one that is gone.
    InvalidJoint,
    /// The world already holds [`MAX_JOINTS`] joints.
    TooManyJoints,
}

impl fmt::Display for PhysicsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PhysicsError::InvalidBody => "the body has a non-finite or out-of-range value",
            PhysicsError::TooManyBodies => "the world has too many bodies",
            PhysicsError::InvalidJoint => "the joint has nothing to join or an out-of-range value",
            PhysicsError::TooManyJoints => "the world has too many joints",
        })
    }
}

impl std::error::Error for PhysicsError {}

/// A body in the world.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    kind: BodyKind,
    pieces: Arc<[Piece]>,
    /// Where the centre of mass is, from the origin.
    middle: Vec2,
    /// Where the centre of mass is in the world.
    centre: Vec2,
    angle: f32,
    linear_velocity: Vec2,
    angular_velocity: f32,
    traits: Traits,
    inv_mass: f32,
    inv_inertia: f32,
    /// The smallest it is across, to notice when it moves further than that in one step.
    pub(crate) slim: f32,
    pub(crate) rest: Rest,
}

impl Body {
    /// Static, kinematic or dynamic.
    pub fn kind(&self) -> BodyKind {
        self.kind
    }
    /// What it is made of.
    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }
    /// Position of its origin.
    pub fn position(&self) -> Vec2 {
        self.centre - self.middle.rotated(self.angle)
    }
    /// Where its centre of mass is in the world.
    pub fn centre(&self) -> Vec2 {
        self.centre
    }
    /// Rotation in radians.
    pub fn angle(&self) -> f32 {
        self.angle
    }
    /// Linear velocity.
    pub fn linear_velocity(&self) -> Vec2 {
        self.linear_velocity
    }
    /// Angular velocity in radians per second.
    pub fn angular_velocity(&self) -> f32 {
        self.angular_velocity
    }
    /// What can be changed about it.
    pub fn traits(&self) -> Traits {
        self.traits
    }
    /// Its mass; zero for a body that forces do not move.
    pub fn mass(&self) -> f32 {
        if self.inv_mass > 0.0 {
            1.0 / self.inv_mass
        } else {
            0.0
        }
    }
    /// How fast the point of the body at `point` in the world moves.
    pub fn velocity_at(&self, point: Vec2) -> Vec2 {
        self.linear_velocity + cross_sv(self.angular_velocity, point - self.centre)
    }

    /// Its pieces where they stand.
    pub(crate) fn placed(&self) -> impl Iterator<Item = Placed> + '_ {
        let at = self.position();
        self.pieces
            .iter()
            .map(move |p| Placed::new(p, at, self.angle))
    }

    /// Axis-aligned bounds as `(min, max)`.
    pub(crate) fn bounds(&self) -> (Vec2, Vec2) {
        bounds_of(self.placed())
    }

    /// How far it goes in `dt` seconds if nothing stops it.
    pub(crate) fn way(&self, dt: f32) -> Vec2 {
        if self.awake() {
            self.linear_velocity * dt
        } else {
            Vec2::ZERO
        }
    }

    /// How fast it moves and how fast it turns.
    pub(crate) fn pace(&self) -> (f32, f32) {
        (self.linear_velocity.length(), self.angular_velocity.abs())
    }

    pub(crate) fn stopped(&self) -> bool {
        self.linear_velocity == Vec2::ZERO && self.angular_velocity == 0.0
    }

    pub(crate) fn stop(&mut self) {
        self.linear_velocity = Vec2::ZERO;
        self.angular_velocity = 0.0;
    }

    pub(crate) fn place(&mut self, position: Vec2, angle: f32) {
        self.angle = angle;
        self.centre = position + self.middle.rotated(angle);
    }

    pub(crate) fn inverse_mass(&self) -> (f32, f32) {
        (self.inv_mass, self.inv_inertia)
    }

    pub(crate) fn push(&mut self, impulse: Vec2, arm: Vec2) {
        self.linear_velocity = self.linear_velocity + impulse * self.inv_mass;
        self.angular_velocity += self.inv_inertia * arm.cross(impulse);
    }

    pub(crate) fn twist(&mut self, impulse: f32) {
        self.angular_velocity += self.inv_inertia * impulse;
    }
}

pub(crate) fn bounds_of(placed: impl Iterator<Item = Placed>) -> (Vec2, Vec2) {
    let mut lo = Vec2::new(f32::INFINITY, f32::INFINITY);
    let mut hi = Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
    for p in placed {
        let (a, b) = p.bounds();
        lo = Vec2::new(lo.x.min(a.x), lo.y.min(a.y));
        hi = Vec2::new(hi.x.max(b.x), hi.y.max(b.y));
    }
    (lo, hi)
}

/// Whether two bounds meet.
pub(crate) fn meet(a: (Vec2, Vec2), b: (Vec2, Vec2)) -> bool {
    a.0.x <= b.1.x && b.0.x <= a.1.x && a.0.y <= b.1.y && b.0.y <= a.1.y
}

/// Identifies a body in a [`World`].
pub type BodyId = Handle<Body>;

/// Where two bodies touched, from the first one's centre in its own space, and the push that took.
type Kept = (Vec2, Vec2);

/// A set of bodies and the rules they move by.
#[derive(Debug)]
pub struct World {
    pub(crate) bodies: Arena<Body>,
    pub(crate) joints: Arena<Joint>,
    gravity: Vec2,
    pub(crate) contacts: Vec<(BodyId, BodyId, Manifold)>,
    /// What held the bodies that touch, to start from next time.
    kept: HashMap<(BodyId, BodyId), Vec<Kept>>,
}

pub(crate) fn finite_vec(v: Vec2) -> bool {
    v.is_finite() && v.x.abs() <= MAX_EXTENT && v.y.abs() <= MAX_EXTENT
}

fn clamp_speed(v: Vec2) -> Vec2 {
    let len = v.length();
    if len > MAX_SPEED {
        v * (MAX_SPEED / len)
    } else {
        v
    }
}

/// `w x r` for a scalar angular velocity.
pub(crate) fn cross_sv(w: f32, r: Vec2) -> Vec2 {
    Vec2::new(-w * r.y, w * r.x)
}

/// The body `def` describes.
fn build(def: BodyDef) -> Result<Body, PhysicsError> {
    let ok = def.pieces.len() <= MAX_PIECES
        && def.pieces.iter().all(Piece::valid)
        && finite_vec(def.position)
        && def.angle.is_finite()
        && def.density.is_finite()
        && def.density > 0.0
        && def.density <= MAX_EXTENT
        && def.linear_velocity.is_finite()
        && def.angular_velocity.is_finite()
        && def.traits.valid();
    if !ok {
        return Err(PhysicsError::InvalidBody);
    }
    let (inv_mass, middle, inv_inertia) = match def.kind {
        BodyKind::Static | BodyKind::Kinematic => (0.0, Vec2::ZERO, 0.0),
        BodyKind::Dynamic => {
            let (mass, middle, inertia) = weigh(&def).ok_or(PhysicsError::InvalidBody)?;
            let turns = if def.upright { 0.0 } else { 1.0 / inertia };
            (1.0 / mass, middle, turns)
        }
    };
    let slim = def
        .pieces
        .iter()
        .map(|p| {
            let mut p = *p;
            p.offset = Vec2::ZERO;
            let (lo, hi) = Placed::new(&p, Vec2::ZERO, 0.0).bounds();
            (hi.x - lo.x).min(hi.y - lo.y)
        })
        .fold(f32::INFINITY, f32::min);
    let mut body = Body {
        kind: def.kind,
        pieces: def.pieces.into(),
        middle,
        centre: Vec2::ZERO,
        angle: 0.0,
        linear_velocity: clamp_speed(def.linear_velocity),
        angular_velocity: def.angular_velocity.clamp(-MAX_SPEED, MAX_SPEED),
        traits: def.traits,
        inv_mass,
        inv_inertia,
        slim,
        rest: Rest::default(),
    };
    body.place(def.position, def.angle);
    Ok(body)
}

/// Mass, centre of mass and moment of inertia around it.
fn weigh(def: &BodyDef) -> Option<(f32, Vec2, f32)> {
    if def.pieces.is_empty() {
        let mass = def.mass.unwrap_or(def.density);
        let middle = def.middle.unwrap_or(Vec2::ZERO);
        let ok = mass.is_finite() && mass > 0.0 && finite_vec(middle);
        return ok.then_some((mass, middle, mass));
    }
    let (mut area, mut centre) = (0.0, Vec2::ZERO);
    let bulks: Vec<_> = def
        .pieces
        .iter()
        .map(|p| {
            let mut b = p.shape.bulk();
            b.centre = p.offset + b.centre.rotated(p.angle);
            area += b.area;
            centre = centre + b.centre * b.area;
            b
        })
        .collect();
    let centre = def.middle.unwrap_or(centre / area);
    let mass = def.mass.unwrap_or(def.density * area);
    let round: f32 = bulks
        .iter()
        .map(|b| b.area / area * (b.inertia + (b.centre - centre).length_squared()))
        .sum();
    let inertia = mass * round;
    let ok = |v: f32| v.is_finite() && v > 0.0;
    (ok(mass) && ok(inertia) && finite_vec(centre)).then_some((mass, centre, inertia))
}

struct Constraint {
    a: usize,
    b: usize,
    ids: (BodyId, BodyId),
    /// Where it is, from the first body's centre in its own space.
    at: Vec2,
    normal: Vec2,
    ra: Vec2,
    rb: Vec2,
    /// Inverse mass and inertia of each body as this contact sees them: zero for a body the other
    /// one does not stop.
    ima: f32,
    iia: f32,
    imb: f32,
    iib: f32,
    mass_n: f32,
    mass_t: f32,
    bias: f32,
    friction: f32,
    jn: f32,
    jt: f32,
}

impl Constraint {
    /// How it pushes the second body and pushes the first one back.
    fn push(&self) -> Vec2 {
        self.normal * self.jn + Vec2::new(-self.normal.y, self.normal.x) * self.jt
    }

    /// Pushes with what it starts from.
    fn start(&self, work: &mut [Body]) {
        let push = self.push();
        if let Some(a) = work.get_mut(self.a) {
            a.linear_velocity = a.linear_velocity - push * self.ima;
            a.angular_velocity -= self.iia * self.ra.cross(push);
        }
        if let Some(b) = work.get_mut(self.b) {
            b.linear_velocity = b.linear_velocity + push * self.imb;
            b.angular_velocity += self.iib * self.rb.cross(push);
        }
    }
}

/// A contact by the places of its bodies in the step's list, with what each of them weighs in it.
struct Pressed {
    a: usize,
    b: usize,
    ima: f32,
    imb: f32,
    manifold: Manifold,
}

impl World {
    /// An empty world with this gravity (units per second squared).
    pub fn new(gravity: Vec2) -> World {
        let gravity = if gravity.is_finite() {
            gravity
        } else {
            Vec2::ZERO
        };
        World {
            bodies: Arena::new(),
            kept: HashMap::new(),
            joints: Arena::new(),
            gravity,
            contacts: Vec::new(),
        }
    }

    /// The gravity vector.
    pub fn gravity(&self) -> Vec2 {
        self.gravity
    }

    /// Sets the gravity; a non-finite vector is ignored.
    pub fn set_gravity(&mut self, gravity: Vec2) {
        if gravity.is_finite() && gravity != self.gravity {
            self.gravity = gravity;
            self.wake_all();
        }
    }

    /// How many bodies there are.
    pub fn len(&self) -> usize {
        self.bodies.len()
    }

    /// Whether there are no bodies.
    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    /// Adds a body.
    pub fn add_body(&mut self, def: BodyDef) -> Result<BodyId, PhysicsError> {
        let mut body = build(def)?;
        body.rouse();
        if self.bodies.len() >= MAX_BODIES {
            return Err(PhysicsError::TooManyBodies);
        }
        self.bodies.insert(body).ok_or(PhysicsError::TooManyBodies)
    }

    /// Makes a body anew from `def`, as another kind or of other pieces, keeping its joints where
    /// they hold it. It stays as it was when `def` is not valid.
    pub fn remake(&mut self, id: BodyId, def: BodyDef) -> Result<(), PhysicsError> {
        let mut body = build(def)?;
        body.rouse();
        let old = self.bodies.get_mut(id).ok_or(PhysicsError::InvalidBody)?;
        let shift = old.middle - body.middle;
        *old = body;
        let held: Vec<JointId> = self.joints.iter().map(|(h, _)| h).collect();
        for h in held {
            if let Some(j) = self.joints.get_mut(h) {
                j.recentre(id, shift);
            }
        }
        self.disturb(id);
        Ok(())
    }

    /// Removes a body and the joints that held it. Returns whether it existed.
    pub fn remove_body(&mut self, id: BodyId) -> bool {
        self.disturb(id);
        let loose: Vec<JointId> = self
            .joints
            .iter()
            .filter(|(_, j)| j.holds(id))
            .map(|(h, _)| h)
            .collect();
        for h in loose {
            self.remove_joint(h);
        }
        self.bodies.remove(id).is_some()
    }

    /// Looks a body up.
    pub fn body(&self, id: BodyId) -> Option<&Body> {
        self.bodies.get(id)
    }

    /// Ties two bodies together, or one to the world.
    pub fn add_joint(&mut self, def: JointDef) -> Result<JointId, PhysicsError> {
        if self.joints.len() >= MAX_JOINTS {
            return Err(PhysicsError::TooManyJoints);
        }
        let there = |id: Option<BodyId>| id.is_none_or(|id| self.bodies.get(id).is_some());
        if def.a == def.b || !there(def.a) || !there(def.b) {
            return Err(PhysicsError::InvalidJoint);
        }
        let body = |id: Option<BodyId>| id.and_then(|id| self.bodies.get(id));
        let joint = Joint::new(&def, body(def.a), body(def.b)).ok_or(PhysicsError::InvalidJoint)?;
        for id in [def.a, def.b].into_iter().flatten() {
            self.wake(id);
        }
        self.joints.insert(joint).ok_or(PhysicsError::TooManyJoints)
    }

    /// Looks a joint up.
    pub fn joint(&self, id: JointId) -> Option<&Joint> {
        self.joints.get(id)
    }

    /// Sets how fast a pin turns its second body from the first, or lets it turn freely. Returns
    /// whether it was applied.
    pub fn drive(&mut self, id: JointId, motor: Option<f32>) -> bool {
        let before = self.joints.get(id).cloned();
        let done = motor.is_none_or(f32::is_finite)
            && self.joints.get_mut(id).is_some_and(|j| j.drive(motor));
        if self.joints.get(id) != before.as_ref() {
            self.wake_tied(id);
        }
        done
    }

    /// Wakes the bodies a joint ties.
    fn wake_tied(&mut self, id: JointId) {
        let ends = self.joints.get(id).map(|j| [j.a, j.b]);
        for id in ends.into_iter().flatten().flatten() {
            self.wake(id);
        }
    }

    /// Takes a joint away. Returns whether it existed.
    pub fn remove_joint(&mut self, id: JointId) -> bool {
        self.wake_tied(id);
        self.joints.remove(id).is_some()
    }

    /// Changes a body with `how`, and wakes it and what touches it when that made a difference.
    /// Returns whether the body was there and `how` applied.
    fn alter(&mut self, id: BodyId, how: impl FnOnce(&mut Body) -> bool) -> bool {
        let Some(b) = self.bodies.get_mut(id) else {
            return false;
        };
        let before = b.clone();
        let done = how(b);
        let changed = *b != before;
        if changed && b.kind == BodyKind::Dynamic {
            b.rouse();
        } else if changed {
            self.disturb(id);
        }
        done
    }

    /// Sets a dynamic body's linear velocity, or how fast a static one carries things along.
    /// Returns whether it was applied.
    pub fn set_linear_velocity(&mut self, id: BodyId, v: Vec2) -> bool {
        self.alter(id, |b| {
            let ok = b.kind != BodyKind::Kinematic && v.is_finite();
            if ok {
                b.linear_velocity = clamp_speed(v);
            }
            ok
        })
    }

    /// Sets how fast a dynamic body turns, or how fast a static one turns things around it.
    /// Returns whether it was applied.
    pub fn set_angular_velocity(&mut self, id: BodyId, w: f32) -> bool {
        self.alter(id, |b| {
            let ok = b.kind != BodyKind::Kinematic && w.is_finite();
            if ok {
                b.angular_velocity = w.clamp(-MAX_SPEED, MAX_SPEED);
            }
            ok
        })
    }

    /// Changes a body's traits. Returns whether they were applied.
    pub fn set_traits(&mut self, id: BodyId, traits: Traits) -> bool {
        self.alter(id, |b| {
            if traits.valid() {
                b.traits = traits;
            }
            traits.valid()
        })
    }

    /// Puts a body somewhere else at once, keeping its speed. Returns whether it was applied.
    pub fn place(&mut self, id: BodyId, position: Vec2, angle: f32) -> bool {
        let ok = finite_vec(position) && angle.is_finite();
        let moves = self
            .bodies
            .get(id)
            .is_some_and(|b| b.position() != position || b.angle != angle);
        if ok && moves {
            // What leaned on it does so no longer.
            self.disturb(id);
        }
        self.alter(id, |b| {
            if ok {
                b.place(position, angle);
            }
            ok
        })
    }

    /// Moves a kinematic body to where it has to be after `dt` seconds, so that it pushes and
    /// carries what it meets at the speed that takes. Returns whether it was applied.
    pub fn move_to(&mut self, id: BodyId, position: Vec2, angle: f32, dt: f32) -> bool {
        match self.bodies.get_mut(id) {
            Some(b)
                if b.kind == BodyKind::Kinematic
                    && finite_vec(position)
                    && angle.is_finite()
                    && dt.is_finite()
                    && dt > 0.0 =>
            {
                b.linear_velocity = clamp_speed((position - b.position()) / dt);
                b.angular_velocity = ((angle - b.angle) / dt).clamp(-MAX_SPEED, MAX_SPEED);
                b.place(position, angle);
                true
            }
            _ => false,
        }
    }

    /// Says that a kinematic body has stopped, so that it no longer carries what rests on it.
    pub fn halt(&mut self, id: BodyId) {
        if let Some(b) = self
            .bodies
            .get_mut(id)
            .filter(|b| b.kind == BodyKind::Kinematic)
        {
            b.linear_velocity = Vec2::ZERO;
            b.angular_velocity = 0.0;
        }
    }

    /// Applies an impulse (mass times velocity change) to a dynamic body's centre.
    pub fn apply_impulse(&mut self, id: BodyId, impulse: Vec2) -> bool {
        let Some(at) = self.bodies.get(id).map(Body::centre) else {
            return false;
        };
        self.apply_impulse_at(id, impulse, at)
    }

    /// Applies an impulse to a dynamic body at `point` in the world, which may also turn it.
    pub fn apply_impulse_at(&mut self, id: BodyId, impulse: Vec2, point: Vec2) -> bool {
        match self.bodies.get_mut(id) {
            Some(b) if b.kind == BodyKind::Dynamic && impulse.is_finite() && finite_vec(point) => {
                let arm = point - b.centre;
                if impulse != Vec2::ZERO {
                    b.rouse();
                }
                b.push(impulse, arm);
                if !b.linear_velocity.is_finite() {
                    b.linear_velocity = Vec2::ZERO;
                }
                if !b.angular_velocity.is_finite() {
                    b.angular_velocity = 0.0;
                }
                b.linear_velocity = clamp_speed(b.linear_velocity);
                b.angular_velocity = b.angular_velocity.clamp(-MAX_SPEED, MAX_SPEED);
                true
            }
            _ => false,
        }
    }

    /// Turns a dynamic body by an impulse of torque.
    pub fn apply_twist(&mut self, id: BodyId, twist: f32) -> bool {
        match self.bodies.get_mut(id) {
            Some(b) if b.kind == BodyKind::Dynamic && twist.is_finite() => {
                if twist != 0.0 {
                    b.rouse();
                }
                let spin = b.angular_velocity + twist * b.inv_inertia;
                b.angular_velocity = if spin.is_finite() {
                    spin.clamp(-MAX_SPEED, MAX_SPEED)
                } else {
                    0.0
                };
                true
            }
            _ => false,
        }
    }

    /// The contacts found by the last step: the two bodies and their manifold, with the normal
    /// pointing from the first to the second. Bodies made of several shapes may meet in several.
    pub fn contacts(&self) -> &[(BodyId, BodyId, Manifold)] {
        &self.contacts
    }

    /// Advances the simulation by `dt` seconds. A non-finite or non-positive `dt` does nothing;
    /// one longer than [`MAX_STEP`] is cut to it.
    pub fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let dt = dt.min(MAX_STEP);
        let handles: Vec<BodyId> = self.bodies.iter().map(|(h, _)| h).collect();
        let places: HashMap<BodyId, usize> =
            handles.iter().enumerate().map(|(i, &h)| (h, i)).collect();
        self.wake_reached();
        let (mut work, (pressed, mut constraints)) = loop {
            let mut work: Vec<Body> = handles
                .iter()
                .filter_map(|&h| self.bodies.get(h).cloned())
                .collect();
            if work.len() != handles.len() {
                return;
            }

            for b in work.iter_mut().filter(|b| b.awake()) {
                let t = b.traits;
                let pull = self.gravity * t.gravity_scale + t.force * b.inv_mass;
                b.linear_velocity =
                    clamp_speed((b.linear_velocity + pull * dt) / (1.0 + t.linear_damp * dt));
                b.angular_velocity = (b.angular_velocity + t.torque * b.inv_inertia * dt)
                    / (1.0 + t.angular_damp * dt);
            }

            let found = self.find_contacts(&work, &handles, &places, dt);
            // What was asleep and is touched now takes part in this step too.
            if !self.wake_reached() {
                break (work, found);
            }
        };

        let mut rows: Vec<(JointId, Option<usize>, Option<usize>, Row)> = Vec::new();
        for (h, j) in self.joints.iter() {
            let at = |id: Option<BodyId>| id.and_then(|id| places.get(&id)).copied();
            let (a, b) = (at(j.a), at(j.b));
            let body = |i: Option<usize>| i.and_then(|i| work.get(i));
            if !(body(a).is_some_and(Body::awake) || body(b).is_some_and(Body::awake)) {
                continue;
            }
            for row in j.rows(body(a), body(b), dt) {
                rows.push((h, a, b, row));
            }
        }
        // Everything starts from what held it last time, so that chains stay taut and piles up.
        for (_, a, b, row) in &rows {
            row.apply(&mut work, *a, *b, row.total);
        }

        for c in &constraints {
            c.start(&mut work);
        }

        for _ in 0..ITERATIONS {
            for (_, a, b, row) in rows.iter_mut() {
                row.solve(&mut work, *a, *b);
            }
            for c in constraints.iter_mut() {
                solve(&mut work, c);
            }
        }
        for (h, _, _, row) in &rows {
            if let Some(j) = self.joints.get_mut(*h) {
                j.remember(row);
            }
        }
        let bodies = &self.bodies;
        let idle = |id: &BodyId| bodies.get(*id).is_some_and(|b| !b.active());
        self.kept.retain(|(a, b), _| idle(a) && idle(b));
        for c in &constraints {
            let push = c.push();
            if push.is_finite() {
                self.kept.entry(c.ids).or_default().push((c.at, push));
            }
        }

        for (i, &h) in handles.iter().enumerate() {
            let Some(b) = work.get_mut(i).filter(|b| b.awake()) else {
                continue;
            };
            b.linear_velocity = clamp_speed(b.linear_velocity);
            b.angular_velocity = b.angular_velocity.clamp(-MAX_SPEED, MAX_SPEED);
            let mut motion = b.linear_velocity * dt;
            // Something fast stops where it would have gone through a thing that stays put.
            if motion.length() > b.slim * 0.5 {
                motion = motion * self.free_way(h, b, motion, (b.slim * 0.1).min(0.02));
            }
            let (centre, angle) = (b.centre + motion, b.angle + b.angular_velocity * dt);
            if finite_vec(centre) && angle.is_finite() {
                (b.centre, b.angle) = (centre, angle);
            } else {
                // Out of range: stop rather than propagate garbage.
                b.linear_velocity = Vec2::ZERO;
                b.angular_velocity = 0.0;
            }
        }

        // Push overlapping bodies apart so resting contacts do not sink.
        for p in &pressed {
            let total = p.ima + p.imb;
            if total <= 0.0 {
                continue;
            }
            for c in p.manifold.contacts() {
                let push = p.manifold.normal * ((c.depth - SLOP).max(0.0) * CORRECTION / total);
                if let Some(a) = work.get_mut(p.a) {
                    a.centre = a.centre - push * p.ima;
                }
                if let Some(b) = work.get_mut(p.b) {
                    b.centre = b.centre + push * p.imb;
                }
            }
        }

        for (&h, b) in handles.iter().zip(work) {
            if let Some(slot) = self.bodies.get_mut(h) {
                *slot = b;
            }
        }
        self.settle(&handles, &places, dt);
    }

    /// Finds what touches what, remembers it, and says how the solver has to hold it.
    fn find_contacts(
        &mut self,
        work: &[Body],
        handles: &[BodyId],
        places: &HashMap<BodyId, usize>,
        dt: f32,
    ) -> (Vec<Pressed>, Vec<Constraint>) {
        let apart: Vec<(usize, usize)> = self
            .joints
            .iter()
            .filter(|(_, j)| !j.collide)
            .filter_map(|(_, j)| {
                let (a, b) = (*places.get(&j.a?)?, *places.get(&j.b?)?);
                Some((a.min(b), a.max(b)))
            })
            .collect();
        let placed: Vec<Vec<(Placed, (Vec2, Vec2))>> = work
            .iter()
            .map(|b| b.placed().map(|p| (p, p.bounds())).collect())
            .collect();
        // What rests on what stays as it was found.
        let bodies = &self.bodies;
        let idle = |id: &BodyId| bodies.get(*id).is_some_and(|b| !b.active());
        self.contacts.retain(|(a, b, _)| idle(a) && idle(b));
        let mut pressed = Vec::new();
        let mut constraints: Vec<Constraint> = Vec::new();
        for (i, j) in broadphase(work, dt) {
            let (Some(a), Some(b)) = (work.get(i), work.get(j)) else {
                continue;
            };
            let a_stops = a.traits.mask & b.traits.layer != 0;
            let b_stops = b.traits.mask & a.traits.layer != 0;
            if !(a_stops || b_stops) || apart.contains(&(i, j)) {
                continue;
            }
            let (ima, iia) = if a_stops {
                a.inverse_mass()
            } else {
                (0.0, 0.0)
            };
            let (imb, iib) = if b_stops {
                b.inverse_mass()
            } else {
                (0.0, 0.0)
            };
            let (Some(pa), Some(pb), Some(&ha), Some(&hb)) =
                (placed.get(i), placed.get(j), handles.get(i), handles.get(j))
            else {
                continue;
            };
            let mut kept = self.kept.get(&(ha, hb)).cloned().unwrap_or_default();
            let close = a.slim.min(b.slim) * 0.1;
            let mut met: Vec<Met> = Vec::new();
            for (p, p_bounds) in pa {
                for (q, q_bounds) in pb {
                    if self.contacts.len() + met.len() >= MAX_CONTACTS {
                        return (pressed, constraints);
                    }
                    if meet(*p_bounds, *q_bounds) {
                        let m = touch(p, q).filter(|m| lets_stop(p, q, m, a, b, dt));
                        met.extend(m.map(Met::now));
                    }
                }
            }
            if met.is_empty() {
                met.extend(Met::ahead((a, pa), (b, pb), dt));
            }
            for m in &met {
                self.contacts.push((ha, hb, m.manifold));
                pressed.push(Pressed {
                    a: i,
                    b: j,
                    ima,
                    imb,
                    manifold: m.manifold,
                });
            }
            let each = met
                .iter()
                .flat_map(|m| m.manifold.contacts().iter().map(move |c| (m, c)));
            for (m, c) in each {
                let n = m.manifold.normal;
                let (ra, rb) = (
                    c.point - (a.centre + m.gone.0),
                    c.point - (b.centre + m.gone.1),
                );
                let t = Vec2::new(-n.y, n.x);
                let k = |dir: Vec2| {
                    let (rna, rnb) = (ra.cross(dir), rb.cross(dir));
                    ima + imb + iia * rna * rna + iib * rnb * rnb
                };
                let (kn, kt) = (k(n), k(t));
                if !(kn > 0.0 && kt > 0.0) {
                    continue;
                }
                let speed = |b: &Body, r: Vec2| b.linear_velocity + cross_sv(b.angular_velocity, r);
                let vn = (speed(b, rb) - speed(a, ra)).dot(n);
                let e = a.traits.restitution.max(b.traits.restitution);
                let bias = if vn < -BOUNCE_THRESHOLD && e > 0.0 {
                    -e * vn
                } else {
                    // They may still come as close as they are.
                    -m.away / dt
                };
                let at = ra.rotated(-a.angle);
                let friction = (a.traits.friction * b.traits.friction).sqrt();
                let was = recall(&mut kept, at, close);
                let jn = was.dot(n).max(0.0);
                let most = friction * jn;
                constraints.push(Constraint {
                    a: i,
                    b: j,
                    ids: (ha, hb),
                    at,
                    normal: n,
                    ra,
                    rb,
                    ima,
                    iia,
                    imb,
                    iib,
                    mass_n: 1.0 / kn,
                    mass_t: 1.0 / kt,
                    bias,
                    friction,
                    jn,
                    jt: was.dot(t).clamp(-most, most),
                });
            }
        }
        (pressed, constraints)
    }
}

/// Whether shapes that only stop one way of moving stop this contact, whose normal goes from `p`
/// to `q`.
fn lets_stop(p: &Placed, q: &Placed, m: &Manifold, a: &Body, b: &Body, dt: f32) -> bool {
    let depth = m.contacts().iter().map(|c| c.depth).fold(0.0, f32::max);
    let at = m.contacts().first().map_or(a.centre, |c| c.point);
    let holds = |one: &Placed, towards: Vec2, relative: Vec2| {
        let Some(w) = one.one_way else { return true };
        let Some(way) = w.direction.normalized() else {
            return true;
        };
        // `towards` goes from the one-way shape to the other: against the way it stops.
        towards.dot(way) < -0.1
            && relative.dot(way) > -BOUNCE_THRESHOLD
            && depth <= w.margin.max(0.0) + relative.length() * dt + SLOP
    };
    let relative = b.velocity_at(at) - a.velocity_at(at);
    holds(p, m.normal, relative) && holds(q, -m.normal, -relative)
}

/// Whether what happens between two bodies has to be looked at: forces move one of them, and one is
/// not at rest.
fn pairs_up(a: &Body, b: &Body) -> bool {
    let moves = |b: &Body| b.kind == BodyKind::Dynamic;
    (moves(a) || moves(b)) && (a.active() || b.active())
}

/// Candidate pairs by sweeping along the x axis; two bodies that are at rest or that forces do
/// not move never pair.
fn broadphase(bodies: &[Body], dt: f32) -> Vec<(usize, usize)> {
    let mut order: Vec<(usize, Vec2, Vec2)> = bodies
        .iter()
        .enumerate()
        .map(|(i, b)| {
            // Where it is and where it may be by the end of the step.
            let ((lo, hi), way) = (b.bounds(), b.way(dt));
            let (least, most) = (
                Vec2::new(way.x.min(0.0), way.y.min(0.0)),
                Vec2::new(way.x.max(0.0), way.y.max(0.0)),
            );
            (i, lo + least, hi + most)
        })
        .collect();
    order.sort_by(|a, b| a.1.x.total_cmp(&b.1.x).then(a.0.cmp(&b.0)));
    let mut pairs = Vec::new();
    for (n, &(i, lo_i, hi_i)) in order.iter().enumerate() {
        for &(j, lo_j, hi_j) in order.iter().skip(n + 1) {
            if lo_j.x > hi_i.x {
                break;
            }
            if lo_j.y > hi_i.y || hi_j.y < lo_i.y {
                continue;
            }
            let (a, b) = if i < j { (i, j) } else { (j, i) };
            if bodies
                .get(a)
                .zip(bodies.get(b))
                .is_some_and(|(a, b)| pairs_up(a, b))
            {
                pairs.push((a, b));
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

/// The push that held the contact closest to `at` last time, taken from the list.
fn recall(kept: &mut Vec<Kept>, at: Vec2, close: f32) -> Vec2 {
    let mut best: Option<(f32, usize)> = None;
    for (i, (was, _)) in kept.iter().enumerate() {
        let far = (*was - at).length();
        if far <= close && best.is_none_or(|(least, _)| far < least) {
            best = Some((far, i));
        }
    }
    best.map_or(Vec2::ZERO, |(_, i)| kept.swap_remove(i).1)
}

fn solve(work: &mut [Body], c: &mut Constraint) {
    let (Some(a), Some(b)) = (work.get(c.a), work.get(c.b)) else {
        return;
    };
    let (mut va, mut wa, mut vb, mut wb) = (
        a.linear_velocity,
        a.angular_velocity,
        b.linear_velocity,
        b.angular_velocity,
    );
    let n = c.normal;
    let t = Vec2::new(-n.y, n.x);

    let apply = |p: Vec2, va: &mut Vec2, wa: &mut f32, vb: &mut Vec2, wb: &mut f32| {
        *va = *va - p * c.ima;
        *wa -= c.iia * c.ra.cross(p);
        *vb = *vb + p * c.imb;
        *wb += c.iib * c.rb.cross(p);
    };
    let relative = |va: Vec2, wa: f32, vb: Vec2, wb: f32| {
        (vb + cross_sv(wb, c.rb)) - (va + cross_sv(wa, c.ra))
    };

    // Holding against sliding first leaves the last word to not going in.
    let vt = relative(va, wa, vb, wb).dot(t);
    let max_t = c.friction * c.jn;
    let new_jt = (c.jt + c.mass_t * -vt).clamp(-max_t, max_t);
    apply(t * (new_jt - c.jt), &mut va, &mut wa, &mut vb, &mut wb);

    let vn = relative(va, wa, vb, wb).dot(n);
    let new_jn = (c.jn + c.mass_n * (-vn + c.bias)).max(0.0);
    apply(n * (new_jn - c.jn), &mut va, &mut wa, &mut vb, &mut wb);
    c.jn = new_jn;
    c.jt = new_jt;

    if let Some(a) = work.get_mut(c.a) {
        a.linear_velocity = va;
        a.angular_velocity = wa;
    }
    if let Some(b) = work.get_mut(c.b) {
        b.linear_velocity = vb;
        b.angular_velocity = wb;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::joint::JointKind;
    use crate::shape::{Hull, OneWay};

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    fn floor(world: &mut World) -> BodyId {
        world
            .add_body(BodyDef::new(
                BodyKind::Static,
                Shape::Box { half: v(50.0, 1.0) },
                v(0.0, 11.0),
            ))
            .unwrap()
    }

    fn dynamic(world: &mut World, shape: Shape, at: Vec2) -> BodyId {
        world
            .add_body(BodyDef::new(BodyKind::Dynamic, shape, at))
            .unwrap()
    }

    #[test]
    fn free_fall_matches_the_formula() {
        let mut w = World::new(v(0.0, 10.0));
        let b = dynamic(&mut w, Shape::Circle { radius: 0.5 }, v(0.0, 0.0));
        for _ in 0..60 {
            w.step(1.0 / 60.0);
        }
        let body = w.body(b).unwrap();
        // Semi-implicit Euler after one second: y = g * dt^2 * n(n+1)/2.
        assert!((body.position().y - 10.0 * (1.0 / 3600.0) * 1830.0).abs() < 1e-2);
        assert!((body.linear_velocity().y - 10.0).abs() < 1e-3);
    }

    #[test]
    fn a_ball_comes_to_rest_on_the_floor() {
        let mut w = World::new(v(0.0, 10.0));
        floor(&mut w);
        let b = dynamic(&mut w, Shape::Circle { radius: 0.5 }, v(0.0, 2.0));
        for _ in 0..300 {
            w.step(1.0 / 60.0);
        }
        let body = w.body(b).unwrap();
        // The floor's top is at y = 10; the ball rests on it.
        assert!(
            (body.position().y - 9.5).abs() < 0.03,
            "y = {}",
            body.position().y
        );
        assert!(body.linear_velocity().length() < 0.1);
    }

    #[test]
    fn restitution_makes_a_ball_bounce() {
        let mut w = World::new(v(0.0, 10.0));
        floor(&mut w);
        let mut def = BodyDef::new(
            BodyKind::Dynamic,
            Shape::Circle { radius: 0.5 },
            v(0.0, 4.0),
        );
        def.traits.restitution = 1.0;
        let b = w.add_body(def).unwrap();
        let mut highest_after_bounce = f32::INFINITY;
        let mut bounced = false;
        for _ in 0..240 {
            w.step(1.0 / 120.0);
            let body = w.body(b).unwrap();
            if body.linear_velocity().y < -0.5 && body.position().y > 8.0 {
                bounced = true; // moving up near the floor after a hit
            }
            if bounced {
                highest_after_bounce = highest_after_bounce.min(body.position().y);
            }
        }
        assert!(bounced);
        assert!(
            highest_after_bounce < 6.0,
            "rebound only reached {highest_after_bounce}"
        );
    }

    #[test]
    fn a_stack_of_boxes_stays_up() {
        let mut w = World::new(v(0.0, 10.0));
        floor(&mut w);
        let boxes: Vec<BodyId> = (0..4)
            .map(|i| {
                dynamic(
                    &mut w,
                    Shape::Box { half: v(0.5, 0.5) },
                    v(0.0, 9.5 - i as f32 * 1.0),
                )
            })
            .collect();
        for _ in 0..240 {
            w.step(1.0 / 60.0);
        }
        for (i, id) in boxes.iter().enumerate() {
            let p = w.body(*id).unwrap().position();
            assert!(p.x.abs() < 0.1, "box {i} drifted sideways to {}", p.x);
            assert!(
                (p.y - (9.5 - i as f32)).abs() < 0.1,
                "box {i} at y = {}",
                p.y
            );
        }
    }

    #[test]
    fn friction_holds_a_box_on_a_slope() {
        let mut w = World::new(v(0.0, 10.0));
        let mut ground = BodyDef::new(
            BodyKind::Static,
            Shape::Box { half: v(50.0, 1.0) },
            v(0.0, 11.0),
        );
        ground.angle = 0.3;
        ground.traits.friction = 1.0;
        w.add_body(ground).unwrap();
        let mut def = BodyDef::new(
            BodyKind::Dynamic,
            Shape::Box { half: v(0.5, 0.5) },
            v(0.0, 9.3),
        );
        def.angle = 0.3;
        def.traits.friction = 1.0;
        let b = w.add_body(def).unwrap();
        for _ in 0..300 {
            w.step(1.0 / 60.0);
        }
        assert!(w.body(b).unwrap().linear_velocity().length() < 0.3);
    }

    #[test]
    fn fast_bodies_do_not_pass_a_thick_floor() {
        let mut w = World::new(v(0.0, 10.0));
        floor(&mut w);
        let b = dynamic(&mut w, Shape::Box { half: v(0.5, 0.5) }, v(0.0, 2.0));
        assert!(w.set_linear_velocity(b, v(0.0, 40.0)));
        for _ in 0..120 {
            w.step(1.0 / 60.0);
        }
        assert!(w.body(b).unwrap().position().y < 11.0);
    }

    #[test]
    fn stepping_is_deterministic() {
        let build = || {
            let mut w = World::new(v(0.0, 10.0));
            floor(&mut w);
            for i in 0..6 {
                let x = (i % 3) as f32 * 0.8;
                let shape = if i % 2 == 0 {
                    Shape::Box { half: v(0.4, 0.4) }
                } else {
                    Shape::Circle { radius: 0.4 }
                };
                dynamic(&mut w, shape, v(x, i as f32 * -1.1));
            }
            w
        };
        let (mut a, mut b) = (build(), build());
        for _ in 0..300 {
            a.step(1.0 / 60.0);
            b.step(1.0 / 60.0);
        }
        let state = |w: &World| {
            w.bodies
                .iter()
                .map(|(_, b)| (b.position(), b.angle))
                .collect::<Vec<_>>()
        };
        assert_eq!(state(&a), state(&b));
    }

    #[test]
    fn hostile_input_is_refused_or_contained() {
        let mut w = World::new(v(f32::NAN, 0.0));
        assert_eq!(w.gravity(), Vec2::ZERO);
        let bad = |f: &dyn Fn(&mut BodyDef)| {
            let mut d = BodyDef::new(
                BodyKind::Dynamic,
                Shape::Circle { radius: 1.0 },
                v(0.0, 0.0),
            );
            f(&mut d);
            d
        };
        for d in [
            bad(&|d| d.position = v(f32::NAN, 0.0)),
            bad(&|d| d.position = v(1e30, 0.0)),
            bad(&|d| d.pieces = vec![Shape::Circle { radius: 0.0 }.into()]),
            bad(&|d| {
                d.pieces = vec![Shape::Box {
                    half: v(1.0, f32::INFINITY),
                }
                .into()]
            }),
            bad(&|d| d.density = -1.0),
            bad(&|d| d.traits.restitution = 2.0),
            bad(&|d| d.traits.friction = f32::NAN),
            bad(&|d| d.linear_velocity = v(f32::INFINITY, 0.0)),
        ] {
            assert_eq!(w.add_body(d), Err(PhysicsError::InvalidBody));
        }
        let id = dynamic(&mut w, Shape::Circle { radius: 1.0 }, v(0.0, 0.0));
        assert!(!w.apply_impulse(id, v(f32::NAN, 0.0)));
        assert!(w.apply_impulse(id, v(1e30, 0.0)));
        w.step(f32::NAN);
        w.step(-1.0);
        w.step(1e9);
        let p = w.body(id).unwrap().position();
        assert!(p.is_finite());
        assert!(w.remove_body(id));
        assert!(!w.remove_body(id));
        assert!(w.body(id).is_none());
        assert!(!w.set_linear_velocity(id, v(0.0, 0.0)));
    }

    #[test]
    fn many_overlapping_bodies_stay_finite() {
        let mut w = World::new(v(0.0, 10.0));
        floor(&mut w);
        for i in 0..200 {
            dynamic(
                &mut w,
                Shape::Box { half: v(0.5, 0.5) },
                v((i % 5) as f32 * 0.01, 9.0),
            );
        }
        for _ in 0..60 {
            w.step(1.0 / 60.0);
        }
        assert!(w
            .bodies
            .iter()
            .all(|(_, b)| b.position().is_finite() && b.angle.is_finite()));
    }

    fn run(w: &mut World, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            w.step(1.0 / 60.0);
        }
    }

    #[test]
    fn a_body_of_several_shapes_balances_on_its_centre_of_mass() {
        // A hammer: a light handle to the right of a heavy head. Its origin is in the head.
        let head = Piece::from(Shape::Box { half: v(1.0, 1.0) });
        let handle = Piece {
            offset: v(3.0, 0.0),
            ..Piece::from(Shape::Box { half: v(2.0, 0.2) })
        };
        let mut w = World::new(Vec2::ZERO);
        let def = BodyDef::of(BodyKind::Dynamic, vec![head, handle], v(5.0, 0.0));
        let b = w.add_body(def).unwrap();
        let body = w.body(b).unwrap();
        // Areas 4 and 1.6 at 0 and 3.
        assert!((body.centre().x - 5.0 - 4.8 / 5.6).abs() < 1e-5);
        assert!((body.mass() - 5.6).abs() < 1e-4);
        // It spins around that centre: the centre stays, the origin goes round it.
        let centre = body.centre();
        assert!(w.set_angular_velocity(b, 2.0));
        run(&mut w, 1.0);
        let body = w.body(b).unwrap();
        assert!((body.centre() - centre).length() < 1e-3);
        assert!((body.position() - v(5.0, 0.0)).length() > 0.5);
    }

    #[test]
    fn a_capsule_and_a_polygon_come_to_rest_on_the_floor() {
        let mut w = World::new(v(0.0, 10.0));
        floor(&mut w);
        let capsule = Shape::Capsule {
            a: v(-1.0, 0.0),
            b: v(1.0, 0.0),
            radius: 0.5,
        };
        let lying = dynamic(&mut w, capsule, v(-4.0, 7.0));
        let hull = Hull::new(&[v(-1.0, 0.5), v(1.0, 0.5), v(0.0, -1.0)]).unwrap();
        let wedge = dynamic(&mut w, Shape::Polygon(hull), v(4.0, 7.0));
        run(&mut w, 5.0);
        for (id, height) in [(lying, 0.5), (wedge, 0.5)] {
            let b = w.body(id).unwrap();
            assert!((b.position().y - (10.0 - height)).abs() < 0.05, "{b:?}");
            assert!(b.linear_velocity().length() < 0.05, "{b:?}");
            assert!(b.angle().abs() < 0.02, "{b:?}");
        }
    }

    #[test]
    fn layers_decide_who_stops_whom() {
        let mut w = World::new(v(0.0, 10.0));
        let mut ground = BodyDef::new(
            BodyKind::Static,
            Shape::Box { half: v(50.0, 1.0) },
            v(0.0, 11.0),
        );
        ground.traits.layer = 2;
        w.add_body(ground).unwrap();
        let mut add = |mask: u32, x: f32| {
            let mut d = BodyDef::new(BodyKind::Dynamic, Shape::Circle { radius: 0.5 }, v(x, 0.0));
            d.traits.mask = mask;
            w.add_body(d).unwrap()
        };
        let (through, stopped) = (add(1, 0.0), add(2, 5.0));
        run(&mut w, 4.0);
        assert!(w.body(through).unwrap().position().y > 20.0);
        assert!((w.body(stopped).unwrap().position().y - 9.5).abs() < 0.05);
    }

    #[test]
    fn a_one_way_floor_lets_things_up_and_holds_them_after() {
        let mut w = World::new(v(0.0, 10.0));
        let ledge = Piece {
            one_way: Some(OneWay {
                direction: v(0.0, 1.0),
                margin: 0.05,
            }),
            ..Piece::from(Shape::Box { half: v(5.0, 0.2) })
        };
        w.add_body(BodyDef::of(BodyKind::Static, vec![ledge], v(0.0, 0.0)))
            .unwrap();
        let b = dynamic(&mut w, Shape::Circle { radius: 0.5 }, v(0.0, 3.0));
        assert!(w.set_linear_velocity(b, v(0.0, -12.0)));
        let mut highest = f32::INFINITY;
        for _ in 0..300 {
            w.step(1.0 / 60.0);
            highest = highest.min(w.body(b).unwrap().position().y);
        }
        assert!(highest < -2.0, "went up through it: {highest}");
        assert!((w.body(b).unwrap().position().y + 0.7).abs() < 0.05);
    }

    #[test]
    fn a_very_fast_body_does_not_go_through_a_thin_wall() {
        let mut w = World::new(Vec2::ZERO);
        let wall = Shape::Box { half: v(0.05, 5.0) };
        w.add_body(BodyDef::new(BodyKind::Static, wall, v(10.0, 0.0)))
            .unwrap();
        let b = dynamic(&mut w, Shape::Circle { radius: 0.1 }, v(0.0, 0.0));
        assert!(w.set_linear_velocity(b, v(3_000.0, 0.0)));
        run(&mut w, 1.0);
        assert!(w.body(b).unwrap().position().x < 10.0);
        // And it bounces when it is bouncy.
        let traits = Traits {
            restitution: 1.0,
            ..Traits::default()
        };
        assert!(w.set_traits(b, traits));
        assert!(w.set_linear_velocity(b, v(3_000.0, 0.0)));
        run(&mut w, 0.2);
        assert!(w.body(b).unwrap().linear_velocity().x < -2_900.0);
    }

    #[test]
    fn a_moving_platform_carries_and_a_conveyor_drags() {
        let mut w = World::new(v(0.0, 10.0));
        let slab = Shape::Box { half: v(3.0, 0.5) };
        let lift = w
            .add_body(BodyDef::new(BodyKind::Kinematic, slab, v(0.0, 0.0)))
            .unwrap();
        let mut belt = BodyDef::new(BodyKind::Static, slab, v(20.0, 0.0));
        belt.linear_velocity = v(1.0, 0.0);
        w.add_body(belt).unwrap();
        let on_lift = dynamic(&mut w, Shape::Box { half: v(0.5, 0.5) }, v(0.0, -1.0));
        let on_belt = dynamic(&mut w, Shape::Box { half: v(0.5, 0.5) }, v(19.0, -1.0));
        for i in 1..=120 {
            let x = i as f32 / 60.0;
            assert!(w.move_to(lift, v(x, 0.0), 0.0, 1.0 / 60.0));
            w.step(1.0 / 60.0);
        }
        assert!((w.body(on_lift).unwrap().position().x - 2.0).abs() < 0.2);
        assert!(w.body(on_belt).unwrap().position().x > 20.5);
    }

    #[test]
    fn traits_change_how_a_body_falls() {
        let mut w = World::new(v(0.0, 10.0));
        let ball = Shape::Circle { radius: 0.5 };
        let mut add = |x: f32, traits: Traits| {
            let mut d = BodyDef::new(BodyKind::Dynamic, ball, v(x, 0.0));
            d.traits = traits;
            d.mass = Some(2.0);
            w.add_body(d).unwrap()
        };
        let plain = Traits::default();
        let floats = add(
            0.0,
            Traits {
                gravity_scale: 0.0,
                ..plain
            },
        );
        let slow = add(
            5.0,
            Traits {
                linear_damp: 5.0,
                ..plain
            },
        );
        let pushed = add(
            10.0,
            Traits {
                force: v(4.0, -20.0),
                ..plain
            },
        );
        run(&mut w, 2.0);
        assert_eq!(w.body(floats).unwrap().position(), v(0.0, 0.0));
        let v_slow = w.body(slow).unwrap().linear_velocity().y;
        assert!((v_slow - 2.0).abs() < 0.05, "{v_slow}");
        // The force lifts exactly its weight and pushes it aside at 2 per second squared.
        let p = w.body(pushed).unwrap();
        assert!((p.linear_velocity() - v(4.0, 0.0)).length() < 0.01, "{p:?}");
    }

    #[test]
    fn a_pin_keeps_a_pendulum_at_its_length() {
        let mut w = World::new(v(0.0, 10.0));
        let bob = dynamic(&mut w, Shape::Circle { radius: 0.2 }, v(2.0, 0.0));
        let pin = JointDef {
            kind: JointKind::Pin {
                at: Vec2::ZERO,
                softness: 0.0,
                limits: None,
                motor: None,
            },
            a: None,
            b: Some(bob),
            collide: false,
        };
        let id = w.add_joint(pin).unwrap();
        let mut lowest = 0.0_f32;
        for _ in 0..600 {
            w.step(1.0 / 60.0);
            let p = w.body(bob).unwrap().position();
            assert!((p.length() - 2.0).abs() < 0.05, "{p:?}");
            lowest = lowest.max(p.y);
        }
        assert!(lowest > 1.95);
        assert!(w.remove_joint(id));
        assert!(!w.remove_joint(id));
        run(&mut w, 2.0);
        assert!(w.body(bob).unwrap().position().length() > 5.0);
    }

    #[test]
    fn a_chain_of_pins_holds_together() {
        let mut w = World::new(v(0.0, 10.0));
        let link = Shape::Box { half: v(0.5, 0.1) };
        let mut before = None;
        let mut links = Vec::new();
        for i in 0..12 {
            let at = v(i as f32, 0.0);
            let b = dynamic(&mut w, link, at + v(0.5, 0.0));
            w.add_joint(JointDef {
                kind: JointKind::Pin {
                    at,
                    softness: 0.0,
                    limits: None,
                    motor: None,
                },
                a: before,
                b: Some(b),
                collide: false,
            })
            .unwrap();
            before = Some(b);
            links.push(b);
        }
        run(&mut w, 5.0);
        for pair in links.windows(2) {
            let end = |id: BodyId, x: f32| {
                let b = w.body(id).unwrap();
                b.position() + v(x, 0.0).rotated(b.angle())
            };
            let slack = (end(pair[0], 0.5) - end(pair[1], -0.5)).length();
            assert!(slack < 0.1, "{slack}");
        }
    }

    #[test]
    fn a_motor_turns_a_wheel_up_to_its_limit() {
        let mut w = World::new(Vec2::ZERO);
        let mut wheel = |limits, x: f32| {
            let b = dynamic(&mut w, Shape::Circle { radius: 1.0 }, v(x, 0.0));
            w.add_joint(JointDef {
                kind: JointKind::Pin {
                    at: v(x, 0.0),
                    softness: 0.0,
                    limits,
                    motor: Some(3.0),
                },
                a: None,
                b: Some(b),
                collide: false,
            })
            .unwrap();
            b
        };
        let (free, held) = (wheel(None, 0.0), wheel(Some((-1.0, 1.0)), 5.0));
        run(&mut w, 2.0);
        assert!((w.body(free).unwrap().angle() - 6.0).abs() < 0.1);
        assert!((w.body(held).unwrap().angle() - 1.0).abs() < 0.06);
    }

    #[test]
    fn a_spring_settles_where_it_carries_the_weight() {
        let mut w = World::new(v(0.0, 10.0));
        let mut d = BodyDef::new(
            BodyKind::Dynamic,
            Shape::Circle { radius: 0.2 },
            v(0.0, 2.0),
        );
        d.mass = Some(1.0);
        let b = w.add_body(d).unwrap();
        let spring = |stiffness, damping| JointDef {
            kind: JointKind::Spring {
                from: Vec2::ZERO,
                to: v(0.0, 2.0),
                rest: 2.0,
                stiffness,
                damping,
            },
            a: None,
            b: Some(b),
            collide: true,
        };
        w.add_joint(spring(20.0, 2.0)).unwrap();
        run(&mut w, 10.0);
        // 10 of weight stretches a spring of 20 by half a unit.
        assert!((w.body(b).unwrap().position().y - 2.5).abs() < 0.01);
        // The stiffest one does not blow up.
        w.add_joint(spring(1e6, 0.0)).unwrap();
        run(&mut w, 5.0);
        assert!((w.body(b).unwrap().position().y - 2.5).abs() < 0.1);
    }

    #[test]
    fn a_groove_lets_a_body_slide_only_along_it() {
        let mut w = World::new(v(3.0, 10.0));
        let b = dynamic(&mut w, Shape::Box { half: v(0.3, 0.3) }, v(0.0, 0.5));
        w.add_joint(JointDef {
            kind: JointKind::Groove {
                from: Vec2::ZERO,
                to: v(0.0, 4.0),
                at: v(0.0, 0.5),
            },
            a: None,
            b: Some(b),
            collide: true,
        })
        .unwrap();
        run(&mut w, 4.0);
        let p = w.body(b).unwrap().position();
        assert!((p - v(0.0, 4.0)).length() < 0.05, "{p:?}");
    }

    #[test]
    fn joints_go_with_their_bodies_and_refuse_nonsense() {
        let mut w = World::new(v(0.0, 10.0));
        let ball = Shape::Circle { radius: 0.5 };
        let (a, b) = (
            dynamic(&mut w, ball, v(0.0, 0.0)),
            dynamic(&mut w, ball, v(0.5, 0.0)),
        );
        let pin = |a, b, at| JointDef {
            kind: JointKind::Pin {
                at,
                softness: 0.0,
                limits: None,
                motor: None,
            },
            a,
            b,
            collide: false,
        };
        let id = w.add_joint(pin(Some(a), Some(b), v(0.0, 0.0))).unwrap();
        w.step(1.0 / 60.0);
        assert!(w.contacts().is_empty(), "joined bodies pass each other");
        assert!(w.remove_body(a));
        assert!(!w.remove_joint(id));
        for bad in [
            pin(Some(a), Some(b), Vec2::ZERO),
            pin(Some(b), Some(b), Vec2::ZERO),
            pin(None, None, Vec2::ZERO),
            pin(None, Some(b), v(f32::NAN, 0.0)),
        ] {
            assert_eq!(w.add_joint(bad), Err(PhysicsError::InvalidJoint));
        }
    }

    #[test]
    fn a_body_made_anew_keeps_the_joint_that_holds_it() {
        let mut w = World::new(v(0.0, 10.0));
        let b = dynamic(&mut w, Shape::Circle { radius: 0.5 }, v(3.0, 0.0));
        let kind = JointKind::Pin {
            at: v(0.0, 0.0),
            softness: 0.0,
            limits: None,
            motor: None,
        };
        let pin = JointDef {
            kind,
            a: None,
            b: Some(b),
            collide: false,
        };
        let pin = w.add_joint(pin).unwrap();
        // Off-centre pieces move the middle; the pin still holds the same place of the body.
        let piece = Piece {
            offset: v(1.0, 0.0),
            ..Piece::from(Shape::Circle { radius: 0.5 })
        };
        let def = BodyDef::of(BodyKind::Dynamic, vec![piece], v(3.0, 0.0));
        w.remake(b, def).unwrap();
        for _ in 0..90 {
            w.step(1.0 / 60.0);
        }
        let body = w.body(b).unwrap();
        assert!(body.position().y > 0.5, "{:?}", body.position());
        assert!((body.position().length() - 3.0).abs() < 0.05);
        assert!(w.joint(pin).is_some());

        // What is not valid changes nothing.
        let before = body.position();
        let bad = BodyDef::new(
            BodyKind::Dynamic,
            Shape::Circle { radius: -1.0 },
            v(0.0, 0.0),
        );
        assert!(w.remake(b, bad).is_err());
        assert_eq!(w.body(b).unwrap().position(), before);
    }

    #[test]
    fn a_motor_is_set_and_let_go_while_it_runs() {
        let mut w = World::new(v(0.0, 0.0));
        let b = dynamic(&mut w, Shape::Circle { radius: 0.5 }, v(0.0, 0.0));
        let kind = JointKind::Pin {
            at: v(0.0, 0.0),
            softness: 0.0,
            limits: None,
            motor: None,
        };
        let pin = JointDef {
            kind,
            a: None,
            b: Some(b),
            collide: false,
        };
        let pin = w.add_joint(pin).unwrap();
        w.step(1.0 / 60.0);
        assert_eq!(w.body(b).unwrap().angular_velocity(), 0.0);
        assert!(w.drive(pin, Some(2.0)));
        for _ in 0..30 {
            w.step(1.0 / 60.0);
        }
        assert!((w.body(b).unwrap().angular_velocity() - 2.0).abs() < 0.05);
        assert!(!w.drive(pin, Some(f32::NAN)));
        assert!(w.drive(pin, None));
        assert!(w.set_angular_velocity(b, 5.0));
        w.step(1.0 / 60.0);
        assert!((w.body(b).unwrap().angular_velocity() - 5.0).abs() < 0.05);
    }

    #[test]
    fn a_body_of_no_pieces_falls_through_everything() {
        let mut w = World::new(v(0.0, 10.0));
        floor(&mut w);
        let b = w
            .add_body(BodyDef::of(BodyKind::Dynamic, Vec::new(), v(0.0, 0.0)))
            .unwrap();
        for _ in 0..180 {
            w.step(1.0 / 60.0);
        }
        assert!(w.body(b).unwrap().position().y > 20.0);
        assert!(w.contacts().is_empty());
    }
}
