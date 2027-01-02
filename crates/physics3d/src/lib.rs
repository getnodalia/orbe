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
//! A [`World`] holds bodies made of balls, boxes, capsules, cylinders and convex solids
//! ([`Hull::new`] finds the one around any points). They are static, kinematic (moved by the game)
//! or dynamic; the ones forces do not move can also be floors without end and surfaces of any form
//! ([`Mesh`]). [`World::step`] moves the dynamic ones with semi-implicit Euler integration, finds
//! contacts (separating axes, closest points and face clipping, one test for every pair of shapes)
//! and resolves them with a sequential impulse solver with friction and restitution that starts
//! from what held the last step. Fast bodies stop at what they would have gone through. Joints
//! ([`JointDef`]) tie bodies together with limits, motors and springs on each of six axes,
//! [`World::ray`] and [`World::cast`] ask what is in the way, and [`World::walk`] moves a character
//! that slides along walls and stands on floors. Bodies that have come to rest fall asleep with all
//! they lean on until something reaches them ([`Body::asleep`]). Stepping is deterministic: the same inputs give
//! the same bodies, bit for bit, on the same platform.
//!
//! [`Soft`] bodies are cloth, flags and jelly: surfaces whose points give way, which lean on the
//! bodies of a world and push them back. They do not feel themselves or each other.
//!
//! [`Still`] keeps bodies that never move so that thousands of small balls, such as particles, can
//! ask what is in their way without a world.
//!
//! What it leaves out: stopping fast bodies at each other.
//!
//! The world has no unit system and no fixed "up"; pick units and a gravity vector that fit the
//! scene. Every number that enters is checked, bodies with non-finite or absurd values are refused,
//! and nothing here panics.

mod collide;
mod fast;
mod hull;
mod joint;
mod matrix;
mod mesh;
mod query;
mod rest;
mod shape;
mod simplex;
mod soft;
mod still;
mod world;

pub use collide::{gap, touch, Contact, Gap, Manifold};
pub use hull::{Hull, MAX_CORNERS, MAX_POINTS};
pub use joint::{Axis, Joint, JointDef, JointId, Motor, Spring, Travel};
pub use mesh::{Mesh, MAX_TRIANGLES};
pub use query::{Hit, Volume, Walk, Walked};
pub use shape::{Piece, Placed, Shape, MAX_PIECES};
pub use soft::{weld, Feel, Soft, MAX_SOFT_POINTS};
pub use still::{Bump, Form, Still};
pub use world::{
    Body, BodyDef, BodyId, BodyKind, Locks, PhysicsError, Traits, World, MAX_BODIES, MAX_CONTACTS,
    MAX_JOINTS, MAX_SPEED, MAX_STEP,
};
