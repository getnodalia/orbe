// SPDX-License-Identifier: MIT
//! The physics world and its solver.

use crate::collide::{touch, Manifold};
use crate::fast::Met;
use crate::hull::across;
use crate::joint::{Joint, JointDef, JointId, Motor, Ties};
use crate::matrix::Mat3;
use crate::rest::Rest;
use crate::shape::{joined, meet, Bounds, Piece, Placed, Region, MAX_EXTENT, MAX_PIECES, NOWHERE};
use orbe_core::{Arena, Handle};
use orbe_math::{Quat, Vec3};
use std::collections::{HashMap, HashSet};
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

/// Parts each step is solved in. Many small ones keep stacks and chains stiffer than many rounds.
const PARTS: usize = 4;
/// Rounds over everything that holds, for each part, before moving and after it.
const ROUNDS: usize = 2;
/// Overlap that is tolerated so resting contacts stay stable.
const SLOP: f32 = 0.005;
/// How quickly overlapping bodies come apart: for each part of a step, the share of the overlap
/// put right, how much of the push that takes is given at once, and how much of what was given
/// before is let go. The last is what keeps tall stacks from swaying.
const MEND: f32 = 0.05;
const FIRM: f32 = 0.94;
const EASE: f32 = 1.0 - FIRM;
/// Fastest that overlapping bodies are pushed apart.
const MOST_MEND: f32 = 4.0;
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
    pub force: Vec3,
    /// A torque that always turns it.
    pub torque: Vec3,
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
            force: Vec3::ZERO,
            torque: Vec3::ZERO,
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

/// The axes of the world a body does not move along or turn around.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Locks {
    /// Not along x, y or z.
    pub linear: [bool; 3],
    /// Not around x, y or z.
    pub angular: [bool; 3],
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
    pub position: Vec3,
    /// How it is turned.
    pub rotation: Quat,
    /// Mass per unit of volume (dynamic bodies).
    pub density: f32,
    /// Its whole mass, instead of what `density` gives.
    pub mass: Option<f32>,
    /// Where its centre of mass is, from its origin, instead of where its shapes put it.
    pub middle: Option<Vec3>,
    /// What it never does.
    pub locks: Locks,
    /// Starting linear velocity.
    pub linear_velocity: Vec3,
    /// Starting angular velocity: an axis times radians per second.
    pub angular_velocity: Vec3,
    /// What can be changed later.
    pub traits: Traits,
}

impl BodyDef {
    /// A body of this kind made of `pieces` at `position`, with density 1, friction 0.4 and no
    /// bounce.
    pub fn new(kind: BodyKind, pieces: Vec<Piece>, position: Vec3) -> BodyDef {
        BodyDef {
            kind,
            pieces,
            position,
            rotation: Quat::IDENTITY,
            density: 1.0,
            mass: None,
            middle: None,
            locks: Locks::default(),
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            traits: Traits::default(),
        }
    }
}

/// Why a body or a joint could not be added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysicsError {
    /// A number in the definition is not finite or is out of range, or a body that forces move has
    /// a shape only others can have.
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
            PhysicsError::InvalidBody => {
                "the body has an out-of-range value or a shape that cannot move"
            }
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
    middle: Vec3,
    /// Where the centre of mass is in the world.
    centre: Vec3,
    rotation: Quat,
    linear_velocity: Vec3,
    angular_velocity: Vec3,
    traits: Traits,
    locks: Locks,
    mass: f32,
    /// The moment of inertia in the body's own space, and the other way round.
    inertia: Mat3,
    inv_inertia: Mat3,
    /// How much it gives way along each axis of the world, and how it turns as it stands now.
    inv_mass: Vec3,
    turns: Mat3,
    /// The smallest it is across, to notice when it moves further than that in one step.
    pub(crate) slim: f32,
    pub(crate) rest: Rest,
}

fn product(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x * b.x, a.y * b.y, a.z * b.z)
}

fn unlocked(locks: [bool; 3]) -> Vec3 {
    let [x, y, z] = locks.map(|l| if l { 0.0 } else { 1.0 });
    Vec3::new(x, y, z)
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
    pub fn position(&self) -> Vec3 {
        self.centre - self.rotation.rotate(self.middle)
    }
    /// Where its centre of mass is in the world.
    pub fn centre(&self) -> Vec3 {
        self.centre
    }
    /// How it is turned.
    pub fn rotation(&self) -> Quat {
        self.rotation
    }
    /// Linear velocity.
    pub fn linear_velocity(&self) -> Vec3 {
        self.linear_velocity
    }
    /// Angular velocity: an axis times radians per second.
    pub fn angular_velocity(&self) -> Vec3 {
        self.angular_velocity
    }
    /// What can be changed about it.
    pub fn traits(&self) -> Traits {
        self.traits
    }
    /// Its mass; zero for a body that forces do not move.
    pub fn mass(&self) -> f32 {
        self.mass
    }
    /// How fast the point of the body at `point` in the world moves.
    pub fn velocity_at(&self, point: Vec3) -> Vec3 {
        self.linear_velocity + self.angular_velocity.cross(point - self.centre)
    }

    /// The mass a push at `point` along the unit way `along` meets: less than the whole mass
    /// when the push would also turn the body. Zero for a body that pushes do not move.
    pub fn mass_met(&self, point: Vec3, along: Vec3) -> f32 {
        let arm = (point - self.centre).cross(along);
        let give = along.dot(product(along, self.inv_mass)) + arm.dot(self.turns.times(arm));
        if give > 0.0 && give.is_finite() {
            1.0 / give
        } else {
            0.0
        }
    }

    /// Moves it a little further.
    pub(crate) fn go_on(&mut self, by: Vec3) {
        if finite_vec(self.centre + by) {
            self.centre = self.centre + by;
        }
    }

    /// Takes an impulse at `point` in the world, when it is one that forces move.
    pub(crate) fn take(&mut self, impulse: Vec3, point: Vec3) {
        let twist = (point - self.centre).cross(impulse);
        let v = self.linear_velocity + product(impulse, self.inv_mass);
        let w = self.angular_velocity + self.turns.times(twist);
        if self.kind == BodyKind::Dynamic && v.is_finite() && w.is_finite() {
            (self.linear_velocity, self.angular_velocity) = (clamp_speed(v), clamp_speed(w));
        }
    }

    /// The parts of it that `within` comes across, where they stand.
    pub(crate) fn placed(&self, within: &Region) -> Vec<Placed> {
        let (at, mut out) = (self.position(), Vec::new());
        for p in self.pieces.iter() {
            p.put(at, self.rotation, within, &mut out);
        }
        out
    }

    /// All its parts, for a body that has nothing flat or endless.
    pub(crate) fn whole(&self) -> Vec<Placed> {
        self.placed(&self.bounds().into())
    }

    /// Axis-aligned bounds as `(min, max)`.
    pub(crate) fn bounds(&self) -> Bounds {
        let at = self.position();
        self.pieces
            .iter()
            .fold(NOWHERE, |b, p| joined(b, p.bounds(at, self.rotation)))
    }

    /// How far it goes in `dt` seconds if nothing stops it.
    pub(crate) fn way(&self, dt: f32) -> Vec3 {
        if self.awake() {
            self.linear_velocity * dt
        } else {
            Vec3::ZERO
        }
    }

    /// The bounds of where it is and where it may be `dt` seconds later.
    fn reach(&self, dt: f32) -> Bounds {
        let (own, way) = (self.bounds(), self.way(dt));
        joined(own, (own.0 + way, own.1 + way))
    }

    /// How fast it moves and how fast it turns.
    pub(crate) fn pace(&self) -> (f32, f32) {
        (
            self.linear_velocity.length(),
            self.angular_velocity.length(),
        )
    }

    pub(crate) fn stopped(&self) -> bool {
        self.linear_velocity == Vec3::ZERO && self.angular_velocity == Vec3::ZERO
    }

    pub(crate) fn stop(&mut self) {
        self.linear_velocity = Vec3::ZERO;
        self.angular_velocity = Vec3::ZERO;
    }

    pub(crate) fn place(&mut self, position: Vec3, rotation: Quat) {
        self.rotation = rotation;
        self.centre = position + rotation.rotate(self.middle);
        self.turns = self.turning();
    }

    /// The inverse moment of inertia in the world as it stands, without what is locked.
    fn turning(&self) -> Mat3 {
        let world = self.inv_inertia.turned(self.rotation);
        let [x, y, z] = self.locks.angular;
        if self.mass <= 0.0 || !(x || y || z) {
            return world;
        }
        // What is locked neither turns nor takes part in turning the rest.
        let own = self.inertia.turned(self.rotation);
        let keep = unlocked(self.locks.angular);
        let only = Mat3 {
            x: product(own.x, keep) * keep.x,
            y: product(own.y, keep) * keep.y,
            z: product(own.z, keep) * keep.z,
        };
        let ones = Mat3::diagonal(Vec3::new(1.0, 1.0, 1.0) - keep);
        let inverse = only.plus(ones).inverse().unwrap_or(Mat3::ZERO);
        inverse.plus(ones.scaled(-1.0))
    }

    /// How it gives way: along the axes, and turning.
    fn yields(&self) -> (Vec3, Mat3) {
        (self.inv_mass, self.turns)
    }
}

/// Identifies a body in a [`World`].
pub type BodyId = Handle<Body>;

/// One way two bodies can move against each other, and what a push that way does to them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Line {
    dir: Vec3,
    /// How turning each of them moves it that way.
    xa: Vec3,
    xb: Vec3,
    /// What one unit of push changes.
    la: Vec3,
    lb: Vec3,
    ta: Vec3,
    tb: Vec3,
}

impl Line {
    fn new(dir: Vec3, xa: Vec3, xb: Vec3, a: (Vec3, Mat3), b: (Vec3, Mat3)) -> Line {
        Line {
            dir,
            xa,
            xb,
            la: product(a.0, dir),
            lb: product(b.0, dir),
            ta: a.1.times(xa),
            tb: b.1.times(xb),
        }
    }

    /// Moving along `dir` at `point`.
    pub(crate) fn along(a: Option<&Body>, b: Option<&Body>, dir: Vec3, point: Vec3) -> Line {
        let arm = |body: Option<&Body>| body.map_or(Vec3::ZERO, |b| (point - b.centre).cross(dir));
        let yields = |body: Option<&Body>| body.map_or((Vec3::ZERO, Mat3::ZERO), Body::yields);
        Line::new(dir, arm(a), arm(b), yields(a), yields(b))
    }

    /// Turning around `dir`.
    pub(crate) fn around(a: Option<&Body>, b: Option<&Body>, dir: Vec3) -> Line {
        let yields = |body: Option<&Body>| body.map_or((Vec3::ZERO, Mat3::ZERO), Body::yields);
        Line::new(Vec3::ZERO, dir, dir, yields(a), yields(b))
    }

    /// How much speed one unit of push gives.
    pub(crate) fn weight(&self) -> f32 {
        self.shared(self)
    }

    /// How much speed this way one unit of push along `other` gives.
    pub(crate) fn shared(&self, other: &Line) -> f32 {
        self.dir.dot(other.la + other.lb) + self.xa.dot(other.ta) + self.xb.dot(other.tb)
    }

    /// How fast the second body moves from the first this way.
    pub(crate) fn speed(&self, speeds: &[Motion], a: Option<usize>, b: Option<usize>) -> f32 {
        let of = |i: Option<usize>, x: Vec3| {
            i.and_then(|i| speeds.get(i))
                .map_or(0.0, |m| m.linear.dot(self.dir) + m.angular.dot(x))
        };
        of(b, self.xb) - of(a, self.xa)
    }

    /// Pushes them apart this way.
    pub(crate) fn push(&self, speeds: &mut [Motion], a: Option<usize>, b: Option<usize>, by: f32) {
        if let Some(a) = a.and_then(|i| speeds.get_mut(i)) {
            a.add(self.la * -by, self.ta * -by);
        }
        if let Some(b) = b.and_then(|i| speeds.get_mut(i)) {
            b.add(self.lb * by, self.tb * by);
        }
    }
}

/// How something moves and turns: a speed, or a way gone.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Motion {
    linear: Vec3,
    angular: Vec3,
    /// Whether something stopped it on its way.
    halted: bool,
}

impl Motion {
    fn add(&mut self, linear: Vec3, angular: Vec3) {
        self.linear = self.linear + linear;
        self.angular = self.angular + angular;
    }
}

/// Where two bodies touched, from the first one's centre in its own space, and the push that took.
type Kept = (Vec3, Vec3);

/// A set of bodies and the rules they move by.
#[derive(Debug)]
pub struct World {
    pub(crate) bodies: Arena<Body>,
    pub(crate) joints: Arena<Joint>,
    gravity: Vec3,
    pub(crate) contacts: Vec<(BodyId, BodyId, Manifold)>,
    /// What held each contact of the last step, to start the next one from.
    kept: HashMap<(BodyId, BodyId), Vec<Kept>>,
}

pub(crate) fn finite_vec(v: Vec3) -> bool {
    let near = |v: f32| v.abs() <= MAX_EXTENT;
    v.is_finite() && near(v.x) && near(v.y) && near(v.z)
}

fn clamp_speed(v: Vec3) -> Vec3 {
    let len = v.length();
    if len > MAX_SPEED {
        v * (MAX_SPEED / len)
    } else {
        v
    }
}

/// `q` turned further by the axis times angle `by`.
fn turned(q: Quat, by: Vec3) -> Quat {
    let more = Quat::from_axis_angle(by, by.length());
    more.and_then(|m| (m * q).normalized()).unwrap_or(q)
}

/// The body `def` describes.
fn build(def: BodyDef) -> Result<Body, PhysicsError> {
    let ok = def.pieces.len() <= MAX_PIECES
        && finite_vec(def.position)
        && def.density.is_finite()
        && def.density > 0.0
        && def.density <= MAX_EXTENT
        && def.linear_velocity.is_finite()
        && def.angular_velocity.is_finite()
        && def.traits.valid();
    let rotation = def.rotation.normalized().filter(|_| ok);
    let rotation = rotation.ok_or(PhysicsError::InvalidBody)?;
    let mut body = Body {
        kind: def.kind,
        middle: Vec3::ZERO,
        centre: Vec3::ZERO,
        rotation,
        linear_velocity: clamp_speed(def.linear_velocity),
        angular_velocity: clamp_speed(def.angular_velocity),
        traits: def.traits,
        locks: def.locks,
        mass: 0.0,
        inertia: Mat3::ZERO,
        inv_inertia: Mat3::ZERO,
        inv_mass: Vec3::ZERO,
        turns: Mat3::ZERO,
        slim: def
            .pieces
            .iter()
            .map(Piece::slim)
            .fold(f32::INFINITY, f32::min),
        rest: Rest::default(),
        pieces: Arc::from([]),
    };
    if def.kind == BodyKind::Dynamic {
        let (mass, middle, inertia) = weigh(&def).ok_or(PhysicsError::InvalidBody)?;
        body.inv_inertia = inertia
            .inverse()
            .filter(|m| m.is_finite())
            .ok_or(PhysicsError::InvalidBody)?;
        (body.mass, body.middle, body.inertia) = (mass, middle, inertia);
        body.inv_mass = unlocked(def.locks.linear) * (1.0 / mass);
        body.hold();
    }
    body.pieces = def.pieces.into();
    body.place(def.position, rotation);
    Ok(body)
}

impl Body {
    /// Takes in what gravity and the forces on it do to its speed in `dt` seconds.
    fn pull(&mut self, gravity: Vec3, dt: f32) {
        let t = self.traits;
        let pull = gravity * t.gravity_scale + t.force * (1.0 / self.mass);
        let v = self.linear_velocity + pull * dt;
        let w = self.wobbled(dt) + self.turns.times(t.torque) * dt;
        self.linear_velocity = clamp_speed(v / (1.0 + t.linear_damp * dt));
        self.angular_velocity = clamp_speed(w / (1.0 + t.angular_damp * dt));
        self.hold();
    }

    /// How it turns after `dt` seconds left to itself. Something longer one way than another does
    /// not keep turning around the same line: a plate wobbles and a thrown racket turns over.
    fn wobbled(&self, dt: f32) -> Vec3 {
        let was = self.angular_velocity;
        if self.mass <= 0.0 || self.locks.angular != [false; 3] || was == Vec3::ZERO {
            return was;
        }
        // One step of Newton's method for the speed at the end of the step, in the body's own
        // space, where its inertia stays as it is. It never gains speed out of nothing.
        let w = self.rotation.conjugate().rotate(was);
        let held = self.inertia.times(w);
        let off = w.cross(held) * dt;
        let slope = self
            .inertia
            .crossed(w)
            .plus(
                Mat3::diagonal(Vec3::new(1.0, 1.0, 1.0))
                    .crossed(held)
                    .scaled(-1.0),
            )
            .scaled(dt)
            .plus(self.inertia);
        slope
            .inverse()
            .map(|m| self.rotation.rotate(w - m.times(off)))
            .filter(|w| w.is_finite())
            .unwrap_or(was)
    }

    /// Moves and turns it. Returns whether where that leads is in range; otherwise it stays.
    fn shift(&mut self, by: Motion) -> bool {
        let centre = self.centre + by.linear;
        let ok = finite_vec(centre) && by.angular.is_finite();
        if ok {
            self.centre = centre;
            self.rotation = turned(self.rotation, by.angular);
            self.turns = self.turning();
        }
        ok
    }

    /// Forgets the speed it cannot have.
    fn hold(&mut self) {
        if self.kind == BodyKind::Dynamic {
            self.linear_velocity = product(self.linear_velocity, unlocked(self.locks.linear));
            self.angular_velocity = product(self.angular_velocity, unlocked(self.locks.angular));
        }
    }
}

/// Mass, centre of mass and moment of inertia around it.
fn weigh(def: &BodyDef) -> Option<(f32, Vec3, Mat3)> {
    let one = Mat3::diagonal(Vec3::new(1.0, 1.0, 1.0));
    if def.pieces.is_empty() {
        let mass = def.mass.unwrap_or(def.density);
        let ok = mass.is_finite() && mass > 0.0;
        let middle = def.middle.unwrap_or(Vec3::ZERO);
        return (ok && finite_vec(middle)).then(|| (mass, middle, one.scaled(mass)));
    }
    let mut bulks = Vec::with_capacity(def.pieces.len());
    let (mut volume, mut centre) = (0.0, Vec3::ZERO);
    for p in &def.pieces {
        let mut b = p.bulk()?;
        b.centre = p.offset() + p.rotation().rotate(b.centre);
        b.inertia = b.inertia.turned(p.rotation());
        volume += b.volume;
        centre = centre + b.centre * b.volume;
        bulks.push(b);
    }
    let centre = def.middle.unwrap_or(centre / volume);
    let mass = def.mass.unwrap_or(def.density * volume);
    let round = bulks.iter().fold(Mat3::ZERO, |sum, b| {
        let own = b.inertia.shifted(b.centre - centre);
        sum.plus(own.scaled(b.volume / volume))
    });
    let ok = mass.is_finite() && mass > 0.0 && finite_vec(centre) && round.trace() > 0.0;
    ok.then(|| (mass, centre, round.scaled(mass)))
}

/// One point where two bodies press on each other.
struct Constraint {
    a: usize,
    b: usize,
    ids: (BodyId, BodyId),
    /// Where it is, from the first body's centre in its own space.
    at: Vec3,
    normal: Line,
    /// Two ways to slide.
    slide: [Line; 2],
    /// The speed they part at after they hit, and the one they need now.
    bounce: f32,
    apart: f32,
    friction: f32,
    jn: f32,
    jt: [f32; 2],
    /// How deep it was when it was found, and the most it has pressed since.
    deep: f32,
    hardest: f32,
}

impl World {
    /// An empty world with this gravity (units per second squared).
    pub fn new(gravity: Vec3) -> World {
        World {
            bodies: Arena::new(),
            joints: Arena::new(),
            gravity: if gravity.is_finite() {
                gravity
            } else {
                Vec3::ZERO
            },
            contacts: Vec::new(),
            kept: HashMap::new(),
        }
    }

    /// The gravity vector.
    pub fn gravity(&self) -> Vec3 {
        self.gravity
    }

    /// Sets the gravity; a non-finite vector is ignored.
    pub fn set_gravity(&mut self, gravity: Vec3) {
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

    /// Sets the motor on one of a joint's six axes, or takes it off: 0 to 2 are along x, y and z
    /// and 3 to 5 around them. Returns whether it was applied.
    pub fn drive(&mut self, id: JointId, axis: usize, motor: Option<Motor>) -> bool {
        let before = self.joints.get(id).cloned();
        let done = self
            .joints
            .get_mut(id)
            .is_some_and(|j| j.drive(axis, motor));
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
    pub fn set_linear_velocity(&mut self, id: BodyId, v: Vec3) -> bool {
        self.alter(id, |b| {
            let ok = b.kind != BodyKind::Kinematic && v.is_finite();
            if ok {
                b.linear_velocity = clamp_speed(v);
                b.hold();
            }
            ok
        })
    }

    /// Sets how fast a dynamic body turns, or how fast a static one turns things around it.
    /// Returns whether it was applied.
    pub fn set_angular_velocity(&mut self, id: BodyId, w: Vec3) -> bool {
        self.alter(id, |b| {
            let ok = b.kind != BodyKind::Kinematic && w.is_finite();
            if ok {
                b.angular_velocity = clamp_speed(w);
                b.hold();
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
    pub fn place(&mut self, id: BodyId, position: Vec3, rotation: Quat) -> bool {
        let Some(rotation) = rotation.normalized() else {
            return false;
        };
        let ok = finite_vec(position);
        let moves = self
            .bodies
            .get(id)
            .is_some_and(|b| b.position() != position || b.rotation != rotation);
        if ok && moves {
            // What leaned on it does so no longer.
            self.disturb(id);
        }
        self.alter(id, |b| {
            if ok {
                b.place(position, rotation);
            }
            ok
        })
    }

    /// Moves a kinematic body to where it has to be after `dt` seconds, so that it pushes and
    /// carries what it meets at the speed that takes. Returns whether it was applied.
    pub fn move_to(&mut self, id: BodyId, position: Vec3, rotation: Quat, dt: f32) -> bool {
        match (self.bodies.get_mut(id), rotation.normalized()) {
            (Some(b), Some(rotation))
                if b.kind == BodyKind::Kinematic
                    && finite_vec(position)
                    && dt.is_finite()
                    && dt > 0.0 =>
            {
                b.linear_velocity = clamp_speed((position - b.position()) / dt);
                let by = crate::joint::bend(rotation * b.rotation.conjugate());
                b.angular_velocity = clamp_speed(by / dt);
                b.place(position, rotation);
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
            b.linear_velocity = Vec3::ZERO;
            b.angular_velocity = Vec3::ZERO;
        }
    }

    /// Applies an impulse (mass times velocity change) to a dynamic body's centre.
    pub fn apply_impulse(&mut self, id: BodyId, impulse: Vec3) -> bool {
        let Some(at) = self.bodies.get(id).map(Body::centre) else {
            return false;
        };
        self.apply_impulse_at(id, impulse, at)
    }

    /// Applies an impulse to a dynamic body at `point` in the world, which may also turn it.
    pub fn apply_impulse_at(&mut self, id: BodyId, impulse: Vec3, point: Vec3) -> bool {
        match self.bodies.get(id) {
            Some(b) if finite_vec(point) => {
                let twist = (point - b.centre).cross(impulse);
                self.strike(id, impulse, twist)
            }
            _ => false,
        }
    }

    /// Turns a dynamic body by an impulse of torque.
    pub fn apply_twist(&mut self, id: BodyId, twist: Vec3) -> bool {
        self.strike(id, Vec3::ZERO, twist)
    }

    fn strike(&mut self, id: BodyId, impulse: Vec3, twist: Vec3) -> bool {
        match self.bodies.get_mut(id) {
            Some(b) if b.kind == BodyKind::Dynamic && impulse.is_finite() && twist.is_finite() => {
                let v = b.linear_velocity + product(impulse, b.inv_mass);
                let w = b.angular_velocity + b.turns.times(twist);
                let usable = |v: Vec3| {
                    if v.is_finite() {
                        clamp_speed(v)
                    } else {
                        Vec3::ZERO
                    }
                };
                let next = (usable(v), usable(w));
                if next != (b.linear_velocity, b.angular_velocity) {
                    (b.linear_velocity, b.angular_velocity) = next;
                    b.rouse();
                }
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

    /// Whether any shape of `a` overlaps one of `b` now, whatever layers they are on.
    pub fn overlap(&self, a: BodyId, b: BodyId) -> bool {
        let (Some(a), Some(b)) = (self.bodies.get(a), self.bodies.get(b)) else {
            return false;
        };
        let (x, y) = (a.bounds(), b.bounds());
        if !meet(x, y) {
            return false;
        }
        let (a, b) = (a.placed(&y.into()), b.placed(&x.into()));
        a.iter().any(|p| b.iter().any(|q| touch(p, q).is_some()))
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
        let (mut work, mut constraints) = loop {
            let work: Vec<Body> = handles
                .iter()
                .filter_map(|&h| self.bodies.get(h).cloned())
                .collect();
            if work.len() != handles.len() {
                return;
            }

            let found = self.find_contacts(&work, &handles, &places, dt);
            // What was asleep and is touched now takes part in this step too.
            if !self.wake_reached() {
                break (work, found);
            }
        };
        let part = dt / PARTS as f32;
        // How far each body has gone since the contacts were found.
        let mut gone = vec![Motion::default(); work.len()];
        for n in 0..PARTS {
            for b in work.iter_mut().filter(|b| b.awake()) {
                b.pull(self.gravity, part);
            }
            let mut speeds: Vec<Motion> = work
                .iter()
                .map(|b| Motion {
                    linear: b.linear_velocity,
                    angular: b.angular_velocity,
                    halted: false,
                })
                .collect();
            let mut ties: Vec<Ties> = Vec::with_capacity(self.joints.len());
            for (h, j) in self.joints.iter() {
                let at = |id: Option<BodyId>| id.and_then(|id| places.get(&id)).copied();
                let (a, b) = (at(j.a), at(j.b));
                let body = |i: Option<usize>| i.and_then(|i| work.get(i));
                if !(body(a).is_some_and(Body::awake) || body(b).is_some_and(Body::awake)) {
                    continue;
                }
                ties.push(Ties::new(h, j.rows(body(a), body(b), part), a, b));
            }
            // Everything starts from what held it last time, so that chains and stacks stay up.
            for t in &ties {
                t.start(&mut speeds);
            }
            for c in &mut constraints {
                c.aim(&gone, part);
                c.start(&mut speeds);
            }
            // First with what puts right what is out of place; that moves the bodies, but the
            // speed it takes is not theirs to keep.
            for mend in [true, false] {
                for _ in 0..ROUNDS {
                    for t in &mut ties {
                        t.solve(&mut speeds, mend);
                    }
                    for c in &mut constraints {
                        c.solve(&mut speeds, mend);
                    }
                }
                if mend {
                    self.go(&handles, &mut work, &mut speeds, &mut gone, part);
                }
            }
            if n + 1 == PARTS {
                for c in &mut constraints {
                    c.bounce(&mut speeds);
                }
            }
            for (b, speed) in work.iter_mut().zip(&speeds) {
                if b.awake() {
                    b.linear_velocity = clamp_speed(speed.linear);
                    b.angular_velocity = clamp_speed(speed.angular);
                }
            }
            for t in &ties {
                if let Some(j) = self.joints.get_mut(t.joint) {
                    t.rows().for_each(|row| j.remember(row));
                }
            }
        }

        let bodies = &self.bodies;
        let idle = |id: &BodyId| bodies.get(*id).is_some_and(|b| !b.active());
        self.kept.retain(|(a, b), _| idle(a) && idle(b));
        for c in &constraints {
            let [t, u] = c.slide.map(|l| l.dir);
            let [jt, ju] = c.jt;
            let push = c.normal.dir * c.jn + t * jt + u * ju;
            if push.is_finite() {
                self.kept.entry(c.ids).or_default().push((c.at, push));
            }
        }

        for (&h, b) in handles.iter().zip(work) {
            if let Some(slot) = self.bodies.get_mut(h) {
                *slot = b;
            }
        }
        self.settle(&handles, &places, dt);
    }

    /// Moves the bodies on by their speeds for `dt` seconds.
    fn go(
        &self,
        handles: &[BodyId],
        work: &mut [Body],
        speeds: &mut [Motion],
        gone: &mut [Motion],
        dt: f32,
    ) {
        let all = handles.iter().zip(work).zip(speeds).zip(gone);
        for (((&id, b), speed), gone) in all {
            // One that is already where it has to be at the end is on its way there for the others.
            let mut by = Motion {
                linear: clamp_speed(speed.linear) * dt,
                angular: clamp_speed(speed.angular) * dt,
                halted: false,
            };
            if b.awake() {
                // Something fast stops where it would have gone through a thing that stays put.
                // Contacts are looked for once a step, so what counts is how far it goes in all
                // of it, and once stopped it waits for the next one.
                if by.linear.length() * PARTS as f32 > b.slim * 0.5 {
                    let free = if gone.halted {
                        0.0
                    } else {
                        self.free_way(id, b, by.linear, (b.slim * 0.1).min(0.02))
                    };
                    gone.halted |= free < 1.0;
                    by.linear = by.linear * free;
                }
                if !b.shift(by) {
                    // Out of range: stop rather than propagate garbage.
                    *speed = Motion::default();
                    by = Motion::default();
                }
            }
            if b.kind != BodyKind::Static {
                gone.add(by.linear, by.angular);
            }
        }
    }

    /// Finds what touches what, remembers it, and says how the solver has to hold it.
    fn find_contacts(
        &mut self,
        work: &[Body],
        handles: &[BodyId],
        places: &HashMap<BodyId, usize>,
        dt: f32,
    ) -> Vec<Constraint> {
        let apart: HashSet<(usize, usize)> = self
            .joints
            .iter()
            .filter(|(_, j)| !j.collide)
            .filter_map(|(_, j)| {
                let (a, b) = (*places.get(&j.a?)?, *places.get(&j.b?)?);
                Some((a.min(b), a.max(b)))
            })
            .collect();
        let bounds: Vec<Bounds> = work.iter().map(|b| b.reach(dt)).collect();
        // Bodies that forces move are whole in many pairs; of the others only what is near counts.
        let whole: Vec<Option<Vec<Placed>>> =
            work.iter().map(|b| b.awake().then(|| b.whole())).collect();
        // What rests on what stays as it was found.
        let bodies = &self.bodies;
        let idle = |id: &BodyId| bodies.get(*id).is_some_and(|b| !b.active());
        self.contacts.retain(|(a, b, _)| idle(a) && idle(b));
        let mut constraints: Vec<Constraint> = Vec::new();
        for (i, j) in broadphase(work, &bounds) {
            let (Some(a), Some(b)) = (work.get(i), work.get(j)) else {
                continue;
            };
            let a_stops = a.traits.mask & b.traits.layer != 0;
            let b_stops = b.traits.mask & a.traits.layer != 0;
            if !(a_stops || b_stops) || apart.contains(&(i, j)) {
                continue;
            }
            let (Some(&ha), Some(&hb)) = (handles.get(i), handles.get(j)) else {
                continue;
            };
            let near = |own: usize, body: &Body, other: usize| -> Vec<Placed> {
                match (whole.get(own), bounds.get(other)) {
                    (Some(Some(all)), _) => all.clone(),
                    (_, Some(b)) => body.placed(&(*b).into()),
                    _ => Vec::new(),
                }
            };
            let (pa, pb) = (near(i, a, j), near(j, b, i));
            let still = (Vec3::ZERO, Mat3::ZERO);
            let ya = if a_stops { a.yields() } else { still };
            let yb = if b_stops { b.yields() } else { still };
            let mut kept = self.kept.get(&(ha, hb)).cloned().unwrap_or_default();
            let close = (a.slim.min(b.slim) * 0.1).clamp(0.01, 1.0);
            let mut met: Vec<Met> = Vec::new();
            for p in &pa {
                for q in &pb {
                    if self.contacts.len() + met.len() >= MAX_CONTACTS {
                        return constraints;
                    }
                    if meet(p.bounds(), q.bounds()) {
                        met.extend(touch(p, q).map(Met::now));
                    }
                }
            }
            if met.is_empty() {
                met.extend(Met::ahead((a, &pa), (b, &pb), dt));
            }
            for Met { manifold: m, .. } in &met {
                self.contacts.push((ha, hb, *m));
            }
            let each = met
                .iter()
                .flat_map(|m| m.manifold.contacts().iter().map(move |c| (m, c)));
            for (m, c) in each {
                let normal = m.manifold.normal;
                let (ra, rb) = (
                    c.point - (a.centre + m.gone.0),
                    c.point - (b.centre + m.gone.1),
                );
                let line = |dir: Vec3| Line::new(dir, ra.cross(dir), rb.cross(dir), ya, yb);
                let (t, u) = across(normal);
                let (push, slide) = (line(normal), [line(t), line(u)]);
                if push.weight() <= 0.0 {
                    continue;
                }
                let speed = |b: &Body, r: Vec3| b.linear_velocity + b.angular_velocity.cross(r);
                let vn = (speed(b, rb) - speed(a, ra)).dot(normal);
                let e = a.traits.restitution.max(b.traits.restitution);
                let at = a.rotation.conjugate().rotate(ra);
                let friction = (a.traits.friction * b.traits.friction).sqrt();
                let was = recall(&mut kept, at, close);
                let jn = was.dot(normal).max(0.0);
                constraints.push(Constraint {
                    a: i,
                    b: j,
                    ids: (ha, hb),
                    at,
                    normal: push,
                    slide,
                    bounce: if vn < -BOUNCE_THRESHOLD { -e * vn } else { 0.0 },
                    apart: 0.0,
                    friction,
                    jn,
                    deep: c.depth - m.away,
                    hardest: 0.0,
                    jt: within([was.dot(t), was.dot(u)], jn * friction),
                });
            }
        }
        constraints
    }
}

/// The push that held the contact closest to `at` last time, taken from the list.
fn recall(kept: &mut Vec<Kept>, at: Vec3, close: f32) -> Vec3 {
    let mut best: Option<(f32, usize)> = None;
    for (i, (was, _)) in kept.iter().enumerate() {
        let far = (*was - at).length();
        if far <= close && best.is_none_or(|(least, _)| far < least) {
            best = Some((far, i));
        }
    }
    best.map_or(Vec3::ZERO, |(_, i)| kept.swap_remove(i).1)
}

/// The two parts of a push no longer than `most`.
fn within([x, y]: [f32; 2], most: f32) -> [f32; 2] {
    let long = x.hypot(y);
    if long > most {
        [x * most / long, y * most / long]
    } else {
        [x, y]
    }
}

/// Whether what happens between two bodies has to be looked at: forces move one of them, and one is
/// not at rest.
fn pairs_up(a: &Body, b: &Body) -> bool {
    let moves = |b: &Body| b.kind == BodyKind::Dynamic;
    (moves(a) || moves(b)) && (a.active() || b.active())
}

/// Candidate pairs by sweeping along the x axis; two bodies that are at rest or that forces do
/// not move never pair.
fn broadphase(bodies: &[Body], bounds: &[Bounds]) -> Vec<(usize, usize)> {
    let mut order: Vec<(usize, &Body, Bounds)> = bodies
        .iter()
        .zip(bounds)
        .enumerate()
        .filter(|(_, (_, b))| b.0.x <= b.1.x)
        .map(|(i, (body, b))| (i, body, *b))
        .collect();
    order.sort_by(|a, b| a.2 .0.x.total_cmp(&b.2 .0.x).then(a.0.cmp(&b.0)));
    let mut pairs = Vec::new();
    for (n, &(i, body, own)) in order.iter().enumerate() {
        for &(j, beside, other) in order.iter().skip(n + 1) {
            if other.0.x > own.1.x {
                break;
            }
            if pairs_up(body, beside) && meet(own, other) {
                pairs.push((i.min(j), i.max(j)));
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

impl Constraint {
    /// How deep the bodies are in each other here after what they have `gone`.
    fn depth(&self, gone: &[Motion]) -> f32 {
        self.deep - self.normal.speed(gone, Some(self.a), Some(self.b))
    }

    /// Finds the speed they need to part at, `dt` seconds before looking again.
    fn aim(&mut self, gone: &[Motion], dt: f32) {
        let depth = self.depth(gone);
        self.apart = if depth < 0.0 {
            // It may come back as fast as takes it there and no faster.
            depth / dt
        } else {
            ((depth - SLOP).max(0.0) * MEND / dt).min(MOST_MEND)
        };
    }

    /// Makes them part as fast as they should after they hit.
    fn bounce(&mut self, speeds: &mut [Motion]) {
        let (a, b) = (Some(self.a), Some(self.b));
        if self.bounce > 0.0 && self.hardest > 0.0 {
            let vn = self.normal.speed(speeds, a, b);
            let jn = (self.jn + (self.bounce - vn) / self.normal.weight()).max(0.0);
            self.normal.push(speeds, a, b, jn - self.jn);
            self.jn = jn;
        }
    }

    /// Pushes with what it starts from.
    fn start(&self, speeds: &mut [Motion]) {
        let (a, b) = (Some(self.a), Some(self.b));
        self.normal.push(speeds, a, b, self.jn);
        for (line, by) in self.slide.iter().zip(self.jt) {
            line.push(speeds, a, b, by);
        }
    }

    fn solve(&mut self, speeds: &mut [Motion], mend: bool) {
        let (a, b) = (Some(self.a), Some(self.b));
        // Holding against sliding first leaves the last word to not going in.
        let [t, u] = self.slide;
        let [jt, ju] = self.jt;
        let next = |l: &Line, j: f32| {
            let k = l.weight();
            if k > 0.0 {
                j - l.speed(speeds, a, b) / k
            } else {
                0.0
            }
        };
        let to = within([next(&t, jt), next(&u, ju)], self.friction * self.jn);
        for (line, (to, was)) in [t, u].iter().zip(to.into_iter().zip([jt, ju])) {
            line.push(speeds, a, b, to - was);
        }
        self.jt = to;
        let vn = self.normal.speed(speeds, a, b);
        let (apart, firm, ease) = if self.apart < 0.0 {
            (self.apart, 1.0, 0.0)
        } else if mend {
            (self.apart, FIRM, EASE)
        } else {
            (0.0, 1.0, 0.0)
        };
        let by = (apart - vn) / self.normal.weight() * firm - self.jn * ease;
        let jn = (self.jn + by).max(0.0);
        self.normal.push(speeds, a, b, jn - self.jn);
        self.jn = jn;
        self.hardest = self.hardest.max(jn);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mesh, Shape};

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    const G: Vec3 = Vec3::new(0.0, -10.0, 0.0);

    fn floor(world: &mut World) -> BodyId {
        world
            .add_body(BodyDef::new(
                BodyKind::Static,
                vec![Piece::new(Shape::Box {
                    half: v(50.0, 1.0, 50.0),
                })
                .unwrap()],
                v(0.0, -1.0, 0.0),
            ))
            .unwrap()
    }

    fn dynamic(world: &mut World, shape: Shape, at: Vec3) -> BodyId {
        world
            .add_body(BodyDef::new(
                BodyKind::Dynamic,
                vec![Piece::new(shape).unwrap()],
                at,
            ))
            .unwrap()
    }

    fn run(world: &mut World, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            world.step(1.0 / 60.0);
        }
    }

    #[test]
    fn free_fall_follows_gravity() {
        let mut w = World::new(G);
        let b = dynamic(&mut w, Shape::Sphere { radius: 0.5 }, v(0.0, 100.0, 0.0));
        run(&mut w, 1.0);
        let body = w.body(b).unwrap();
        assert!((body.linear_velocity().y + 10.0).abs() < 0.01);
        // Half of gravity times the time squared, a little more for its going in parts.
        let fallen = 100.0 - body.position().y;
        assert!((5.0..5.03).contains(&fallen), "{fallen}");
        assert_eq!(body.position().x, 0.0);
    }

    #[test]
    fn a_sphere_comes_to_rest_on_the_floor() {
        let mut w = World::new(G);
        floor(&mut w);
        let b = dynamic(&mut w, Shape::Sphere { radius: 0.5 }, v(0.0, 3.0, 0.0));
        run(&mut w, 4.0);
        let body = w.body(b).unwrap();
        assert!(
            (body.position().y - 0.5).abs() < 0.02,
            "{:?}",
            body.position()
        );
        assert!(body.linear_velocity().length() < 0.1);
    }

    #[test]
    fn a_box_rests_and_stacks() {
        let mut w = World::new(G);
        floor(&mut w);
        let half = v(0.5, 0.5, 0.5);
        let lower = dynamic(&mut w, Shape::Box { half }, v(0.0, 0.6, 0.0));
        let upper = dynamic(&mut w, Shape::Box { half }, v(0.0, 2.0, 0.0));
        run(&mut w, 5.0);
        let (lo, up) = (w.body(lower).unwrap(), w.body(upper).unwrap());
        assert!((lo.position().y - 0.5).abs() < 0.03, "{:?}", lo.position());
        assert!((up.position().y - 1.5).abs() < 0.05, "{:?}", up.position());
        assert!(up.angular_velocity().length() < 0.01);
    }

    #[test]
    fn restitution_makes_a_ball_bounce() {
        let mut w = World::new(G);
        floor(&mut w);
        let mut def = BodyDef::new(
            BodyKind::Dynamic,
            vec![Piece::new(Shape::Sphere { radius: 0.5 }).unwrap()],
            v(0.0, 5.0, 0.0),
        );
        def.traits.restitution = 0.8;
        let b = w.add_body(def).unwrap();
        let mut peak_after_bounce = 0.0f32;
        let mut bounced = false;
        for _ in 0..240 {
            w.step(1.0 / 60.0);
            let body = w.body(b).unwrap();
            if body.linear_velocity().y > 1.0 {
                bounced = true;
            }
            if bounced {
                peak_after_bounce = peak_after_bounce.max(body.position().y);
            }
        }
        assert!(bounced);
        assert!(peak_after_bounce > 2.0, "peak {peak_after_bounce}");
        assert!(peak_after_bounce < 5.0);
    }

    #[test]
    fn a_ball_rolls_without_slipping() {
        let mut w = World::new(G);
        floor(&mut w);
        let mut def = BodyDef::new(
            BodyKind::Dynamic,
            vec![Piece::new(Shape::Sphere { radius: 0.5 }).unwrap()],
            v(0.0, 0.5, 0.0),
        );
        def.linear_velocity = v(4.0, 0.0, 0.0);
        def.traits.friction = 0.8;
        let b = w.add_body(def).unwrap();
        run(&mut w, 2.0);
        let body = w.body(b).unwrap();
        // Rolling without slipping: v = w x r, here w_z = -v / r.
        let (vx, wz) = (body.linear_velocity().x, body.angular_velocity().z);
        assert!(vx > 1.0, "friction should not stop it entirely");
        assert!((vx + wz * 0.5).abs() < 0.2, "v {vx} w {wz}");
        assert_ne!(body.rotation(), Quat::IDENTITY);
    }

    #[test]
    fn equal_spheres_swap_velocity_in_a_head_on_bounce() {
        let mut w = World::new(Vec3::ZERO);
        let mut a = BodyDef::new(
            BodyKind::Dynamic,
            vec![Piece::new(Shape::Sphere { radius: 0.5 }).unwrap()],
            v(-2.0, 0.0, 0.0),
        );
        a.linear_velocity = v(5.0, 0.0, 0.0);
        a.traits.restitution = 1.0;
        let mut b = BodyDef::new(
            BodyKind::Dynamic,
            vec![Piece::new(Shape::Sphere { radius: 0.5 }).unwrap()],
            v(2.0, 0.0, 0.0),
        );
        b.traits.restitution = 1.0;
        let (ia, ib) = (w.add_body(a).unwrap(), w.add_body(b).unwrap());
        run(&mut w, 2.0);
        let (va, vb) = (
            w.body(ia).unwrap().linear_velocity().x,
            w.body(ib).unwrap().linear_velocity().x,
        );
        assert!(va.abs() < 0.2, "{va}");
        assert!((vb - 5.0).abs() < 0.2, "{vb}");
    }

    #[test]
    fn a_sphere_inside_a_box_is_pushed_out() {
        let mut w = World::new(Vec3::ZERO);
        let wall = w
            .add_body(BodyDef::new(
                BodyKind::Static,
                vec![Piece::new(Shape::Box {
                    half: v(5.0, 5.0, 5.0),
                })
                .unwrap()],
                Vec3::ZERO,
            ))
            .unwrap();
        let ball = dynamic(&mut w, Shape::Sphere { radius: 0.5 }, v(4.5, 0.0, 0.0));
        run(&mut w, 2.0);
        let _ = wall;
        // It left through the nearest (+x) face.
        assert!(w.body(ball).unwrap().position().x > 5.4);
    }

    #[test]
    fn static_bodies_never_move() {
        let mut w = World::new(G);
        let f = floor(&mut w);
        dynamic(&mut w, Shape::Sphere { radius: 0.5 }, v(0.0, 0.4, 0.0));
        run(&mut w, 1.0);
        assert_eq!(w.body(f).unwrap().position(), v(0.0, -1.0, 0.0));
        assert_eq!(w.body(f).unwrap().linear_velocity(), Vec3::ZERO);
    }

    #[test]
    fn stepping_is_deterministic() {
        let build = || {
            let mut w = World::new(G);
            floor(&mut w);
            for i in 0..20 {
                let f = i as f32;
                dynamic(
                    &mut w,
                    if i % 2 == 0 {
                        Shape::Sphere { radius: 0.4 }
                    } else {
                        Shape::Box {
                            half: v(0.3, 0.3, 0.3),
                        }
                    },
                    v(
                        (f * 0.37).sin() * 2.0,
                        1.0 + f * 0.9,
                        (f * 0.53).cos() * 2.0,
                    ),
                );
            }
            run(&mut w, 3.0);
            w.bodies.iter().map(|(_, b)| b.clone()).collect::<Vec<_>>()
        };
        assert_eq!(build(), build());
    }

    #[test]
    fn hostile_input_is_refused_or_survived() {
        let mut w = World::new(v(f32::NAN, 0.0, 0.0));
        assert_eq!(w.gravity(), Vec3::ZERO);
        let ball = Shape::Sphere { radius: 1.0 };
        let at = Vec3::ZERO;
        for bad in [
            Shape::Sphere { radius: 0.0 },
            Shape::Sphere { radius: f32::NAN },
            Shape::Box {
                half: v(1.0, -1.0, 1.0),
            },
            Shape::Sphere { radius: 1.0e9 },
        ] {
            assert!(Piece::new(bad).is_none());
        }
        // What has no inside cannot be moved by forces.
        let ground = Piece::new(Shape::Floor {
            normal: Vec3::Y,
            offset: 0.0,
        });
        let def = BodyDef::new(BodyKind::Dynamic, vec![ground.unwrap()], at);
        assert_eq!(w.add_body(def), Err(PhysicsError::InvalidBody));
        let mut def = BodyDef::new(
            BodyKind::Dynamic,
            vec![Piece::new(ball.clone()).unwrap()],
            at,
        );
        def.density = 0.0;
        assert!(w.add_body(def.clone()).is_err());
        def.density = 1.0;
        def.traits.restitution = 2.0;
        assert!(w.add_body(def.clone()).is_err());
        def.traits.restitution = 0.0;
        def.linear_velocity = v(f32::INFINITY, 0.0, 0.0);
        assert!(w.add_body(def.clone()).is_err());
        assert!(w
            .add_body(BodyDef::new(
                BodyKind::Dynamic,
                vec![Piece::new(ball.clone()).unwrap()],
                v(f32::NAN, 0.0, 0.0)
            ))
            .is_err());
        // Absurd steps and velocities do not break anything.
        let b = dynamic(&mut w, ball, at);
        w.step(f32::NAN);
        w.step(-1.0);
        w.step(1.0e9);
        assert!(w.set_linear_velocity(b, v(1.0e30, 0.0, 0.0)));
        w.step(0.05);
        assert!(w.body(b).unwrap().position().is_finite());
        assert!(!w.set_linear_velocity(b, v(f32::NAN, 0.0, 0.0)));
        assert!(!w.apply_impulse(b, v(f32::NAN, 0.0, 0.0)));
        assert!(w.remove_body(b));
        assert!(!w.remove_body(b));
        assert!(w.body(b).is_none());
        assert!(!w.set_linear_velocity(b, Vec3::ZERO));
    }

    #[test]
    fn a_pile_of_overlapping_bodies_does_not_explode() {
        let mut w = World::new(G);
        floor(&mut w);
        let mut ids = Vec::new();
        for i in 0..30 {
            // Every body starts on the same spot.
            ids.push(dynamic(
                &mut w,
                if i % 2 == 0 {
                    Shape::Sphere { radius: 0.5 }
                } else {
                    Shape::Box {
                        half: v(0.4, 0.4, 0.4),
                    }
                },
                v(0.0, 1.0, 0.0),
            ));
        }
        run(&mut w, 3.0);
        for id in ids {
            let p = w.body(id).unwrap().position();
            assert!(p.is_finite() && p.length() < 100.0, "{p:?}");
        }
    }

    fn still(world: &World, id: BodyId) -> bool {
        let b = world.body(id).unwrap();
        b.linear_velocity().length() < 0.02 && b.angular_velocity().length() < 0.02
    }

    #[test]
    fn a_box_dropped_on_its_corner_tumbles_onto_a_face() {
        let mut w = World::new(G);
        floor(&mut w);
        let half = v(0.5, 0.5, 0.5);
        let b = dynamic(&mut w, Shape::Box { half }, v(0.0, 3.0, 0.0));
        let turn = Quat::from_axis_angle(v(1.0, 0.3, 0.7), 0.7).unwrap();
        assert!(w.place(b, v(0.0, 3.0, 0.0), turn));
        run(&mut w, 6.0);
        assert!(still(&w, b));
        let body = w.body(b).unwrap();
        assert!((body.position().y - 0.5).abs() < 0.02);
        // One of its axes is upright.
        let up = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| body.rotation().rotate(a).y.abs());
        assert!(up.iter().any(|u| *u > 0.9999), "{up:?}");
    }

    #[test]
    fn a_tower_of_ten_boxes_stands() {
        let mut w = World::new(G);
        floor(&mut w);
        let half = v(0.5, 0.5, 0.5);
        let all: Vec<BodyId> = (0..10)
            .map(|i| dynamic(&mut w, Shape::Box { half }, v(0.0, 0.5 + i as f32, 0.0)))
            .collect();
        run(&mut w, 10.0);
        for (i, id) in all.iter().enumerate() {
            let p = w.body(*id).unwrap().position();
            assert!(
                (p - v(0.0, 0.5 + i as f32, 0.0)).length() < 0.1,
                "{i} {p:?}"
            );
            let b = w.body(*id).unwrap();
            let speeds = (b.linear_velocity(), b.angular_velocity());
            assert!(still(&w, *id), "{i} {speeds:?}");
        }
    }

    #[test]
    fn friction_decides_whether_a_box_slides_down_a_slope() {
        let slide = |friction: f32| {
            let mut w = World::new(G);
            let tilt = Quat::from_axis_angle(Vec3::Z, -0.4).unwrap();
            let mut ramp = BodyDef::new(
                BodyKind::Static,
                vec![Piece::new(Shape::Box {
                    half: v(50.0, 1.0, 50.0),
                })
                .unwrap()],
                Vec3::ZERO,
            );
            ramp.rotation = tilt;
            ramp.traits.friction = friction;
            w.add_body(ramp).unwrap();
            let half = v(0.5, 0.5, 0.5);
            let at = tilt.rotate(v(0.0, 1.5, 0.0));
            let b = dynamic(&mut w, Shape::Box { half }, at);
            w.place(b, at, tilt);
            let mut traits = w.body(b).unwrap().traits();
            traits.friction = friction;
            w.set_traits(b, traits);
            run(&mut w, 2.0);
            (w.body(b).unwrap().position() - at).length()
        };
        // tan(0.4) is 0.42.
        assert!(slide(0.6) < 0.03, "{}", slide(0.6));
        // g (sin - mu cos) t^2 / 2 with mu = 0.2.
        let far = 0.5 * 10.0 * (0.4f32.sin() - 0.2 * 0.4f32.cos()) * 4.0;
        let went = slide(0.2);
        assert!((went - far).abs() < far * 0.03, "{went} {far}");
    }

    #[test]
    fn a_push_away_from_the_centre_turns_by_the_moment_of_inertia() {
        let mut w = World::new(Vec3::ZERO);
        let half = v(1.0, 2.0, 3.0);
        let b = dynamic(&mut w, Shape::Box { half }, Vec3::ZERO);
        let mass = w.body(b).unwrap().mass();
        assert!((mass - 48.0).abs() < 1e-3);
        assert!(w.apply_impulse_at(b, v(0.0, 48.0, 0.0), v(1.0, 0.0, 0.0)));
        let body = w.body(b).unwrap();
        assert!((body.linear_velocity() - Vec3::Y).length() < 1e-5);
        // Around z: m (2a)^2 + (2b)^2 over 12.
        let round = mass * (4.0 + 16.0) / 12.0;
        assert!((body.angular_velocity() - Vec3::Z * (48.0 / round)).length() < 1e-4);
    }

    #[test]
    fn a_body_of_several_pieces_balances_on_its_centre_of_mass() {
        let mut w = World::new(Vec3::ZERO);
        let ball = Shape::Sphere { radius: 0.5 };
        let at = |x: f32| Piece::at(ball.clone(), v(x, 0.0, 0.0), Quat::IDENTITY).unwrap();
        let def = BodyDef::new(BodyKind::Dynamic, vec![at(0.0), at(4.0)], v(1.0, 0.0, 0.0));
        let b = w.add_body(def).unwrap();
        assert!((w.body(b).unwrap().centre() - v(3.0, 0.0, 0.0)).length() < 1e-5);
        w.set_angular_velocity(b, Vec3::Z);
        run(&mut w, 2.0);
        // It turns around its centre, not its origin.
        let body = w.body(b).unwrap();
        assert!((body.centre() - v(3.0, 0.0, 0.0)).length() < 1e-3);
        let out = v(-2.0 * 2f32.cos(), -2.0 * 2f32.sin(), 0.0);
        assert!((body.position() - body.centre() - out).length() < 0.02);
    }

    #[test]
    fn what_is_locked_does_not_move() {
        let mut w = World::new(G);
        floor(&mut w);
        let capsule = Shape::Capsule {
            radius: 0.4,
            half: 0.6,
        };
        let mut def = BodyDef::new(
            BodyKind::Dynamic,
            vec![Piece::new(capsule).unwrap()],
            v(0.0, 1.5, 0.0),
        );
        def.locks.angular = [true, false, true];
        def.locks.linear = [false, false, true];
        let b = w.add_body(def).unwrap();
        w.apply_impulse_at(b, v(3.0, 0.0, 5.0), v(0.3, 2.0, 0.1));
        w.apply_twist(b, v(5.0, 0.0, 5.0));
        run(&mut w, 3.0);
        let body = w.body(b).unwrap();
        assert_eq!(body.position().z, 0.0);
        assert!((body.rotation().rotate(Vec3::Y) - Vec3::Y).length() < 1e-3);
        assert!(body.position().x > 0.1);
        let p = body.position();
        assert!((p.y - 1.0).abs() < 0.02, "{p:?}");
    }

    #[test]
    fn a_fast_ball_does_not_go_through_a_thin_wall() {
        let mut w = World::new(Vec3::ZERO);
        let half = v(0.05, 5.0, 5.0);
        w.add_body(BodyDef::new(
            BodyKind::Static,
            vec![Piece::new(Shape::Box { half }).unwrap()],
            v(10.0, 0.0, 0.0),
        ))
        .unwrap();
        let b = dynamic(&mut w, Shape::Sphere { radius: 0.1 }, Vec3::ZERO);
        w.set_linear_velocity(b, v(500.0, 0.0, 0.0));
        run(&mut w, 1.0);
        let x = w.body(b).unwrap().position().x;
        assert!((9.0..9.95).contains(&x), "{x}");
    }

    #[test]
    fn a_ball_rolls_over_a_terrain_without_catching_on_its_edges() {
        let mut w = World::new(G);
        let ground = Mesh::heights(65, &[0.0; 65 * 65]).unwrap();
        w.add_body(BodyDef::new(
            BodyKind::Static,
            vec![Piece::new(Shape::Mesh(Arc::new(ground))).unwrap()],
            Vec3::ZERO,
        ))
        .unwrap();
        let b = dynamic(&mut w, Shape::Sphere { radius: 0.5 }, v(-20.0, 0.5, 0.3));
        w.set_linear_velocity(b, v(10.0, 0.0, 1.0));
        w.set_angular_velocity(b, v(2.0, 0.0, -20.0));
        for _ in 0..180 {
            w.step(1.0 / 60.0);
            let body = w.body(b).unwrap();
            assert!(
                (body.position().y - 0.5).abs() < 0.02,
                "{:?}",
                body.position()
            );
            let speed = body.linear_velocity();
            let along = v(speed.x - 10.0, 0.0, speed.z - 1.0);
            assert!(along.length() < 0.05, "{speed:?}");
        }
    }

    #[test]
    fn a_box_rests_on_a_terrain_and_on_an_endless_floor() {
        for ground in [
            Shape::Mesh(Arc::new(Mesh::heights(9, &[0.0; 81]).unwrap())),
            Shape::Floor {
                normal: Vec3::Y,
                offset: 0.0,
            },
        ] {
            let mut w = World::new(G);
            let piece = vec![Piece::new(ground).unwrap()];
            w.add_body(BodyDef::new(BodyKind::Static, piece, Vec3::ZERO))
                .unwrap();
            let half = v(1.3, 0.4, 0.9);
            let b = dynamic(&mut w, Shape::Box { half }, v(0.2, 2.0, -0.3));
            run(&mut w, 4.0);
            let p = w.body(b).unwrap().position();
            assert!((p - v(0.2, 0.4, -0.3)).length() < 0.05, "{p:?}");
            assert!(still(&w, b));
        }
    }

    #[test]
    fn a_moving_platform_carries_what_stands_on_it() {
        let mut w = World::new(G);
        let half = v(3.0, 0.5, 3.0);
        let lift = w
            .add_body(BodyDef::new(
                BodyKind::Kinematic,
                vec![Piece::new(Shape::Box { half }).unwrap()],
                Vec3::ZERO,
            ))
            .unwrap();
        let half = v(0.5, 0.5, 0.5);
        let b = dynamic(&mut w, Shape::Box { half }, v(0.0, 1.0, 0.0));
        let dt = 1.0 / 60.0;
        for i in 1..=180 {
            let t = i as f32 * dt;
            w.move_to(lift, v(t, t * 0.5, 0.0), Quat::IDENTITY, dt);
            w.step(dt);
        }
        let p = w.body(b).unwrap().position();
        assert!((p - v(3.0, 2.5, 0.0)).length() < 0.15, "{p:?}");
    }

    #[test]
    fn layers_say_who_stops_whom() {
        let mut w = World::new(G);
        let f = floor(&mut w);
        let ball = Shape::Sphere { radius: 0.5 };
        let through = dynamic(&mut w, ball.clone(), v(0.0, 2.0, 0.0));
        let stopped = dynamic(&mut w, ball, v(5.0, 2.0, 0.0));
        let mut t = w.body(f).unwrap().traits();
        t.layer = 2;
        t.mask = 0;
        w.set_traits(f, t);
        t = w.body(stopped).unwrap().traits();
        t.mask = 3;
        w.set_traits(stopped, t);
        run(&mut w, 2.0);
        assert!(w.body(through).unwrap().position().y < -5.0);
        assert!((w.body(stopped).unwrap().position().y - 0.5).abs() < 0.02);
    }
}
