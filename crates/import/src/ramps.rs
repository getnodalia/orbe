// SPDX-License-Identifier: MIT
//! The gradients and curves particles change by, as the lists Orbe's emitters read.

use crate::bodies::{used, Resources};
use crate::import::SubResource;
use orbe_core::{Curve, Knot, Variant};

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
    let knots = data.as_chunks::<5>().0.iter().take(MOST).map(|knot| {
        let Some(Variant::Vec2(at)) = knot.first() else {
            return None;
        };
        let (into, out) = (slope(knot.get(1)), slope(knot.get(2)));
        Some(Knot {
            at: *at,
            into: Some(into),
            out: Some(out),
        })
    });
    Some(Curve::new(knots.collect::<Option<_>>()?).write())
}

#[cfg(test)]
mod tests {
    use crate::{import_scene, resources_to_properties};
    use orbe_core::{Curve, Variant};

    #[test]
    fn the_gradient_and_curve_of_particles_become_lists() {
        let mut s = import_scene(
            "[gd_scene format=3]\n\
             [sub_resource type=\"Gradient\" id=\"g\"]\n\
             offsets = PackedFloat32Array(0, 0.8, 1)\n\
             colors = PackedColorArray(1, 0, 0, 1, 0, 1, 0, 1, 0, 0, 1, 0)\n\
             [sub_resource type=\"Curve\" id=\"c\"]\n\
             _data = [Vector2(0, 1), 0.0, 0.0, 0, 0, Vector2(1, 0), -2.0, 0.0, 0, 0]\n\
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
        let curve = Curve::read(t.property(p, "scale_amount_curve"));
        let [first, last] = curve.knots() else {
            panic!("not its two points: {curve:?}");
        };
        assert_eq!((first.out, last.into), (Some(0.0), Some(-2.0)));
        assert!((curve.at(0.5) - 0.75).abs() < 1.0e-4, "{}", curve.at(0.5));
    }

    #[test]
    fn a_line_keeps_its_gradient_width_and_sharp_corners() {
        let mut s = import_scene(
            "[gd_scene format=3]\n\
             [sub_resource type=\"Gradient\" id=\"g\"]\n\
             offsets = PackedFloat32Array(0, 1)\n\
             colors = PackedColorArray(1, 0, 0, 1, 0, 0, 1, 1)\n\
             [sub_resource type=\"Curve\" id=\"c\"]\n\
             _data = [Vector2(0, 1), 0.0, 0.0, 0, 0, Vector2(1, 0), -1.0, 0.0, 0, 0]\n\
             point_count = 2\n\
             [node name=\"Root\" type=\"Node\"]\n\
             [node name=\"Trail\" type=\"Line2D\" parent=\".\"]\n\
             default_color = Color(0, 1, 0, 1)\n\
             gradient = SubResource(\"g\")\n\
             width_curve = SubResource(\"c\")\n\
             [node name=\"Round\" type=\"Line2D\" parent=\".\"]\n\
             joint_mode = 2\n\
             [node name=\"Words\" type=\"Label3D\" parent=\".\"]\n\
             font_size = 64\n",
        )
        .unwrap();
        resources_to_properties(&mut s.tree, &s.sub_resources);
        let t = &s.tree;
        let trail = t.find(t.root(), "Trail").unwrap();
        let ramp = orbe_core::Ramp::read(t.property(trail, "gradient"));
        let ends: Vec<f32> = ramp.stops().iter().map(|(at, c)| at + c.r).collect();
        assert_eq!(ends, [1.0, 1.0]);
        let curve = Curve::read(t.property(trail, "width_curve"));
        assert_eq!((curve.at(0.0), curve.at(1.0)), (1.0, 0.0));
        assert_eq!(t.property(trail, "joint_mode"), Some(&Variant::Int(0)));
        assert!(t.property(trail, "default_color").is_none());
        assert!(matches!(t.property(trail, "color"), Some(Variant::Color(c)) if c.g > 0.99));
        let round = t.find(t.root(), "Round").unwrap();
        assert_eq!(t.property(round, "joint_mode"), Some(&Variant::Int(2)));
        let words = t.find(t.root(), "Words").unwrap();
        assert_eq!(t.property(words, "font_size"), Some(&Variant::Int(64)));
        assert_eq!(t.property(words, "outline_size"), Some(&Variant::Int(12)));
    }
}
