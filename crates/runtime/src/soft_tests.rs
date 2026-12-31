// SPDX-License-Identifier: MIT
//! Cloth and jelly as a scene uses them.

use super::*;
use orbe_math::Vec3;

fn v(x: f32, y: f32, z: f32) -> Variant {
    Variant::Vec3(Vec3::new(x, y, z))
}

fn text(s: &str) -> Variant {
    Variant::Str(s.into())
}

fn num(n: f64) -> Variant {
    Variant::Float(n)
}

/// A level sheet two metres wide of eight squares each way, as a renderer would hand it out.
fn sheet() -> Vec<[Vec3; 3]> {
    let at = |x: i32, z: i32| Vec3::new(x as f32 * 0.25 - 1.0, 0.0, z as f32 * 0.25 - 1.0);
    (0..64)
        .map(|i| (i % 8, i / 8))
        .flat_map(|(x, z)| {
            let [a, b, c, d] = [at(x, z), at(x, z + 1), at(x + 1, z + 1), at(x + 1, z)];
            [[a, b, c], [a, c, d]]
        })
        .collect()
}

fn game(set: &[(&str, Variant)], more: impl Fn(&mut SceneTree)) -> (Game, Handle<Node>) {
    let mut t = SceneTree::new("Root", "Node3D").unwrap();
    let h = t.add_child(t.root(), "Cloth", "SoftBody3D").unwrap();
    for (k, value) in set {
        t.set_property(h, k, value.clone()).unwrap();
    }
    more(&mut t);
    let mut g = Game::new(t, InputMap::new());
    g.set_shaper(Box::new(|tree, h| match tree.node(h).map(|n| n.kind()) {
        Some("SoftBody3D") => sheet(),
        _ => Vec::new(),
    }));
    (g, h)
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

fn points(g: &Game, h: Handle<Node>) -> Vec<Vec3> {
    let Some(Variant::Array(all)) = g.tree().property(h, "soft_points") else {
        panic!("no points");
    };
    let point = |p: &Variant| match p {
        Variant::Vec3(p) => *p,
        other => panic!("{other:?}"),
    };
    all.iter().map(point).collect()
}

fn heights(g: &Game, h: Handle<Node>) -> (f32, f32) {
    let all = points(g, h);
    let y = all.iter().map(|p| p.y);
    (
        y.clone().fold(f32::MAX, f32::min),
        y.fold(f32::MIN, f32::max),
    )
}

/// How many points are still where they were.
fn still(g: &Game, h: Handle<Node>, high: f32) -> usize {
    let there = |p: &&Vec3| (p.y - high).abs() < 1e-5;
    points(g, h).iter().filter(there).count()
}

#[test]
fn what_holds_a_cloth_is_what_its_pins_say() {
    for (pins, count) in [
        ("none", 0),
        ("top", 9),
        ("top_corners", 2),
        ("corners", 4),
        ("border", 32),
    ] {
        let (mut g, h) = game(
            &[("position", v(0.0, 5.0, 0.0)), ("pins", text(pins))],
            |_| {},
        );
        go(&mut g, 60);
        assert_eq!(points(&g, h).len(), 81);
        assert_eq!(still(&g, h, 5.0), count, "{pins}");
    }
    // A flag flies from the side of its pole, however it was stood up.
    for (pins, side) in [("left", -1.0), ("right", 1.0)] {
        for turn in [90.0_f32, -90.0] {
            let set = [
                ("rotation", v(turn.to_radians(), 0.0, 0.0)),
                ("pins", text(pins)),
            ];
            let (mut g, h) = game(&set, |_| {});
            go(&mut g, 60);
            let on_pole = |p: &&Vec3| (p.x - side).abs() < 1e-5;
            assert_eq!(points(&g, h).iter().filter(on_pole).count(), 9, "{pins}");
        }
    }
    // Standing up, what is held is what is up, whichever way it was turned.
    for turn in [90.0_f32, -90.0] {
        let set = [
            ("position", v(0.0, 5.0, 0.0)),
            ("rotation", v(turn.to_radians(), 0.0, 0.0)),
            ("pins", text("top")),
        ];
        let (mut g, h) = game(&set, |_| {});
        go(&mut g, 120);
        assert_eq!(still(&g, h, 6.0), 9, "{turn}");
        let (low, _) = heights(&g, h);
        assert!((3.8..4.1).contains(&low), "{low}");
    }
}

#[test]
fn a_held_cloth_follows_its_node_and_a_loose_one_is_carried_by_it() {
    // Led there little by little, or put there at once.
    for (pins, step, steps) in [("top", 0.05, 60), ("top", 3.0, 1), ("none", 0.05, 60)] {
        let set = [
            ("position", v(0.0, 5.0, 0.0)),
            ("pins", text(pins)),
            ("damping_coefficient", num(0.05)),
        ];
        let (mut g, h) = game(&set, |_| {});
        go(&mut g, 30);
        for i in 1..=steps {
            let before = points(&g, h)[80];
            g.tree_mut()
                .set_property(h, "position", v(step * i as f32, 5.0, 0.0))
                .unwrap();
            go(&mut g, 1);
            let after = points(&g, h)[80];
            if steps == 1 {
                assert!((after.x - before.x - step).abs() < 0.1, "{pins} {step}");
            }
        }
        go(&mut g, 240);
        let x = points(&g, h).iter().map(|p| p.x).sum::<f32>() / 81.0;
        assert!((x - 3.0).abs() < 0.05, "{pins} {step} {x}");
    }
}

#[test]
fn a_cloth_lies_on_the_floor_and_a_push_lifts_it() {
    let floor = |t: &mut SceneTree| {
        let f = t.add_child(t.root(), "Floor", "StaticBody3D").unwrap();
        t.set_property(f, "size", v(20.0, 1.0, 20.0)).unwrap();
        t.set_property(f, "position", v(0.0, -0.5, 0.0)).unwrap();
        let s = t.add_child(t.root(), "Hand", "Node").unwrap();
        let code = "fn hit() {\n apply_impulse(\"../Cloth\", vec3(0, 6, 0))\n}\nfn _process(dt) {\n if get(\"../Hand\", \"go\") {\n set(\"../Hand\", \"go\", false)\n hit()\n }\n}";
        t.set_property(s, "script", Variant::Str(code.into()))
            .unwrap();
        t.set_property(s, "go", Variant::Bool(false)).unwrap();
    };
    let (mut g, h) = game(&[("position", v(0.0, 1.0, 0.0))], floor);
    go(&mut g, 180);
    let (low, high) = heights(&g, h);
    assert!(low > 0.0 && high < 0.06, "{low} {high}");
    let hand = g.tree().find(g.tree().root(), "Hand").unwrap();
    g.tree_mut()
        .set_property(hand, "go", Variant::Bool(true))
        .unwrap();
    go(&mut g, 20);
    assert!(heights(&g, h).0 > 0.5, "{:?}", heights(&g, h));
    // Of another shape, it starts again where its node is.
    g.tree_mut()
        .set_property(h, "detail", Variant::Int(3))
        .unwrap();
    go(&mut g, 1);
    assert!((heights(&g, h).0 - 1.0).abs() < 0.01);
}

#[test]
fn a_trampoline_holds_a_box_up_unless_it_is_told_to_ignore_it() {
    for ignored in [false, true] {
        let set = [
            ("position", v(0.0, 2.0, 0.0)),
            ("pins", text("border")),
            ("damping_coefficient", num(0.05)),
            (
                "parent_collision_ignore",
                text(if ignored { "../Box" } else { "" }),
            ),
        ];
        let (mut g, _) = game(&set, |t| {
            let b = t.add_child(t.root(), "Box", "RigidBody3D").unwrap();
            t.set_property(b, "size", v(0.5, 0.5, 0.5)).unwrap();
            t.set_property(b, "position", v(0.05, 2.6, 0.0)).unwrap();
        });
        go(&mut g, 300);
        let b = g.tree().find(g.tree().root(), "Box").unwrap();
        let Some(Variant::Vec3(p)) = g.tree().property(b, "position") else {
            panic!()
        };
        assert_eq!(p.y < 1.0, ignored, "{p:?}");
    }
}

#[test]
fn a_mesh_that_makes_no_soft_body_says_so_once() {
    let mut t = SceneTree::new("Root", "Node3D").unwrap();
    t.add_child(t.root(), "Cloth", "SoftBody3D").unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.set_shaper(Box::new(|_, _| vec![[Vec3::ZERO; 3]]));
    for _ in 0..5 {
        g.update(1.0 / 60.0);
    }
    assert_eq!(g.physics_problems().len(), 1, "{:?}", g.physics_problems());
}
