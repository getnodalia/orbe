// SPDX-License-Identifier: MIT
//! 3D bodies, characters, areas, joints and rays as a scene uses them.

use super::*;
use orbe_math::Vec3;

type Values<'a> = &'a [(&'a str, Variant)];

fn v(x: f32, y: f32, z: f32) -> Variant {
    Variant::Vec3(Vec3::new(x, y, z))
}

fn text(s: &str) -> Variant {
    Variant::Str(s.into())
}

fn num(n: f64) -> Variant {
    Variant::Float(n)
}

fn world() -> SceneTree {
    SceneTree::new("Root", "Node3D").unwrap()
}

fn add(t: &mut SceneTree, name: &str, kind: &str, set: Values) -> Handle<Node> {
    let h = t.add_child(t.root(), name, kind).unwrap();
    for (k, value) in set {
        t.set_property(h, k, value.clone()).unwrap();
    }
    h
}

fn floor(t: &mut SceneTree) -> Handle<Node> {
    let set = [
        ("size", v(40.0, 1.0, 40.0)),
        ("position", v(0.0, -0.5, 0.0)),
    ];
    add(t, "Floor", "StaticBody3D", &set)
}

fn run(t: SceneTree) -> Game {
    Game::new(t, InputMap::new())
}

fn go(g: &mut Game, frames: usize) {
    for _ in 0..frames {
        g.update(1.0 / 60.0);
    }
    assert!(g.failures().is_empty(), "{:?}", g.failures());
    assert!(
        g.physics_problems().is_empty(),
        "{:?}",
        g.physics_problems()
    );
}

fn vec_of(g: &Game, h: Handle<Node>, key: &str) -> Vec3 {
    match g.tree().property(h, key) {
        Some(Variant::Vec3(p)) => *p,
        other => panic!("{key}: {other:?}"),
    }
}

fn flag_of(g: &Game, h: Handle<Node>, key: &str) -> bool {
    g.tree().property(h, key) == Some(&Variant::Bool(true))
}

fn close(a: Vec3, b: Vec3, by: f32) {
    assert!((a - b).length() < by, "{a:?} is not {b:?}");
}

#[test]
fn a_crate_falls_on_the_floor_and_its_node_follows() {
    let mut t = world();
    floor(&mut t);
    let set = [
        ("position", v(1.0, 3.0, -2.0)),
        ("rotation", v(0.0, 0.5, 0.0)),
    ];
    let body = add(&mut t, "Crate", "RigidBody3D", &set);
    let mut g = run(t);
    assert_eq!(g.body_count(), 2);
    go(&mut g, 30);
    assert!(vec_of(&g, body, "velocity").y < -4.0, "it falls at 9.8");
    go(&mut g, 150);
    close(
        vec_of(&g, body, "position"),
        Vec3::new(1.0, 0.5, -2.0),
        0.03,
    );
    close(vec_of(&g, body, "rotation"), Vec3::Y * 0.5, 0.02);
}

#[test]
fn flat_and_deep_bodies_fall_their_own_way() {
    let mut t = world();
    let root = t.root();
    t.set_property(root, "gravity", v(0.0, 0.0, 2.0)).unwrap();
    let deep = add(&mut t, "Deep", "RigidBody3D", &[]);
    let flat = add(&mut t, "Flat", "RigidBody2D", &[]);
    let mut g = run(t);
    go(&mut g, 60);
    close(vec_of(&g, deep, "velocity"), Vec3::Z * 2.0, 0.05);
    let Some(Variant::Vec2(v)) = g.tree().property(flat, "velocity") else {
        panic!("no speed");
    };
    assert!((v.y - 980.0).abs() < 20.0);
}

#[test]
fn a_shape_child_inside_a_turned_parent_is_where_it_looks() {
    let mut t = world();
    // The floor is a child turned a quarter around y and twice as large.
    let place = add(&mut t, "Place", "Node3D", &[]);
    let quarter = std::f32::consts::FRAC_PI_2;
    t.set_property(place, "rotation", v(0.0, quarter, 0.0))
        .unwrap();
    t.set_property(place, "scale", v(2.0, 2.0, 2.0)).unwrap();
    let body = t.add_child(place, "Shelf", "StaticBody3D").unwrap();
    let shape = t.add_child(body, "Shape", "CollisionShape3D").unwrap();
    t.set_property(shape, "position", v(3.0, 0.0, 0.0)).unwrap();
    // It is now at z = -6.
    let set = [("shape", text("sphere")), ("position", v(0.0, 3.0, -6.0))];
    let on = add(&mut t, "On", "RigidBody3D", &set);
    let set = [("shape", text("sphere")), ("position", v(6.0, 3.0, 0.0))];
    let off = add(&mut t, "Off", "RigidBody3D", &set);
    let mut g = run(t);
    go(&mut g, 120);
    close(vec_of(&g, on, "position"), Vec3::new(0.0, 1.5, -6.0), 0.05);
    assert!(vec_of(&g, off, "position").y < -5.0);
}

#[test]
fn locked_axes_and_frozen_bodies_stay() {
    let mut t = world();
    let locked = [
        ("axis_lock_linear_y", Variant::Bool(true)),
        ("velocity", v(1.0, 0.0, 0.0)),
    ];
    let slides = add(&mut t, "Slides", "RigidBody3D", &locked);
    let frozen = [
        ("freeze", Variant::Bool(true)),
        ("position", v(0.0, 9.0, 0.0)),
    ];
    let stays = add(&mut t, "Stays", "RigidBody3D", &frozen);
    let mut g = run(t);
    go(&mut g, 60);
    close(vec_of(&g, slides, "position"), Vec3::X, 0.05);
    close(vec_of(&g, stays, "position"), Vec3::Y * 9.0, 1e-4);
}

#[test]
fn a_moving_body_cannot_be_a_surface_and_the_game_says_so() {
    let mut t = world();
    let set = [("shape", text("boundary"))];
    add(&mut t, "Ground", "StaticBody3D", &set);
    add(&mut t, "Wrong", "RigidBody3D", &set);
    let g = run(t);
    assert_eq!(g.body_count(), 1);
    let said = g.physics_problems();
    assert!(said.len() == 1 && said[0].contains("Wrong"), "{said:?}");
}

const WALKER: &str = "fn _physics_process(delta) {
    let v = get(\".\", \"velocity\")
    let y = v[1] - 9.8 * delta
    if get(\".\", \"jump\") and is_on_floor() { y = 5 }
    set(\".\", \"velocity\", vec3(get(\".\", \"go\"), y, 0))
    move_and_slide()
    set(\".\", \"normal\", floor_normal())
}";

#[test]
fn a_character_walks_stops_at_a_wall_and_jumps() {
    let mut t = world();
    floor(&mut t);
    let wall = [("size", v(1.0, 4.0, 10.0)), ("position", v(4.0, 2.0, 0.0))];
    add(&mut t, "Wall", "StaticBody3D", &wall);
    let hero = add(
        &mut t,
        "Hero",
        "CharacterBody3D",
        &[
            ("shape", text("capsule")),
            ("position", v(0.0, 1.2, 0.0)),
            ("go", num(2.0)),
            ("jump", Variant::Bool(false)),
            ("script", text(WALKER)),
        ],
    );
    let mut g = run(t);
    go(&mut g, 60);
    assert!(flag_of(&g, hero, "on_floor") && !flag_of(&g, hero, "on_wall"));
    close(vec_of(&g, hero, "normal"), Vec3::Y, 1e-3);
    close(vec_of(&g, hero, "position"), Vec3::new(2.0, 1.0, 0.0), 0.06);
    go(&mut g, 60);
    assert!(flag_of(&g, hero, "on_wall"));
    close(vec_of(&g, hero, "position"), Vec3::new(3.0, 1.0, 0.0), 0.06);
    let _ = g.tree_mut().set_property(hero, "jump", Variant::Bool(true));
    go(&mut g, 20);
    assert!(!flag_of(&g, hero, "on_floor"));
    assert!(vec_of(&g, hero, "position").y > 1.8);
}

#[test]
fn a_character_rides_a_platform_an_animation_moves() {
    let mut t = world();
    let mover = "fn _physics_process(delta) {
        set(\".\", \"position\", get(\".\", \"position\") + vec3(0, 0, delta))
    }";
    let set = [
        ("size", v(4.0, 1.0, 4.0)),
        ("position", v(0.0, -0.5, 0.0)),
        ("script", text(mover)),
    ];
    add(&mut t, "Lift", "AnimatableBody3D", &set);
    let set = [
        ("position", v(0.0, 0.55, 0.0)),
        ("go", num(0.0)),
        ("script", text(WALKER)),
    ];
    let hero = add(&mut t, "Hero", "CharacterBody3D", &set);
    let mut g = run(t);
    go(&mut g, 90);
    let at = vec_of(&g, hero, "position");
    assert!(at.z > 1.2 && (at.y - 0.5).abs() < 0.05, "{at:?}");
}

#[test]
fn scripts_push_turn_and_look_in_space() {
    let mut t = world();
    let root = t.root();
    t.set_property(root, "gravity", v(0.0, 0.0, 0.0)).unwrap();
    let ball = [
        ("shape", text("sphere")),
        ("mass", num(2.0)),
        ("position", v(5.0, 0.0, 0.0)),
    ];
    let ball = add(&mut t, "Ball", "RigidBody3D", &ball);
    let script = "fn _ready() {
        apply_impulse(\"../Ball\", vec3(0, 4, 0))
        apply_torque_impulse(\"../Ball\", vec3(0, 0, 0.1))
        let hit = ray(vec3(0, 0, 0), vec3(9, 0, 0))
        set(\".\", \"hit\", hit[\"position\"])
        set(\".\", \"who\", hit[\"node\"])
        set(\".\", \"none\", ray(vec3(0, 0, 0), vec3(-9, 0, 0)) == nil)
        set(\".\", \"collided\", move_and_collide(vec3(9, 0, 0))[\"node\"])
    }";
    let hand = [
        ("script", text(script)),
        ("collision_layer", Variant::Int(0)),
    ];
    let hand = add(&mut t, "Hand", "CharacterBody3D", &hand);
    let mut g = run(t);
    g.update(0.0);
    assert!(g.failures().is_empty(), "{:?}", g.failures());
    close(vec_of(&g, ball, "velocity"), Vec3::Y * 2.0, 1e-4);
    // A solid ball of mass 2 and radius a half has an inertia of 0.2.
    close(vec_of(&g, ball, "angular_velocity"), Vec3::Z * 0.5, 1e-3);
    close(vec_of(&g, hand, "hit"), Vec3::X * 4.5, 1e-3);
    assert_eq!(g.tree().property(hand, "who"), Some(&text("Ball")));
    assert_eq!(g.tree().property(hand, "collided"), Some(&text("Ball")));
    assert!(flag_of(&g, hand, "none"));
    close(vec_of(&g, hand, "position"), Vec3::X * 4.0, 0.01);
}

#[test]
fn ray_and_shape_casts_find_the_first_body() {
    let mut t = world();
    floor(&mut t);
    let set = [
        ("position", v(0.0, 2.0, 0.0)),
        ("target_position", v(0.0, -4.0, 0.0)),
    ];
    let ray = add(&mut t, "Ray", "RayCast3D", &set);
    let ball = add(&mut t, "Ball", "ShapeCast3D", &set);
    t.set_property(ball, "shape", text("sphere")).unwrap();
    let up = add(
        &mut t,
        "Up",
        "RayCast3D",
        &[("target_position", v(0.0, 5.0, 0.0))],
    );
    t.set_property(up, "position", v(0.0, 1.0, 0.0)).unwrap();
    let mut g = run(t);
    go(&mut g, 2);
    assert!(flag_of(&g, ray, "colliding") && !flag_of(&g, up, "colliding"));
    assert_eq!(g.tree().property(ray, "collider"), Some(&text("Floor")));
    close(vec_of(&g, ray, "collision_point"), Vec3::ZERO, 1e-3);
    close(vec_of(&g, ray, "collision_normal"), Vec3::Y, 1e-3);
    let part = |h| match g.tree().property(h, "collision_fraction") {
        Some(Variant::Float(f)) => *f,
        other => panic!("{other:?}"),
    };
    assert!((part(ray) - 0.5).abs() < 1e-3 && (part(ball) - 0.375).abs() < 2e-3);
}

#[test]
fn a_ray_meets_what_it_starts_in_only_when_asked_to() {
    let mut t = world();
    add(&mut t, "Fog", "StaticBody3D", &[("size", v(2.0, 2.0, 2.0))]);
    let to = ("target_position", v(0.0, 5.0, 0.0));
    let ray = add(&mut t, "Ray", "RayCast3D", &[to]);
    let mut g = run(t);
    go(&mut g, 1);
    assert!(!flag_of(&g, ray, "colliding"));
    g.tree_mut()
        .set_property(ray, "hit_from_inside", Variant::Bool(true))
        .unwrap();
    go(&mut g, 1);
    assert_eq!(g.tree().property(ray, "collider"), Some(&text("Fog")));
    close(vec_of(&g, ray, "collision_point"), Vec3::ZERO, 1e-6);
}

#[test]
fn an_area_tells_who_enters_and_leaves() {
    let mut t = world();
    let script = "let log = \"\"
        fn _entered(who) { log = log + \"+\" + who\n set(\".\", \"log\", log) }
        fn _exited(who) { log = log + \"-\" + who\n set(\".\", \"log\", log) }";
    let set = [("size", v(2.0, 1.0, 2.0)), ("script", text(script))];
    let area = add(&mut t, "Zone", "Area3D", &set);
    let set = [("shape", text("sphere")), ("position", v(0.0, 3.0, 0.0))];
    add(&mut t, "Ball", "RigidBody3D", &set);
    // Beside it, never in.
    let set = [("shape", text("sphere")), ("position", v(3.0, 3.0, 0.0))];
    add(&mut t, "Miss", "RigidBody3D", &set);
    let mut g = run(t);
    go(&mut g, 120);
    assert_eq!(g.tree().property(area, "log"), Some(&text("+Ball-Ball")));
}

#[test]
fn joints_hold_bodies_the_way_their_kind_says() {
    let swinging = |kind: &str, set: Values| {
        let mut t = world();
        let post = add(&mut t, "Post", "StaticBody3D", &[]);
        let arm = [
            ("position", v(2.0, 0.0, 0.0)),
            ("collision_mask", Variant::Int(0)),
        ];
        let arm = add(&mut t, "Arm", "RigidBody3D", &arm);
        let joint = add(
            &mut t,
            "Joint",
            kind,
            &[("node_a", text("../Post")), ("node_b", text("../Arm"))],
        );
        for (k, value) in set {
            t.set_property(joint, k, value.clone()).unwrap();
        }
        let mut g = run(t);
        go(&mut g, 45);
        let _ = post;
        (vec_of(&g, arm, "position"), g, arm)
    };
    // A pin and a hinge around z let it swing down at the same distance.
    for kind in ["PinJoint3D", "HingeJoint3D"] {
        let (at, _, _) = swinging(kind, &[]);
        assert!(
            (at.length() - 2.0).abs() < 0.05 && at.y < -1.0,
            "{kind} {at:?}"
        );
    }
    // A hinge around another axis, or one with no room, holds it up.
    let (at, _, _) = swinging(
        "HingeJoint3D",
        &[("rotation", v(std::f32::consts::FRAC_PI_2, 0.0, 0.0))],
    );
    close(at, Vec3::X * 2.0, 0.05);
    let limits = [
        ("angular_limit/enable", Variant::Bool(true)),
        ("angular_limit/lower", num(-0.3)),
        ("angular_limit/upper", num(0.3)),
    ];
    let (at, _, _) = swinging("HingeJoint3D", &limits);
    close(
        at,
        Vec3::new(2.0 * 0.3f32.cos(), -2.0 * 0.3f32.sin(), 0.0),
        0.06,
    );
    // A slider along the way down goes its unit and no further.
    let down = [("rotation", v(0.0, 0.0, -std::f32::consts::FRAC_PI_2))];
    let (at, _, _) = swinging("SliderJoint3D", &down);
    close(at, Vec3::new(2.0, -1.0, 0.0), 0.05);
    let (at, _, _) = swinging("Generic6DOFJoint3D", &[]);
    close(at, Vec3::X * 2.0, 0.05);
    let slack = [("linear_limit_y/lower_distance", num(-0.5))];
    let (at, _, _) = swinging("Generic6DOFJoint3D", &slack);
    close(at, Vec3::new(2.0, -0.5, 0.0), 0.05);
    // Twisting is around the cone's x axis, which is where the arm is.
    let (at, _, _) = swinging("ConeTwistJoint3D", &[("swing_span", num(0.4))]);
    let leans = (-at.y).atan2(at.x);
    assert!((leans - 0.4).abs() < 0.05, "{at:?}");
}

#[test]
fn the_motor_of_a_hinge_turns_its_body_and_can_be_changed() {
    let mut t = world();
    let root = t.root();
    t.set_property(root, "gravity", v(0.0, 0.0, 0.0)).unwrap();
    let wheel = add(&mut t, "Wheel", "RigidBody3D", &[]);
    let set = [
        ("node_b", text("../Wheel")),
        ("motor/enable", Variant::Bool(true)),
        ("motor/target_velocity", num(3.0)),
    ];
    let joint = add(&mut t, "Axle", "HingeJoint3D", &set);
    let mut g = run(t);
    go(&mut g, 30);
    close(vec_of(&g, wheel, "angular_velocity"), Vec3::Z * 3.0, 0.05);
    let _ = g
        .tree_mut()
        .set_property(joint, "motor/target_velocity", num(-1.0));
    go(&mut g, 30);
    close(vec_of(&g, wheel, "angular_velocity"), -Vec3::Z, 0.05);
}

#[test]
fn hostile_numbers_do_not_bring_the_game_down() {
    let bad = [f32::NAN, f32::INFINITY, -f32::MAX, 0.0];
    for b in bad {
        let mut t = world();
        floor(&mut t);
        for kind in [
            "RigidBody3D",
            "CharacterBody3D",
            "Area3D",
            "ShapeCast3D",
            "RayCast3D",
            "HingeJoint3D",
        ] {
            for key in [
                "position",
                "rotation",
                "scale",
                "size",
                "velocity",
                "target_position",
            ] {
                let set = [
                    (key, v(b, 1.0, b)),
                    ("mass", num(f64::from(b))),
                    ("node_a", text("../Floor")),
                    ("script", text(WALKER)),
                    ("go", num(f64::from(b))),
                ];
                add(&mut t, &format!("{kind}{key}"), kind, &set);
            }
        }
        let mut g = run(t);
        for _ in 0..5 {
            g.update(1.0 / 60.0);
        }
    }
}

#[test]
fn a_crate_rests_on_the_solid_surface_under_a_mesh() {
    let mut t = world();
    let set = [("position", v(0.0, -1.0, 0.0))];
    let ground = add(&mut t, "Ground", "MeshInstance3D", &set);
    let solid = t.add_child(ground, "Solid", "StaticBody3D").unwrap();
    // Two triangles facing up, as the editor writes a flat mesh.
    let at = |x: f32, z: f32| v(x, 0.0, z);
    let faces = vec![
        at(-5.0, -5.0),
        at(-5.0, 5.0),
        at(5.0, 5.0),
        at(-5.0, -5.0),
        at(5.0, 5.0),
        at(5.0, -5.0),
    ];
    t.set_property(solid, "shape", text("concave")).unwrap();
    t.set_property(solid, "faces", Variant::Array(faces))
        .unwrap();
    let body = add(
        &mut t,
        "Crate",
        "RigidBody3D",
        &[("position", v(0.0, 2.0, 0.0))],
    );
    let mut g = run(t);
    go(&mut g, 180);
    close(
        vec_of(&g, body, "position"),
        Vec3::new(0.0, -0.5, 0.0),
        0.05,
    );
}

#[test]
fn a_car_rides_on_its_wheels_drives_and_steers() {
    let mut t = world();
    floor(&mut t);
    let car = add(
        &mut t,
        "Car",
        "VehicleBody3D",
        &[
            ("position", v(0.0, 1.2, 0.0)),
            ("mass", Variant::Float(40.0)),
        ],
    );
    let mut wheels = Vec::new();
    for (i, (x, z)) in [(-0.6, 0.8), (0.6, 0.8), (-0.6, -0.8), (0.6, -0.8)]
        .into_iter()
        .enumerate()
    {
        let w = t
            .add_child(car, &format!("Wheel{i}"), "VehicleWheel3D")
            .unwrap();
        for (key, value) in [
            ("position", v(x, -0.3, z)),
            ("suspension_stiffness", Variant::Float(60.0)),
            ("damping_compression", Variant::Float(6.0)),
            ("damping_relaxation", Variant::Float(7.0)),
            ("use_as_traction", Variant::Bool(z < 0.0)),
            ("use_as_steering", Variant::Bool(z > 0.0)),
        ] {
            t.set_property(w, key, value).unwrap();
        }
        wheels.push(w);
    }
    let mut g = run(t);
    go(&mut g, 120);
    let rest = vec_of(&g, car, "position");
    // Its box is half a unit under its middle: the springs keep it off the floor.
    assert!(rest.y > 0.8 && rest.y < 1.2, "{rest:?}");
    assert!(vec_of(&g, car, "velocity").length() < 0.1);
    let hung = vec_of(&g, wheels[0], "position");
    assert!(hung.y < -0.3 && hung.x == -0.6, "{hung:?}");

    g.tree_mut()
        .set_property(car, "engine_force", Variant::Float(80.0))
        .unwrap();
    go(&mut g, 120);
    let driven = vec_of(&g, car, "position");
    assert!(driven.z > 3.0 && driven.x.abs() < 0.2, "{driven:?}");

    g.tree_mut()
        .set_property(car, "steering", Variant::Float(0.3))
        .unwrap();
    go(&mut g, 90);
    assert!(vec_of(&g, car, "position").x > 0.5, "it turns to its left");
    assert_eq!(vec_of(&g, wheels[0], "rotation").y, 0.3);

    g.tree_mut()
        .set_property(car, "engine_force", Variant::Float(0.0))
        .unwrap();
    g.tree_mut()
        .set_property(car, "brake", Variant::Float(5.0))
        .unwrap();
    go(&mut g, 180);
    assert!(vec_of(&g, car, "velocity").length() < 0.3, "it stops");
}

/// A cart of 40 units of mass that drives on its back wheels, at rest on the floor.
fn cart(grip: f64) -> (Game, Handle<Node>, Vec<Handle<Node>>) {
    let mut t = world();
    let ground = floor(&mut t);
    let size = v(400.0, 1.0, 4000.0);
    t.set_property(ground, "size", size).unwrap();
    let mass = ("mass", Variant::Float(40.0));
    let car = add(
        &mut t,
        "Car",
        "VehicleBody3D",
        &[("position", v(0.0, 1.0, 0.0)), mass],
    );
    let mut wheels = Vec::new();
    for (i, (x, z)) in [(-0.6, 0.8), (0.6, 0.8), (-0.6, -0.8), (0.6, -0.8)]
        .into_iter()
        .enumerate()
    {
        let name = format!("Wheel{i}");
        let w = t.add_child(car, &name, "VehicleWheel3D").unwrap();
        for (key, value) in [
            ("position", v(x, -0.3, z)),
            ("suspension_stiffness", Variant::Float(60.0)),
            ("damping_compression", Variant::Float(6.0)),
            ("damping_relaxation", Variant::Float(7.0)),
            ("wheel_friction_slip", Variant::Float(grip)),
            ("use_as_traction", Variant::Bool(z < 0.0)),
        ] {
            t.set_property(w, key, value).unwrap();
        }
        wheels.push(w);
    }
    let mut g = run(t);
    go(&mut g, 120);
    (g, car, wheels)
}

fn ask(g: &mut Game, h: Handle<Node>, key: &str, value: f64) {
    let value = Variant::Float(value);
    g.tree_mut().set_property(h, key, value).unwrap();
}

fn told(g: &Game, h: Handle<Node>, key: &str) -> f64 {
    match g.tree().property(h, key) {
        Some(Variant::Float(v)) => *v,
        Some(Variant::Bool(on)) => f64::from(u8::from(*on)),
        other => panic!("{key}: {other:?}"),
    }
}

#[test]
fn wheels_roll_as_fast_as_the_ground_goes_by() {
    let (mut g, car, wheels) = cart(10.5);
    let still = vec_of(&g, wheels[0], "rotation").x;
    go(&mut g, 60);
    assert!((vec_of(&g, wheels[0], "rotation").x - still).abs() < 0.02);
    ask(&mut g, car, "engine_force", 80.0);
    go(&mut g, 120);
    let speed = f64::from(vec_of(&g, car, "velocity").z);
    assert!(speed > 2.0, "{speed}");
    for w in &wheels {
        assert_eq!(told(&g, *w, "on_ground"), 1.0);
        assert_eq!(told(&g, *w, "skid"), 0.0);
        let rolled = told(&g, *w, "rpm") / 60.0 * std::f64::consts::TAU * 0.5;
        assert!((rolled - speed).abs() < speed * 0.05, "{rolled} {speed}");
        let turn = vec_of(&g, *w, "rotation");
        assert!(turn.x.abs() <= std::f32::consts::PI + 1.0e-4 && turn.y == 0.0);
    }
    // One step turns the front of the wheel down and its top ahead.
    let before = vec_of(&g, wheels[0], "rotation").x;
    go(&mut g, 1);
    let by = (vec_of(&g, wheels[0], "rotation").x - before).rem_euclid(std::f32::consts::TAU);
    assert!(by > 0.02 && by < 1.0, "{by}");
}

/// The cart with an engine that turns with `torque`.
fn geared(grip: f64, torque: f64) -> (Game, Handle<Node>, Vec<Handle<Node>>) {
    let (mut g, car, wheels) = cart(grip);
    ask(&mut g, car, "engine_torque", torque);
    (g, car, wheels)
}

fn gear(g: &Game, car: Handle<Node>) -> i64 {
    match g.tree().property(car, "gear") {
        Some(Variant::Int(v)) => *v,
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_engine_goes_up_through_its_gears_and_the_pedal_brings_it_back() {
    let (mut g, car, _) = geared(10.5, 9.0);
    go(&mut g, 30);
    assert_eq!(gear(&g, car), 0);
    assert!((told(&g, car, "engine_rpm") - 900.0).abs() < 1.0);
    ask(&mut g, car, "throttle", 1.0);
    let (mut best, mut highest) = (0, 0.0_f64);
    for _ in 0..1500 {
        go(&mut g, 1);
        let now = gear(&g, car);
        assert!(
            now >= best && now <= best + 1,
            "one at a time: {best} {now}"
        );
        best = now;
        highest = highest.max(told(&g, car, "engine_rpm"));
    }
    let speed = vec_of(&g, car, "velocity").z;
    assert!(best >= 4, "{best} at {speed}");
    assert!(highest > 5000.0 && highest <= 6500.0, "{highest}");
    // Back on the pedal brakes first, and then it goes back.
    ask(&mut g, car, "throttle", -1.0);
    go(&mut g, 60);
    let slower = vec_of(&g, car, "velocity").z;
    assert!(slower < speed - 5.0 && gear(&g, car) > 0, "{slower}");
    go(&mut g, 900);
    assert_eq!(gear(&g, car), -1);
    assert!(vec_of(&g, car, "velocity").z < -2.0);
}

#[test]
fn a_gear_put_in_by_hand_stays_and_limits_the_speed() {
    let (mut g, car, _) = geared(10.5, 6.0);
    g.tree_mut()
        .set_property(car, "automatic", Variant::Bool(false))
        .unwrap();
    ask(&mut g, car, "throttle", 1.0);
    go(&mut g, 120);
    assert!(vec_of(&g, car, "velocity").z.abs() < 0.05, "in none");
    assert!(told(&g, car, "engine_rpm") > 6000.0);
    g.tree_mut()
        .set_property(car, "gear", Variant::Int(1))
        .unwrap();
    go(&mut g, 1200);
    assert_eq!(gear(&g, car), 1);
    // As fast as the wheels go with the engine at its most.
    let most = 6500.0 / (3.6 * 3.7) / 60.0 * std::f32::consts::TAU * 0.5;
    let speed = vec_of(&g, car, "velocity").z;
    assert!((speed - most).abs() < most * 0.08, "{speed} of {most}");
    // Without the pedal the engine holds it back.
    ask(&mut g, car, "throttle", 0.0);
    go(&mut g, 300);
    assert!(vec_of(&g, car, "velocity").z < speed * 0.9);
}

#[test]
fn a_cart_left_to_roll_stops_by_itself() {
    let (mut g, car, _) = cart(10.5);
    let push = v(0.0, 0.0, 1.0);
    g.tree_mut().set_property(car, "velocity", push).unwrap();
    go(&mut g, 60);
    assert!(vec_of(&g, car, "velocity").z > 0.5);
    go(&mut g, 600);
    assert!(vec_of(&g, car, "velocity").z.abs() < 0.02);
}

#[test]
fn locked_wheels_leave_marks_on_the_ground() {
    let (mut g, car, wheels) = cart(0.4);
    for w in &wheels {
        g.tree_mut()
            .set_property(*w, "skid_marks", Variant::Bool(true))
            .unwrap();
    }
    ask(&mut g, car, "engine_force", 60.0);
    go(&mut g, 200);
    assert!(g.tree().property(wheels[0], "skid_trail").is_none());
    let from = vec_of(&g, car, "position").z;
    ask(&mut g, car, "engine_force", 0.0);
    ask(&mut g, car, "brake", 50.0);
    go(&mut g, 200);
    let gone = vec_of(&g, car, "position").z - from;
    let Some(Variant::Array(trail)) = g.tree().property(wheels[0], "skid_trail") else {
        panic!("no marks")
    };
    let end = |i: usize| match &trail[i] {
        Variant::Vec3(v) => *v,
        other => panic!("{other:?}"),
    };
    let long = end(trail.len() - 3).z - end(0).z;
    assert!((long - gone).abs() < 0.5, "{long} of {gone}");
    assert!(end(0).y.abs() < 0.05, "{:?}", end(0));
    assert_eq!(end(trail.len() - 1), Vec3::ZERO, "it ends where it stops");
}

#[test]
fn a_wheel_without_grip_spins_and_a_braked_one_locks() {
    let (mut g, car, wheels) = cart(0.1);
    ask(&mut g, car, "engine_force", 200.0);
    go(&mut g, 60);
    let speed = f64::from(vec_of(&g, car, "velocity").z);
    let rim = |g: &Game, w| told(g, w, "rpm") / 60.0 * std::f64::consts::TAU * 0.5;
    assert!(rim(&g, wheels[2]) > speed * 3.0, "the driven ones spin");
    assert!(told(&g, wheels[2], "skid") > 0.5);
    assert!((rim(&g, wheels[0]) - speed).abs() < 0.1 + speed * 0.1);

    let (mut g, car, wheels) = cart(0.4);
    g.tree_mut()
        .set_property(car, "velocity", v(0.0, 0.0, 12.0))
        .unwrap();
    go(&mut g, 20);
    assert!(told(&g, wheels[0], "rpm") > 150.0);
    ask(&mut g, car, "brake", 40.0);
    go(&mut g, 10);
    assert!(vec_of(&g, car, "velocity").z > 4.0, "it still slides");
    assert!(
        told(&g, wheels[0], "rpm").abs() < 5.0,
        "with its wheels locked"
    );
    assert!(told(&g, wheels[0], "skid") > 0.3);
}

#[test]
fn a_wheel_in_the_air_keeps_its_spin_and_the_brake_stops_it() {
    let (mut g, car, wheels) = cart(10.5);
    g.tree_mut()
        .set_property(car, "velocity", v(0.0, 0.0, 6.0))
        .unwrap();
    go(&mut g, 20);
    g.tree_mut()
        .set_property(car, "velocity", v(0.0, 12.0, 6.0))
        .unwrap();
    go(&mut g, 30);
    assert_eq!(told(&g, wheels[0], "on_ground"), 0.0);
    assert!(told(&g, wheels[0], "rpm") > 80.0);
    ask(&mut g, car, "engine_force", 400.0);
    go(&mut g, 20);
    let (front, back) = (told(&g, wheels[0], "rpm"), told(&g, wheels[2], "rpm"));
    assert!(back > front * 2.0 && back < 1200.0, "{front} {back}");
    ask(&mut g, car, "engine_force", 0.0);
    ask(&mut g, car, "brake", 5.0);
    go(&mut g, 20);
    assert_eq!(told(&g, wheels[2], "rpm"), 0.0);
}

#[test]
fn a_csg_floor_with_collision_holds_what_falls_on_it() {
    let mut t = SceneTree::new("World", "Node3D").unwrap();
    let ground = add(
        &mut t,
        "Ground",
        "CSGBox3D",
        &[("use_collision", Variant::Bool(true))],
    );
    let mut game = Game::new(t, InputMap::new());
    game.set_shaper(Box::new(|_, _| {
        let at = |x: f32, z: f32| Vec3::new(x, 0.0, z);
        vec![
            [at(-5.0, -5.0), at(-5.0, 5.0), at(5.0, 5.0)],
            [at(-5.0, -5.0), at(5.0, 5.0), at(5.0, -5.0)],
        ]
    }));
    let body = game.tree().find(ground, "CSGSolid").unwrap();
    assert_eq!(
        game.tree().node(body).map(|n| n.kind()),
        Some("StaticBody3D")
    );
    assert!(game.tree().property(body, "faces").is_some());
}

#[test]
fn a_toy_with_its_weight_low_stands_up_again() {
    let leaning = |custom: i64| {
        let mut t = world();
        let ground = [
            ("shape", text("box")),
            ("size", v(20.0, 1.0, 20.0)),
            ("position", v(0.0, -0.5, 0.0)),
        ];
        add(&mut t, "Ground", "StaticBody3D", &ground);
        let toy = [
            ("shape", text("sphere")),
            ("position", v(0.0, 0.5, 0.0)),
            ("rotation", v(0.0, 0.0, 1.0)),
            ("center_of_mass_mode", Variant::Int(custom)),
            ("center_of_mass", v(0.0, -0.3, 0.0)),
            ("angular_damp", num(2.0)),
        ];
        let toy = add(&mut t, "Toy", "RigidBody3D", &toy);
        let mut g = run(t);
        for _ in 0..600 {
            g.update(1.0 / 60.0);
        }
        vec_of(&g, toy, "rotation").z
    };
    assert!(leaning(1).abs() < 0.05, "{}", leaning(1));
    assert!(leaning(0) > 0.9);
}

fn valley() -> (SceneTree, Handle<Node>) {
    let mut t = world();
    let ground = add(
        &mut t,
        "Ground",
        "Terrain3D",
        &[("side", num(64.0)), ("detail", Variant::Int(64))],
    );
    let land = orbe_land::Land::made(orbe_land::Form::Hills, 64, 64.0, 6.0, 1.0, 5);
    t.set_property(ground, orbe_land::LAND, orbe_land::kept(land))
        .unwrap();
    (t, ground)
}

#[test]
fn a_ball_comes_to_rest_on_a_terrain() {
    let (mut t, ground) = valley();
    let ball = [
        ("shape", text("sphere")),
        ("radius", num(0.5)),
        ("position", v(4.0, 12.0, -7.0)),
        ("linear_damp", num(1.0)),
    ];
    let ball = add(&mut t, "Ball", "RigidBody3D", &ball);
    let mut g = run(t);
    for _ in 0..60 {
        go(&mut g, 10);
        let at = vec_of(&g, ball, "position");
        let high = orbe_land::of(g.tree(), ground).height(at, 64.0).unwrap();
        assert!(at.y > high + 0.3, "{at:?} {high}");
    }
    let at = vec_of(&g, ball, "position");
    let high = orbe_land::of(g.tree(), ground).height(at, 64.0).unwrap();
    assert!(at.y < high + 0.9, "{at:?} {high}");
}

#[test]
fn a_terrain_without_collision_has_no_bodies() {
    let (mut t, ground) = valley();
    t.set_property(ground, "use_collision", Variant::Bool(false))
        .unwrap();
    let g = run(t);
    assert!(g.tree().node(ground).unwrap().children().is_empty());
}

#[test]
fn trunks_stop_what_runs_into_them_and_follow_their_ground() {
    let mut t = world();
    let ground = add(&mut t, "Ground", "Terrain3D", &[("side", num(40.0))]);
    let trees = t.add_child(ground, "Trees", "Scatter3D").unwrap();
    for (key, value) in [
        ("plant", Variant::Int(3)),
        ("density", num(2.0)),
        ("clumps", num(0.0)),
        ("use_collision", Variant::Bool(true)),
        ("position", v(5.0, 5.0, 5.0)),
    ] {
        t.set_property(trees, key, value).unwrap();
    }
    let scatter = orbe_land::Scatter::of(&t, trees);
    let land = orbe_land::of(&t, ground);
    let plants = |land: &orbe_land::Land| scatter.sow(land, 40.0, (0, 0), 1.0);
    let first = plants(&land)[0];
    let root = t.root();
    let (x, z) = (first.at.x, first.at.z);
    let script = format!(
        r#"
let n = 0
fn _process(dt) {{
    n = n + 1
    let hit = ray(vec3({x} - 2, 1, {z}), vec3({x} + 2, 1, {z}))
    if hit == nil {{ print("nothing") }} else {{ print(hit["position"].x - {x}) }}
    if n == 2 {{ shape_ground("Ground", vec3({x}, 0, {z}), 6, 3) }}
}}
"#
    );
    t.set_property(root, "script", text(&script)).unwrap();
    let mut g = run(t);
    go(&mut g, 6);
    let met: f32 = g.log()[1].parse().unwrap();
    let wide = 0.25 * first.size;
    assert!((met + wide).abs() < 0.03 || met < -wide, "{met} {wide}");
    // The ground that rose carries its trees up.
    let stands = |g: &Game| {
        let all = g.tree().subtree(trees);
        let posts = all.into_iter().filter(|h| {
            g.tree()
                .node(*h)
                .is_some_and(|n| n.kind() == "CollisionShape3D")
        });
        posts.count()
    };
    let now = orbe_land::of(g.tree(), ground);
    let (many, _) = scatter.tiles(40.0);
    let all = (0..many * many).map(|n| scatter.sow(&now, 40.0, (n % many, n / many), 1.0));
    assert_eq!(stands(&g), all.map(|p| p.len()).sum::<usize>());
    let body = g.tree().child_named(trees, "PlantBody0x0").unwrap();
    assert_eq!(vec_of(&g, body, "position"), plants(&now)[0].at);
}

#[test]
fn scripts_read_the_ground_and_change_it() {
    let mut t = world();
    add(
        &mut t,
        "Ground",
        "Terrain3D",
        &[("position", v(0.0, 2.0, 0.0))],
    );
    let mark = add(&mut t, "Mark", "Node3D", &[]);
    let root = t.root();
    let script = r#"
fn _ready() {
    print([ground_height("Ground", vec3(3, 50, 3)), ground_layer("Ground", vec3(3, 0, 3))])
    print([ground_height("Ground", vec3(300, 0, 3)), ground_layer("Ground", vec3(0, 0, -90))])
    shape_ground("Ground", vec3(0, 0, 0), 8, -1.5)
    paint_ground("Ground", vec3(0, 0, 0), 8, 3)
    print([ground_height("Ground", vec3(0, 0, 0)), ground_layer("Ground", vec3(0, 0, 0))])
}
fn _process(dt) {
    let hit = ray(vec3(0, 50, 0), vec3(0, -50, 0))
    if hit != nil { set("Mark", "position", hit["position"]) }
}
"#;
    t.set_property(root, "script", text(script)).unwrap();
    let mut g = run(t);
    go(&mut g, 3);
    assert_eq!(g.log(), ["[2, 1]", "[nil, nil]", "[0.5, 3]"]);
    let met = vec_of(&g, mark, "position");
    assert!((met.y - 0.5).abs() < 0.01, "{met:?}");
    let mut t = world();
    add(&mut t, "Ground", "Terrain3D", &[]);
    let root = t.root();
    let bad = r#"fn _ready() { paint_ground("Ground", vec3(0, 0, 0), 8, 5) }"#;
    t.set_property(root, "script", text(bad)).unwrap();
    let mut g = run(t);
    g.update(1.0 / 60.0);
    let said = &g.failures()[0].error.message;
    assert!(said.contains("1 to 4"), "{said}");
}

#[test]
fn a_ball_falls_through_a_hole_in_the_ground_and_not_through_a_closed_one() {
    let mut t = world();
    let ground = add(&mut t, "Ground", "Terrain3D", &[("side", num(64.0))]);
    let mut land = orbe_land::Land::made(orbe_land::Form::Hills, 64, 64.0, 2.0, 1.0, 5);
    let hole = orbe_land::Stroke {
        at: orbe_math::Vec3::new(10.0, 0.0, 10.0),
        radius: 3.0,
        tool: Tool::Open,
    };
    assert!(land.brush(&hole, 64.0));
    t.set_property(ground, orbe_land::LAND, orbe_land::kept(land))
        .unwrap();
    let ball = |t: &mut SceneTree, name: &str, x: f32, z: f32| {
        let set = [
            ("shape", text("sphere")),
            ("radius", num(0.4)),
            ("position", v(x, 8.0, z)),
        ];
        add(t, name, "RigidBody3D", &set)
    };
    let through = ball(&mut t, "Through", 10.0, 10.0);
    let edge = ball(&mut t, "Edge", 10.0, 14.5);
    let other = ball(&mut t, "Other", -20.0, -20.0);
    let root = t.root();
    let script = r#"
let n = 0
fn _process(dt) {
    n = n + 1
    if n == 2 {
        print([ground_height("Ground", vec3(10, 0, 10)), ground_layer("Ground", vec3(10, 0, 10))])
        open_ground("Ground", vec3(-20, 0, -20), 4)
        print(ground_height("Ground", vec3(-20, 0, -20)))
    }
    if n == 120 {
        close_ground("Ground", vec3(-20, 0, -20), 6)
        set("Other", "position", vec3(-20, 8, -20))
        set("Other", "linear_velocity", vec3(0, 0, 0))
    }
}
"#;
    t.set_property(root, "script", text(script)).unwrap();
    let mut g = run(t);
    go(&mut g, 110);
    assert_eq!(g.log(), ["[nil, nil]", "nil"]);
    let high = |g: &Game, h| vec_of(g, h, "position").y;
    assert!(high(&g, through) < -1.0, "{}", high(&g, through));
    assert!(high(&g, other) < -1.0, "{}", high(&g, other));
    // The others lie on the ground, which closing a hole brings back as it was.
    let lies = |g: &Game, h| {
        let at = vec_of(g, h, "position");
        let under = orbe_land::of(g.tree(), ground).height(at, 64.0).unwrap();
        let over = at.y - under;
        assert!((0.3..0.6).contains(&over), "{at:?} {under}");
    };
    lies(&g, edge);
    go(&mut g, 110);
    lies(&g, other);
}

/// Still water of 40 by 40 metres with a box of half a metre each way around its middle over it.
fn afloat(water: &[(&str, Variant)], set: &[(&str, Variant)]) -> (Game, Handle<Node>) {
    let mut t = world();
    let sea = add(&mut t, "Sea", "Water3D", &[("wave_height", num(0.0))]);
    let size = Variant::Vec2(orbe_math::Vec2::new(40.0, 40.0));
    t.set_property(sea, "size", size).unwrap();
    for (key, value) in water {
        t.set_property(sea, key, value.clone()).unwrap();
    }
    let body = add(
        &mut t,
        "Crate",
        "RigidBody3D",
        &[("position", v(0.0, 1.5, 0.0)), ("mass", num(300.0))],
    );
    for (key, value) in set {
        t.set_property(body, key, value.clone()).unwrap();
    }
    let shape = t.add_child(body, "Shape", "CollisionShape3D").unwrap();
    t.set_property(shape, "shape", text("box")).unwrap();
    t.set_property(shape, "size", v(1.0, 1.0, 1.0)).unwrap();
    (run(t), body)
}

#[test]
fn bodies_float_half_sunk_and_as_well_as_they_say() {
    let (mut g, body) = afloat(&[], &[]);
    go(&mut g, 600);
    let y = vec_of(&g, body, "position").y;
    assert!(y.abs() < 0.03, "{y}");
    // Twice as light, twice as much of it is over the water.
    let (mut g, body) = afloat(&[], &[("buoyancy", num(2.0))]);
    go(&mut g, 600);
    let y = vec_of(&g, body, "position").y;
    assert!((y - 0.25).abs() < 0.03, "{y}");
    let none: [(&str, Variant); 3] = [
        ("buoyancy", num(0.0)),
        ("collision_layer", Variant::Int(2)),
        ("position", v(30.0, 1.5, 0.0)),
    ];
    for set in none {
        let (mut g, body) = afloat(&[], std::slice::from_ref(&set));
        go(&mut g, 300);
        let y = vec_of(&g, body, "position").y;
        assert!(y < -4.0, "{set:?}: {y}");
    }
    let (mut g, body) = afloat(&[("floats", Variant::Bool(false))], &[]);
    go(&mut g, 300);
    assert!(vec_of(&g, body, "position").y < -4.0);
}

#[test]
fn what_falls_in_the_water_is_told_and_throws_it_up() {
    let says =
        "fn _entered(path) { print(\"in \" + path) }\nfn _exited(path) { print(\"out \" + path) }";
    let high = ("position", v(0.0, 6.0, 0.0));
    let drops = |g: &Game| {
        let sea = g.tree().find(g.tree().root(), "Sea").unwrap();
        g.tree().node(sea).unwrap().children().len()
    };
    let rings = |g: &Game| {
        let sea = g.tree().find(g.tree().root(), "Sea").unwrap();
        orbe_land::Splash::all(g.tree(), sea)
    };
    let (mut g, body) = afloat(&[("script", text(says))], std::slice::from_ref(&high));
    go(&mut g, 30);
    assert!(g.log().is_empty() && drops(&g) == 0 && rings(&g).is_empty());
    // It falls in, comes up and stays: it is told once.
    go(&mut g, 70);
    assert_eq!(g.log(), ["in Crate"]);
    assert_eq!(drops(&g), 1);
    let first = rings(&g)[0];
    assert!(first.tall > 0.2 && first.x.abs() < 0.1, "{first:?}");
    go(&mut g, 500);
    assert_eq!(g.log(), ["in Crate"]);
    assert_eq!(drops(&g), 0);
    g.tree_mut()
        .set_property(body, "position", v(0.0, 9.0, 0.0))
        .unwrap();
    go(&mut g, 2);
    assert_eq!(g.log(), ["in Crate", "out Crate"]);
    // A water without splashes still tells, and one that looks at other layers does not.
    let quiet = [("script", text(says)), ("splashes", Variant::Bool(false))];
    let (mut g, _) = afloat(&quiet, std::slice::from_ref(&high));
    go(&mut g, 100);
    assert_eq!(g.log(), ["in Crate"]);
    assert!(drops(&g) == 0 && rings(&g).is_empty());
    let blind = [("script", text(says)), ("collision_mask", Variant::Int(4))];
    let (mut g, _) = afloat(&blind, &[high]);
    go(&mut g, 100);
    assert!(g.log().is_empty() && drops(&g) == 0);
    // What begins in the water has not fallen in it.
    let (mut g, _) = afloat(&[("script", text(says))], &[("position", v(0.0, 0.0, 0.0))]);
    go(&mut g, 30);
    assert_eq!(g.log(), ["in Crate"]);
    assert!(rings(&g).is_empty());
}

#[test]
fn a_current_takes_what_floats_along() {
    let (mut g, body) = afloat(&[("flow", v(2.0, 0.0, 0.0))], &[]);
    go(&mut g, 900);
    let speed = vec_of(&g, body, "velocity");
    assert!(
        (speed.x - 2.0).abs() < 0.1 && speed.z.abs() < 0.05,
        "{speed:?}"
    );
}

#[test]
fn a_raft_that_falls_on_its_edge_comes_to_float_flat() {
    let (mut g, body) = afloat(&[], &[("rotation", v(0.9, 0.0, 0.4))]);
    let shape = g.tree().find(body, "Shape").unwrap();
    let flat = v(3.0, 0.4, 2.0);
    g.tree_mut().set_property(shape, "size", flat).unwrap();
    go(&mut g, 900);
    let turn = vec_of(&g, body, "rotation");
    let turn = orbe_math::Quat::from_euler(turn).unwrap();
    let up = turn.rotate(Vec3::Y).y.abs();
    assert!(up > 0.99, "{up}");
    assert!(vec_of(&g, body, "position").y.abs() < 0.1);
}

#[test]
fn bodies_ride_the_waves_that_scripts_read() {
    let waves = [("wave_height", num(1.2)), ("wave_length", num(18.0))];
    let reads = "fn _process(dt) { print([water_height(vec3(3, 9, 2)), water_height(vec3(3, -99, 2)), water_height(vec3(33, 0, 2))]) }";
    let (mut g, body) = afloat(&waves, &[("script", text(reads))]);
    let root = g.tree().root();
    go(&mut g, 300);
    let water = orbe_land::Water::of(g.tree(), g.tree().find(root, "Sea").unwrap());
    let (mut apart, mut least, mut most) = (0.0f32, 0.0f32, 0.0f32);
    for _ in 0..600 {
        go(&mut g, 1);
        let at = vec_of(&g, body, "position");
        let high = water.waves().height(at.x, at.z, g.time() as f32);
        apart = apart.max((at.y - high).abs());
        (least, most) = (least.min(at.y), most.max(at.y));
    }
    assert!(apart < 0.4, "{apart}");
    assert!(most - least > 0.5, "{least} {most}");
    let said = g.log().last().cloned().unwrap_or_default();
    let high = water.waves().height(3.0, 2.0, g.time() as f32);
    let told: f32 = said[1..].split(',').next().unwrap().parse().unwrap();
    assert!((told - high).abs() < 1e-3, "{said} {high}");
    assert!(said.ends_with("nil, nil]"), "{said}");
}
