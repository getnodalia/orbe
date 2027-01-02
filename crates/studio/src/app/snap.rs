// SPDX-License-Identifier: MIT
//! Keeping what is dragged in the view to round numbers while Ctrl is held: places to a grid,
//! turns to fifteen degrees and sizes to tenths.

use orbe_core::Variant;
use orbe_math::{Vec2, Vec3};

/// The 2D grid, in pixels.
pub(crate) const PIXELS: f32 = 8.0;
/// The 3D grid, in units.
pub(crate) const UNITS: f32 = 0.5;

fn near(v: f32, step: f32) -> f32 {
    (v / step).round() * step
}

/// The point of the 2D grid nearest `v`.
pub(crate) fn place(v: Vec2) -> Vec2 {
    Vec2::new(near(v.x, PIXELS), near(v.y, PIXELS))
}

/// `value`, a `position`, `rotation`, `rotation_degrees` or `scale`, rounded to its step.
/// Anything else is returned as it is.
pub(crate) fn rounded(key: &str, value: Variant) -> Variant {
    let turn = std::f32::consts::PI / 12.0;
    match (key, value) {
        ("position", Variant::Vec2(v)) => Variant::Vec2(place(v)),
        ("position", Variant::Vec3(v)) => Variant::Vec3(Vec3::new(
            near(v.x, UNITS),
            near(v.y, UNITS),
            near(v.z, UNITS),
        )),
        ("rotation", Variant::Float(a)) => {
            let turn = std::f64::consts::PI / 12.0;
            Variant::Float((a / turn).round() * turn)
        }
        ("rotation", Variant::Vec3(v)) => {
            Variant::Vec3(Vec3::new(near(v.x, turn), near(v.y, turn), near(v.z, turn)))
        }
        ("scale", Variant::Vec2(v)) => Variant::Vec2(Vec2::new(near(v.x, 0.1), near(v.y, 0.1))),
        ("scale", Variant::Vec3(v)) => {
            Variant::Vec3(Vec3::new(near(v.x, 0.1), near(v.y, 0.1), near(v.z, 0.1)))
        }
        (_, other) => other,
    }
}

/// How far several nodes are taken together, rounded to its step.
pub(crate) fn snapped(mode: crate::gizmo3d::Tool, by: f32) -> f32 {
    use crate::gizmo3d::Tool;
    match mode {
        Tool::Move => near(by, UNITS),
        Tool::Rotate => near(by, std::f32::consts::PI / 12.0),
        Tool::Scale => near(by, 0.1).max(0.1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_turns_and_sizes_go_to_their_steps() {
        assert_eq!(place(Vec2::new(11.0, -13.0)), Vec2::new(8.0, -16.0));
        assert_eq!(
            rounded("position", Variant::Vec3(Vec3::new(0.7, 0.1, -0.8))),
            Variant::Vec3(Vec3::new(0.5, 0.0, -1.0))
        );
        let Variant::Float(a) = rounded("rotation", Variant::Float(0.5)) else {
            panic!()
        };
        assert!((a - std::f64::consts::PI / 6.0).abs() < 1.0e-9);
        assert_eq!(rounded("name", Variant::Int(3)), Variant::Int(3));
    }
}
