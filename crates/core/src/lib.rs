// SPDX-License-Identifier: MIT
//! Orbe's core types: generational handles ([`Arena`]), resource paths ([`ResPath`]) and the
//! dynamic [`Variant`] value that scenes, resources and scripts exchange.
//!
//! Nothing here performs I/O. Everything that parses outside data returns a `Result`.

/// Orbe's version, the one a release is tagged with (`ORBE_VERSION` at the repository's root).
pub const VERSION: &str = include_str!("../../../ORBE_VERSION").trim_ascii();

mod arena;
pub mod base64;
mod curve;
mod groups;
mod ramp;
mod respath;
mod share;
mod text;
mod variant;

pub use arena::{Arena, Handle};
pub use curve::{Curve, Knot};
pub use groups::Groups;
pub use ramp::Ramp;
pub use respath::{PathError, ResPath, Scheme};
pub use share::{share, workers};
pub use text::ParseError;
pub use variant::{Variant, MAX_DEPTH};
