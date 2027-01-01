// SPDX-License-Identifier: MIT
//! Bodies, characters, joints and rays as a scene uses them.

use super::*;

fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

fn add(
    t: &mut SceneTree,
    parent: Handle<Node>,
    name: &str,
    kind: &str,
    set: &[(&str, Variant)],
) -> Handle<Node> {
    let h = t.add_child(parent, name, kind).unwrap();
    for (k, value) in set {
        t.set_property(h, k, value.clone()).unwrap();
    }
    h
}

fn at(x: f32, y: f32) -> (&'static str, Variant) {
    ("position", Variant::Vec2(v(x, y)))
}

fn size(x: f32, y: f32) -> (&'static str, Variant) {
    ("size", Variant::Vec2(v(x, y)))
}

fn text_of(key: &'static str, s: &str) -> (&'static str, Variant) {
    (key, Variant::Str(s.into()))
}

fn world() -> SceneTree {
    SceneTree::new("Root", "Node2D").unwrap()
}

fn run(t: SceneTree) -> Game {
    Game::new(t, InputMap::new())
}

fn go(g: &mut Game, frames: usize) {
    for _ in 0..frames {
        g.update(1.0 / 60.0);
    }
    assert!(g.failures().is_empty(), "{:?}", g.failures());
}

fn vec_of(g: &Game, h: Handle<Node>, key: &str) -> Vec2 {
    match g.tree().property(h, key) {
        Some(Variant::Vec2(p)) => *p,
        other => panic!("{key}: {other:?}"),
    }
}

fn num_of(g: &Game, h: Handle<Node>, key: &str) -> f64 {
    match g.tree().property(h, key) {
        Some(Variant::Float(f)) => *f,
        Some(Variant::Int(i)) => *i as f64,
        other => panic!("{key}: {other:?}"),
    }
}

#[test]
fn a_body_is_made_of_its_shape_children_inside_moved_parents() {
    let mut t = world();
    let root = t.root();
    let group = add(&mut t, root, "Group", "Node2D", &[at(100.0, 0.0)]);
    let ball = add(&mut t, group, "Ball", "RigidBody2D", &[at(0.0, -50.0)]);
    add(
        &mut t,
        ball,
        "Shape",
        "CollisionShape2D",
        &[text_of("shape", "circle"), ("radius", Variant::Float(5.0))],
    );
    let floor = add(&mut t, root, "Floor", "StaticBody2D", &[at(100.0, 0.0)]);
    let shape = add(
        &mut t,
        floor,
        "Shape",
        "CollisionShape2D",
        &[size(200.0, 10.0), at(0.0, 45.0)],
    );
    let mut g = run(t);
    go(&mut g, 120);
    // The floor's top is at 40 and the ball reaches 5 from its middle, in the group's own space.
    let p = vec_of(&g, ball, "position");
    assert!((p - v(0.0, 35.0)).length() < 0.6, "{p:?}");
    // Without the floor's shape it falls on, from where it was.
    g.tree_mut()
        .set_property(shape, "disabled", Variant::Bool(true))
        .unwrap();
    go(&mut g, 30);
    assert!(vec_of(&g, ball, "position").y > 100.0);
}

#[test]
fn a_ledge_lets_things_up_and_not_down() {
    let mut t = world();
    let root = t.root();
    let ledge = add(&mut t, root, "Ledge", "StaticBody2D", &[]);
    add(
        &mut t,
        ledge,
        "Shape",
        "CollisionShape2D",
        &[
            size(200.0, 10.0),
            ("one_way_collision", Variant::Bool(true)),
        ],
    );
    let box_ = add(
        &mut t,
        root,
        "Box",
        "RigidBody2D",
        &[
            size(10.0, 10.0),
            at(0.0, 60.0),
            ("velocity", Variant::Vec2(v(0.0, -500.0))),
        ],
    );
    let mut g = run(t);
    let mut highest = f32::INFINITY;
    for _ in 0..180 {
        go(&mut g, 1);
        highest = highest.min(vec_of(&g, box_, "position").y);
    }
    assert!(highest < -40.0, "{highest}");
    let y = vec_of(&g, box_, "position").y;
    assert!((y + 10.0).abs() < 0.6, "{y}");
}

/// A character of 20 by 40 whose script walks at `speed` and falls.
fn hero(t: &mut SceneTree, x: f32, y: f32, speed: i32) -> Handle<Node> {
    let script = format!(
        "fn _physics_process(d) {{\n\
           let v = get(\".\", \"velocity\")\n\
           set(\".\", \"velocity\", vec2({speed}, v[1] + 980 * d))\n\
           move_and_slide()\n\
         }}"
    );
    let root = t.root();
    add(
        t,
        root,
        "Hero",
        "CharacterBody2D",
        &[
            at(x, y),
            text_of("shape", "capsule"),
            ("radius", Variant::Float(10.0)),
            ("height", Variant::Float(40.0)),
            text_of("script", &script),
        ],
    )
}

#[test]
fn a_character_stands_walks_and_stops_at_a_wall() {
    let mut t = world();
    let root = t.root();
    add(
        &mut t,
        root,
        "Floor",
        "StaticBody2D",
        &[at(0.0, 10.0), size(1000.0, 20.0)],
    );
    add(
        &mut t,
        root,
        "Wall",
        "StaticBody2D",
        &[at(110.0, -50.0), size(20.0, 100.0)],
    );
    let h = hero(&mut t, 0.0, -30.0, 100);
    let mut g = run(t);
    go(&mut g, 30);
    let p = vec_of(&g, h, "position");
    assert!(
        (p.y + 20.0).abs() < 0.2 && (p.x - 50.0).abs() < 1.0,
        "{p:?}"
    );
    assert_eq!(g.tree().property(h, "on_floor"), Some(&Variant::Bool(true)));
    assert_eq!(g.tree().property(h, "on_wall"), Some(&Variant::Bool(false)));
    go(&mut g, 60);
    let p = vec_of(&g, h, "position");
    assert!((p.x - 90.0).abs() < 0.5, "{p:?}");
    assert_eq!(g.tree().property(h, "on_wall"), Some(&Variant::Bool(true)));
}

#[test]
fn a_character_rides_a_platform_that_an_animation_moves() {
    let mut t = world();
    let root = t.root();
    let platform = add(
        &mut t,
        root,
        "Platform",
        "AnimatableBody2D",
        &[
            size(100.0, 10.0),
            text_of(
                "script",
                "fn _physics_process(d) {\n\
                 let p = get(\".\", \"position\")\n\
                 set(\".\", \"position\", vec2(p[0] + 60 * d, p[1]))\n}",
            ),
        ],
    );
    let h = hero(&mut t, 0.0, -25.0, 0);
    let mut g = run(t);
    go(&mut g, 120);
    let (p, h) = (vec_of(&g, platform, "position"), vec_of(&g, h, "position"));
    assert!((p.x - 120.0).abs() < 0.5, "{p:?}");
    assert!((h.x - p.x).abs() < 3.0, "{h:?} on {p:?}");
}

#[test]
fn move_and_collide_says_what_is_in_the_way() {
    let mut t = world();
    let root = t.root();
    add(
        &mut t,
        root,
        "Wall",
        "StaticBody2D",
        &[at(100.0, 0.0), size(20.0, 100.0)],
    );
    let h = add(
        &mut t,
        root,
        "Hero",
        "CharacterBody2D",
        &[
            size(20.0, 20.0),
            text_of(
                "script",
                "fn _ready() {\n\
                 print(move_and_collide(vec2(10, 0)) == nil)\n\
                 let hit = move_and_collide(vec2(200, 0))\n\
                 print(hit[\"node\"])\n\
                 print(hit[\"normal\"])\n}",
            ),
        ],
    );
    let mut g = run(t);
    go(&mut g, 1);
    assert_eq!(g.log(), ["true", "Wall", "(-1, 0)"]);
    let p = vec_of(&g, h, "position");
    assert!((p.x - 80.0).abs() < 0.2, "{p:?}");
}

#[test]
fn a_pin_makes_a_pendulum_and_a_spring_holds_a_weight() {
    let mut t = world();
    let root = t.root();
    let bob = add(
        &mut t,
        root,
        "Bob",
        "RigidBody2D",
        &[at(50.0, 0.0), size(10.0, 10.0)],
    );
    add(
        &mut t,
        root,
        "Pin",
        "PinJoint2D",
        &[text_of("node_b", "../Bob")],
    );
    let weight = add(
        &mut t,
        root,
        "Weight",
        "RigidBody2D",
        &[at(300.0, 50.0), size(10.0, 10.0)],
    );
    add(
        &mut t,
        root,
        "Spring",
        "DampedSpringJoint2D",
        &[
            at(300.0, 0.0),
            text_of("node_b", "../Weight"),
            ("damping", Variant::Float(4.0)),
        ],
    );
    let mut g = run(t);
    let mut lowest = 0.0_f32;
    for _ in 0..300 {
        go(&mut g, 1);
        let p = vec_of(&g, bob, "position");
        assert!((p.length() - 50.0).abs() < 2.0, "{p:?}");
        lowest = lowest.max(p.y);
    }
    assert!(lowest > 45.0, "{lowest}");
    // The spring gives until it pulls as hard as the weight: 980 / 20 further down.
    let y = vec_of(&g, weight, "position").y;
    assert!((y - 99.0).abs() < 1.0, "{y}");
}

#[test]
fn taking_a_joint_or_its_body_away_lets_go() {
    let mut t = world();
    let root = t.root();
    let bob = add(&mut t, root, "Bob", "RigidBody2D", &[at(0.0, 20.0)]);
    let pin = add(
        &mut t,
        root,
        "Pin",
        "PinJoint2D",
        &[text_of("node_a", "../Bob")],
    );
    let mut g = run(t);
    go(&mut g, 60);
    assert!(vec_of(&g, bob, "position").y < 21.0);
    // A body made anew stays where it is held.
    g.tree_mut()
        .set_property(bob, "size", Variant::Vec2(v(8.0, 8.0)))
        .unwrap();
    go(&mut g, 60);
    assert!(vec_of(&g, bob, "position").y < 21.0);
    g.tree_mut().remove(pin).unwrap();
    go(&mut g, 30);
    assert!(vec_of(&g, bob, "position").y > 60.0);
}

#[test]
fn a_ray_sees_the_first_body_on_its_layers() {
    let mut t = world();
    let root = t.root();
    let me = add(&mut t, root, "Me", "CharacterBody2D", &[]);
    let ray = add(
        &mut t,
        me,
        "Ray",
        "RayCast2D",
        &[("target_position", Variant::Vec2(v(200.0, 0.0)))],
    );
    let glass = add(
        &mut t,
        root,
        "Glass",
        "StaticBody2D",
        &[at(60.0, 0.0), ("collision_layer", Variant::Int(2))],
    );
    add(&mut t, root, "Wall", "StaticBody2D", &[at(150.0, 0.0)]);
    let mut g = run(t);
    go(&mut g, 1);
    let seen = |g: &Game| g.tree().property(ray, "collider").cloned();
    assert_eq!(seen(&g), Some(Variant::Str("Wall".into())));
    let p = vec_of(&g, ray, "collision_point");
    assert!((p - v(134.0, 0.0)).length() < 0.05, "{p:?}");
    g.tree_mut()
        .set_property(glass, "collision_layer", Variant::Int(3))
        .unwrap();
    go(&mut g, 1);
    assert_eq!(seen(&g), Some(Variant::Str("Glass".into())));
    // Turned away, or off, it sees nothing.
    g.tree_mut()
        .set_property(me, "rotation", Variant::Float(1.5))
        .unwrap();
    go(&mut g, 1);
    assert_eq!(seen(&g), Some(Variant::Nil));
    assert_eq!(
        g.tree().property(ray, "colliding"),
        Some(&Variant::Bool(false))
    );
}

#[test]
fn a_ray_meets_what_it_starts_in_only_when_asked_to() {
    let mut t = world();
    let root = t.root();
    let to = ("target_position", Variant::Vec2(v(200.0, 0.0)));
    let ray = add(&mut t, root, "Ray", "RayCast2D", &[to]);
    add(&mut t, root, "Fog", "StaticBody2D", &[at(5.0, 0.0)]);
    add(&mut t, root, "Wall", "StaticBody2D", &[at(150.0, 0.0)]);
    let mut g = run(t);
    go(&mut g, 1);
    let seen = |g: &Game| g.tree().property(ray, "collider").cloned();
    assert_eq!(seen(&g), Some(Variant::Str("Wall".into())));
    g.tree_mut()
        .set_property(ray, "hit_from_inside", Variant::Bool(true))
        .unwrap();
    go(&mut g, 1);
    assert_eq!(seen(&g), Some(Variant::Str("Fog".into())));
    assert_eq!(vec_of(&g, ray, "collision_point"), Vec2::ZERO);
    assert_eq!(vec_of(&g, ray, "collision_normal"), Vec2::ZERO);
}

#[test]
fn a_ray_sees_areas_only_when_asked_to() {
    let mut t = world();
    let root = t.root();
    let ray = add(
        &mut t,
        root,
        "Ray",
        "RayCast2D",
        &[("target_position", Variant::Vec2(v(200.0, 0.0)))],
    );
    add(&mut t, root, "Water", "Area2D", &[at(60.0, 0.0)]);
    add(&mut t, root, "Wall", "StaticBody2D", &[at(150.0, 0.0)]);
    let mut g = run(t);
    go(&mut g, 1);
    let seen = |g: &Game| g.tree().property(ray, "collider").cloned();
    let set = |g: &mut Game, key: &str, on: bool| {
        g.tree_mut()
            .set_property(ray, key, Variant::Bool(on))
            .unwrap();
        go(g, 1);
    };
    assert_eq!(seen(&g), Some(Variant::Str("Wall".into())));
    set(&mut g, "collide_with_areas", true);
    assert_eq!(seen(&g), Some(Variant::Str("Water".into())));
    set(&mut g, "collide_with_bodies", false);
    assert_eq!(seen(&g), Some(Variant::Str("Water".into())));
    set(&mut g, "collide_with_areas", false);
    assert_eq!(seen(&g), Some(Variant::Nil));
}

#[test]
fn a_body_that_watches_hears_what_it_touches() {
    let mut t = world();
    let root = t.root();
    add(
        &mut t,
        root,
        "Floor",
        "StaticBody2D",
        &[at(0.0, 100.0), size(400.0, 20.0)],
    );
    let ball = add(
        &mut t,
        root,
        "Ball",
        "RigidBody2D",
        &[
            ("contact_monitor", Variant::Bool(true)),
            text_of(
                "script",
                "fn _entered(p) { print(\"in \" + p) }\nfn _exited(p) { print(\"out \" + p) }",
            ),
        ],
    );
    let mut g = run(t);
    go(&mut g, 90);
    assert_eq!(g.log(), ["in Floor"]);
    assert_eq!(num_of(&g, ball, "contact_count"), 1.0);
    g.tree_mut()
        .set_property(ball, "position", Variant::Vec2(v(0.0, -200.0)))
        .unwrap();
    go(&mut g, 3);
    assert_eq!(g.log(), ["in Floor", "out Floor"]);
}

#[test]
fn a_script_pushes_and_the_mass_counts() {
    let mut t = world();
    let root = t.root();
    t.set_property(root, "gravity", Variant::Vec2(Vec2::ZERO))
        .unwrap();
    let light = add(&mut t, root, "Light", "RigidBody2D", &[]);
    let heavy = add(
        &mut t,
        root,
        "Heavy",
        "RigidBody2D",
        &[at(0.0, 300.0), ("mass", Variant::Float(10.0))],
    );
    add(
        &mut t,
        root,
        "Hand",
        "Node2D",
        &[text_of(
            "script",
            "fn _ready() {\n\
             apply_impulse(\"/Light\", vec2(100, 0))\n\
             apply_impulse(\"/Heavy\", vec2(100, 0), vec2(0, -16))\n}",
        )],
    );
    let mut g = run(t);
    go(&mut g, 1);
    assert!((vec_of(&g, light, "velocity") - v(100.0, 0.0)).length() < 0.1);
    assert!((vec_of(&g, heavy, "velocity") - v(10.0, 0.0)).length() < 0.1);
    assert_eq!(num_of(&g, light, "angular_velocity"), 0.0);
    assert!(num_of(&g, heavy, "angular_velocity") > 0.1);
}

#[test]
fn a_frozen_body_waits_and_a_belt_carries() {
    let mut t = world();
    let root = t.root();
    add(
        &mut t,
        root,
        "Belt",
        "StaticBody2D",
        &[
            at(0.0, 26.0),
            size(2000.0, 20.0),
            ("constant_linear_velocity", Variant::Vec2(v(50.0, 0.0))),
        ],
    );
    let b = add(
        &mut t,
        root,
        "Box",
        "RigidBody2D",
        &[at(0.0, 0.0), ("freeze", Variant::Bool(true))],
    );
    let mut g = run(t);
    go(&mut g, 30);
    assert_eq!(vec_of(&g, b, "position"), Vec2::ZERO);
    g.tree_mut()
        .set_property(b, "freeze", Variant::Bool(false))
        .unwrap();
    go(&mut g, 120);
    let speed = vec_of(&g, b, "velocity");
    assert!((speed.x - 50.0).abs() < 1.0, "{speed:?}");
}

#[test]
fn an_area_reaches_as_far_as_its_turned_shapes_on_its_layers() {
    let mut t = world();
    let root = t.root();
    let area = add(
        &mut t,
        root,
        "Zone",
        "Area2D",
        &[
            size(100.0, 4.0),
            ("rotation", Variant::Float(std::f64::consts::FRAC_PI_4)),
        ],
    );
    let near = add(
        &mut t,
        root,
        "Near",
        "StaticBody2D",
        &[at(33.0, 33.0), size(4.0, 4.0)],
    );
    // Within the box around the leaning zone and outside the zone itself.
    add(
        &mut t,
        root,
        "Beside",
        "StaticBody2D",
        &[at(30.0, -30.0), size(4.0, 4.0)],
    );
    let mut g = run(t);
    go(&mut g, 1);
    assert_eq!(
        g.tree().property(area, "overlapping"),
        Some(&Variant::Array(vec![Variant::Str("Near".into())]))
    );
    g.tree_mut()
        .set_property(near, "collision_layer", Variant::Int(4))
        .unwrap();
    go(&mut g, 1);
    assert_eq!(num_of(&g, area, "overlap_count"), 0.0);
}

#[test]
fn a_function_for_bodies_on_the_wrong_node_only_stops_its_script() {
    for call in [
        "move_and_slide()",
        "move_and_collide(vec2(1, 0))",
        "apply_impulse(\"/Nobody\", vec2(1, 0))",
        "apply_impulse(\".\", vec2(1, 0))",
        "ray(1, 2)",
    ] {
        let mut t = world();
        let root = t.root();
        let script = format!("fn _ready() {{ {call} }}");
        add(&mut t, root, "N", "Node2D", &[text_of("script", &script)]);
        let mut g = run(t);
        g.update(1.0 / 60.0);
        assert_eq!(g.failures().len(), 1, "{call}");
    }
}

#[test]
fn physics_goes_at_its_own_pace() {
    let mut t = world();
    let root = t.root();
    let n = add(
        &mut t,
        root,
        "N",
        "Node2D",
        &[
            ("steps", Variant::Int(0)),
            text_of(
                "script",
                "fn _physics_process(d) { set(\".\", \"steps\", get(\".\", \"steps\") + 1) }",
            ),
        ],
    );
    let mut g = run(t);
    for _ in 0..240 {
        g.update(1.0 / 240.0);
    }
    assert_eq!(num_of(&g, n, "steps"), 60.0);
    for _ in 0..30 {
        g.update(1.0 / 30.0);
    }
    assert_eq!(num_of(&g, n, "steps"), 120.0);
}

#[test]
fn a_script_reads_what_the_scene_leaves_to_the_class() {
    let mut t = world();
    let root = t.root();
    let script = "fn _ready() {\n\
                  print(get(\"../Body\", \"mass\"))\n\
                  print(get(\"../Body\", \"nothing\"))\n}";
    add(&mut t, root, "Body", "RigidBody2D", &[]);
    add(&mut t, root, "Asks", "Node", &[text_of("script", script)]);
    let mut g = run(t);
    go(&mut g, 1);
    assert_eq!(g.log(), ["1", "nil"]);
}

#[test]
fn an_area_changes_how_a_body_inside_it_falls() {
    let fall = |mode: i64, strength: f64| {
        let mut t = world();
        let root = t.root();
        add(
            &mut t,
            root,
            "Water",
            "Area2D",
            &[
                size(4000.0, 4000.0),
                ("gravity_space_override", Variant::Int(mode)),
                ("gravity", Variant::Float(strength)),
            ],
        );
        let ball = add(&mut t, root, "Ball", "RigidBody2D", &[size(10.0, 10.0)]);
        let mut g = run(t);
        go(&mut g, 60);
        match g.tree().property(ball, "position") {
            Some(Variant::Vec2(p)) => p.y,
            _ => 0.0,
        }
    };
    let normal = fall(0, 980.0);
    assert!(fall(3, 0.0) < normal * 0.1, "{} {normal}", fall(3, 0.0));
    assert!(fall(1, 980.0) > normal * 1.7);
    assert!(fall(3, -980.0) < 0.0);
}

#[test]
fn an_area_can_pull_bodies_towards_a_point() {
    let mut t = world();
    let root = t.root();
    add(
        &mut t,
        root,
        "Planet",
        "Area2D",
        &[
            size(4000.0, 4000.0),
            ("gravity_space_override", Variant::Int(3)),
            ("gravity_point", Variant::Bool(true)),
            ("gravity_point_center", Variant::Vec2(Vec2::new(300.0, 0.0))),
        ],
    );
    let ball = add(&mut t, root, "Ball", "RigidBody2D", &[size(10.0, 10.0)]);
    let mut g = run(t);
    go(&mut g, 30);
    let Some(Variant::Vec2(p)) = g.tree().property(ball, "position") else {
        panic!("no position");
    };
    // The first step still falls, before the area has looked.
    assert!(p.x > 50.0 && p.y.abs() < p.x * 0.1, "{p:?}");
}

#[test]
fn an_area_slows_the_bodies_inside_it() {
    let fall = |mode: i64| {
        let mut t = world();
        let root = t.root();
        add(
            &mut t,
            root,
            "Honey",
            "Area2D",
            &[
                size(4000.0, 4000.0),
                ("linear_damp_space_override", Variant::Int(mode)),
                ("linear_damp", Variant::Float(10.0)),
            ],
        );
        let ball = add(&mut t, root, "Ball", "RigidBody2D", &[size(10.0, 10.0)]);
        let mut g = run(t);
        go(&mut g, 60);
        match g.tree().property(ball, "position") {
            Some(Variant::Vec2(p)) => p.y,
            _ => 0.0,
        }
    };
    let (free, slowed) = (fall(0), fall(1));
    assert!(slowed > 0.0 && slowed < free * 0.4, "{slowed} {free}");
}

#[test]
fn what_lies_still_falls_asleep_and_a_script_can_wake_it() {
    let mut t = world();
    let root = t.root();
    let floor = [at(0.0, 100.0), size(400.0, 20.0)];
    let floor = add(&mut t, root, "Floor", "StaticBody2D", &floor);
    let watch = (
        "script",
        Variant::Str("fn _exited(p) { print(\"out \" + p) }".into()),
    );
    let set = [
        at(0.0, 70.0),
        size(32.0, 32.0),
        ("contact_monitor", Variant::Bool(true)),
        watch,
    ];
    let a = add(&mut t, root, "A", "RigidBody2D", &set);
    let set = [
        at(100.0, 70.0),
        size(32.0, 32.0),
        ("can_sleep", Variant::Bool(false)),
    ];
    let b = add(&mut t, root, "B", "RigidBody2D", &set);
    let set = [
        at(-100.0, -300.0),
        size(32.0, 32.0),
        ("sleeping", Variant::Bool(true)),
    ];
    let c = add(&mut t, root, "C", "RigidBody2D", &set);
    let mut g = run(t);
    let asleep = |g: &Game, h| g.tree().property(h, "sleeping") == Some(&Variant::Bool(true));
    go(&mut g, 180);
    assert!(asleep(&g, a) && !asleep(&g, b) && asleep(&g, c));
    // Still touching the floor, and hanging where the scene put it.
    assert_eq!(num_of(&g, a, "contact_count"), 1.0);
    assert!(g.log().is_empty());
    assert_eq!(vec_of(&g, c, "position"), v(-100.0, -300.0));
    assert_eq!(vec_of(&g, a, "velocity"), Vec2::ZERO);

    let set = |g: &mut Game, h, key: &str, value| {
        g.tree_mut().set_property(h, key, value).unwrap();
    };
    set(&mut g, c, "sleeping", Variant::Bool(false));
    set(&mut g, a, "velocity", Variant::Vec2(v(0.0, -300.0)));
    go(&mut g, 10);
    assert!(!asleep(&g, a) && !asleep(&g, c));
    assert!(vec_of(&g, a, "position").y < 50.0);
    assert!(vec_of(&g, c, "position").y > -300.0);
    go(&mut g, 240);
    assert!(asleep(&g, a) && asleep(&g, c));
    // Growing wakes it, and so does losing the floor.
    set(&mut g, a, "size", Variant::Vec2(v(40.0, 40.0)));
    go(&mut g, 2);
    assert!(!asleep(&g, a));
    go(&mut g, 240);
    assert!(asleep(&g, a));
    set(&mut g, floor, "position", Variant::Vec2(v(0.0, 900.0)));
    go(&mut g, 30);
    assert!(!asleep(&g, a) && vec_of(&g, a, "position").y > 150.0);
}

#[test]
fn a_flat_body_turns_around_the_centre_it_is_given() {
    let spun = |custom: i64| {
        let mut t = world();
        let root = t.root();
        t.set_property(root, "gravity", Variant::Vec2(Vec2::ZERO))
            .unwrap();
        let hammer = [
            ("center_of_mass_mode", Variant::Int(custom)),
            ("center_of_mass", Variant::Vec2(v(40.0, 0.0))),
            ("angular_velocity", Variant::Float(std::f64::consts::PI)),
        ];
        let hammer = add(&mut t, root, "Hammer", "RigidBody2D", &hammer);
        let mut g = run(t);
        go(&mut g, 60);
        vec_of(&g, hammer, "position")
    };
    // Half a turn around a point 40 to its right leaves it 80 to the right.
    assert!((spun(1) - v(80.0, 0.0)).length() < 2.0, "{:?}", spun(1));
    assert!(spun(0).length() < 0.1);
}
