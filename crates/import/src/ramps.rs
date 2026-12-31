// SPDX-License-Identifier: MIT
//! The gradients and curves particles change by, as the lists Orbe's emitters read.

use crate::bodies::{used, Resources};
use crate::import::SubResource;
use orbe_core::Variant;
use orbe_math::Vec2;

/// Straight pieces each curved stretch is cut into.
const PIECES: u8 = 8;
/// Most stops or points that are read.
const MOST: usize = 256;

/// The settings of an emitter that change over a life or are picked from a gradient at birth.
pub(crate) const KEYS: [&str; 11] = [
    "color_ramp",
    "color_initial_ramp",
    "scale_amount_curve",
    "angle_curve",
    "angular_velocity_curve",
    "damping_curve",
    "linear_accel_curve",
    "radial_accel_curve",
    "tangential_accel_curve",
    "orbit_velocity_curve",
    "hue_variation_curve",
];

/// The list of a gradient or a curve, or of the texture made from one.
pub(crate) fn read(resource: &SubResource, resources: &Resources) -> Option<Variant> {
    let inside = |key: &str| used(resource.properties.get(key)?, resources);
    let within = match resource.kind.as_str() {
        "GradientTexture1D" => inside("gradient"),
        "CurveTexture" => inside("curve"),
        _ => None,
    };
    let resource = within.unwrap_or(resource);
    gradient(resource).or_else(|| curve(resource))
}

/// The `color_ramp` of a `Gradient`: its colours, with their places when they are not evenly
/// spread.
fn gradient(resource: &SubResource) -> Option<Variant> {
    if resource.kind != "Gradient" {
        return None;
    }
    let black_to_white = || {
        Some(Variant::Array(vec![
            Variant::Color(orbe_math::Color::new(0.0, 0.0, 0.0, 1.0)),
            Variant::Color(orbe_math::Color::new(1.0, 1.0, 1.0, 1.0)),
        ]))
    };
    let colors = match resource.properties.get("colors") {
        Some(Variant::Array(all)) => Variant::Array(all.iter().take(MOST).cloned().collect()),
        Some(_) => return None,
        None => black_to_white()?,
    };
    let Variant::Array(list) = &colors else {
        return None;
    };
    let Some(Variant::Array(offsets)) = resource.properties.get("offsets") else {
        return Some(colors);
    };
    let last = list.len().saturating_sub(1).max(1) as f64;
    let even = offsets.len() == list.len()
        && offsets
            .iter()
            .enumerate()
            .all(|(i, at)| matches!(at, Variant::Float(f) if (f - i as f64 / last).abs() < 1.0e-4));
    if even {
        return Some(colors);
    }
    let offsets = Variant::Array(offsets.iter().take(MOST).cloned().collect());
    Some(Variant::Dict(
        [
            ("offsets".to_string(), offsets),
            ("colors".to_string(), colors),
        ]
        .into(),
    ))
}

/// The points of a `Curve`. Its data holds, for each of its points, the point, the slope that
/// leads in, the one that leads out and how each was chosen.
fn curve(resource: &SubResource) -> Option<Variant> {
    if resource.kind != "Curve" {
        return None;
    }
    let Some(Variant::Array(data)) = resource.properties.get("_data") else {
        return None;
    };
    let slope = |v: Option<&Variant>| match v {
        Some(Variant::Float(f)) if f.is_finite() => *f as f32,
        Some(Variant::Int(i)) => *i as f32,
        _ => 0.0,
    };
    let mut out: Vec<Variant> = Vec::new();
    let mut before: Option<(Vec2, f32)> = None;
    for knot in data.as_chunks::<5>().0.iter().take(MOST) {
        let Some(Variant::Vec2(at)) = knot.first() else {
            return None;
        };
        let at = *at;
        match before {
            None => out.push(Variant::Vec2(at)),
            Some((from, leaving)) => {
                let third = (at.x - from.x) / 3.0;
                let (a, b) = (from.y + leaving * third, at.y - slope(knot.get(1)) * third);
                for i in 1..=PIECES {
                    let t = f32::from(i) / f32::from(PIECES);
                    let s = 1.0 - t;
                    let y = from.y * (s * s * s)
                        + a * (3.0 * s * s * t)
                        + b * (3.0 * s * t * t)
                        + at.y * (t * t * t);
                    out.push(Variant::Vec2(Vec2::new(from.x + (at.x - from.x) * t, y)));
                }
            }
        }
        before = Some((at, slope(knot.get(2))));
        if out.len() >= MOST {
            break;
        }
    }
    out.truncate(MOST);
    Some(Variant::Array(out))
}

#[cfg(test)]
mod tests {
    use crate::{import_scene, resources_to_properties};
    use orbe_core::Variant;

    #[test]
    fn the_gradient_and_curve_of_particles_become_lists() {
        let mut s = import_scene(
            "[gd_scene format=3]\n\
             [sub_resource type=\"Gradient\" id=\"g\"]\n\
             offsets = PackedFloat32Array(0, 0.8, 1)\n\
             colors = PackedColorArray(1, 0, 0, 1, 0, 1, 0, 1, 0, 0, 1, 0)\n\
             [sub_resource type=\"Curve\" id=\"c\"]\n\
             _data = [Vector2(0, 1), 0.0, 0.0, 0, 0, Vector2(1, 0), 0.0, 0.0, 0, 0]\n\
             point_count = 2\n\
             [node name=\"Root\" type=\"Node\"]\n\
             [node name=\"P\" type=\"CPUParticles2D\" parent=\".\"]\n\
             color_ramp = SubResource(\"g\")\n\
             scale_amount_curve = SubResource(\"c\")\n",
        )
        .unwrap();
        resources_to_properties(&mut s.tree, &s.sub_resources);
        let t = &s.tree;
        let p = t.find(t.root(), "P").unwrap();
        assert!(matches!(
            t.property(p, "color_ramp"),
            Some(Variant::Dict(_))
        ));
        let Some(Variant::Array(points)) = t.property(p, "scale_amount_curve") else {
            panic!("no curve");
        };
        assert_eq!(points.len(), 9);
        let Some(Variant::Vec2(middle)) = points.get(4) else {
            panic!("no point");
        };
        assert!((middle.x - 0.5).abs() < 1.0e-4 && (middle.y - 0.5).abs() < 1.0e-4);
    }
}
