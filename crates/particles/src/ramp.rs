// SPDX-License-Identifier: MIT
//! The colours of a particle: one multiplied by another, and its hue moved round.

use orbe_core::Variant;
use orbe_math::Color;

pub(crate) fn color(v: &Variant) -> Option<Color> {
    match v {
        Variant::Color(c) if [c.r, c.g, c.b, c.a].iter().all(|x| x.is_finite()) => Some(*c),
        _ => None,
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
