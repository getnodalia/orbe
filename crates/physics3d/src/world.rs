// SPDX-License-Identifier: MIT
//! The physics world and its solver.

use crate::collide::{box_box, ray_box, ray_sphere, sphere_box, sphere_sphere, Manifold};
use orbe_core::{Arena, Handle};
use orbe_math::{Quat, Vec3};
use std::fmt;

/// Most bodies a world holds.
pub const MAX_BODIES: usize = 100_000;
/// Most contacts one step keeps; further pairs are ignored for that step.
pub const MAX_CONTACTS: usize = 1_000_000;
/// Longest time step; longer ones are cut to this.
pub const MAX_STEP: f32 = 0.1;
/// Fastest a body may move or turn; faster ones are clamped.
pub const MAX_SPEED: f32 = 1.0e5;

/// Solver iterations per step.
const ITERATIONS: usize = 10;
/// Overlap that is tolerated so resting contacts stay stable.
const SLOP: f32 = 0.005;
/// Share of the remaining overlap removed per step.
const CORRECTION: f32 = 0.4;
/// Impact speed below which restitution is ignored.
const BOUNCE_THRESHOLD: f32 = 1.0;
/// Largest shape dimension and position accepted.
const MAX_EXTENT: f32 = 1.0e6;

/// A body's shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// A ball around the body's position.
    Sphere {
        /// Radius.
        radius: f32,
    },
    /// A box centred on the body's position whose faces stay aligned with the axes.
    Box {
        /// Half the size along each axis.
        half: Vec3,
    },
}

impl Shape {
    fn volume(self) -> f32 {
        match self {
            Shape::Sphere { radius } => 4.0 / 3.0 * std::f32::consts::PI * radius * radius * radius,
            Shape::Box { half } => 8.0 * half.x * half.y * half.z,
        }
    }

    /// Moment of inertia per unit of mass; zero for shapes that never turn.
    fn inertia_per_mass(self) -> f32 {
        match self {
            Shape::Sphere { radius } => 0.4 * radius * radius,
            Shape::Box { .. } => 0.0,
        }
    }

    fn valid(self) -> bool {
        let ok = |v: f32| v.is_finite() && v > 0.0 && v <= MAX_EXTENT;
        match self {
            Shape::Sphere { radius } => ok(radius),
            Shape::Box { half } => ok(half.x) && ok(half.y) && ok(half.z),
        }
    }
}

/// Whether a body moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    /// Never moves; has infinite mass.
    Static,
    /// Moves under gravity and collisions.
    Dynamic,
}

/// How to create a body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyDef {
    /// Static or dynamic.
    pub kind: BodyKind,
    /// The shape.
    pub shape: Shape,
    /// Position of the centre.
    pub position: Vec3,
    /// Mass per unit of volume (dynamic bodies).
    pub density: f32,
    /// Bounciness, from 0 to 1.
    pub restitution: f32,
    /// Friction coefficient, 0 or more.
    pub friction: f32,
    /// Starting linear velocity.
    pub linear_velocity: Vec3,
    /// Starting angular velocity in radians per second (spheres only).
    pub angular_velocity: Vec3,
}

impl BodyDef {
    /// A body of this kind and shape at `position` with density 1, friction 0.4 and no bounce.
    pub fn new(kind: BodyKind, shape: Shape, position: Vec3) -> BodyDef {
        BodyDef {
            kind,
            shape,
            position,
            density: 1.0,
            restitution: 0.0,
            friction: 0.4,
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
        }
    }
}

/// Why a body could not be added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysicsError {
    /// A number in the definition is not finite or is out of range.
    InvalidBody,
    /// The world already holds [`MAX_BODIES`] bodies.
    TooManyBodies,
}

impl fmt::Display for PhysicsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PhysicsError::InvalidBody => "the body has a non-finite or out-of-range value",
            PhysicsError::TooManyBodies => "the world has too many bodies",
        })
    }
}

impl std::error::Error for PhysicsError {}

/// A body in the world.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    kind: BodyKind,
    shape: Shape,
    position: Vec3,
    rotation: Quat,
    linear_velocity: Vec3,
    angular_velocity: Vec3,
    restitution: f32,
    friction: f32,
    inv_mass: f32,
    inv_inertia: f32,
}

impl Body {
    /// Static or dynamic.
    pub fn kind(&self) -> BodyKind {
        self.kind
    }
    /// The shape.
    pub fn shape(&self) -> Shape {
        self.shape
    }
    /// Position of the centre.
    pub fn position(&self) -> Vec3 {
        self.position
    }
    /// Orientation. Only spheres turn; boxes keep the identity.
    pub fn rotation(&self) -> Quat {
        self.rotation
    }
    /// Linear velocity.
    pub fn linear_velocity(&self) -> Vec3 {
        self.linear_velocity
    }
    /// Angular velocity in radians per second.
    pub fn angular_velocity(&self) -> Vec3 {
        self.angular_velocity
    }

    /// Axis-aligned bounds as `(min, max)`.
    fn bounds(&self) -> (Vec3, Vec3) {
        let h = match self.shape {
            Shape::Sphere { radius } => Vec3::new(radius, radius, radius),
            Shape::Box { half } => half,
        };
        (self.position - h, self.position + h)
    }
}

/// Identifies a body in a [`World`].
pub type BodyId = Handle<Body>;

/// What a ray hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    /// The body.
    pub body: BodyId,
    /// Where the ray met it.
    pub point: Vec3,
    /// The surface normal there, facing the ray.
    pub normal: Vec3,
    /// Distance from the ray's origin.
    pub distance: f32,
}

/// A set of bodies and the rules they move by.
#[derive(Debug)]
pub struct World {
    bodies: Arena<Body>,
    gravity: Vec3,
    contacts: Vec<(BodyId, BodyId, Manifold)>,
}

fn finite_vec(v: Vec3) -> bool {
    v.is_finite() && v.x.abs() <= MAX_EXTENT && v.y.abs() <= MAX_EXTENT && v.z.abs() <= MAX_EXTENT
}

fn clamp_speed(v: Vec3) -> Vec3 {
    let len = v.length();
    if len > MAX_SPEED {
        v * (MAX_SPEED / len)
    } else {
        v
    }
}

/// Two unit vectors that, with `n`, form an orthonormal basis.
fn tangents(n: Vec3) -> (Vec3, Vec3) {
    let helper = if n.x.abs() < 0.57 { Vec3::X } else { Vec3::Y };
    let t1 = n.cross(helper).normalized().unwrap_or(Vec3::X);
    let t2 = n.cross(t1);
    (t1, t2)
}

struct Constraint {
    a: usize,
    b: usize,
    normal: Vec3,
    t1: Vec3,
    t2: Vec3,
    ra: Vec3,
    rb: Vec3,
    mass_n: f32,
    mass_t1: f32,
    mass_t2: f32,
    bias: f32,
    friction: f32,
    jn: f32,
    jt1: f32,
    jt2: f32,
}

impl World {
    /// An empty world with this gravity (units per second squared).
    pub fn new(gravity: Vec3) -> World {
        World {
            bodies: Arena::new(),
            gravity: if gravity.is_finite() {
                gravity
            } else {
                Vec3::ZERO
            },
            contacts: Vec::new(),
        }
    }

    /// The gravity vector.
    pub fn gravity(&self) -> Vec3 {
        self.gravity
    }

    /// Sets the gravity; a non-finite vector is ignored.
    pub fn set_gravity(&mut self, gravity: Vec3) {
        if gravity.is_finite() {
            self.gravity = gravity;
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
        let ok = def.shape.valid()
            && finite_vec(def.position)
            && def.density.is_finite()
            && def.density > 0.0
            && def.density <= MAX_EXTENT
            && (0.0..=1.0).contains(&def.restitution)
            && def.friction.is_finite()
            && def.friction >= 0.0
            && def.linear_velocity.is_finite()
            && def.angular_velocity.is_finite();
        if !ok {
            return Err(PhysicsError::InvalidBody);
        }
        if self.bodies.len() >= MAX_BODIES {
            return Err(PhysicsError::TooManyBodies);
        }
        let (inv_mass, inv_inertia, lin, ang) = match def.kind {
            BodyKind::Static => (0.0, 0.0, Vec3::ZERO, Vec3::ZERO),
            BodyKind::Dynamic => {
                let mass = def.density * def.shape.volume();
                if !(mass.is_finite() && mass > 0.0) {
                    return Err(PhysicsError::InvalidBody);
                }
                let inertia = mass * def.shape.inertia_per_mass();
                let inv_inertia = if inertia > 0.0 { 1.0 / inertia } else { 0.0 };
                let ang = if inv_inertia > 0.0 {
                    clamp_speed(def.angular_velocity)
                } else {
                    Vec3::ZERO
                };
                (
                    1.0 / mass,
                    inv_inertia,
                    clamp_speed(def.linear_velocity),
                    ang,
                )
            }
        };
        self.bodies
            .insert(Body {
                kind: def.kind,
                shape: def.shape,
                position: def.position,
                rotation: Quat::IDENTITY,
                linear_velocity: lin,
                angular_velocity: ang,
                restitution: def.restitution,
                friction: def.friction,
                inv_mass,
                inv_inertia,
            })
            .ok_or(PhysicsError::TooManyBodies)
    }

    /// Removes a body. Returns whether it existed.
    pub fn remove_body(&mut self, id: BodyId) -> bool {
        self.bodies.remove(id).is_some()
    }

    /// Looks a body up.
    pub fn body(&self, id: BodyId) -> Option<&Body> {
        self.bodies.get(id)
    }

    /// Sets a dynamic body's linear velocity. Returns whether it was applied.
    pub fn set_linear_velocity(&mut self, id: BodyId, v: Vec3) -> bool {
        match self.bodies.get_mut(id) {
            Some(b) if b.kind == BodyKind::Dynamic && v.is_finite() => {
                b.linear_velocity = clamp_speed(v);
                true
            }
            _ => false,
        }
    }

    /// Applies an impulse (mass times velocity change) to a dynamic body's centre.
    pub fn apply_impulse(&mut self, id: BodyId, impulse: Vec3) -> bool {
        match self.bodies.get_mut(id) {
            Some(b) if b.kind == BodyKind::Dynamic && impulse.is_finite() => {
                b.linear_velocity = clamp_speed(b.linear_velocity + impulse * b.inv_mass);
                true
            }
            _ => false,
        }
    }

    /// The contacts found by the last step: the two bodies and their manifold, with the normal
    /// pointing from the first to the second.
    pub fn contacts(&self) -> &[(BodyId, BodyId, Manifold)] {
        &self.contacts
    }

    /// The first body a ray meets within `max_distance`, or `None`. `direction` need not be a unit
    /// vector but must not be zero; non-finite input finds nothing. A ray that starts inside a
    /// body hits it at distance zero.
    pub fn raycast(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<RayHit> {
        if !origin.is_finite() || !max_distance.is_finite() || max_distance < 0.0 {
            return None;
        }
        let dir = direction.normalized()?;
        let mut best: Option<RayHit> = None;
        for (id, body) in self.bodies.iter() {
            let hit = match body.shape {
                Shape::Sphere { radius } => {
                    ray_sphere(origin, dir, body.position, radius).map(|t| {
                        let point = origin + dir * t;
                        let normal = (point - body.position).normalized().unwrap_or(-dir);
                        (t, normal)
                    })
                }
                Shape::Box { half } => ray_box(origin, dir, body.position, half),
            };
            let Some((t, normal)) = hit else { continue };
            if !t.is_finite() || t > max_distance || best.is_some_and(|b| b.distance <= t) {
                continue;
            }
            best = Some(RayHit {
                body: id,
                point: origin + dir * t,
                normal: if normal == Vec3::ZERO { -dir } else { normal },
                distance: t,
            });
        }
        best
    }

    /// Advances the simulation by `dt` seconds. A non-finite or non-positive `dt` does nothing;
    /// one longer than [`MAX_STEP`] is cut to it.
    pub fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let dt = dt.min(MAX_STEP);
        let handles: Vec<BodyId> = self.bodies.iter().map(|(h, _)| h).collect();
        let mut work: Vec<Body> = handles
            .iter()
            .filter_map(|&h| self.bodies.get(h).cloned())
            .collect();
        if work.len() != handles.len() {
            return;
        }

        for b in work.iter_mut().filter(|b| b.kind == BodyKind::Dynamic) {
            b.linear_velocity = clamp_speed(b.linear_velocity + self.gravity * dt);
        }

        self.contacts.clear();
        let mut found: Vec<(usize, usize, Manifold)> = Vec::new();
        let mut constraints: Vec<Constraint> = Vec::new();
        for (i, j) in broadphase(&work) {
            let (Some(a), Some(b)) = (work.get(i), work.get(j)) else {
                continue;
            };
            let Some(m) = collide(a, b) else { continue };
            if found.len() >= MAX_CONTACTS {
                break;
            }
            found.push((i, j, m));
            if let (Some(&ha), Some(&hb)) = (handles.get(i), handles.get(j)) {
                self.contacts.push((ha, hb, m));
            }
            let ra = m.point - a.position;
            let rb = m.point - b.position;
            let n = m.normal;
            let (t1, t2) = tangents(n);
            let k = |dir: Vec3| {
                let (rna, rnb) = (ra.cross(dir), rb.cross(dir));
                a.inv_mass
                    + b.inv_mass
                    + a.inv_inertia * rna.length_squared()
                    + b.inv_inertia * rnb.length_squared()
            };
            let (kn, k1, k2) = (k(n), k(t1), k(t2));
            if !(kn > 0.0 && k1 > 0.0 && k2 > 0.0) {
                continue;
            }
            let vrel = (b.linear_velocity + b.angular_velocity.cross(rb))
                - (a.linear_velocity + a.angular_velocity.cross(ra));
            let vn = vrel.dot(n);
            let e = a.restitution.max(b.restitution);
            constraints.push(Constraint {
                a: i,
                b: j,
                normal: n,
                t1,
                t2,
                ra,
                rb,
                mass_n: 1.0 / kn,
                mass_t1: 1.0 / k1,
                mass_t2: 1.0 / k2,
                bias: if vn < -BOUNCE_THRESHOLD { -e * vn } else { 0.0 },
                friction: (a.friction * b.friction).sqrt(),
                jn: 0.0,
                jt1: 0.0,
                jt2: 0.0,
            });
        }

        for _ in 0..ITERATIONS {
            for c in constraints.iter_mut() {
                solve(&mut work, c);
            }
        }

        for b in work.iter_mut().filter(|b| b.kind == BodyKind::Dynamic) {
            b.linear_velocity = clamp_speed(b.linear_velocity);
            b.angular_velocity = clamp_speed(b.angular_velocity);
            b.position = b.position + b.linear_velocity * dt;
            let w = b.angular_velocity;
            if let Some(spin) = Quat::from_axis_angle(w, w.length() * dt) {
                if let Some(q) = (spin * b.rotation).normalized() {
                    b.rotation = q;
                }
            }
            if !finite_vec(b.position) {
                // Out of range: freeze rather than propagate garbage.
                b.position = Vec3::ZERO;
                b.linear_velocity = Vec3::ZERO;
                b.angular_velocity = Vec3::ZERO;
            }
        }

        // Push overlapping bodies apart so resting contacts do not sink.
        for (i, j, m) in found {
            let (Some(a), Some(b)) = (work.get(i), work.get(j)) else {
                continue;
            };
            let (ima, imb) = (a.inv_mass, b.inv_mass);
            let total = ima + imb;
            if total <= 0.0 {
                continue;
            }
            let push = m.normal * ((m.depth - SLOP).max(0.0) * CORRECTION / total);
            if let Some(a) = work.get_mut(i) {
                a.position = a.position - push * ima;
            }
            if let Some(b) = work.get_mut(j) {
                b.position = b.position + push * imb;
            }
        }

        for (&h, b) in handles.iter().zip(work) {
            if let Some(slot) = self.bodies.get_mut(h) {
                *slot = b;
            }
        }
    }
}

/// Candidate pairs by sweeping along the x axis; two static bodies never pair.
fn broadphase(bodies: &[Body]) -> Vec<(usize, usize)> {
    let mut order: Vec<(usize, Vec3, Vec3)> = bodies
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let (lo, hi) = b.bounds();
            (i, lo, hi)
        })
        .collect();
    order.sort_by(|a, b| a.1.x.total_cmp(&b.1.x).then(a.0.cmp(&b.0)));
    let mut pairs = Vec::new();
    for (n, &(i, lo_i, hi_i)) in order.iter().enumerate() {
        for &(j, lo_j, hi_j) in order.iter().skip(n + 1) {
            if lo_j.x > hi_i.x {
                break;
            }
            if lo_j.y > hi_i.y || hi_j.y < lo_i.y || lo_j.z > hi_i.z || hi_j.z < lo_i.z {
                continue;
            }
            let (a, b) = if i < j { (i, j) } else { (j, i) };
            let both_static = matches!(
                (bodies.get(a), bodies.get(b)),
                (Some(x), Some(y)) if x.kind == BodyKind::Static && y.kind == BodyKind::Static
            );
            if !both_static {
                pairs.push((a, b));
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

/// The manifold between two bodies, normal from `a` to `b`.
fn collide(a: &Body, b: &Body) -> Option<Manifold> {
    match (a.shape, b.shape) {
        (Shape::Sphere { radius: ra }, Shape::Sphere { radius: rb }) => {
            sphere_sphere(a.position, ra, b.position, rb)
        }
        (Shape::Sphere { radius }, Shape::Box { half }) => {
            sphere_box(a.position, radius, b.position, half)
        }
        (Shape::Box { half }, Shape::Sphere { radius }) => {
            sphere_box(b.position, radius, a.position, half).map(Manifold::flipped)
        }
        (Shape::Box { half: ha }, Shape::Box { half: hb }) => {
            box_box(a.position, ha, b.position, hb)
        }
    }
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
    let (ima, iia, imb, iib) = (a.inv_mass, a.inv_inertia, b.inv_mass, b.inv_inertia);

    let apply = |p: Vec3, va: &mut Vec3, wa: &mut Vec3, vb: &mut Vec3, wb: &mut Vec3| {
        *va = *va - p * ima;
        *wa = *wa - c.ra.cross(p) * iia;
        *vb = *vb + p * imb;
        *wb = *wb + c.rb.cross(p) * iib;
    };
    let relative =
        |va: Vec3, wa: Vec3, vb: Vec3, wb: Vec3| (vb + wb.cross(c.rb)) - (va + wa.cross(c.ra));

    let n = c.normal;
    let vn = relative(va, wa, vb, wb).dot(n);
    let new_jn = (c.jn + c.mass_n * (-vn + c.bias)).max(0.0);
    let dj = new_jn - c.jn;
    c.jn = new_jn;
    apply(n * dj, &mut va, &mut wa, &mut vb, &mut wb);

    let max_t = c.friction * c.jn;
    for (dir, mass, acc) in [(c.t1, c.mass_t1, &mut c.jt1), (c.t2, c.mass_t2, &mut c.jt2)] {
        let vt = relative(va, wa, vb, wb).dot(dir);
        let new_jt = (*acc + mass * -vt).clamp(-max_t, max_t);
        let dt = new_jt - *acc;
        *acc = new_jt;
        apply(dir * dt, &mut va, &mut wa, &mut vb, &mut wb);
    }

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

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    const G: Vec3 = Vec3::new(0.0, -10.0, 0.0);

    fn floor(world: &mut World) -> BodyId {
        world
            .add_body(BodyDef::new(
                BodyKind::Static,
                Shape::Box {
                    half: v(50.0, 1.0, 50.0),
                },
                v(0.0, -1.0, 0.0),
            ))
            .unwrap()
    }

    fn dynamic(world: &mut World, shape: Shape, at: Vec3) -> BodyId {
        world
            .add_body(BodyDef::new(BodyKind::Dynamic, shape, at))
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
        // Semi-implicit Euler: g * dt^2 * n(n+1)/2 below the start.
        assert!((body.position().y - (100.0 - 10.0 / 3600.0 * 1830.0)).abs() < 0.01);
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
        // Boxes never turn.
        assert_eq!(up.rotation(), Quat::IDENTITY);
    }

    #[test]
    fn restitution_makes_a_ball_bounce() {
        let mut w = World::new(G);
        floor(&mut w);
        let mut def = BodyDef::new(
            BodyKind::Dynamic,
            Shape::Sphere { radius: 0.5 },
            v(0.0, 5.0, 0.0),
        );
        def.restitution = 0.8;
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
            Shape::Sphere { radius: 0.5 },
            v(0.0, 0.5, 0.0),
        );
        def.linear_velocity = v(4.0, 0.0, 0.0);
        def.friction = 0.8;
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
            Shape::Sphere { radius: 0.5 },
            v(-2.0, 0.0, 0.0),
        );
        a.linear_velocity = v(5.0, 0.0, 0.0);
        a.restitution = 1.0;
        let mut b = BodyDef::new(
            BodyKind::Dynamic,
            Shape::Sphere { radius: 0.5 },
            v(2.0, 0.0, 0.0),
        );
        b.restitution = 1.0;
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
                Shape::Box {
                    half: v(5.0, 5.0, 5.0),
                },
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
    fn raycasts_find_the_nearest_body() {
        let mut w = World::new(Vec3::ZERO);
        let near = dynamic(&mut w, Shape::Sphere { radius: 1.0 }, v(0.0, 0.0, -5.0));
        let far = dynamic(
            &mut w,
            Shape::Box {
                half: v(1.0, 1.0, 1.0),
            },
            v(0.0, 0.0, -10.0),
        );
        let hit = w.raycast(Vec3::ZERO, v(0.0, 0.0, -2.0), 100.0).unwrap();
        assert_eq!(hit.body, near);
        assert!((hit.distance - 4.0).abs() < 1e-4);
        assert!((hit.normal - v(0.0, 0.0, 1.0)).length() < 1e-4);
        // Past the first body's range, the box is not reached either.
        assert!(w.raycast(Vec3::ZERO, -Vec3::Z, 3.0).is_none());
        // Aimed past the sphere, the box behind is hit on its front face.
        w.remove_body(near);
        let hit = w.raycast(Vec3::ZERO, -Vec3::Z, 100.0).unwrap();
        assert_eq!(hit.body, far);
        assert!((hit.distance - 9.0).abs() < 1e-4);
        assert_eq!(hit.normal, Vec3::Z);
        // A ray from inside hits at distance zero.
        let inside = w.raycast(v(0.0, 0.0, -10.0), Vec3::X, 100.0).unwrap();
        assert_eq!(inside.distance, 0.0);
        // Misses and nonsense.
        assert!(w.raycast(Vec3::ZERO, Vec3::Y, 100.0).is_none());
        assert!(w.raycast(Vec3::ZERO, Vec3::ZERO, 100.0).is_none());
        assert!(w
            .raycast(Vec3::ZERO, v(f32::NAN, 0.0, 1.0), 100.0)
            .is_none());
        assert!(w
            .raycast(v(f32::INFINITY, 0.0, 0.0), Vec3::Z, 100.0)
            .is_none());
        assert!(w.raycast(Vec3::ZERO, -Vec3::Z, f32::NAN).is_none());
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
            assert_eq!(
                w.add_body(BodyDef::new(BodyKind::Dynamic, bad, at)),
                Err(PhysicsError::InvalidBody)
            );
        }
        let mut def = BodyDef::new(BodyKind::Dynamic, ball, at);
        def.density = 0.0;
        assert!(w.add_body(def).is_err());
        def.density = 1.0;
        def.restitution = 2.0;
        assert!(w.add_body(def).is_err());
        def.restitution = 0.0;
        def.linear_velocity = v(f32::INFINITY, 0.0, 0.0);
        assert!(w.add_body(def).is_err());
        assert!(w
            .add_body(BodyDef::new(BodyKind::Dynamic, ball, v(f32::NAN, 0.0, 0.0)))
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
}
