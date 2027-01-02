// SPDX-License-Identifier: MIT
//! What the inspector shows of the nodes the 2D physics reads: the shapes, the bodies, the joints
//! and the rays. Those of the 3D physics are in [`crate::solid`].

use crate::inspector::{between, spec, Field, Section, Spec};
use crate::solid;
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};

const SHAPES: &[(&str, &str)] = &[
    ("box", "Box"),
    ("circle", "Circle"),
    ("capsule", "Capsule"),
    ("segment", "Segment"),
    ("polygon", "Polygon"),
    ("lines", "Edges"),
    ("boundary", "Boundless ground"),
];

/// The keys that say what a shape is like.
const SHAPE_KEYS: [&str; 8] = [
    "shape", "size", "radius", "height", "a", "b", "normal", "distance",
];

fn length(key: &'static str, label: &'static str, default: f64) -> Spec {
    spec(
        key,
        label,
        between(0.0, 1.0e6, 0.5),
        Variant::Float(default),
    )
}

pub(crate) fn number(
    key: &'static str,
    label: &'static str,
    most: f64,
    speed: f64,
    default: f64,
) -> Spec {
    spec(
        key,
        label,
        between(0.0, most, speed),
        Variant::Float(default),
    )
}

pub(crate) fn signed(key: &'static str, label: &'static str, speed: f64, default: f64) -> Spec {
    let field = between(-1.0e6, 1.0e6, speed);
    spec(key, label, field, Variant::Float(default))
}

fn place(key: &'static str, label: &'static str, x: f32, y: f32) -> Spec {
    spec(key, label, Field::Vec2, Variant::Vec2(Vec2::new(x, y)))
}

pub(crate) fn switch(key: &'static str, label: &'static str, on: bool) -> Spec {
    spec(key, label, Field::Bool, Variant::Bool(on))
}

pub(crate) fn angle(key: &'static str, label: &'static str, default: f64) -> Spec {
    spec(key, label, Field::Angle, Variant::Float(default))
}

pub(crate) fn layers(key: &'static str, label: &'static str) -> Spec {
    spec(key, label, Field::Layers, Variant::Int(1))
}

pub(crate) fn body(key: &'static str, label: &'static str) -> Spec {
    spec(key, label, Field::Body, Variant::Str(String::new()))
}

fn shape() -> Vec<Spec> {
    vec![
        spec(
            "shape",
            "Kind",
            Field::Pick(SHAPES),
            Variant::Str("box".into()),
        ),
        place("size", "Size", 32.0, 32.0),
        length("radius", "Radius", 16.0),
        length("height", "Height", 64.0),
        place("a", "Start", 0.0, 0.0),
        place("b", "End", 0.0, 32.0),
        place("normal", "Way out", 0.0, -1.0),
        signed("distance", "Distance", 0.5, 0.0),
    ]
}

fn one_way() -> Vec<Spec> {
    vec![
        switch("disabled", "Disabled", false),
        switch("one_way_collision", "One way", false),
        number("one_way_collision_margin", "Margin", 128.0, 0.1, 1.0),
    ]
}

pub(crate) fn reach() -> Section {
    Section {
        title: "Collision",
        specs: vec![
            layers("collision_layer", "Is on"),
            layers("collision_mask", "Looks at"),
        ],
    }
}

/// How a body or an area takes the pointer; none for any other kind.
pub(crate) fn pointing(kind: &str) -> Option<Section> {
    let flat = orbe_classes::is_a(kind, "CollisionObject2D");
    let specs = if flat {
        vec![switch("input_pickable", "Is pointed at", false)]
    } else {
        vec![switch("input_ray_pickable", "Is pointed at", true)]
    };
    let feels = flat || orbe_classes::is_a(kind, "CollisionObject3D");
    let held = switch("input_capture_on_drag", "Keeps the drag", false);
    feels.then(|| titled("Mouse", specs.into_iter().chain([held]).collect()))
}

pub(crate) fn surface() -> [Spec; 2] {
    [
        number("friction", "Friction", 10.0, 0.01, 0.4),
        number("restitution", "Bounce", 1.0, 0.01, 0.0),
    ]
}

pub(crate) fn titled(title: &'static str, specs: Vec<Spec>) -> Section {
    Section { title, specs }
}

fn ends(mut rest: Vec<Spec>) -> Section {
    let mut specs = vec![body("node_a", "Body A"), body("node_b", "Body B")];
    specs.append(&mut rest);
    specs.push(switch("disable_collision", "Pass through", true));
    titled("Joint", specs)
}

/// The sections of a node the physics reads; none for any other kind.
pub fn sections(kind: &str) -> Vec<Section> {
    match kind {
        "CollisionShape2D" => {
            let mut specs = shape();
            specs.extend(one_way());
            vec![titled("Shape", specs)]
        }
        "CollisionPolygon2D" => {
            let made = Field::IntChoice(&[("0", "Solid"), ("1", "Edges")]);
            let mut specs = vec![spec("build_mode", "Made of", made, Variant::Int(0))];
            specs.extend(one_way());
            vec![titled("Polygon", specs)]
        }
        "Area2D" => {
            let watch = vec![
                switch("monitoring", "Active", true),
                switch("monitorable", "Can be seen", true),
            ];
            vec![titled("Shape", shape()), titled("Area", watch), reach()]
        }
        "RigidBody2D" => {
            let mut specs = vec![
                number("mass", "Mass", 1.0e6, 0.05, 1.0),
                signed("gravity_scale", "Gravity", 0.01, 1.0),
            ];
            specs.extend(surface());
            specs.extend([
                weight(),
                place("center_of_mass", "Placed at", 0.0, 0.0),
                place("velocity", "Velocity", 0.0, 0.0),
                angle("angular_velocity", "Spin", 0.0),
                switch("lock_rotation", "Upright", false),
                switch("freeze", "Frozen", false),
            ]);
            vec![titled("Shape", shape()), titled("Physics", specs), reach()]
        }
        "StaticBody2D" | "AnimatableBody2D" => {
            let mut specs = Vec::from(surface());
            specs.push(place("constant_linear_velocity", "Conveyor", 0.0, 0.0));
            vec![titled("Shape", shape()), titled("Physics", specs), reach()]
        }
        "CharacterBody2D" => {
            let modes = Field::IntChoice(&[("0", "Walks"), ("1", "Floats")]);
            let quarter = std::f64::consts::FRAC_PI_4;
            let specs = vec![
                spec("motion_mode", "Moves", modes, Variant::Int(0)),
                angle("floor_max_angle", "Steepest", quarter),
                length("floor_snap_length", "Floor hold", 1.0),
                place("velocity", "Velocity", 0.0, 0.0),
            ];
            vec![
                titled("Shape", shape()),
                titled("Character", specs),
                reach(),
            ]
        }
        "RayCast2D" | "ShapeCast2D" => {
            let ray = titled(
                "Ray",
                vec![
                    switch("enabled", "Active", true),
                    place("target_position", "Reaches", 0.0, 50.0),
                    switch("exclude_parent", "Skip parent", true),
                    layers("collision_mask", "Looks at"),
                    switch("collide_with_bodies", "Meets bodies", true),
                    switch("collide_with_areas", "Meets areas", false),
                    switch("hit_from_inside", "From inside", false),
                ],
            );
            if kind == "ShapeCast2D" {
                vec![titled("Shape", shape()), ray]
            } else {
                vec![ray]
            }
        }
        "PinJoint2D" => vec![ends(vec![
            number("softness", "Softness", 100.0, 0.01, 0.0),
            switch("angular_limit_enabled", "Limited", false),
            angle("angular_limit_lower", "From", 0.0),
            angle("angular_limit_upper", "To", 0.0),
            switch("motor_enabled", "Motor", false),
            angle("motor_target_velocity", "Spin", 0.0),
        ])],
        "DampedSpringJoint2D" => vec![ends(vec![
            length("length", "Length", 50.0),
            length("rest_length", "At rest", 0.0),
            number("stiffness", "Stiffness", 1.0e5, 0.1, 20.0),
            number("damping", "Damping", 1.0e4, 0.01, 1.0),
        ])],
        "GrooveJoint2D" => vec![ends(vec![
            length("length", "Length", 50.0),
            length("initial_offset", "Starts at", 25.0),
        ])],
        _ => solid::sections(kind),
    }
}

/// Whether the weight of a body is in the middle of its shapes or where a person says.
pub fn weight() -> Spec {
    let how = Field::IntChoice(&[("0", "Its shapes"), ("1", "By hand")]);
    spec("center_of_mass_mode", "Weight centre", how, Variant::Int(0))
}

/// Whether `key` matters for the node as it is now: a circle has a radius and no size, and a body
/// whose shapes are nodes of their own has none itself.
pub fn relevant(key: &str, tree: &SceneTree, h: Handle<Node>) -> bool {
    if tree.node(h).is_some_and(|n| n.kind().ends_with("3D")) {
        return solid::relevant(key, tree, h);
    }
    let on = |k: &str| orbe_collision::flag(tree, h, k, false);
    match key {
        "one_way_collision_margin" => return on("one_way_collision"),
        "angular_limit_lower" | "angular_limit_upper" => return on("angular_limit_enabled"),
        "motor_target_velocity" => return on("motor_enabled"),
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
    let body = orbe_collision::has_shapes(kind);
    if !(body || matches!(kind, "CollisionShape2D" | "ShapeCast2D")) || !SHAPE_KEYS.contains(&key) {
        return true;
    }
    if body && orbe_collision::sources(tree, h).first() != Some(&h) {
        return false;
    }
    let shape = match tree.property(h, "shape") {
        Some(Variant::Str(s)) => s.as_str(),
        _ => "box",
    };
    match key {
        "radius" => matches!(shape, "circle" | "capsule"),
        "height" => shape == "capsule",
        "a" | "b" => shape == "segment",
        "normal" | "distance" => shape == "boundary",
        "size" => !SHAPES.iter().any(|(s, _)| *s == shape && *s != "box"),
        _ => true,
    }
}

/// The bodies a joint `from` can name and the path to each.
pub fn bodies(tree: &SceneTree, from: Handle<Node>) -> Vec<(String, String)> {
    let solid = tree.node(from).is_some_and(|n| n.kind().ends_with("3D"));
    let is_body = if solid {
        orbe_collision::space::is_body
    } else {
        orbe_collision::is_body
    };
    tree.subtree(tree.root())
        .into_iter()
        .filter_map(|h| {
            let node = tree.node(h)?;
            let path = is_body(node.kind()).then(|| path(tree, from, h))??;
            Some((path, node.name().to_string()))
        })
        .collect()
}

/// The nodes with a shape the emitter `from` can cover, as it names them, and their names.
pub fn shaped(tree: &SceneTree, from: Handle<Node>) -> Vec<(String, String)> {
    let flat = tree
        .node(from)
        .is_some_and(|n| orbe_particles::is_2d(n.kind()));
    let has_shape = |h: Handle<Node>, kind: &str| {
        if flat {
            matches!(kind, "Sprite2D" | "AnimatedSprite2D" | "Polygon2D")
                || orbe_collision::has_shapes(kind)
                || orbe_collision::is_shape(kind)
        } else {
            let mesh = matches!(tree.property(h, "mesh"), Some(Variant::Str(s)) if !s.is_empty());
            !orbe_particles::is_3d(kind)
                && (mesh
                    || matches!(kind, "MeshInstance3D" | "SoftBody3D")
                    || kind.starts_with("CSG"))
        }
    };
    let all = tree.subtree(tree.root()).into_iter();
    all.filter_map(|h| {
        let node = tree.node(h)?;
        let path = has_shape(h, node.kind()).then(|| path(tree, from, h))??;
        Some((path, node.name().to_string()))
    })
    .collect()
}

/// The other 3D nodes of the scene, as `from` names them, and their names.
pub fn placed(tree: &SceneTree, from: Handle<Node>) -> Vec<(String, String)> {
    let up = tree.node(from).and_then(Node::parent);
    let all = tree.subtree(tree.root()).into_iter();
    // Neither itself nor the model it belongs to, which it would follow round and round.
    all.filter(|h| *h != from && Some(*h) != up)
        .filter_map(|h| {
            let node = tree.node(h)?;
            let solid = orbe_classes::family(node.kind()) == orbe_classes::Family::Space;
            let path = solid.then(|| path(tree, from, h))??;
            Some((path, node.name().to_string()))
        })
        .collect()
}

/// The other emitters of the scene, as `from` names them, and their names.
pub fn emitters(tree: &SceneTree, from: Handle<Node>) -> Vec<(String, String)> {
    let others = tree.subtree(tree.root()).into_iter().filter(|h| *h != from);
    let named = others.filter_map(|h| {
        let node = tree.node(h)?;
        let kind = node.kind();
        let emits = orbe_particles::is_2d(kind) || orbe_particles::is_3d(kind);
        let path = emits.then(|| path(tree, from, h))??;
        Some((path, node.name().to_string()))
    });
    named.collect()
}

/// The way from `from` to `to`, as a path that still holds when what is above both moves.
fn path(tree: &SceneTree, from: Handle<Node>, to: Handle<Node>) -> Option<String> {
    let line = |mut h: Handle<Node>| {
        let mut up = vec![h];
        while let Some(parent) = tree.node(h).and_then(Node::parent) {
            up.push(parent);
            h = parent;
        }
        up.reverse();
        up
    };
    let (a, b) = (line(from), line(to));
    let shared = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut steps = vec!["..".to_string(); a.len() - shared];
    for h in b.iter().skip(shared) {
        steps.push(tree.node(*h)?.name().to_string());
    }
    Some(steps.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_shows_the_measures_its_shape_has_and_none_when_its_shapes_are_nodes() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let b = t.add_child(root, "Ball", "RigidBody2D").unwrap();
        let seen = |t: &SceneTree| -> Vec<&str> {
            let all = SHAPE_KEYS.into_iter();
            all.filter(|k| relevant(k, t, b)).collect()
        };
        assert_eq!(seen(&t), ["shape", "size"]);
        t.set_property(b, "shape", Variant::Str("capsule".into()))
            .unwrap();
        assert_eq!(seen(&t), ["shape", "radius", "height"]);
        t.add_child(b, "Shape", "CollisionShape2D").unwrap();
        assert!(seen(&t).is_empty());
        assert!(relevant("mass", &t, b));
    }

    #[test]
    fn the_path_to_a_body_leads_to_it() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let car = t.add_child(root, "Car", "Node2D").unwrap();
        let joint = t.add_child(car, "Axle", "PinJoint2D").unwrap();
        let wheel = t.add_child(car, "Wheel", "RigidBody2D").unwrap();
        let ground = t.add_child(root, "Ground", "StaticBody2D").unwrap();
        let found = bodies(&t, joint);
        assert_eq!(
            found,
            [
                ("../Wheel".to_string(), "Wheel".to_string()),
                ("../../Ground".to_string(), "Ground".to_string())
            ]
        );
        assert_eq!(t.find(joint, &found[0].0), Some(wheel));
        assert_eq!(t.find(joint, &found[1].0), Some(ground));
        // A joint in space names bodies in space only.
        let hinge = t.add_child(root, "Hinge", "HingeJoint3D").unwrap();
        t.add_child(root, "Door", "RigidBody3D").unwrap();
        assert_eq!(
            bodies(&t, hinge),
            [("../Door".to_string(), "Door".to_string())]
        );
        assert_eq!(bodies(&t, joint).len(), 2);
    }
}
