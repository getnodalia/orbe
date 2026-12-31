// SPDX-License-Identifier: MIT
//! Orbe's 2D rigid body physics.
//!
//! A [`World`] holds bodies made of circles, boxes, capsules and convex polygons ([`hulls`] cuts
//! any outline into those). They are static, kinematic (moved by the game) or dynamic.
//! [`World::step`] moves the dynamic ones with semi-implicit Euler integration, finds contacts
//! (separating axes, closest points and side clipping, one test for every pair of shapes) and
//! resolves them with a sequential impulse solver with friction and restitution. Fast bodies stop
//! at what they would have gone through, moving or not. Pins, springs and grooves ([`JointKind`]) tie bodies
//! together, [`World::ray`] and [`World::cast`] ask what is in the way, and [`World::walk`] moves a
//! character that slides along walls and stands on floors. Bodies that have come to rest fall
//! asleep with all they lean on until something reaches them ([`Body::asleep`]). Stepping is deterministic: the same
//! inputs give the same bodies, bit for bit, on the same platform.
//!
//! The world has no unit system and no preferred "up": pick units and a gravity vector that fit
//! the scene. Every number that enters the world is checked; bodies with non-finite or absurd
//! values are refused, and the simulation never panics.

mod collide;
mod fast;
mod joint;
mod query;
mod rest;
mod shape;
mod still;
mod world;

pub use collide::{gap, touch, Contact, Gap, Manifold};
pub use joint::{Joint, JointDef, JointId, JointKind};
pub use query::{Hit, Walk, Walked};
pub use shape::{hulls, Hull, OneWay, Piece, Placed, Shape, MAX_CORNERS, MAX_OUTLINE, MAX_PIECES};
pub use still::{Bump, Still};
pub use world::{
    Body, BodyDef, BodyId, BodyKind, PhysicsError, Traits, World, MAX_BODIES, MAX_CONTACTS,
    MAX_JOINTS, MAX_SPEED, MAX_STEP,
};
