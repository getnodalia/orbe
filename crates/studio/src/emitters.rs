// SPDX-License-Identifier: MIT
//! What the inspector shows for particle emitters and for what stands around them.

use orbe_core::{Handle, Variant};
use orbe_math::{Color, Vec2, Vec3};
use orbe_scene::{Node, SceneTree};

use crate::inspector::{
    alpha_cutoff, alpha_mode, between, soft_distance, spec, Field, Section, Spec,
};
use crate::pickers::Sort;

const WHITE: Color = Color {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};

/// A number picked between `key` and `high` for each particle.
fn span(
    key: &'static str,
    high: &'static str,
    label: &'static str,
    (min, max, speed): (f64, f64, f64),
    default: f64,
) -> Spec {
    let field = Field::Span {
        high,
        min,
        max,
        speed,
    };
    spec(key, label, field, Variant::Float(default))
}

fn number(key: &'static str, label: &'static str, field: Field, default: f64) -> Spec {
    spec(key, label, field, Variant::Float(default))
}

fn yes_or_no(key: &'static str, label: &'static str, default: bool) -> Spec {
    spec(key, label, Field::Bool, Variant::Bool(default))
}

fn over_life(key: &'static str, label: &'static str, field: Field) -> Spec {
    spec(key, label, field, Variant::Array(Vec::new()))
}

/// When and where particles are born.
fn birth(flat: bool) -> Section {
    let radii = if flat { 1.0 } else { 0.05 };
    let (extents, shapes) = if flat {
        (
            spec(
                "emission_rect_extents",
                "Half size",
                Field::Vec2,
                Variant::Vec2(Vec2::ONE),
            ),
            "Point:0,Sphere:1,Sphere Surface:2,Rectangle:3,Ring:6,A node's shape:7",
        )
    } else {
        (
            spec(
                "emission_box_extents",
                "Half size",
                Field::Vec3,
                Variant::Vec3(Vec3::ONE),
            ),
            "Point:0,Sphere:1,Sphere Surface:2,Box:3,Ring:6,A node's shape:7",
        )
    };
    let radius = |key, label, default| number(key, label, between(0.0, 1.0e5, radii), default);
    Section {
        title: "Particles",
        specs: vec![
            spec(
                "born_from",
                "Born from",
                Field::Emitter,
                Variant::Str(String::new()),
            ),
            spec(
                "born_when",
                "Born when",
                Field::Enum("It ends:0,It flies:1"),
                Variant::Int(0),
            ),
            number(
                "born_speed_kept",
                "Speed it keeps",
                between(-10.0, 10.0, 0.01),
                0.0,
            ),
            yes_or_no("born_tinted", "Takes its colour", false),
            yes_or_no("emitting", "Emitting", true),
            spec("amount", "Amount", Field::Int, Variant::Int(8)),
            number("lifetime", "Lifetime", between(0.01, 600.0, 0.05), 1.0),
            yes_or_no("one_shot", "Once", false),
            number("explosiveness", "All at once", between(0.0, 1.0, 0.01), 0.0),
            number(
                "preprocess",
                "Already running (s)",
                between(0.0, 600.0, 0.05),
                0.0,
            ),
            yes_or_no("local_coords", "Moves with the emitter", false),
            spec(
                "emission_shape",
                "Born in",
                Field::Enum(shapes),
                Variant::Int(0),
            ),
            radius("emission_sphere_radius", "Radius", 1.0),
            extents,
            radius("emission_ring_radius", "Outer radius", 1.0),
            radius("emission_ring_inner_radius", "Inner radius", 0.8),
            spec(
                "emission_from",
                "Which node",
                Field::Shape,
                Variant::Str(String::new()),
            ),
            yes_or_no("emission_outwards", "Flies outwards", false),
            yes_or_no("emission_tinted", "Takes its colour", true),
        ],
    }
}

/// Where they go.
fn movement(flat: bool) -> Section {
    let fine = if flat { 1.0 } else { 0.05 };
    let any = (-1.0e5, 1.0e5, fine);
    let some = (0.0, 1.0e5, fine);
    let mut specs = if flat {
        vec![
            spec(
                "direction",
                "Direction",
                Field::Vec2,
                Variant::Vec2(Vec2::new(1.0, 0.0)),
            ),
            number("spread", "Spread", between(0.0, 180.0, 1.0), 45.0),
            spec(
                "gravity",
                "Gravity",
                Field::Vec2,
                Variant::Vec2(Vec2::new(0.0, 980.0)),
            ),
        ]
    } else {
        vec![
            spec(
                "direction",
                "Direction",
                Field::Vec3,
                Variant::Vec3(Vec3::Y),
            ),
            number("spread", "Spread", between(0.0, 180.0, 1.0), 45.0),
            spec(
                "gravity",
                "Gravity",
                Field::Vec3,
                Variant::Vec3(Vec3::new(0.0, -9.8, 0.0)),
            ),
        ]
    };
    specs.extend([
        span(
            "initial_velocity_min",
            "initial_velocity_max",
            "Speed",
            any,
            0.0,
        ),
        span("damping_min", "damping_max", "Braking", some, 0.0),
        over_life("damping_curve", "Braking over life", Field::Curve),
        span(
            "linear_accel_min",
            "linear_accel_max",
            "Push ahead",
            any,
            0.0,
        ),
        span(
            "radial_accel_min",
            "radial_accel_max",
            "Push outwards",
            any,
            0.0,
        ),
        span(
            "tangential_accel_min",
            "tangential_accel_max",
            "Push sideways",
            any,
            0.0,
        ),
    ]);
    if flat {
        let turns = (-100.0, 100.0, 0.01);
        specs.push(span(
            "orbit_velocity_min",
            "orbit_velocity_max",
            "Orbit (turns/s)",
            turns,
            0.0,
        ));
    }
    let degrees = (-1.0e5, 1.0e5, 1.0);
    specs.extend([
        span("angle_min", "angle_max", "Turned (°)", degrees, 0.0),
        span(
            "angular_velocity_min",
            "angular_velocity_max",
            "Spin (°/s)",
            degrees,
            0.0,
        ),
        over_life("angular_velocity_curve", "Spin over life", Field::Curve),
        yes_or_no("particle_flag_align_y", "Points where it goes", false),
    ]);
    Section {
        title: "Movement",
        specs,
    }
}

/// What they look like.
fn looks(flat: bool) -> Section {
    let sizes = (0.0, 1000.0, 0.05);
    let mut specs = vec![
        spec(
            "texture",
            "Image",
            Field::File(Sort::Image),
            Variant::Str(String::new()),
        ),
        span("scale_amount_min", "scale_amount_max", "Size", sizes, 1.0),
        number(
            "scale_end",
            "Size at the end",
            between(0.0, 1000.0, 0.05),
            1.0,
        ),
        over_life("scale_amount_curve", "Size over life", Field::Curve),
        spec("color", "Colour", Field::Color, Variant::Color(WHITE)),
        spec(
            "color_end",
            "Colour at the end",
            Field::Color,
            Variant::Color(WHITE),
        ),
        over_life("color_ramp", "Colours over life", Field::Ramp),
        over_life("color_initial_ramp", "Colours at birth", Field::Ramp),
        span(
            "hue_variation_min",
            "hue_variation_max",
            "Hue turn",
            (-1.0, 1.0, 0.01),
            0.0,
        ),
    ];
    if !flat {
        specs.extend([
            spec("hframes", "Columns", Field::Int, Variant::Int(1)),
            spec("vframes", "Rows", Field::Int, Variant::Int(1)),
            alpha_mode(),
            alpha_cutoff(),
            soft_distance(),
        ]);
    }
    Section {
        title: "Colour and size",
        specs,
    }
}

/// The air they fly through.
fn turbulence(flat: bool) -> Section {
    let (strength, size, fine) = if flat {
        (200.0, 100.0, 1.0)
    } else {
        (4.0, 1.0, 0.05)
    };
    Section {
        title: "Turbulence",
        specs: vec![
            yes_or_no("turbulence_enabled", "Stirred air", false),
            number(
                "turbulence_strength",
                "Strength",
                between(-1.0e5, 1.0e5, fine),
                strength,
            ),
            number(
                "turbulence_size",
                "Swirl size",
                between(0.01, 1.0e5, fine),
                size,
            ),
            number(
                "turbulence_speed",
                "Changes (1/s)",
                between(0.0, 100.0, 0.01),
                0.5,
            ),
        ],
    }
}

fn trail() -> Section {
    Section {
        title: "Trail",
        specs: vec![
            yes_or_no("trail_enabled", "Leaves a trail", false),
            number(
                "trail_lifetime",
                "Trail time (s)",
                between(0.01, 600.0, 0.01),
                0.3,
            ),
            spec("trail_sections", "Pieces", Field::Int, Variant::Int(8)),
        ],
    }
}

fn collision(flat: bool) -> Section {
    let share = || between(0.0, 1.0, 0.01);
    let (size, fine) = if flat { (1.0, 0.1) } else { (0.01, 0.01) };
    let mut specs = vec![
        spec(
            "collision_mode",
            "On contact",
            Field::Enum("None:0,Bounces:1,Vanishes:2"),
            Variant::Int(0),
        ),
        number("collision_bounce", "Bounce", share(), 0.0),
        number("collision_friction", "Friction", share(), 0.0),
        number(
            "collision_base_size",
            "Contact size",
            between(0.0, 1000.0, fine),
            size,
        ),
    ];
    if !flat {
        specs.push(yes_or_no(
            "attractor_interaction_enabled",
            "Pulled by attractors",
            true,
        ));
    }
    Section {
        title: "Collision",
        specs,
    }
}

/// What stands around emitters: a solid or an attractor.
fn around(kind: &str) -> Option<Section> {
    let solid = kind.starts_with("GPUParticlesCollision");
    let mut specs = if kind.ends_with("Sphere3D") {
        vec![number("radius", "Radius", between(0.0, 1.0e5, 0.05), 1.0)]
    } else if kind.ends_with("Box3D") {
        let size = Variant::Vec3(Vec3::new(2.0, 2.0, 2.0));
        vec![spec("size", "Size", Field::Vec3, size)]
    } else {
        return None;
    };
    if solid {
        return Some(Section {
            title: "Particle obstacle",
            specs,
        });
    }
    if !kind.starts_with("GPUParticlesAttractor") {
        return None;
    }
    specs.extend([
        number("strength", "Strength", between(-1.0e5, 1.0e5, 0.05), 1.0),
        number(
            "attenuation",
            "Fades with distance",
            between(0.0, 100.0, 0.02),
            1.0,
        ),
        number("directionality", "Push ahead", between(0.0, 1.0, 0.01), 0.0),
    ]);
    Some(Section {
        title: "Particle attractor",
        specs,
    })
}

/// The sections of a node of `kind`; none when it has nothing to do with particles.
pub fn sections(kind: &str) -> Vec<Section> {
    let flat = orbe_particles::is_2d(kind);
    if !flat && !orbe_particles::is_3d(kind) {
        return around(kind).into_iter().collect();
    }
    vec![
        birth(flat),
        movement(flat),
        turbulence(flat),
        looks(flat),
        trail(),
        collision(flat),
    ]
}

/// Whether the property `key` matters for the node as it is now.
pub fn relevant(kind: &str, key: &str, tree: &SceneTree, h: Handle<Node>) -> bool {
    if !orbe_particles::is_2d(kind) && !orbe_particles::is_3d(kind) {
        return true;
    }
    let chosen = |key: &str| match tree.property(h, key) {
        Some(Variant::Int(i)) => *i,
        _ => 0,
    };
    let some = |key: &str| match tree.property(h, key) {
        Some(Variant::Float(n)) => *n != 0.0,
        Some(Variant::Int(n)) => *n != 0,
        _ => false,
    };
    let is_on = |key: &str| matches!(tree.property(h, key), Some(Variant::Bool(true)));
    let born_of_another =
        matches!(tree.property(h, "born_from"), Some(Variant::Str(s)) if !s.is_empty());
    match key {
        "born_when" | "born_speed_kept" | "born_tinted" => born_of_another,
        // The emitter it is born from says when.
        "emitting" | "one_shot" | "explosiveness" | "preprocess" | "local_coords" => {
            !born_of_another
        }
        "turbulence_strength" | "turbulence_size" | "turbulence_speed" => {
            is_on("turbulence_enabled")
        }
        "emission_sphere_radius" => matches!(chosen("emission_shape"), 1 | 2),
        "emission_box_extents" | "emission_rect_extents" => chosen("emission_shape") == 3,
        "emission_ring_radius" | "emission_ring_inner_radius" => chosen("emission_shape") == 6,
        "emission_from" | "emission_outwards" | "emission_tinted" => chosen("emission_shape") == 7,
        // Each leaves its own way.
        "direction" => match chosen("emission_shape") {
            5 => false,
            7 => !is_on("emission_outwards"),
            _ => true,
        },
        "trail_lifetime" | "trail_sections" => is_on("trail_enabled"),
        "collision_bounce" | "collision_friction" => chosen("collision_mode") == 1,
        "collision_base_size" => chosen("collision_mode") != 0,
        // A curve of something that is always zero changes nothing.
        "damping_curve" => some("damping_min") || some("damping_max"),
        "angular_velocity_curve" => {
            let turns = some("angular_velocity_min") || some("angular_velocity_max");
            turns && !is_on("trail_enabled") && !is_on("particle_flag_align_y")
        }
        // A ribbon has no turn of its own.
        "angle_min" | "angular_velocity_min" => {
            !is_on("trail_enabled") && !is_on("particle_flag_align_y")
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_emitter_shows_only_what_its_choices_use() {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let p = t.add_child(t.root(), "P", "CPUParticles3D").unwrap();
        let shows = |t: &SceneTree, key: &str| relevant("CPUParticles3D", key, t, p);
        assert!(!shows(&t, "emission_sphere_radius") && !shows(&t, "trail_sections"));
        assert!(!shows(&t, "collision_bounce") && shows(&t, "angle_min"));
        for (key, value) in [
            ("emission_shape", Variant::Int(1)),
            ("trail_enabled", Variant::Bool(true)),
            ("collision_mode", Variant::Int(1)),
        ] {
            t.set_property(p, key, value).unwrap();
        }
        assert!(shows(&t, "emission_sphere_radius") && shows(&t, "trail_sections"));
        assert!(shows(&t, "collision_bounce") && !shows(&t, "angle_min"));
        assert!(!shows(&t, "emission_box_extents"));
        assert!(shows(&t, "one_shot") && !shows(&t, "born_when"));
        assert!(!shows(&t, "emission_from") && shows(&t, "direction"));
        t.set_property(p, "emission_shape", Variant::Int(7))
            .unwrap();
        t.set_property(p, "emission_outwards", Variant::Bool(true))
            .unwrap();
        assert!(shows(&t, "emission_from") && !shows(&t, "direction"));
        assert!(!shows(&t, "turbulence_size"));
        t.set_property(p, "born_from", Variant::Str("../Q".into()))
            .unwrap();
        t.set_property(p, "turbulence_enabled", Variant::Bool(true))
            .unwrap();
        assert!(!shows(&t, "one_shot") && shows(&t, "born_when"));
        assert!(shows(&t, "turbulence_size"));
    }

    #[test]
    fn what_stands_around_emitters_has_its_own_section() {
        let title = |kind: &str| sections(kind).first().map(|s| s.title);
        assert_eq!(
            title("GPUParticlesCollisionBox3D"),
            Some("Particle obstacle")
        );
        assert_eq!(
            title("GPUParticlesAttractorSphere3D"),
            Some("Particle attractor")
        );
        assert_eq!(title("CSGSphere3D"), None);
        assert_eq!(sections("CPUParticles3D").len(), 6);
        assert_eq!(sections("CPUParticles2D").len(), 6);
    }
}
