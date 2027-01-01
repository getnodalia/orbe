// SPDX-License-Identifier: MIT
//! Orbe's paints: how a surface looks and moves, written in a few lines.
//!
//! ```text
//! orbe_paint 1
//!
//! # Water that swells.
//! param deep = color("#06303f")
//! param shallow = color("#2f9fb0")
//! param speed = 1 from 0 to 4
//!
//! let swell = noise(vec3(world.x, world.z, time * speed))
//! move = vec3(0, swell * 0.4, 0)
//! color = mix(deep, shallow, swell)
//! roughness = 0.08
//! ```
//!
//! A paint only computes: it has no loops, reaches no file and no memory, and its size and cost
//! are bounded, so a hostile one ends with a [`PaintError`]. It is read into a list of small steps
//! ([`Paint`]) that the processor runs and that is written out for the graphics card
//! ([`Paint::wgsl`]), so both draw the same.
//!
//! Lengths are the scene's. Colours are given as they are seen, as in the rest of a scene, and
//! computed with as light.

mod card;
mod flat;
mod lexer;
mod messages;
mod noise;
mod parser;
mod run;
mod steps;

pub use card::{FUNCTIONS, GROUP, LINES, NAMES};
pub use flat::in_pixels;
pub use messages::MESSAGES;
pub use run::{Look, Spot, Values, BEHIND, GAP, NOTHING_BEHIND, OWN};
pub use steps::{Output, Param, ParamKind, Picture};

use std::fmt;
use steps::{Reg, Step};

/// What the first line of a paint's file says.
pub const HEADER: &str = "orbe_paint 1";
/// The extension of a paint's file.
pub const EXTENSION: &str = "paint";
/// Most bytes in a paint.
pub const MAX_SOURCE: usize = 64 * 1024;
/// Most settings a paint can have.
pub const MAX_PARAMS: usize = 16;
/// Most pictures a paint can use.
pub const MAX_PICTURES: usize = 4;

/// What does not let a paint be read, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaintError {
    /// 1-based line, or 0 when it is about the whole.
    pub line: u32,
    /// What went wrong, with `{}` where [`PaintError::about`] goes.
    pub message: &'static str,
    /// The name or the text it is about.
    pub about: String,
}

impl PaintError {
    pub(crate) fn new(line: u32, message: &'static str, about: impl Into<String>) -> PaintError {
        PaintError {
            line,
            message,
            about: about.into(),
        }
    }
}

impl fmt::Display for PaintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line > 0 {
            write!(f, "line {}: ", self.line)?;
        }
        f.write_str(&self.message.replace("{}", &self.about))
    }
}

impl std::error::Error for PaintError {}

/// A paint that has been read.
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    steps: Vec<Step>,
    /// The step that gives each output, where the paint sets it.
    outputs: [Option<Reg>; Output::ALL.len()],
    /// The steps `move`, `alpha` alone and the whole look need, in order.
    moving: Vec<Reg>,
    fading: Vec<Reg>,
    looking: Vec<Reg>,
    params: Vec<Param>,
    pictures: Vec<Picture>,
    wgsl: String,
}

impl Paint {
    /// Whether these bytes begin as a paint does.
    pub fn is_paint(bytes: &[u8]) -> bool {
        bytes.trim_ascii_start().starts_with(b"orbe_paint")
    }

    /// Reads a paint.
    ///
    /// # Errors
    /// What is wrong in it, and on which line.
    pub fn parse(source: &str) -> Result<Paint, PaintError> {
        let read = parser::parse(source)?;
        let reg = |o: Output| read.outputs.get(o as usize).copied().flatten();
        let needed =
            |wanted: &[Output]| steps::needed(&read.steps, wanted.iter().filter_map(|o| reg(*o)));
        let mut paint = Paint {
            moving: needed(&[Output::Move]),
            fading: needed(&[Output::Alpha]),
            looking: needed(Output::LOOK),
            outputs: read.outputs,
            steps: read.steps,
            params: read.params,
            pictures: read.pictures,
            wgsl: String::new(),
        };
        paint.wgsl = card::write(&paint);
        Ok(paint)
    }

    /// Whether the paint sets `output`.
    pub fn sets(&self, output: Output) -> bool {
        self.reg(output).is_some()
    }

    pub(crate) fn reg(&self, output: Output) -> Option<Reg> {
        self.outputs.get(output as usize).copied().flatten()
    }

    /// Its settings, in the order the file has them.
    pub fn params(&self) -> &[Param] {
        &self.params
    }

    /// Its pictures, in the order the file has them.
    pub fn pictures(&self) -> &[Picture] {
        &self.pictures
    }

    /// Whether what it draws changes by itself.
    pub fn is_alive(&self) -> bool {
        let all = self.moving.iter().chain(&self.looking);
        all.filter_map(|r| self.steps.get(*r as usize))
            .any(|s| s.op == steps::Op::Input(steps::Input::Time))
    }

    /// Whether it reads what is drawn behind it, which has to be there first.
    pub fn sees_behind(&self) -> bool {
        self.looking
            .iter()
            .filter_map(|r| self.steps.get(*r as usize))
            .any(|s| matches!(s.op, steps::Op::Behind(_) | steps::Op::Gap(_)))
    }

    /// Whether it asks how far what is behind it is.
    pub fn measures_behind(&self) -> bool {
        self.looking
            .iter()
            .filter_map(|r| self.steps.get(*r as usize))
            .any(|s| matches!(s.op, steps::Op::Gap(_)))
    }

    /// Its functions for the graphics card: `coat_move`, `coat_alpha` and `coat_look`, each from
    /// a `CoatIn`. They use what the shader around them has: the
    /// `sample` of a picture and its `sample_seen`, as fine as it is seen; `coat_own`, what is
    /// drawn at a place without the paint; and `coat_behind` and `coat_gap`, the light behind a
    /// place of the screen and how far it is.
    pub fn wgsl(&self) -> &str {
        &self.wgsl
    }
}

/// A paint to begin with.
pub const STARTER: &str = "orbe_paint 1

# What can be set from the inspector of each node.
param tint = color(\"#3aa5b8\")
param size = 4 from 0.5 to 20
param speed = 0.5 from 0 to 4

# From 0 to 1, always on the move.
let cloud = clouds(world * size + vec3(0, time * speed, 0))

color = color * mix(tint * 0.3, tint, cloud)
roughness = mix(0.2, 0.7, cloud)

# The edges give off light.
glow = tint * fresnel(3)
";

/// Paints to begin with, each with its name.
pub const EXAMPLES: [(&str, &str); 13] = [
    ("Clouds", STARTER),
    ("Water", include_str!("examples/water.paint")),
    ("Lava", include_str!("examples/lava.paint")),
    ("Hologram", include_str!("examples/hologram.paint")),
    ("Dissolve", include_str!("examples/dissolve.paint")),
    ("Leaves in the wind", include_str!("examples/leaves.paint")),
    ("Drawing", include_str!("examples/toon.paint")),
    ("Outline", include_str!("examples/outline.paint")),
    ("Ripples", include_str!("examples/ripples.paint")),
    ("Flash", include_str!("examples/flash.paint")),
    ("Glass", include_str!("examples/glass.paint")),
    ("Hot air", include_str!("examples/haze.paint")),
    ("Screen filter", include_str!("examples/filter.paint")),
];

#[cfg(test)]
mod tests;
