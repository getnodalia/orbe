// SPDX-License-Identifier: MIT
//! What changes over a particle's life: a `color_ramp` (and a `color_initial_ramp` picked from
//! at birth), a list of colours spread evenly or a dictionary of `offsets` and `colors`.

use orbe_core::{Handle, Variant};
use orbe_math::Color;
use orbe_scene::{Node, SceneTree};

/// Most stops or points that are read.
const MAX_STOPS: usize = 256;

/// Colours at places from 0 to 1.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Ramp(Vec<(f32, Color)>);

pub(crate) fn color(v: &Variant) -> Option<Color> {
    match v {
        Variant::Color(c) if [c.r, c.g, c.b, c.a].iter().all(|x| x.is_finite()) => Some(*c),
        _ => None,
    }
}

fn number(v: &Variant) -> Option<f32> {
    match v {
        Variant::Float(f) if f.is_finite() => Some(*f as f32),
        Variant::Int(i) => Some(*i as f32),
        _ => None,
    }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    let m = |a: f32, b: f32| a + (b - a) * t;
    Color::new(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b), m(a.a, b.a))
}

impl Ramp {
    pub(crate) fn read(tree: &SceneTree, h: Handle<Node>, key: &str) -> Ramp {
        let mut stops: Vec<(f32, Color)> = match tree.property(h, key) {
            Some(Variant::Array(all)) => {
                let colors: Vec<Color> = all.iter().take(MAX_STOPS).filter_map(color).collect();
                let last = colors.len().saturating_sub(1).max(1) as f32;
                let spread = colors.into_iter().enumerate();
                spread.map(|(i, c)| (i as f32 / last, c)).collect()
            }
            Some(Variant::Dict(d)) => match (d.get("offsets"), d.get("colors")) {
                (Some(Variant::Array(at)), Some(Variant::Array(colors))) => at
                    .iter()
                    .zip(colors)
                    .take(MAX_STOPS)
                    .filter_map(|(at, c)| Some((number(at)?, color(c)?)))
                    .collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ramp(stops)
    }

    /// The colour at `t`, white when there is no ramp.
    pub(crate) fn at(&self, t: f32) -> Color {
        let after = self.0.iter().position(|(at, _)| *at > t);
        let before = after.unwrap_or(self.0.len()).checked_sub(1);
        match (
            before.and_then(|i| self.0.get(i)),
            after.and_then(|i| self.0.get(i)),
        ) {
            (Some(&(a, x)), Some(&(b, y))) => mix(x, y, (t - a) / (b - a)),
            (Some(&(_, only)), None) | (None, Some(&(_, only))) => only,
            (None, None) => Color::new(1.0, 1.0, 1.0, 1.0),
        }
    }
}

/// `a` with each of its parts multiplied by that of `b`.
pub(crate) fn tint(a: Color, b: Color) -> Color {
    Color::new(a.r * b.r, a.g * b.g, a.b * b.b, a.a * b.a)
}

/// `c` with its hue moved round by `by` turns, as bright as it was.
pub(crate) fn shifted(c: Color, by: f32) -> Color {
    let (sin, cos) = (by * std::f32::consts::TAU).sin_cos();
    // A turn about the grey line, where red, green and blue are equal.
    let grey = (c.r + c.g + c.b) / 3.0 * (1.0 - cos);
    let side = sin / 3.0_f32.sqrt();
    Color::new(
        (c.r * cos + (c.b - c.g) * side + grey).max(0.0),
        (c.g * cos + (c.r - c.b) * side + grey).max(0.0),
        (c.b * cos + (c.g - c.r) * side + grey).max(0.0),
        c.a,
    )
}
