use super::*;
use orbe_input::Input;

fn scene(script: &str) -> SceneTree {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    t.set_property(root, "script", Variant::Str(script.into()))
        .unwrap();
    t.set_property(root, "position", Variant::Vec2(Vec2::new(0.0, 0.0)))
        .unwrap();
    t
}

#[test]
fn ready_runs_once_then_process_every_update() {
    let t = scene(
        "let n = 0\nfn _ready() { print(\"ready\") }\n\
         fn _process(dt) { n += 1\n set(\".\", \"frames\", n) }",
    );
    let mut g = Game::new(t, InputMap::new());
    g.update(0.5);
    g.update(0.5);
    assert_eq!(g.log(), ["ready"]);
    let root = g.tree().root();
    assert_eq!(g.tree().property(root, "frames"), Some(&Variant::Int(2)));
    assert_eq!(g.time(), 1.0);
}

#[test]
fn scripts_move_nodes_from_input() {
    let mut map = InputMap::new();
    map.bind("right", Input::Key(1)).unwrap();
    map.bind("left", Input::Key(2)).unwrap();
    let t = scene(
        "fn _process(dt) {\n let p = get(\".\", \"position\")\n \
         set(\".\", \"position\", p + vec2(axis(\"left\", \"right\") * 100 * dt, 0))\n}",
    );
    let mut g = Game::new(t, map);
    g.handle(Event::Button {
        input: Input::Key(1),
        down: true,
    });
    g.update(0.5);
    g.update(0.5);
    let root = g.tree().root();
    assert_eq!(
        g.tree().property(root, "position"),
        Some(&Variant::Vec2(Vec2::new(100.0, 0.0)))
    );
    g.handle(Event::Button {
        input: Input::Key(1),
        down: false,
    });
    g.update(1.0);
    assert_eq!(
        g.tree().property(root, "position"),
        Some(&Variant::Vec2(Vec2::new(100.0, 0.0)))
    );
}

#[test]
fn just_pressed_lasts_one_update() {
    let mut map = InputMap::new();
    map.bind("jump", Input::Key(9)).unwrap();
    let t = scene("fn _process(dt) { if just_pressed(\"jump\") { print(\"jump\") } }");
    let mut g = Game::new(t, map);
    g.handle(Event::Button {
        input: Input::Key(9),
        down: true,
    });
    g.update(0.1);
    g.update(0.1);
    assert_eq!(g.log(), ["jump"]);
}

#[test]
fn failing_and_broken_scripts_are_contained() {
    let mut t = scene("fn _process(dt) { print(\"ok\") }");
    let root = t.root();
    let bad = t.add_child(root, "Bad", "Node").unwrap();
    t.set_property(
        bad,
        "script",
        Variant::Str("fn _process(dt) { 1 / 0 }".into()),
    )
    .unwrap();
    let broken = t.add_child(root, "Broken", "Node").unwrap();
    t.set_property(broken, "script", Variant::Str("let = ".into()))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    assert_eq!(g.script_count(), 2);
    g.update(0.1);
    g.update(0.1);
    assert_eq!(g.script_count(), 1);
    assert_eq!(g.log(), ["ok", "ok"]);
    assert_eq!(g.failures().len(), 2);
    assert!(g.failures().iter().any(|f| f.node == "Bad"));
}

#[test]
fn hostile_calls_and_time_do_not_panic() {
    let t = scene("fn _process(dt) {\n print(get(1, 2))\n }\n");
    let mut g = Game::new(t, InputMap::new());
    g.update(f64::NAN);
    assert_eq!(g.time(), 0.0);
    assert_eq!(g.failures().len(), 1);
    let t = scene("fn _process(dt) { set(\"Nope\", \"x\", 1) }");
    let mut g = Game::new(t, InputMap::new());
    g.update(-5.0);
    assert!(g.failures()[0].error.message.contains("no node"));
    // A script whose node was removed stops quietly.
    let mut t = scene("");
    let root = t.root();
    let c = t.add_child(root, "C", "Node").unwrap();
    t.set_property(c, "script", Variant::Str("fn _process(dt) { }".into()))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.tree_mut().remove(c).unwrap();
    g.update(0.1);
    assert_eq!(g.script_count(), 1);
}

#[test]
fn the_log_is_bounded() {
    let t = scene("fn _process(dt) { for i in range(50) { print(i) } }");
    let mut g = Game::new(t, InputMap::new());
    for _ in 0..40 {
        g.update(0.1);
    }
    assert_eq!(g.log().len(), MAX_LOG_LINES);
}

fn body(t: &mut SceneTree, name: &str, kind: &str, pos: Vec2) -> Handle<Node> {
    let root = t.root();
    let h = t.add_child(root, name, kind).unwrap();
    t.set_property(h, "position", Variant::Vec2(pos)).unwrap();
    h
}

fn position(g: &Game, h: Handle<Node>) -> Vec2 {
    match g.tree().property(h, "position") {
        Some(Variant::Vec2(v)) => *v,
        other => panic!("no position: {other:?}"),
    }
}

#[test]
fn a_ball_falls_and_rests_on_the_floor() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let ball = body(&mut t, "Ball", "RigidBody2D", Vec2::new(0.0, 0.0));
    t.set_property(ball, "shape", Variant::Str("circle".into()))
        .unwrap();
    t.set_property(ball, "radius", Variant::Float(10.0))
        .unwrap();
    let floor = body(&mut t, "Floor", "StaticBody2D", Vec2::new(0.0, 200.0));
    t.set_property(floor, "size", Variant::Vec2(Vec2::new(400.0, 20.0)))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    assert_eq!(g.body_count(), 2);
    for _ in 0..240 {
        g.update(1.0 / 60.0);
    }
    let p = position(&g, ball);
    assert!(
        (p.y - 180.0).abs() < 1.0,
        "ball rests on the floor, y = {}",
        p.y
    );
    assert_eq!(position(&g, floor), Vec2::new(0.0, 200.0));
}

#[test]
fn scripts_can_set_a_bodys_velocity() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let ball = body(&mut t, "Ball", "RigidBody2D", Vec2::new(0.0, 0.0));
    let root = t.root();
    t.set_property(root, "gravity", Variant::Vec2(Vec2::ZERO))
        .unwrap();
    t.set_property(
        ball,
        "script",
        Variant::Str("fn _ready() { set(\".\", \"velocity\", vec2(60, 0)) }".into()),
    )
    .unwrap();
    let mut g = Game::new(t, InputMap::new());
    for _ in 0..60 {
        g.update(1.0 / 60.0);
    }
    let p = position(&g, ball);
    assert!(
        (p.x - 60.0).abs() < 2.0,
        "moved one second at 60 px/s, x = {}",
        p.x
    );
}

#[test]
fn invalid_bodies_are_reported_and_removed_nodes_leave_the_world() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let bad = body(&mut t, "Bad", "RigidBody2D", Vec2::new(0.0, 0.0));
    t.set_property(bad, "size", Variant::Vec2(Vec2::new(-1.0, 4.0)))
        .unwrap();
    let good = body(&mut t, "Good", "RigidBody2D", Vec2::new(0.0, 0.0));
    let mut g = Game::new(t, InputMap::new());
    assert_eq!(g.body_count(), 1);
    assert_eq!(g.physics_problems().len(), 1);
    g.tree_mut().remove(good).unwrap();
    g.update(1.0 / 60.0);
    assert_eq!(g.body_count(), 0);
}

#[test]
fn hostile_time_never_breaks_the_physics() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let b = body(&mut t, "B", "RigidBody2D", Vec2::new(0.0, 0.0));
    let mut g = Game::new(t, InputMap::new());
    g.update(f64::NAN);
    g.update(f64::INFINITY);
    g.update(1.0e9);
    assert!(position(&g, b).y.is_finite());
}

#[test]
fn animations_move_nodes_before_scripts_and_finish() {
    use orbe_anim::{Animation, Interpolation, Key, Track};
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    t.set_property(root, "x", Variant::Float(0.0)).unwrap();
    let mut anim = Animation::new("slide", 1.0, false).unwrap();
    anim.add_track(
        Track::new(
            ".",
            "x",
            Interpolation::Linear,
            vec![
                Key {
                    time: 0.0,
                    value: Variant::Float(0.0),
                },
                Key {
                    time: 1.0,
                    value: Variant::Float(10.0),
                },
            ],
        )
        .unwrap(),
    )
    .unwrap();
    let mut g = Game::new(t, InputMap::new());
    assert!(g.play_animation(root, anim));
    g.update(0.5);
    assert_eq!(g.tree().property(root, "x"), Some(&Variant::Float(5.0)));
    assert_eq!(g.animation_count(), 1);
    g.update(0.5);
    g.update(0.5);
    assert_eq!(g.tree().property(root, "x"), Some(&Variant::Float(10.0)));
    assert_eq!(g.animation_count(), 0);
}
