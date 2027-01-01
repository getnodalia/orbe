// SPDX-License-Identifier: MIT
//! Colours from 0 to 1, over a life or along a line: a list of colours spread evenly, or a
//! dictionary of `offsets` and `colors`.

use crate::Variant;
use orbe_math::Color;

/// Most colours that are read.
const MAX_STOPS: usize = 256;

/// Colours at places from 0 to 1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ramp(Vec<(f32, Color)>);

fn color(v: &Variant) -> Option<Color> {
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
    /// The colours a property holds; none when it holds none.
    pub fn read(value: Option<&Variant>) -> Ramp {
        let mut stops: Vec<(f32, Color)> = match value {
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

    /// The colours and where each is, in order.
    pub fn stops(&self) -> &[(f32, Color)] {
        &self.0
    }

    /// Whether it has no colours.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The colour at `t`, white when there is no ramp.
    pub fn at(&self, t: f32) -> Color {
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
