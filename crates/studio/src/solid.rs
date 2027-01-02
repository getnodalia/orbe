// SPDX-License-Identifier: MIT
//! What the inspector shows of the nodes the 3D physics reads: the shapes, the bodies, the joints
//! and the rays.

use crate::inspector::{spec, Field, Section, Spec};
use crate::physical::{angle, body, layers, number, reach, signed, surface, switch, titled};
use crate::vehicle;
use orbe_collision::{flag, space};
use orbe_core::{Handle, Variant};
use orbe_math::Vec3;
use orbe_scene::{Node, SceneTree};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

const SHAPES: &[(&str, &str)] = &[
    ("box", "Box"),
    ("sphere", "Sphere"),
    ("capsule", "Capsule"),
    ("cylinder", "Cylinder"),
    ("convex", "Convex solid"),
    ("concave", "Surface"),
    ("heightmap", "Landscape"),
    ("boundary", "Boundless ground"),
];

/// The keys that say what a shape is like.
const SHAPE_KEYS: [&str; 7] = [
    "shape",
    "size",
    "radius",
    "height",
    "backface_collision",
    "normal",
    "distance",
];

fn place(key: &'static str, label: &'static str, at: Vec3) -> Spec {
    spec(key, label, Field::Vec3, Variant::Vec3(at))
}

fn length(key: &'static str, label: &'static str, default: f64) -> Spec {
    number(key, label, 1.0e6, 0.01, default)
}

fn shape() -> Section {
    titled(
        "Shape",
        vec![
            spec(
                "shape",
                "Kind",
                Field::Pick(SHAPES),
                Variant::Str("box".into()),
            ),
            place("size", "Size", Vec3::ONE),
            length("radius", "Radius", 0.5),
            length("height", "Height", 2.0),
            switch("backface_collision", "Both sides", false),
            place("normal", "Way out", Vec3::Y),
            signed("distance", "Distance", 0.01, 0.0),
        ],
    )
}

fn joint(mut rest: Vec<Spec>) -> Vec<Section> {
    let mut specs = vec![body("node_a", "Body A"), body("node_b", "Body B")];
    specs.append(&mut rest);
    specs.push(switch("exclude_nodes_from_collision", "Pass through", true));
    vec![titled("Joint", specs)]
}

/// Whether one of the node's children already gives it a still body.
pub fn has_body(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h).is_some_and(|node| {
        node.children()
            .iter()
            .any(|c| tree.node(*c).map(Node::kind) == Some("StaticBody3D"))
    })
}

/// What a cloth or a jelly is like.
pub fn soft() -> Vec<Section> {
    const HELD: &[(&str, &str)] = &[
        ("none", "Nothing"),
        ("top", "Top edge"),
        ("left", "Left edge"),
        ("right", "Right edge"),
        ("top_corners", "Top corners"),
        ("corners", "Corners"),
        ("border", "Border"),
    ];
    let share = |key, label, value| number(key, label, 1.0, 0.005, value);
    let fine = Field::Enum("Automatic,As it comes,Fine,Finer,Very fine,Finest");
    vec![
        titled(
            "Soft body",
            vec![
                spec(
                    "pins",
                    "Held by",
                    Field::Pick(HELD),
                    Variant::Str("none".into()),
                ),
                spec("detail", "Detail", fine, Variant::Int(0)),
                number("total_mass", "Mass", 1.0e6, 0.05, 1.0),
                signed("gravity_scale", "Gravity", 0.01, 1.0),
                share("linear_stiffness", "Firmness", 0.5),
                share("bending_stiffness", "Unfolds", 0.1),
                share("shape_stiffness", "Keeps shape", 0.3),
                number("pressure_coefficient", "Pressure", 100.0, 0.01, 1.0),
                number("shrinking_factor", "Shrinks", 0.95, 0.005, 0.0),
                share("damping_coefficient", "Damping", 0.01),
                spec(
                    "simulation_precision",
                    "Precision",
                    Field::Int,
                    Variant::Int(5),
                ),
            ],
        ),
        titled(
            "Air",
            vec![
                place("wind", "Wind", Vec3::ZERO),
                number("drag_coefficient", "Air drag", 1.0e3, 0.01, 0.0),
            ],
        ),
        titled(
            "Collision",
            vec![
                layers("collision_layer", "Is on"),
                layers("collision_mask", "Looks at"),
                body("parent_collision_ignore", "Passes by"),
                number("friction", "Friction", 10.0, 0.01, 0.5),
                number("thickness", "Thickness", 1.0e3, 0.001, 0.0),
            ],
        ),
    ]
}

/// The sections of a node the 3D physics reads; none for any other kind.
pub fn sections(kind: &str) -> Vec<Section> {
    match kind {
        "CollisionShape3D" => {
            let mut all = shape();
            all.specs.push(switch("disabled", "Disabled", false));
            vec![all]
        }
        "CollisionPolygon3D" => vec![titled(
            "Polygon",
            vec![
                length("depth", "Depth", 1.0),
                switch("disabled", "Disabled", false),
            ],
        )],
        "Area3D" => {
            let watch = vec![
                switch("monitoring", "Active", true),
                switch("monitorable", "Can be seen", true),
            ];
            vec![shape(), titled("Area", watch), reach()]
        }
        "RigidBody3D" | "VehicleBody3D" => {
            let mut specs = vec![
                number("mass", "Mass", 1.0e6, 0.05, 1.0),
                signed("gravity_scale", "Gravity", 0.01, 1.0),
                number("buoyancy", "Floats", 100.0, 0.01, 1.0),
            ];
            specs.extend(surface());
            specs.extend([
                crate::physical::weight(),
                place("center_of_mass", "Placed at", Vec3::ZERO),
                place("velocity", "Velocity", Vec3::ZERO),
                spec(
                    "angular_velocity",
                    "Spin",
                    Field::Euler,
                    Variant::Vec3(Vec3::ZERO),
                ),
                switch("lock_rotation", "Upright", false),
                switch("freeze", "Frozen", false),
            ]);
            let driven = (kind == vehicle::BODY).then(vehicle::driving);
            let mut all = vec![shape()];
            all.extend(driven.into_iter().flatten());
            all.extend([titled("Physics", specs), reach()]);
            all
        }
        vehicle::WHEEL => vehicle::wheel(),
        "StaticBody3D" | "AnimatableBody3D" => {
            let mut specs = Vec::from(surface());
            specs.push(place("constant_linear_velocity", "Conveyor", Vec3::ZERO));
            vec![shape(), titled("Physics", specs), reach()]
        }
        "CharacterBody3D" => {
            let modes = Field::IntChoice(&[("0", "Walks"), ("1", "Floats")]);
            let specs = vec![
                spec("motion_mode", "Moves", modes, Variant::Int(0)),
                angle("floor_max_angle", "Steepest", FRAC_PI_4),
                length("floor_snap_length", "Floor hold", 0.1),
                place("velocity", "Velocity", Vec3::ZERO),
            ];
            vec![shape(), titled("Character", specs), reach()]
        }
        "RayCast3D" | "ShapeCast3D" => {
            let ray = titled(
                "Ray",
                vec![
                    switch("enabled", "Active", true),
                    place("target_position", "Reaches", -Vec3::Y),
                    switch("exclude_parent", "Skip parent", true),
                    layers("collision_mask", "Looks at"),
                    switch("collide_with_bodies", "Meets bodies", true),
                    switch("collide_with_areas", "Meets areas", false),
                    switch("hit_from_inside", "From inside", false),
                ],
            );
            let shaped = (kind == "ShapeCast3D").then(shape);
            shaped.into_iter().chain([ray]).collect()
        }
        "HingeJoint3D" => joint(vec![
            switch("angular_limit/enable", "Limited", false),
            angle("angular_limit/lower", "From", -FRAC_PI_2),
            angle("angular_limit/upper", "To", FRAC_PI_2),
            switch("motor/enable", "Motor", false),
            angle("motor/target_velocity", "Spin", 1.0),
            number("motor/max_impulse", "Strength", 1.0e6, 0.01, 1.0),
        ]),
        "SliderJoint3D" => joint(vec![
            signed("linear_limit/lower_distance", "From", 0.01, -1.0),
            signed("linear_limit/upper_distance", "To", 0.01, 1.0),
            angle("angular_limit/lower_angle", "Turns from", 0.0),
            angle("angular_limit/upper_angle", "Turns to", 0.0),
        ]),
        "ConeTwistJoint3D" => joint(vec![
            angle("swing_span", "Swing", FRAC_PI_4),
            angle("twist_span", "Twist", PI),
        ]),
        "PinJoint3D" | "Generic6DOFJoint3D" => joint(Vec::new()),
        _ => Vec::new(),
    }
}

/// Whether `key` matters for the 3D node as it is now.
pub fn relevant(key: &str, tree: &SceneTree, h: Handle<Node>) -> bool {
    match key {
        "angular_limit/lower" | "angular_limit/upper" => {
            return flag(tree, h, "angular_limit/enable", false)
        }
        "motor/target_velocity" | "motor/max_impulse" => {
            return flag(tree, h, "motor/enable", false)
        }
        "center_of_mass" => {
            return orbe_collision::number(tree, h, "center_of_mass_mode") == Some(1.0)
        }
        "floor_max_angle" | "floor_snap_length" => {
            return orbe_collision::number(tree, h, "motion_mode") != Some(1.0)
        }
        _ => {}
    }
    let Some(kind) = tree.node(h).map(Node::kind) else {
        return true;
    };
    let whole = space::has_shapes(kind);
    let shaped = whole || matches!(kind, "CollisionShape3D" | "ShapeCast3D");
    if !shaped || !SHAPE_KEYS.contains(&key) {
        return true;
    }
    if whole && space::sources(tree, h).first() != Some(&h) {
        return false;
    }
    let shape = match tree.property(h, "shape") {
        Some(Variant::Str(s)) => s.as_str(),
        _ => "box",
    };
    match key {
        "radius" => matches!(shape, "sphere" | "capsule" | "cylinder"),
        "height" => matches!(shape, "capsule" | "cylinder"),
        "backface_collision" => shape == "concave",
        "normal" | "distance" => shape == "boundary",
        "size" => !SHAPES.iter().any(|(s, _)| *s == shape && *s != "box"),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_solid_shows_the_measures_its_shape_has() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let root = t.root();
        let b = t.add_child(root, "Can", "RigidBody3D").unwrap();
        let seen = |t: &SceneTree| -> Vec<&str> {
            let all = SHAPE_KEYS.into_iter();
            all.filter(|k| relevant(k, t, b)).collect()
        };
        assert_eq!(seen(&t), ["shape", "size"]);
        let named = |t: &mut SceneTree, name: &str| {
            t.set_property(b, "shape", Variant::Str(name.into()))
                .unwrap();
        };
        named(&mut t, "cylinder");
        assert_eq!(seen(&t), ["shape", "radius", "height"]);
        named(&mut t, "boundary");
        assert_eq!(seen(&t), ["shape", "normal", "distance"]);
        named(&mut t, "heightmap");
        assert_eq!(seen(&t), ["shape"]);
        t.add_child(b, "Shape", "CollisionShape3D").unwrap();
        assert!(seen(&t).is_empty());
        let hinge = t.add_child(root, "Hinge", "HingeJoint3D").unwrap();
        assert!(!relevant("angular_limit/lower", &t, hinge));
        t.set_property(hinge, "angular_limit/enable", Variant::Bool(true))
            .unwrap();
        assert!(relevant("angular_limit/lower", &t, hinge));
    }

    #[test]
    fn every_3d_physics_node_that_can_be_added_has_its_sections() {
        for kind in orbe_editor::NODE_KINDS {
            let physical = space::has_shapes(kind)
                || space::is_shape(kind)
                || *kind == vehicle::WHEEL
                || kind.ends_with("Cast3D")
                || kind.ends_with("Joint3D");
            assert_eq!(!sections(kind).is_empty(), physical, "{kind}");
        }
    }
}
