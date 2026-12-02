// SPDX-License-Identifier: MIT
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]
//! Orbe's 3D rigid body physics.
//!
//! A [`World`] holds spheres and axis-aligned boxes that are either static or dynamic.
//! [`World::step`] moves them with semi-implicit Euler integration, finds collisions and resolves
//! them with a sequential impulse solver with friction and restitution. Spheres roll and spin;
//! boxes keep their orientation, so they slide and stack but never tumble. Rotating boxes, other
//! shapes and joints are not there yet. [`World::raycast`] finds the first body along a ray.
//!
//! Stepping is deterministic: the same inputs give the same bodies, bit for bit, on the same
//! platform. The world has no unit system and no fixed "up"; pick units and a gravity vector that
//! fit the scene. Every number that enters is checked, bodies with non-finite or absurd values are
//! refused, and nothing here panics.

mod collide;
mod world;

pub use collide::Manifold;
pub use world::{
    Body, BodyDef, BodyId, BodyKind, PhysicsError, RayHit, Shape, World, MAX_BODIES, MAX_CONTACTS,
    MAX_SPEED, MAX_STEP,
};
