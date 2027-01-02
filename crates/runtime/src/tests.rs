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
fn the_lowest_priority_goes_first() {
    let mut t = scene("fn _process(dt) { print(\"root\") }");
    let root = t.root();
    for (name, priority) in [("A", 5), ("B", 0), ("C", -1)] {
        let h = t.add_child(root, name, "Node").unwrap();
        let script = format!("fn _process(dt) {{ print(\"{name}\") }}");
        t.set_property(h, "script", Variant::Str(script)).unwrap();
        t.set_property(h, "process_priority", Variant::Int(priority))
            .unwrap();
    }
    let mut game = Game::new(t, InputMap::new());
    game.update(0.016);
    let said = |game: &Game| {
        game.log()
            .iter()
            .rev()
            .take(4)
            .rev()
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(said(&game), ["C", "root", "B", "A"]);
    for name in ["A", "C"] {
        let h = game.tree().find(game.tree().root(), name).unwrap();
        let _ = game
            .tree_mut()
            .set_property(h, "process_priority", Variant::Int(0));
    }
    game.update(0.016);
    assert_eq!(said(&game), ["root", "A", "B", "C"]);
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

fn with_player(props: &[(&str, Variant)]) -> (SceneTree, Handle<Node>) {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let p = t.add_child(root, "Boom", "AudioStreamPlayer").unwrap();
    for (key, value) in props {
        t.set_property(p, key, value.clone()).unwrap();
    }
    (t, p)
}

#[test]
fn an_autoplay_player_asks_for_its_sound_once_when_the_game_starts() {
    let (t, p) = with_player(&[
        ("stream", Variant::Str("res://boom.wav".into())),
        ("autoplay", Variant::Bool(true)),
        ("volume", Variant::Float(0.5)),
        ("loop", Variant::Bool(true)),
    ]);
    let mut g = Game::new(t, InputMap::new());
    assert!(
        g.take_sounds().is_empty(),
        "nothing before the first update"
    );
    g.update(0.016);
    let sounds = g.take_sounds();
    assert_eq!(
        sounds,
        [SoundRequest {
            voice: 0,
            node: "Boom".into(),
            stream: "res://boom.wav".into(),
            heard: Heard {
                volume: 0.5,
                ..Heard::default()
            },
            fade_in: 0.0,
            bus: String::new(),
            looping: true,
        }]
    );
    assert_eq!(g.tree().property(p, "playing"), Some(&Variant::Bool(false)));
    g.update(0.016);
    assert!(g.take_sounds().is_empty(), "it does not ask again");
}

#[test]
fn a_script_starts_a_sound_by_setting_playing_and_a_missing_stream_is_ignored() {
    let (mut t, _) = with_player(&[("stream", Variant::Str("boom.wav".into()))]);
    let root = t.root();
    t.set_property(
        root,
        "script",
        Variant::Str("fn _process(dt) { set(\"Boom\", \"playing\", true) }".into()),
    )
    .unwrap();
    let silent = t.add_child(root, "Silent", "AudioStreamPlayer").unwrap();
    t.set_property(silent, "playing", Variant::Bool(true))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.update(0.016);
    let sounds = g.take_sounds();
    assert_eq!(sounds.len(), 1, "{sounds:?}");
    assert_eq!(sounds[0].stream, "boom.wav");
    assert_eq!(sounds[0].heard.volume, 1.0);
    assert!(!sounds[0].looping);
}

#[test]
fn a_listener_that_never_listens_does_not_make_requests_pile_up() {
    let (t, p) = with_player(&[("stream", Variant::Str("boom.wav".into()))]);
    let mut g = Game::new(t, InputMap::new());
    for _ in 0..(MAX_PENDING * 2) {
        g.tree_mut()
            .set_property(p, "playing", Variant::Bool(true))
            .unwrap();
        g.update(0.016);
    }
    assert_eq!(g.take_sounds().len(), MAX_PENDING);
}

fn timer_scene(props: &[(&str, Variant)], script: Option<&str>) -> (SceneTree, Handle<Node>) {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let timer = t.add_child(root, "T", "Timer").unwrap();
    for (k, v) in props {
        t.set_property(timer, k, v.clone()).unwrap();
    }
    if let Some(src) = script {
        t.set_property(timer, "script", Variant::Str(src.into()))
            .unwrap();
    }
    (t, timer)
}

#[test]
fn a_timer_times_out_every_wait_and_calls_its_script() {
    let (t, timer) = timer_scene(
        &[
            ("wait_time", Variant::Float(0.5)),
            ("autostart", Variant::Bool(true)),
        ],
        Some("fn _timeout() { print(\"tick\") }"),
    );
    let mut g = Game::new(t, InputMap::new());
    for _ in 0..4 {
        g.update(0.25);
    }
    assert_eq!(g.log(), ["tick", "tick"]);
    assert_eq!(g.tree().property(timer, "timeouts"), Some(&Variant::Int(2)));
    assert_eq!(
        g.tree().property(timer, "running"),
        Some(&Variant::Bool(true))
    );
}

#[test]
fn a_one_shot_timer_stops_and_can_be_started_again() {
    let (t, timer) = timer_scene(
        &[
            ("wait_time", Variant::Float(1.0)),
            ("one_shot", Variant::Bool(true)),
            ("autostart", Variant::Bool(true)),
        ],
        None,
    );
    let mut g = Game::new(t, InputMap::new());
    g.update(1.5);
    assert_eq!(g.tree().property(timer, "timeouts"), Some(&Variant::Int(1)));
    assert_eq!(
        g.tree().property(timer, "running"),
        Some(&Variant::Bool(false))
    );
    g.update(5.0);
    assert_eq!(g.tree().property(timer, "timeouts"), Some(&Variant::Int(1)));
    g.tree_mut()
        .set_property(timer, "running", Variant::Bool(true))
        .unwrap();
    g.update(1.0);
    assert_eq!(g.tree().property(timer, "timeouts"), Some(&Variant::Int(2)));
}

#[test]
fn a_stopped_timer_does_nothing_and_hostile_waits_are_bounded() {
    let (t, timer) = timer_scene(&[("wait_time", Variant::Float(f64::NAN))], None);
    let mut g = Game::new(t, InputMap::new());
    g.update(10.0);
    assert_eq!(g.tree().property(timer, "timeouts"), None);
    // A tiny wait and a long frame report a bounded number of timeouts.
    for w in [0.0, -5.0, 1e-12] {
        let (t, timer) = timer_scene(
            &[
                ("wait_time", Variant::Float(w)),
                ("autostart", Variant::Bool(true)),
            ],
            None,
        );
        let mut g = Game::new(t, InputMap::new());
        g.update(1.0e6);
        let Some(Variant::Int(n)) = g.tree().property(timer, "timeouts") else {
            panic!("no timeouts for wait {w}");
        };
        assert!(
            *n >= 1 && *n <= i64::from(timers::MAX_FIRES_PER_UPDATE),
            "{w}: {n}"
        );
    }
}

fn area_at(
    t: &mut SceneTree,
    kind: &str,
    name: &str,
    at: (f32, f32),
    size: (f32, f32),
) -> Handle<Node> {
    let root = t.root();
    let h = t.add_child(root, name, kind).unwrap();
    t.set_property(h, "position", Variant::Vec2(Vec2::new(at.0, at.1)))
        .unwrap();
    t.set_property(h, "size", Variant::Vec2(Vec2::new(size.0, size.1)))
        .unwrap();
    h
}

#[test]
fn an_area_counts_what_overlaps_it_and_tells_its_script() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    t.set_property(t.root(), "gravity", Variant::Vec2(Vec2::ZERO))
        .unwrap();
    let area = area_at(&mut t, "Area2D", "Zone", (0.0, 0.0), (100.0, 100.0));
    t.set_property(
        area,
        "script",
        Variant::Str(
            "fn _entered(p) { print(\"in \" + p) }\nfn _exited(p) { print(\"out \" + p) }".into(),
        ),
    )
    .unwrap();
    let ball = area_at(&mut t, "RigidBody2D", "Ball", (300.0, 0.0), (20.0, 20.0));
    t.set_property(ball, "velocity", Variant::Vec2(Vec2::new(-200.0, 0.0)))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    assert_eq!(g.tree().property(area, "overlap_count"), None);
    for _ in 0..120 {
        g.update(1.0 / 60.0);
    }
    // After two seconds the ball has crossed the zone (at 200 per second) and is gone.
    assert_eq!(g.log(), ["in Ball", "out Ball"], "{:?}", g.log());
    assert_eq!(
        g.tree().property(area, "overlap_count"),
        Some(&Variant::Int(0))
    );
}

#[test]
fn overlap_shapes_and_hostile_areas() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let area = area_at(&mut t, "Area2D", "Zone", (0.0, 0.0), (10.0, 10.0));
    let near = area_at(&mut t, "StaticBody2D", "Near", (9.0, 0.0), (10.0, 10.0));
    // A circle just reaching the corner of the box counts; one just short does not.
    let ring = area_at(&mut t, "StaticBody2D", "Ring", (8.0, 8.0), (1.0, 1.0));
    t.set_property(ring, "shape", Variant::Str("circle".into()))
        .unwrap();
    t.set_property(ring, "radius", Variant::Float(4.2)).unwrap();
    let far = area_at(&mut t, "StaticBody2D", "Far", (500.0, 0.0), (10.0, 10.0));
    let bad = area_at(&mut t, "StaticBody2D", "Bad", (0.0, 0.0), (10.0, 10.0));
    t.set_property(bad, "position", Variant::Vec2(Vec2::new(f32::NAN, 0.0)))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.update(0.0);
    let Some(Variant::Array(list)) = g.tree().property(area, "overlapping") else {
        panic!("no list");
    };
    let names: Vec<String> = list.iter().map(|v| format!("{v:?}")).collect();
    assert_eq!(
        g.tree().property(area, "overlap_count"),
        Some(&Variant::Int(1)),
        "{names:?} (near {near:?}, far {far:?})"
    );
    // The ring at (8, 8) with radius 4.2 is 4.24 from the corner (5, 5)... it reaches only when bigger.
    g.tree_mut()
        .set_property(ring, "radius", Variant::Float(4.3))
        .unwrap();
    g.update(0.0);
    assert_eq!(
        g.tree().property(area, "overlap_count"),
        Some(&Variant::Int(2))
    );
    // Turning monitoring off silences it.
    g.tree_mut()
        .set_property(area, "monitoring", Variant::Bool(false))
        .unwrap();
    g.update(0.0);
    assert_eq!(
        g.tree().property(area, "overlap_count"),
        Some(&Variant::Int(0))
    );
}

fn click_scene() -> (SceneTree, Handle<Node>, Handle<Node>) {
    let mut t = SceneTree::new("Menu", "VBoxContainer").unwrap();
    let r = t.root();
    t.set_property(r, "size", Variant::Vec2(Vec2::new(200.0, 200.0)))
        .unwrap();
    let a = t.add_child(r, "Play", "Button").unwrap();
    t.set_property(a, "text", Variant::Str("Play".into()))
        .unwrap();
    t.set_property(
        a,
        "script",
        Variant::Str("fn _pressed() { print(\"play\") }".into()),
    )
    .unwrap();
    let b = t.add_child(r, "Sound", "CheckButton").unwrap();
    t.set_property(b, "text", Variant::Str("Sound".into()))
        .unwrap();
    t.set_property(
        b,
        "script",
        Variant::Str("fn _toggled(on) { print(on) }".into()),
    )
    .unwrap();
    (t, a, b)
}

fn mouse(g: &mut Game, x: f32, y: f32, down: Option<bool>) {
    g.handle(Event::MousePosition(Vec2::new(x, y)));
    if let Some(down) = down {
        g.handle(Event::Button {
            input: Input::MouseButton(0),
            down,
        });
    }
}

#[test]
fn a_click_inside_a_button_calls_its_pressed() {
    let (t, a, _) = click_scene();
    let mut g = Game::new(t, InputMap::new());
    mouse(&mut g, 10.0, 5.0, Some(true));
    g.update(0.016);
    assert_eq!(
        g.tree().property(a, "button_pressed"),
        Some(&Variant::Bool(true))
    );
    assert!(g.log().is_empty());
    mouse(&mut g, 10.0, 5.0, Some(false));
    g.update(0.016);
    assert_eq!(g.log(), ["play"]);
    assert_eq!(
        g.tree().property(a, "button_pressed"),
        Some(&Variant::Bool(false))
    );
}

#[test]
fn releasing_outside_or_pressing_a_disabled_button_does_nothing() {
    let (mut t, a, _) = click_scene();
    t.set_property(a, "disabled", Variant::Bool(true)).unwrap();
    let mut g = Game::new(t, InputMap::new());
    mouse(&mut g, 10.0, 5.0, Some(true));
    g.update(0.016);
    mouse(&mut g, 10.0, 5.0, Some(false));
    g.update(0.016);
    assert!(g.log().is_empty());
    g.tree_mut()
        .set_property(a, "disabled", Variant::Bool(false))
        .unwrap();
    mouse(&mut g, 10.0, 5.0, Some(true));
    g.update(0.016);
    mouse(&mut g, 150.0, 190.0, Some(false));
    g.update(0.016);
    assert!(g.log().is_empty());
    assert_eq!(
        g.tree().property(a, "button_pressed"),
        Some(&Variant::Bool(false))
    );
}

#[test]
fn a_toggle_button_flips_and_reports_its_state() {
    let (t, _, b) = click_scene();
    let mut g = Game::new(t, InputMap::new());
    // The second button sits below the first (its row is the text height plus padding, plus 4).
    let y = 40.0;
    for _ in 0..2 {
        mouse(&mut g, 10.0, y, Some(true));
        g.update(0.016);
        mouse(&mut g, 10.0, y, Some(false));
        g.update(0.016);
    }
    assert_eq!(g.log(), ["true", "false"]);
    assert_eq!(
        g.tree().property(b, "button_pressed"),
        Some(&Variant::Bool(false))
    );
    assert_eq!(g.tree().property(b, "hovered"), Some(&Variant::Bool(true)));
}

#[test]
fn a_button_in_a_hidden_node_cannot_be_clicked() {
    let (mut t, _, _) = click_scene();
    let r = t.root();
    t.set_property(r, "visible", Variant::Bool(false)).unwrap();
    let mut g = Game::new(t, InputMap::new());
    mouse(&mut g, 10.0, 5.0, Some(true));
    g.update(0.016);
    mouse(&mut g, 10.0, 5.0, Some(false));
    g.update(0.016);
    assert!(g.log().is_empty());
}

fn key_down(g: &mut Game, name: &str) {
    let code = orbe_input::key_code(name).unwrap();
    g.handle(Event::Button {
        input: Input::Key(code),
        down: true,
    });
    g.update(0.016);
    g.handle(Event::Button {
        input: Input::Key(code),
        down: false,
    });
    g.update(0.016);
}

#[test]
fn tab_moves_focus_and_enter_clicks_the_focused_button() {
    let (t, a, b) = click_scene();
    let mut g = Game::new(t, InputMap::new());
    let focused = |g: &Game, h| g.tree().property(h, "focused") == Some(&Variant::Bool(true));
    key_down(&mut g, "Tab");
    assert!(focused(&g, a) && !focused(&g, b));
    key_down(&mut g, "Enter");
    assert_eq!(g.log(), ["play"]);
    key_down(&mut g, "Tab");
    assert!(focused(&g, b) && !focused(&g, a));
    key_down(&mut g, "Space");
    assert_eq!(g.log(), ["play", "true"]);
    key_down(&mut g, "Tab");
    assert!(focused(&g, a), "focus wraps round");
    key_down(&mut g, "ArrowUp");
    assert!(focused(&g, b), "up goes back");
}

#[test]
fn disabled_buttons_and_focus_mode_zero_are_skipped_and_a_click_focuses() {
    let (mut t, a, b) = click_scene();
    t.set_property(a, "focus_mode", Variant::Int(0)).unwrap();
    let mut g = Game::new(t, InputMap::new());
    key_down(&mut g, "Tab");
    assert_eq!(g.tree().property(b, "focused"), Some(&Variant::Bool(true)));
    g.tree_mut()
        .set_property(b, "disabled", Variant::Bool(true))
        .unwrap();
    key_down(&mut g, "Enter");
    assert_eq!(g.tree().property(b, "focused"), Some(&Variant::Bool(false)));
    assert!(g.log().is_empty());
    g.tree_mut()
        .set_property(b, "disabled", Variant::Bool(false))
        .unwrap();
    g.tree_mut()
        .set_property(a, "focus_mode", Variant::Int(2))
        .unwrap();
    mouse(&mut g, 10.0, 5.0, Some(true));
    g.update(0.016);
    assert_eq!(g.tree().property(a, "focused"), Some(&Variant::Bool(true)));
}

#[test]
fn particles_stay_behind_an_emitter_that_moves() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let r = t.root();
    let ship = t.add_child(r, "Ship", "Node2D").unwrap();
    let p = t.add_child(ship, "Smoke", "CPUParticles2D").unwrap();
    t.set_property(p, "amount", Variant::Int(1)).unwrap();
    t.set_property(p, "gravity", Variant::Vec2(Vec2::ZERO))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.update(0.1);
    let away = Variant::Vec2(Vec2::new(300.0, 0.0));
    g.tree_mut().set_property(ship, "position", away).unwrap();
    g.update(0.1);
    let far = orbe_math::Mat4::from_translation(orbe_math::Vec3::new(300.0, 0.0, 0.0));
    let all = orbe_particles::live(g.tree(), p, &far, &Default::default());
    assert_eq!(all.len(), 1);
    assert!(all[0].position.x.abs() < 1.0e-3, "{:?}", all[0].position);
}

#[test]
fn an_emitter_runs_on_game_time_and_a_one_shot_ends() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let r = t.root();
    let p = t.add_child(r, "Sparks", "CPUParticles2D").unwrap();
    t.set_property(p, "amount", Variant::Int(6)).unwrap();
    t.set_property(p, "one_shot", Variant::Bool(true)).unwrap();
    t.set_property(p, "explosiveness", Variant::Float(1.0))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.update(0.5);
    assert_eq!(
        g.tree().property(p, "emitter_time"),
        Some(&Variant::Float(0.5))
    );
    assert_eq!(
        orbe_particles::live(g.tree(), p, &orbe_math::Mat4::IDENTITY, &Default::default()).len(),
        6
    );
    for _ in 0..20 {
        g.update(0.5);
    }
    assert_eq!(
        g.tree().property(p, "emitting"),
        Some(&Variant::Bool(false))
    );
    assert!(
        orbe_particles::live(g.tree(), p, &orbe_math::Mat4::IDENTITY, &Default::default())
            .is_empty()
    );
}

#[test]
fn an_agent_heads_for_the_corner_of_the_wall() {
    use std::collections::BTreeMap;
    let sq = |x0: f32, y0: f32, x1: f32, y1: f32| {
        Variant::Array(vec![
            Variant::Vec2(Vec2::new(x0, y0)),
            Variant::Vec2(Vec2::new(x1, y0)),
            Variant::Vec2(Vec2::new(x1, y1)),
            Variant::Vec2(Vec2::new(x0, y1)),
        ])
    };
    let mut poly = BTreeMap::new();
    poly.insert(
        "outlines".to_string(),
        Variant::Array(vec![sq(0.0, 0.0, 100.0, 100.0), sq(40.0, 30.0, 60.0, 70.0)]),
    );
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let region = t.add_child(root, "Region", "NavigationRegion2D").unwrap();
    t.set_property(region, "navigation_polygon", Variant::Dict(poly))
        .unwrap();
    let body = t.add_child(root, "Body", "Node2D").unwrap();
    t.set_property(body, "position", Variant::Vec2(Vec2::new(10.0, 50.0)))
        .unwrap();
    let agent = t.add_child(body, "Agent", "NavigationAgent2D").unwrap();
    t.set_property(
        agent,
        "target_position",
        Variant::Vec2(Vec2::new(90.0, 50.0)),
    )
    .unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.update(0.016);
    let next = |g: &Game| match g.tree().property(agent, "next_path_position") {
        Some(Variant::Vec2(v)) => *v,
        other => panic!("{other:?}"),
    };
    let n = next(&g);
    assert!(
        (n.x - 40.0).abs() < 1e-3 && (n.y == 30.0 || n.y == 70.0),
        "{n:?}"
    );
    assert_eq!(
        g.tree().property(agent, "navigation_finished"),
        Some(&Variant::Bool(false))
    );
    // Walk there: the next corner is then the other side of the obstacle.
    g.tree_mut()
        .set_property(body, "position", Variant::Vec2(n))
        .unwrap();
    g.update(0.016);
    let n2 = next(&g);
    assert!((n2.x - 60.0).abs() < 1e-3 && n2.y == n.y, "{n2:?}");
    // Standing at the target is finished.
    g.tree_mut()
        .set_property(body, "position", Variant::Vec2(Vec2::new(90.0, 50.0)))
        .unwrap();
    g.update(0.016);
    assert_eq!(
        g.tree().property(agent, "navigation_finished"),
        Some(&Variant::Bool(true))
    );
}

fn dict(pairs: Vec<(&str, Variant)>) -> Variant {
    Variant::Dict(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn slide(from: f32, to: f32, length: f64, looping: bool) -> Variant {
    let key = |t: f64, x: f32| {
        dict(vec![
            ("time", Variant::Float(t)),
            ("value", Variant::Vec2(Vec2::new(x, 0.0))),
        ])
    };
    dict(vec![
        ("length", Variant::Float(length)),
        ("loop", Variant::Bool(looping)),
        (
            "tracks",
            Variant::Array(vec![dict(vec![
                ("node", Variant::Str("Sprite".into())),
                ("property", Variant::Str("position".into())),
                (
                    "keys",
                    Variant::Array(vec![key(0.0, from), key(length, to)]),
                ),
            ])]),
        ),
    ])
}

fn animated() -> (SceneTree, Handle<Node>, Handle<Node>, Handle<Node>) {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let sprite = t.add_child(root, "Sprite", "Node2D").unwrap();
    let player = t.add_child(root, "Player", "AnimationPlayer").unwrap();
    let animations = dict(vec![
        ("walk", slide(0.0, 100.0, 1.0, true)),
        ("idle", slide(0.0, 0.0, 1.0, true)),
        ("hit", slide(0.0, 50.0, 0.5, false)),
    ]);
    t.set_property(player, "animations", animations).unwrap();
    (t, root, sprite, player)
}

#[test]
fn an_animation_player_plays_the_animation_it_is_told_to() {
    let (mut t, _, sprite, player) = animated();
    t.set_property(player, "current_animation", Variant::Str("walk".into()))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.update(0.5);
    let x = |g: &Game| match g.tree().property(sprite, "position") {
        Some(Variant::Vec2(v)) => v.x,
        other => panic!("{other:?}"),
    };
    assert!((x(&g) - 50.0).abs() < 1.0, "{}", x(&g));
    assert_eq!(
        g.tree().property(player, "is_playing"),
        Some(&Variant::Bool(true))
    );
    // An unknown name plays nothing; an empty one stops.
    g.tree_mut()
        .set_property(player, "current_animation", Variant::Str("nope".into()))
        .unwrap();
    g.update(0.1);
    assert_eq!(
        g.tree().property(player, "is_playing"),
        Some(&Variant::Bool(false))
    );
}

#[test]
fn autoplay_starts_and_a_one_shot_stops_at_its_end() {
    let (mut t, _, sprite, player) = animated();
    t.set_property(player, "autoplay", Variant::Str("hit".into()))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.update(0.25);
    assert_eq!(
        g.tree().property(player, "is_playing"),
        Some(&Variant::Bool(true))
    );
    g.update(0.5);
    assert_eq!(
        g.tree().property(player, "is_playing"),
        Some(&Variant::Bool(false))
    );
    match g.tree().property(sprite, "position") {
        Some(Variant::Vec2(v)) => assert!((v.x - 50.0).abs() < 1e-3),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_state_machine_follows_conditions_and_the_end_of_an_animation() {
    let (mut t, root, _, player) = animated();
    let tree_node = t.add_child(root, "Tree", "AnimationTree").unwrap();
    t.set_property(tree_node, "anim_player", Variant::Str("../Player".into()))
        .unwrap();
    let tr = |from: &str, to: &str, cond: Option<&str>, at_end: bool| {
        let mut v = vec![
            ("from", Variant::Str(from.into())),
            ("to", Variant::Str(to.into())),
            ("at_end", Variant::Bool(at_end)),
        ];
        if let Some(c) = cond {
            v.push(("condition", Variant::Str(c.into())));
        }
        dict(v)
    };
    let machine = dict(vec![
        ("start", Variant::Str("idle".into())),
        (
            "states",
            dict(vec![
                ("idle", Variant::Str("idle".into())),
                ("run", Variant::Str("walk".into())),
                ("hurt", Variant::Str("hit".into())),
            ]),
        ),
        (
            "transitions",
            Variant::Array(vec![
                tr("idle", "run", Some("moving"), false),
                tr("run", "idle", Some("stopped"), false),
                tr("hurt", "idle", None, true),
            ]),
        ),
    ]);
    t.set_property(tree_node, "tree_root", machine).unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.update(0.1);
    let state = |g: &Game| g.tree().property(tree_node, "current_state").cloned();
    assert_eq!(state(&g), Some(Variant::Str("idle".into())));
    g.update(0.1);
    assert_eq!(
        g.tree().property(player, "current_animation"),
        Some(&Variant::Str("idle".into()))
    );
    // The condition moves it, and the player follows.
    g.tree_mut()
        .set_property(tree_node, "conditions/moving", Variant::Bool(true))
        .unwrap();
    g.update(0.1);
    assert_eq!(state(&g), Some(Variant::Str("run".into())));
    g.update(0.1);
    assert_eq!(
        g.tree().property(player, "current_animation"),
        Some(&Variant::Str("walk".into()))
    );
    // `run` stays until `stopped`; clear `moving` and jump to the one-shot, which returns only at
    // its end.
    g.tree_mut()
        .set_property(tree_node, "conditions/moving", Variant::Bool(false))
        .unwrap();
    g.tree_mut()
        .set_property(tree_node, "travel", Variant::Str("hurt".into()))
        .unwrap();
    g.update(0.1);
    g.update(0.1);
    assert_eq!(state(&g), Some(Variant::Str("hurt".into())));
    for _ in 0..8 {
        g.update(0.1);
    }
    assert_eq!(state(&g), Some(Variant::Str("idle".into())));
}

fn floor_scene(script: &str, solid: bool) -> (SceneTree, Handle<Node>) {
    let mut t = scene(script);
    let root = t.root();
    let map = t.add_child(root, "Map", "TileMapLayer").unwrap();
    let cells: Vec<Variant> = (0..10)
        .flat_map(|x| [x, 10, 0, 0].map(Variant::Int))
        .collect();
    t.set_property(map, "cells", Variant::Array(cells)).unwrap();
    t.set_property(map, "solid", Variant::Bool(solid)).unwrap();
    let ball = t.add_child(root, "Ball", "RigidBody2D").unwrap();
    t.set_property(ball, "position", Variant::Vec2(Vec2::new(40.0, 40.0)))
        .unwrap();
    t.set_property(ball, "size", Variant::Vec2(Vec2::new(16.0, 16.0)))
        .unwrap();
    (t, ball)
}

fn height(g: &Game, ball: Handle<Node>) -> f32 {
    match g.tree().property(ball, "position") {
        Some(Variant::Vec2(p)) => p.y,
        other => panic!("no position: {other:?}"),
    }
}

#[test]
fn a_body_rests_on_solid_tiles_and_falls_when_they_are_erased() {
    let (t, ball) = floor_scene(
        "fn _process(dt) {\n if time() > 1.5 {\n  for x in range(10) { erase_cell(\"Map\", vec2(x, 10)) }\n }\n}",
        true,
    );
    let mut g = Game::new(t, InputMap::new());
    for _ in 0..90 {
        g.update(1.0 / 60.0);
    }
    // The floor's top is at y = 160 and the body is 16 tall.
    assert!(
        (height(&g, ball) - 152.0).abs() < 1.0,
        "{}",
        height(&g, ball)
    );
    assert!(g.failures().is_empty(), "{:?}", g.failures());
    for _ in 0..60 {
        g.update(1.0 / 60.0);
    }
    assert!(height(&g, ball) > 200.0, "{}", height(&g, ball));
}

#[test]
fn tiles_that_are_not_solid_do_not_block() {
    let (t, ball) = floor_scene("", false);
    let mut g = Game::new(t, InputMap::new());
    for _ in 0..90 {
        g.update(1.0 / 60.0);
    }
    assert!(height(&g, ball) > 200.0, "{}", height(&g, ball));
}

#[test]
fn scripts_read_and_write_cells() {
    let (t, _) = floor_scene(
        "fn _ready() {\n set_cell(\"Map\", vec2(-2, 3), vec2(4, 1))\n print(get_cell(\"Map\", vec2(-2, 3)))\n print(get_cell(\"Map\", vec2(99, 99)))\n}",
        true,
    );
    let mut g = Game::new(t, InputMap::new());
    g.update(0.1);
    assert_eq!(g.log(), ["(4, 1)", "nil"]);
}

/// One control filling a 116 by 16 (or taller) box, whose script prints every report.
fn control_game(kind: &str, size: Vec2, props: &[(&str, Variant)]) -> (Game, Handle<Node>) {
    let mut t = SceneTree::new("Form", "Node2D").unwrap();
    let r = t.root();
    let h = t.add_child(r, "Field", kind).unwrap();
    t.set_property(h, "size", Variant::Vec2(size)).unwrap();
    let script = "fn _value_changed(v) { print(\"value \" + str(v)) }\n\
                  fn _text_changed(t) { print(\"text \" + str(t)) }\n\
                  fn _text_submitted(t) { print(\"sent \" + str(t)) }";
    t.set_property(h, "script", Variant::Str(script.into()))
        .unwrap();
    for (k, v) in props {
        t.set_property(h, k, v.clone()).unwrap();
    }
    (Game::new(t, InputMap::new()), h)
}

fn field(g: &Game, h: Handle<Node>) -> (String, i64) {
    match (
        g.tree().property(h, "text"),
        g.tree().property(h, "caret_column"),
    ) {
        (Some(Variant::Str(s)), Some(Variant::Int(i))) => (s.clone(), *i),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_slider_follows_the_drag_and_reports_each_new_value() {
    let (mut g, h) = control_game("HSlider", Vec2::new(116.0, 16.0), &[]);
    mouse(&mut g, 58.0, 8.0, Some(true));
    g.update(0.016);
    assert_eq!(g.tree().property(h, "value"), Some(&Variant::Float(50.0)));
    // The drag goes on outside the slider and stops at its end.
    mouse(&mut g, 900.0, 300.0, None);
    g.update(0.016);
    g.update(0.016);
    assert_eq!(g.tree().property(h, "value"), Some(&Variant::Float(100.0)));
    assert_eq!(g.log(), ["value 50", "value 100"]);
    mouse(&mut g, 900.0, 300.0, Some(false));
    g.update(0.016);
    mouse(&mut g, 8.0, 8.0, None);
    g.update(0.016);
    assert_eq!(g.tree().property(h, "value"), Some(&Variant::Float(100.0)));
    // It kept the focus, so the arrows along it change it by a step.
    key_down(&mut g, "ArrowLeft");
    assert_eq!(g.tree().property(h, "value"), Some(&Variant::Float(99.0)));
}

#[test]
fn a_dialog_is_answered_by_its_buttons_and_keys_and_holds_everything_else() {
    let mut t = SceneTree::new("Form", "Node2D").unwrap();
    let root = t.root();
    let under = t.add_child(root, "Under", "Button").unwrap();
    t.set_property(under, "size", Variant::Vec2(Vec2::new(300.0, 200.0)))
        .unwrap();
    let ask = t.add_child(root, "Ask", "ConfirmationDialog").unwrap();
    t.set_property(ask, "size", Variant::Vec2(Vec2::new(300.0, 120.0)))
        .unwrap();
    let script = "fn _confirmed() { print(\"yes\") }\nfn _canceled() { print(\"no\") }";
    t.set_property(ask, "script", Variant::Str(script.into()))
        .unwrap();
    t.set_property(
        under,
        "script",
        Variant::Str("fn _pressed() { print(\"under\") }".into()),
    )
    .unwrap();
    let mut g = Game::new(t, InputMap::new());
    // OK is at the right, Cancel beside it.
    click_at(&mut g, 280.0, 100.0);
    assert_eq!(g.log(), ["yes"]);
    assert_eq!(
        g.tree().property(ask, "visible"),
        Some(&Variant::Bool(false))
    );
    // Shown again, what is under it cannot be pressed.
    let show = |g: &mut Game| {
        g.tree_mut()
            .set_property(ask, "visible", Variant::Bool(true))
            .unwrap();
    };
    show(&mut g);
    click_at(&mut g, 20.0, 150.0);
    assert_eq!(g.log(), ["yes"]);
    click_at(&mut g, 180.0, 100.0);
    assert_eq!(g.log(), ["yes", "no"]);
    show(&mut g);
    key_down(&mut g, "Escape");
    assert_eq!(g.log(), ["yes", "no", "no"]);
}

#[test]
fn a_scroll_bar_pages_beside_its_thumb_and_follows_it_when_dragged() {
    let page = [("page", Variant::Float(20.0))];
    let (mut g, h) = control_game("HScrollBar", Vec2::new(100.0, 12.0), &page);
    // The thumb is 20 long at the start; a click beyond it moves a page.
    click_at(&mut g, 90.0, 6.0);
    assert_eq!(g.tree().property(h, "value"), Some(&Variant::Float(20.0)));
    // Held on the thumb, it follows the pointer and stops a page short of the end.
    mouse(&mut g, 30.0, 6.0, Some(true));
    g.update(0.016);
    mouse(&mut g, 900.0, 6.0, None);
    g.update(0.016);
    g.update(0.016);
    assert_eq!(g.tree().property(h, "value"), Some(&Variant::Float(80.0)));
    mouse(&mut g, 900.0, 6.0, Some(false));
    g.update(0.016);
    key_down(&mut g, "ArrowRight");
    assert_eq!(g.tree().property(h, "value"), Some(&Variant::Float(80.0)));
}

#[test]
fn a_locked_slider_and_field_stay_as_they_are() {
    let locked = [("editable", Variant::Bool(false))];
    let (mut g, h) = control_game("VSlider", Vec2::new(16.0, 116.0), &locked);
    mouse(&mut g, 8.0, 8.0, Some(true));
    g.update(0.016);
    assert_eq!(g.tree().property(h, "value"), None);
    let (mut g, h) = control_game("LineEdit", Vec2::new(116.0, 30.0), &locked);
    mouse(&mut g, 8.0, 8.0, Some(true));
    g.update(0.016);
    g.type_text("no");
    g.update(0.016);
    assert_eq!(g.tree().property(h, "text"), None);
}

#[test]
fn a_field_takes_what_is_typed_and_edits_at_its_caret() {
    let (mut g, h) = control_game("LineEdit", Vec2::new(200.0, 36.0), &[]);
    // Nothing has the focus yet.
    g.type_text("lost");
    g.update(0.016);
    assert_eq!(g.tree().property(h, "text"), None);
    mouse(&mut g, 20.0, 10.0, Some(true));
    g.update(0.016);
    mouse(&mut g, 20.0, 10.0, Some(false));
    g.type_text("a\u{f1}o\n\u{7}s");
    g.update(0.016);
    assert_eq!(field(&g, h), ("a\u{f1}os".into(), 4));
    key_down(&mut g, "ArrowLeft");
    key_down(&mut g, "Backspace");
    assert_eq!(field(&g, h), ("a\u{f1}s".into(), 2));
    key_down(&mut g, "Home");
    key_down(&mut g, "Delete");
    assert_eq!(field(&g, h), ("\u{f1}s".into(), 0));
    key_down(&mut g, "Enter");
    assert_eq!(
        g.log(),
        [
            "text a\u{f1}os",
            "text a\u{f1}s",
            "text \u{f1}s",
            "sent \u{f1}s"
        ]
    );
    // A click puts the caret between the letters (12 wide, from 8).
    mouse(&mut g, 21.0, 10.0, Some(true));
    g.update(0.016);
    assert_eq!(field(&g, h).1, 1);
    // A click elsewhere takes the focus away.
    mouse(&mut g, 21.0, 10.0, Some(false));
    g.update(0.016);
    mouse(&mut g, 500.0, 500.0, Some(true));
    g.update(0.016);
    g.type_text("x");
    g.update(0.016);
    assert_eq!(field(&g, h).0, "\u{f1}s");
}

#[test]
fn a_field_stops_at_its_longest_and_a_held_key_repeats() {
    let most = [("max_length", Variant::Int(5))];
    let (mut g, h) = control_game("LineEdit", Vec2::new(200.0, 36.0), &most);
    mouse(&mut g, 20.0, 10.0, Some(true));
    g.update(0.016);
    g.type_text("abcdefgh");
    g.update(0.016);
    assert_eq!(field(&g, h), ("abcde".into(), 5));
    let back = Input::Key(orbe_input::key_code("Backspace").unwrap());
    g.handle(Event::Button {
        input: back,
        down: true,
    });
    g.update(0.15);
    g.update(0.15);
    g.update(0.15);
    assert_eq!(field(&g, h).0, "abcd", "not yet");
    for _ in 0..3 {
        g.update(0.15);
    }
    assert_eq!(field(&g, h).0, "a");
    g.handle(Event::Button {
        input: back,
        down: false,
    });
    g.update(0.5);
    g.update(0.5);
    assert_eq!(field(&g, h).0, "a");
}

#[test]
fn controls_answer_where_the_camera_shows_them() {
    let (t, _, _) = click_scene();
    let mut g = Game::new(t, InputMap::new());
    // The camera looks elsewhere: the pointer is at (400, 300) in the picture, over the button
    // in the scene.
    mouse(&mut g, 400.0, 300.0, Some(true));
    g.point_at(Vec2::new(10.0, 5.0));
    g.update(0.016);
    mouse(&mut g, 400.0, 300.0, Some(false));
    g.update(0.016);
    assert_eq!(g.log(), ["play"]);
    assert_eq!(
        g.input.mouse_position(),
        Vec2::new(400.0, 300.0),
        "scripts still read the picture's"
    );
}

/// A view 100 by 80 onto a column of six buttons 40 high, each printing its number.
fn scroll_game() -> (Game, Handle<Node>) {
    let mut t = SceneTree::new("View", "ScrollContainer").unwrap();
    let r = t.root();
    let vec = |x: f32, y: f32| Variant::Vec2(Vec2::new(x, y));
    t.set_property(r, "size", vec(100.0, 80.0)).unwrap();
    let list = t.add_child(r, "List", "VBoxContainer").unwrap();
    t.set_property(list, "theme_override_constants/separation", Variant::Int(0))
        .unwrap();
    for i in 0..6 {
        let b = t.add_child(list, &format!("B{i}"), "Button").unwrap();
        t.set_property(b, "custom_minimum_size", vec(80.0, 40.0))
            .unwrap();
        let script = format!("fn _pressed() {{ print({i}) }}");
        t.set_property(b, "script", Variant::Str(script)).unwrap();
    }
    (Game::new(t, InputMap::new()), r)
}

fn click_at(g: &mut Game, x: f32, y: f32) {
    mouse(g, x, y, Some(true));
    g.update(0.016);
    mouse(g, x, y, Some(false));
    g.update(0.016);
}

fn offset(g: &Game, h: Handle<Node>) -> i64 {
    match g.tree().property(h, "scroll_vertical") {
        Some(Variant::Int(i)) => *i,
        None => 0,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_wheel_scrolls_and_clicks_reach_only_what_shows() {
    let (mut g, r) = scroll_game();
    // The third button is below the view.
    click_at(&mut g, 10.0, 90.0);
    assert!(g.log().is_empty());
    mouse(&mut g, 10.0, 10.0, None);
    g.turn_wheel(Vec2::new(0.0, 80.0));
    g.update(0.016);
    assert_eq!(offset(&g, r), 80);
    click_at(&mut g, 10.0, 10.0);
    assert_eq!(g.log(), ["2"]);
    g.turn_wheel(Vec2::new(f32::NAN, 0.0));
    g.turn_wheel(Vec2::new(0.0, 1.0e9));
    g.update(0.016);
    assert_eq!(offset(&g, r), 160, "it stops at the end");
}

#[test]
fn a_bar_is_dragged_from_where_it_was_taken() {
    let (mut g, r) = scroll_game();
    mouse(&mut g, 95.0, 5.0, Some(true));
    g.update(0.016);
    assert_eq!(offset(&g, r), 0, "taking it does not move it");
    mouse(&mut g, 300.0, 500.0, None);
    g.update(0.016);
    assert_eq!(offset(&g, r), 160);
    mouse(&mut g, 300.0, 5.0, None);
    g.update(0.016);
    assert_eq!(offset(&g, r), 0);
}

#[test]
fn the_view_follows_the_focus_when_told() {
    let (g, r) = scroll_game();
    let mut t = g.tree().clone();
    t.set_property(r, "follow_focus", Variant::Bool(true))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    for _ in 0..4 {
        key_down(&mut g, "Tab");
    }
    assert_eq!(offset(&g, r), 80);
    key_down(&mut g, "Tab");
    key_down(&mut g, "Tab");
    key_down(&mut g, "Tab");
    assert_eq!(offset(&g, r), 0, "back to the first");
}

#[test]
fn tabs_open_their_page_and_only_it_answers() {
    let mut t = SceneTree::new("Tabs", "TabContainer").unwrap();
    let r = t.root();
    t.set_property(r, "size", Variant::Vec2(Vec2::new(300.0, 100.0)))
        .unwrap();
    t.set_property(
        r,
        "script",
        Variant::Str("fn _tab_changed(i) { print(i) }".into()),
    )
    .unwrap();
    for name in ["One", "Two"] {
        let b = t.add_child(r, name, "Button").unwrap();
        let script = format!("fn _pressed() {{ print(\"{name}\") }}");
        t.set_property(b, "script", Variant::Str(script)).unwrap();
    }
    let mut g = Game::new(t, InputMap::new());
    click_at(&mut g, 10.0, 60.0);
    // The second tab starts at 60.
    click_at(&mut g, 70.0, 10.0);
    click_at(&mut g, 10.0, 60.0);
    click_at(&mut g, 70.0, 10.0);
    key_down(&mut g, "ArrowLeft");
    key_down(&mut g, "ArrowLeft");
    assert_eq!(g.log(), ["One", "1", "Two", "0"]);
}

#[test]
fn a_list_is_picked_with_the_mouse_and_the_keyboard() {
    let mut t = SceneTree::new("List", "ItemList").unwrap();
    let r = t.root();
    t.set_property(r, "size", Variant::Vec2(Vec2::new(100.0, 52.0)))
        .unwrap();
    t.set_property(r, "item_count", Variant::Int(5)).unwrap();
    let script = "fn _item_selected(i) { print(i) }\n\
                  fn _item_activated(i) { print(\"go \" + str(i)) }";
    t.set_property(r, "script", Variant::Str(script.into()))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    // Rows are 26 high.
    click_at(&mut g, 10.0, 30.0);
    key_down(&mut g, "ArrowDown");
    assert_eq!(offset(&g, r), 26, "the third row came into view");
    key_down(&mut g, "Enter");
    key_down(&mut g, "End");
    key_down(&mut g, "ArrowDown");
    key_down(&mut g, "Home");
    assert_eq!(g.log(), ["1", "2", "go 2", "4", "0"]);
    assert_eq!(offset(&g, r), 0);
}

#[test]
fn a_grip_is_dragged_between_the_minimums() {
    let mut t = SceneTree::new("Split", "HSplitContainer").unwrap();
    let r = t.root();
    let vec = |x: f32, y: f32| Variant::Vec2(Vec2::new(x, y));
    t.set_property(r, "size", vec(200.0, 50.0)).unwrap();
    let script = "fn _dragged(offset) { print(offset) }";
    t.set_property(r, "script", Variant::Str(script.into()))
        .unwrap();
    for name in ["A", "B"] {
        let c = t.add_child(r, name, "Control").unwrap();
        t.set_property(c, "custom_minimum_size", vec(40.0, 10.0))
            .unwrap();
    }
    let mut g = Game::new(t, InputMap::new());
    // Beside the grip, nothing.
    mouse(&mut g, 100.0, 10.0, Some(true));
    g.update(0.016);
    mouse(&mut g, 120.0, 10.0, Some(false));
    g.update(0.016);
    assert!(g.log().is_empty());
    // The grip is 12 wide, from 40.
    mouse(&mut g, 45.0, 10.0, Some(true));
    g.update(0.016);
    mouse(&mut g, 75.0, 10.0, None);
    g.update(0.016);
    g.update(0.016);
    mouse(&mut g, 900.0, 10.0, None);
    g.update(0.016);
    mouse(&mut g, 900.0, 10.0, Some(false));
    g.update(0.016);
    mouse(&mut g, 45.0, 10.0, None);
    g.update(0.016);
    assert_eq!(g.log(), ["30", "108"]);
    assert_eq!(
        g.tree().property(r, "split_offset"),
        Some(&Variant::Int(108))
    );
}

fn dropdown(kind: &str) -> (Game, Handle<Node>) {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let d = t.add_child(root, "D", kind).unwrap();
    let set = |t: &mut SceneTree, h, k: &str, v: Variant| t.set_property(h, k, v).unwrap();
    // Rows are 26 high, under a button 36 high.
    set(&mut t, d, "size", Variant::Vec2(Vec2::new(150.0, 36.0)));
    set(&mut t, d, "item_count", Variant::Int(10));
    for i in 0..10 {
        let text = Variant::Str(format!("Row {i}"));
        set(&mut t, d, &format!("popup/item_{i}/text"), text);
    }
    set(&mut t, d, "popup/item_1/disabled", Variant::Bool(true));
    set(&mut t, d, "popup/item_2/id", Variant::Int(42));
    let script = "fn _item_selected(i) { print(\"row \" + str(i)) }\n\
                  fn _id_pressed(i) { print(\"id \" + str(i)) }";
    set(&mut t, d, "script", Variant::Str(script.into()));
    let b = t.add_child(root, "Below", "Button").unwrap();
    set(&mut t, b, "position", Variant::Vec2(Vec2::new(0.0, 40.0)));
    set(&mut t, b, "size", Variant::Vec2(Vec2::new(150.0, 300.0)));
    let script = "fn _pressed() { print(\"below\") }";
    set(&mut t, b, "script", Variant::Str(script.into()));
    (Game::new(t, InputMap::new()), d)
}

fn is_open(g: &Game, h: Handle<Node>) -> bool {
    g.tree().property(h, "popup_open") == Some(&Variant::Bool(true))
}

#[test]
fn a_drop_down_picks_a_row_and_keeps_clicks_from_what_is_under_it() {
    let (mut g, d) = dropdown("OptionButton");
    click_at(&mut g, 20.0, 10.0);
    assert!(is_open(&g, d));
    click_at(&mut g, 20.0, 36.0 + 30.0);
    assert!(is_open(&g, d), "a row that is off");
    click_at(&mut g, 20.0, 36.0 + 60.0);
    assert!(!is_open(&g, d));
    // The same row again says nothing.
    click_at(&mut g, 20.0, 10.0);
    click_at(&mut g, 20.0, 36.0 + 60.0);
    // Clicking away only closes it.
    click_at(&mut g, 20.0, 10.0);
    click_at(&mut g, 20.0, 330.0);
    assert!(!is_open(&g, d));
    assert_eq!(g.log(), ["row 2"]);
    click_at(&mut g, 20.0, 330.0);
    assert_eq!(g.log(), ["row 2", "below"]);
}

#[test]
fn a_drop_down_follows_the_keyboard_and_a_menu_reports_ids() {
    let (mut g, d) = dropdown("OptionButton");
    key_down(&mut g, "Tab");
    key_down(&mut g, "Enter");
    assert!(is_open(&g, d));
    key_down(&mut g, "ArrowDown");
    key_down(&mut g, "Enter");
    key_down(&mut g, "Space");
    key_down(&mut g, "End");
    let scroll = g.tree().property(d, "popup_scroll").cloned();
    assert_eq!(scroll, Some(Variant::Int(52)), "eight of ten rows show");
    key_down(&mut g, "Escape");
    assert!(!is_open(&g, d));
    assert_eq!(g.log(), ["row 2"], "it skipped the row that is off");
    let (mut g, d) = dropdown("MenuButton");
    click_at(&mut g, 20.0, 10.0);
    click_at(&mut g, 20.0, 36.0 + 60.0);
    assert!(!is_open(&g, d));
    assert_eq!(g.log(), ["id 42"]);
}

#[test]
fn a_number_is_typed_and_stepped() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let n = t.add_child(root, "N", "SpinBox").unwrap();
    let set = |t: &mut SceneTree, k: &str, v: Variant| t.set_property(n, k, v).unwrap();
    set(&mut t, "size", Variant::Vec2(Vec2::new(120.0, 40.0)));
    set(&mut t, "value", Variant::Int(5));
    set(&mut t, "max_value", Variant::Int(50));
    let script = "fn _value_changed(v) { print(v) }";
    set(&mut t, "script", Variant::Str(script.into()));
    let mut g = Game::new(t, InputMap::new());
    // The arrows are the last 20.
    click_at(&mut g, 110.0, 5.0);
    click_at(&mut g, 110.0, 35.0);
    key_down(&mut g, "ArrowUp");
    assert_eq!(g.log(), ["6", "5", "6"]);
    key_down(&mut g, "Backspace");
    g.type_text("1x2");
    g.update(0.016);
    assert_eq!(g.log().len(), 3, "not taken in yet");
    key_down(&mut g, "Enter");
    // Too much: the most it takes; nonsense: nothing.
    g.type_text("99");
    g.update(0.016);
    click_at(&mut g, 300.0, 300.0);
    click_at(&mut g, 10.0, 10.0);
    g.type_text("--");
    g.update(0.016);
    key_down(&mut g, "Enter");
    assert_eq!(g.log(), ["6", "5", "6", "12", "50"]);
    let text = g.tree().property(n, "text").cloned();
    assert_eq!(text, Some(Variant::from("50")));
}

#[test]
fn a_tree_folds_with_the_mouse_and_the_keyboard() {
    let mut t = SceneTree::new("Tree", "Tree").unwrap();
    let r = t.root();
    let mut set = |k: &str, v: Variant| t.set_property(r, k, v).unwrap();
    set("size", Variant::Vec2(Vec2::new(200.0, 200.0)));
    set("item_count", Variant::Int(4));
    set("item_1/level", Variant::Int(1));
    set("item_2/level", Variant::Int(1));
    let script = "fn _item_selected(i) { print(i) }\n\
                  fn _item_collapsed(i) { print(\"fold \" + str(i)) }";
    set("script", Variant::Str(script.into()));
    let mut g = Game::new(t, InputMap::new());
    // Rows are 26 high; the mark is in the 16 before the text.
    click_at(&mut g, 100.0, 60.0);
    click_at(&mut g, 10.0, 10.0);
    assert_eq!(g.log(), ["2", "fold 0", "0"], "the picked row was inside");
    key_down(&mut g, "ArrowDown");
    key_down(&mut g, "ArrowUp");
    key_down(&mut g, "ArrowRight");
    key_down(&mut g, "ArrowRight");
    key_down(&mut g, "ArrowLeft");
    assert_eq!(g.log()[3..], ["3", "0", "fold 0", "1", "0"]);
    click_at(&mut g, 100.0, 190.0);
    assert_eq!(g.log().len(), 8, "below the rows");
}

#[test]
fn a_text_of_several_lines_is_edited() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let e = t.add_child(root, "E", "TextEdit").unwrap();
    // Two lines of 20 fit, with 6 above and below.
    let size = Variant::Vec2(Vec2::new(120.0, 52.0));
    t.set_property(e, "size", size).unwrap();
    t.set_property(e, "text", Variant::from("first\na\nthird"))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    let text = |g: &Game| match g.tree().property(e, "text") {
        Some(Variant::Str(s)) => s.clone(),
        _ => String::new(),
    };
    // After "fir", then down past the short line and back to the same column.
    click_at(&mut g, 44.0, 12.0);
    key_down(&mut g, "ArrowDown");
    key_down(&mut g, "ArrowDown");
    assert_eq!(offset(&g, e), 20, "the third line came into view");
    g.type_text("-\r\n-");
    g.update(0.016);
    assert_eq!(text(&g), "first\na\nthi-\n-rd");
    key_down(&mut g, "Home");
    key_down(&mut g, "Backspace");
    key_down(&mut g, "Enter");
    key_down(&mut g, "ArrowLeft");
    key_down(&mut g, "Delete");
    key_down(&mut g, "Delete");
    assert_eq!(text(&g), "first\na\nthi-rd");
    key_down(&mut g, "Tab");
    assert_eq!(text(&g), "first\na\nthi-rd");
    g.tree_mut()
        .set_property(e, "editable", Variant::Bool(false))
        .unwrap();
    click_at(&mut g, 44.0, 12.0);
    g.type_text("no");
    key_down(&mut g, "Enter");
    assert_eq!(text(&g), "first\na\nthi-rd");
}

/// Presses a key while others are held.
fn chord(g: &mut Game, held: &str, name: &str) {
    let on = |k| held.contains(k);
    g.hold(on('S'), on('C'), on('A'), on('M'));
    key_down(g, name);
    g.hold(false, false, false, false);
}

fn selected(g: &Game) -> String {
    g.copy().unwrap_or_default()
}

#[test]
fn a_field_selects_copies_cuts_and_undoes() {
    let (mut g, h) = control_game("LineEdit", Vec2::new(200.0, 36.0), &[]);
    click_at(&mut g, 20.0, 10.0);
    g.type_text("one two");
    g.update(0.016);
    assert_eq!(g.copy(), None);
    chord(&mut g, "S", "ArrowLeft");
    chord(&mut g, "SC", "ArrowLeft");
    assert_eq!(selected(&g), "two");
    // An arrow closes the selection at its side.
    key_down(&mut g, "ArrowRight");
    assert_eq!((selected(&g), field(&g, h).1), (String::new(), 7));
    chord(&mut g, "SC", "ArrowLeft");
    g.type_text("2");
    g.update(0.016);
    assert_eq!(field(&g, h), ("one 2".into(), 5));
    chord(&mut g, "S", "Home");
    assert_eq!(g.cut(), Some("one 2".into()));
    g.update(0.016);
    assert_eq!(field(&g, h), (String::new(), 0));
    for expected in ["one 2", "one two", ""] {
        chord(&mut g, "C", "Z");
        assert_eq!(field(&g, h).0, expected);
    }
    chord(&mut g, "SC", "Z");
    chord(&mut g, "C", "Y");
    assert_eq!(field(&g, h).0, "one 2");
    // What a script writes is not undone.
    g.tree_mut()
        .set_property(h, "text", Variant::from("new"))
        .unwrap();
    chord(&mut g, "C", "Z");
    assert_eq!(field(&g, h).0, "new");
    chord(&mut g, "C", "A");
    assert_eq!(selected(&g), "new");
    // The selection goes with the focus.
    click_at(&mut g, 500.0, 500.0);
    assert_eq!(selected(&g), "");
    assert_eq!(
        g.tree().property(h, "selection_column"),
        Some(&Variant::Int(-1))
    );
}

#[test]
fn a_secret_field_gives_nothing_away() {
    let secret = [("secret", Variant::Bool(true))];
    let (mut g, h) = control_game("LineEdit", Vec2::new(200.0, 36.0), &secret);
    click_at(&mut g, 20.0, 10.0);
    g.type_text("my key");
    g.update(0.016);
    chord(&mut g, "C", "A");
    assert_eq!((g.copy(), g.cut()), (None, None));
    g.update(0.016);
    assert_eq!(field(&g, h).0, "my key");
    // Nor does a word show where it ends.
    key_down(&mut g, "End");
    chord(&mut g, "C", "ArrowLeft");
    assert_eq!(field(&g, h).1, 0);
    key_down(&mut g, "End");
    chord(&mut g, "C", "Backspace");
    assert_eq!(field(&g, h).0, "");
}

#[test]
fn the_mouse_selects_letters_words_and_lines() {
    let text = [("text", Variant::from("one two three four"))];
    // Room for 8 letters of 12.
    let (mut g, h) = control_game("LineEdit", Vec2::new(112.0, 36.0), &text);
    mouse(&mut g, 8.0, 10.0, Some(true));
    g.update(0.016);
    mouse(&mut g, 8.0 + 36.0, 10.0, None);
    g.update(0.016);
    assert_eq!(selected(&g), "one");
    // Out of the field the view follows, one letter a frame.
    mouse(&mut g, 400.0, 10.0, None);
    for _ in 0..3 {
        g.update(0.016);
    }
    assert_eq!(selected(&g), "one two thr");
    mouse(&mut g, 400.0, 10.0, Some(false));
    g.update(0.016);
    g.update(1.0);
    // The field shows from the fifth letter now.
    let first = g.tree().property(h, "scroll_column").cloned();
    assert_eq!(first, Some(Variant::Int(4)));
    click_at(&mut g, 8.0 + 18.0, 10.0);
    assert_eq!((selected(&g), field(&g, h).1), (String::new(), 6));
    click_at(&mut g, 8.0 + 18.0, 10.0);
    assert_eq!(selected(&g), "two");
    click_at(&mut g, 8.0 + 18.0, 10.0);
    assert_eq!(selected(&g), "one two three four");
    g.update(1.0);
    click_at(&mut g, 9.0, 10.0);
    assert_eq!(selected(&g), "", "too late to be another click");
}

#[test]
fn a_text_of_several_lines_selects_across_them() {
    let text = [("text", Variant::from("first\na\nthird"))];
    let (mut g, h) = control_game("TextEdit", Vec2::new(200.0, 120.0), &text);
    // After "fir", dragged to after "th" on the third line.
    mouse(&mut g, 44.0, 12.0, Some(true));
    g.update(0.016);
    mouse(&mut g, 32.0, 52.0, None);
    g.update(0.016);
    mouse(&mut g, 32.0, 52.0, Some(false));
    g.update(0.016);
    assert_eq!(selected(&g), "st\na\nth");
    chord(&mut g, "S", "ArrowUp");
    assert_eq!(selected(&g), "st\na");
    g.type_text("X");
    g.update(0.016);
    assert_eq!(field(&g, h).0, "firX\nthird");
    chord(&mut g, "C", "Z");
    assert_eq!(field(&g, h).0, "first\na\nthird");
    assert_eq!(selected(&g), "st\na");
    chord(&mut g, "C", "End");
    chord(&mut g, "S", "PageUp");
    assert_eq!(selected(&g), "\na\nthird");
    // What cannot be changed can be copied.
    g.tree_mut()
        .set_property(h, "editable", Variant::Bool(false))
        .unwrap();
    chord(&mut g, "C", "A");
    assert_eq!(g.cut(), Some("first\na\nthird".into()));
    g.update(0.016);
    chord(&mut g, "C", "Z");
    assert_eq!(field(&g, h).0, "first\na\nthird");
    g.tree_mut()
        .set_property(h, "selecting_enabled", Variant::Bool(false))
        .unwrap();
    chord(&mut g, "C", "A");
    assert_eq!(g.copy(), None);
}

#[test]
fn a_number_is_selected_and_the_keyboard_can_select_all_it_reaches() {
    let all = [
        ("value", Variant::Float(125.0)),
        ("max_value", Variant::Float(999.0)),
        ("select_all_on_focus", Variant::Bool(true)),
    ];
    let (mut g, h) = control_game("SpinBox", Vec2::new(120.0, 36.0), &all);
    key_down(&mut g, "Tab");
    assert_eq!(selected(&g), "125");
    g.type_text("7");
    key_down(&mut g, "Enter");
    assert_eq!(g.tree().property(h, "value"), Some(&Variant::Float(7.0)));
}

#[test]
fn clicks_land_on_the_letters_as_they_are_drawn() {
    let text = [("text", Variant::from("iiWW"))];
    let (mut g, h) = control_game("LineEdit", Vec2::new(200.0, 36.0), &text);
    let widths = |_: &SceneTree, _: Handle<Node>, text: &str| -> Vec<f32> {
        let wide = |c| if c == 'W' { 20.0 } else { 4.0 };
        text.chars().map(wide).collect()
    };
    mouse(&mut g, 8.0 + 27.0, 10.0, Some(true));
    g.update_with(0.016, &widths);
    assert_eq!(field(&g, h).1, 3);
}

#[test]
fn the_cross_of_a_field_empties_it_and_can_be_undone() {
    let props = [
        ("text", Variant::from("hello")),
        ("clear_button_enabled", Variant::Bool(true)),
    ];
    let (mut g, h) = control_game("LineEdit", Vec2::new(200.0, 36.0), &props);
    // Anywhere else it is a field.
    click_at(&mut g, 100.0, 18.0);
    assert_eq!(field(&g, h), ("hello".into(), 5));
    click_at(&mut g, 185.0, 18.0);
    assert_eq!(field(&g, h), (String::new(), 0));
    assert!(
        g.log().iter().any(|l| l.trim_end() == "text"),
        "{:?}",
        g.log()
    );
    // It goes with the text, and writing goes on at once.
    chord(&mut g, "C", "Z");
    assert_eq!(field(&g, h).0, "hello");
    click_at(&mut g, 185.0, 18.0);
    click_at(&mut g, 185.0, 18.0);
    g.type_text("hi");
    g.update(0.016);
    assert_eq!(field(&g, h), ("hi".into(), 2));
    // One that is only read has none.
    g.tree_mut()
        .set_property(h, "editable", Variant::Bool(false))
        .unwrap();
    click_at(&mut g, 185.0, 18.0);
    assert_eq!(field(&g, h).0, "hi");
}

#[test]
fn a_quick_press_keeps_the_keys_that_went_with_it() {
    let (mut g, _) = control_game("LineEdit", Vec2::new(200.0, 36.0), &[]);
    click_at(&mut g, 20.0, 10.0);
    g.type_text("one two");
    g.update(0.016);
    let input = Input::Key(orbe_input::key_code("ArrowLeft").unwrap());
    // All of it between two updates, as when frames are slow.
    g.hold(true, false, false, false);
    g.handle(Event::Button { input, down: true });
    g.handle(Event::Button { input, down: false });
    g.hold(false, false, false, false);
    g.update(0.016);
    assert_eq!(selected(&g), "o");
    // It ends there.
    key_down(&mut g, "ArrowLeft");
    assert_eq!(g.copy(), None);
}

/// A `MenuButton` 150 by 36 whose third row opens `More`, whose second row opens `Deep`.
fn menu() -> (Game, [Handle<Node>; 3]) {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let m = t.add_child(root, "M", "MenuButton").unwrap();
    let more = t.add_child(m, "More", "PopupMenu").unwrap();
    let deep = t.add_child(more, "Deep", "PopupMenu").unwrap();
    let script = "fn _id_pressed(i) { print(\"id \" + str(i)) }";
    for (h, k, v) in [
        (m, "size", Variant::Vec2(Vec2::new(150.0, 36.0))),
        (m, "item_count", Variant::Int(4)),
        (m, "popup/item_2/submenu", Variant::from("More")),
        (m, "script", Variant::from(script)),
        (more, "item_count", Variant::Int(2)),
        (more, "item_0/id", Variant::Int(10)),
        (more, "item_1/submenu", Variant::from("Deep")),
        (deep, "item_count", Variant::Int(2)),
        (deep, "item_0/disabled", Variant::Bool(true)),
        (deep, "item_1/id", Variant::Int(21)),
    ] {
        t.set_property(h, k, v).unwrap();
    }
    (Game::new(t, InputMap::new()), [m, more, deep])
}

fn point_at(g: &mut Game, x: f32, y: f32, seconds: f64) {
    g.handle(Event::MousePosition(Vec2::new(x, y)));
    g.update(seconds);
}

#[test]
fn a_submenu_opens_under_a_resting_pointer_and_reports_its_ids() {
    let (mut g, [m, more, deep]) = menu();
    let open = |g: &Game| [m, more, deep].map(|h| is_open(g, h));
    // Rows are 26 high from 36.
    let row = |r: f32| 36.0 + 26.0 * r + 10.0;
    click_at(&mut g, 20.0, 10.0);
    point_at(&mut g, 20.0, row(2.0), 0.1);
    assert_eq!(open(&g), [true, false, false], "not yet");
    g.update(0.15);
    assert_eq!(open(&g), [true, true, false]);
    // On the way to it the pointer crosses another row.
    point_at(&mut g, 140.0, row(3.0), 0.05);
    assert_eq!(open(&g), [true, true, false]);
    point_at(&mut g, 155.0, row(3.0), 0.05);
    let marked = |g: &Game, h| g.tree().property(h, "popup_row").cloned();
    assert_eq!(marked(&g, m), Some(Variant::Int(2)), "the row it came from");
    assert_eq!(marked(&g, more), Some(Variant::Int(1)));
    // A click opens one at once.
    click_at(&mut g, 155.0, row(3.0));
    assert_eq!(open(&g), [true, true, true]);
    // The last starts where the second ends: 16 of gaps, 20 for the arrow.
    click_at(&mut g, 195.0, row(3.0));
    assert_eq!(open(&g), [true, true, true], "that row is off");
    click_at(&mut g, 195.0, row(4.0));
    assert_eq!(open(&g), [false, false, false]);
    assert_eq!(g.log(), ["id 21"]);
    // Resting on a row without one closes what is open, and clicking away closes it all.
    click_at(&mut g, 20.0, 10.0);
    click_at(&mut g, 20.0, row(2.0));
    point_at(&mut g, 20.0, row(1.0), 0.3);
    assert_eq!(open(&g), [true, false, false]);
    click_at(&mut g, 20.0, row(2.0));
    click_at(&mut g, 600.0, 400.0);
    assert_eq!(open(&g), [false, false, false]);
    assert_eq!(g.log(), ["id 21"]);
}

#[test]
fn submenus_follow_the_keyboard() {
    let (mut g, [m, more, deep]) = menu();
    let open = |g: &Game| [m, more, deep].map(|h| is_open(g, h));
    let keys = |g: &mut Game, names: &[&str]| names.iter().for_each(|k| key_down(g, k));
    keys(&mut g, &["Tab", "Enter", "ArrowRight"]);
    assert_eq!(open(&g), [true, false, false], "that row opens nothing");
    keys(&mut g, &["ArrowDown", "ArrowDown", "ArrowRight"]);
    assert_eq!(open(&g), [true, true, false]);
    keys(&mut g, &["ArrowDown", "Enter"]);
    assert_eq!(open(&g), [true, true, true]);
    keys(&mut g, &["ArrowLeft"]);
    assert_eq!(open(&g), [true, true, false]);
    keys(&mut g, &["Escape"]);
    assert_eq!(open(&g), [true, false, false]);
    keys(&mut g, &["ArrowRight", "Enter"]);
    assert_eq!(open(&g), [false, false, false]);
    assert_eq!(g.log(), ["id 10"]);
}

#[test]
fn menus_open_where_there_is_room() {
    let (mut g, [m, more, deep]) = menu();
    let by = |g: &Game, h| g.tree().property(h, "popup_offset").cloned();
    let row = |r: f32| 36.0 + 26.0 * r + 10.0;
    // The first is 150 wide, `More` 36.
    g.see(Vec2::new(-200.0, -200.0), Vec2::new(180.0, 145.0));
    click_at(&mut g, 20.0, 10.0);
    assert_eq!(by(&g, m), None, "it fits under the button");
    click_at(&mut g, 20.0, row(2.0));
    // To the left; its two rows end at 140, which shows.
    assert_eq!(by(&g, more), Some(Variant::Vec2(Vec2::new(-188.0, 0.0))));
    click_at(&mut g, -30.0, row(3.0));
    assert!(is_open(&g, deep), "its rows answer where they are drawn");
    // To the right again, over the first; its rows would end at 166, so it is 21 higher.
    assert_eq!(by(&g, deep), Some(Variant::Vec2(Vec2::new(0.0, -21.0))));
    key_down(&mut g, "Tab");
    // With no room under the button it opens over it.
    g.see(Vec2::new(-200.0, -200.0), Vec2::new(400.0, 100.0));
    click_at(&mut g, 20.0, 10.0);
    assert_eq!(by(&g, m), Some(Variant::Vec2(Vec2::new(0.0, -140.0))));
    // With none anywhere it stays.
    key_down(&mut g, "Tab");
    g.see(Vec2::new(-10.0, -10.0), Vec2::new(200.0, 100.0));
    click_at(&mut g, 20.0, 10.0);
    assert_eq!(by(&g, m), None);
}

#[test]
fn a_button_of_a_canvas_layer_is_clicked_where_it_is_on_the_screen() {
    let mut tree = SceneTree::new("Root", "Node2D").unwrap();
    let root = tree.root();
    let hud = tree.add_child(root, "Hud", "CanvasLayer").unwrap();
    let button = tree.add_child(hud, "B", "Button").unwrap();
    tree.set_property(button, "size", Variant::Vec2(Vec2::new(40.0, 20.0)))
        .unwrap();
    let script = "fn _pressed() { print(\"hit\") }";
    tree.set_property(button, "script", Variant::from(script))
        .unwrap();
    let mut game = Game::new(tree, InputMap::new());
    // The camera has the pointer far away in the world.
    game.point_at(Vec2::new(900.0, 900.0));
    for down in [true, false] {
        mouse(&mut game, 10.0, 10.0, Some(down));
        game.update(0.016);
    }
    assert!(game.log().iter().any(|l| l == "hit"), "{:?}", game.log());
}

#[test]
fn a_one_shot_tells_its_script_once_when_it_ends() {
    let (mut t, _, sprite, player) = animated();
    t.set_property(player, "autoplay", Variant::Str("hit".into()))
        .unwrap();
    let script = "fn _animation_finished() { set(\"../Sprite\", \"rotation\", get(\"../Sprite\", \"rotation\") + 1.0) }";
    t.set_property(player, "script", Variant::Str(script.into()))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    for _ in 0..8 {
        g.update(0.25);
    }
    assert_eq!(
        g.tree().property(sprite, "rotation"),
        Some(&Variant::Float(1.0))
    );
}

#[test]
fn a_script_reads_and_writes_its_node_by_name() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let body = t.add_child(root, "Body", "Node2D").unwrap();
    let script = "fn _process(delta) {\n position.x += 10 * delta\n rotation = 1.0\n \
                  let scale = 3\n scale += 1\n }";
    t.set_property(body, "script", Variant::Str(script.into()))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.update(0.5);
    g.update(0.5);
    let property = |name| g.tree().property(body, name).cloned();
    match property("position") {
        Some(Variant::Vec2(v)) => assert!((v.x - 10.0).abs() < 1e-4, "{v:?}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(property("rotation"), Some(Variant::Float(1.0)));
    // A variable of the script's own hides the property.
    assert_eq!(property("scale"), None);
}

#[test]
fn random_numbers_stay_between_their_ends() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let script = "let low = 9\nlet high = 0\nfor i in range(200) {\n let r = random(2, 5)\n \
                  low = min(low, r)\n high = max(high, r)\n }\n \
                  fn _ready() { position = vec2(low, high)\n rotation = random() }";
    t.set_property(root, "script", Variant::Str(script.into()))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.update(0.1);
    assert_eq!(
        g.tree().property(root, "position"),
        Some(&Variant::Vec2(Vec2::new(2.0, 5.0)))
    );
    assert!(matches!(
        g.tree().property(root, "rotation"),
        Some(Variant::Float(r)) if (0.0..1.0).contains(r)
    ));
}

#[test]
fn a_tween_takes_a_property_there_and_after_calls_later() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let script = "fn _ready() {\n tween(\".\", \"position\", vec2(100, 0), 1.0)\n \
                  after(0.5, \"half\")\n }\n fn half() { rotation = position.x }";
    t.set_property(root, "script", Variant::Str(script.into()))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    for _ in 0..8 {
        g.update(0.125);
    }
    for _ in 0..4 {
        g.update(0.125);
    }
    assert!(g.failures().is_empty(), "{:?}", g.failures());
    assert_eq!(
        g.tree().property(root, "position"),
        Some(&Variant::Vec2(Vec2::new(100.0, 0.0)))
    );
    // Called half a second on, half of the way there.
    match g.tree().property(root, "rotation") {
        Some(Variant::Float(x)) => assert!((35.0..65.0).contains(x), "{x}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_signal_carries_several_values_and_a_one_shot_connection_is_heard_once() {
    let mut t = SceneTree::new("Root", "Node").unwrap();
    let root = t.root();
    let script = "let count = 0\n\
        fn _ready() { connect(\".\", \"hit\", \"on_hit\", true) }\n\
        fn on_hit(a, b) { print(a + b) }\n\
        fn _process(delta) { count += 1\n if count < 4 { emit(\"hit\", 2, 3) } }";
    t.set_property(root, "script", Variant::Str(script.into()))
        .unwrap();
    let mut g = Game::new(t, orbe_input::InputMap::default());
    for _ in 0..6 {
        g.update(1.0 / 60.0);
    }
    assert_eq!(g.log(), ["5"], "{:?}", g.failures());
}

#[test]
fn a_connection_hands_its_own_values_after_the_signals() {
    let mut t = SceneTree::new("Root", "Node").unwrap();
    let root = t.root();
    let script = "let count = 0\n\
        fn _ready() { connect(\".\", \"hit\", \"on_hit\", [\"left\"]) }\n\
        fn on_hit(power, side) { print(side + str(power)) }\n\
        fn _process(delta) { count += 1\n if count == 2 { emit(\"hit\", 4) } }";
    t.set_property(root, "script", Variant::Str(script.into()))
        .unwrap();
    let mut g = Game::new(t, orbe_input::InputMap::default());
    for _ in 0..4 {
        g.update(1.0 / 60.0);
    }
    assert_eq!(g.log(), ["left4"], "{:?}", g.failures());
}

#[test]
fn a_run_that_lists_its_pictures_shows_each_for_its_time() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let s = t.add_child(root, "Hero", "AnimatedSprite2D").unwrap();
    let shot = |x: f32, time: f64| {
        Variant::Dict(
            [
                ("texture".to_string(), Variant::from("a.png")),
                ("region".to_string(), Variant::rect([x, 0.0, 8.0, 8.0])),
                ("time".to_string(), Variant::Float(time)),
            ]
            .into(),
        )
    };
    let run = Variant::Dict(
        [
            (
                "frames".to_string(),
                Variant::Array(vec![shot(0.0, 2.0), shot(8.0, 1.0)]),
            ),
            ("fps".to_string(), Variant::Float(10.0)),
            ("loop".to_string(), Variant::Bool(false)),
        ]
        .into(),
    );
    let runs = Variant::Dict([("walk".to_string(), run)].into());
    t.set_property(s, "animations", runs).unwrap();
    t.set_property(s, "animation", Variant::from("walk"))
        .unwrap();
    let mut game = Game::new(t, InputMap::default());
    let left = |g: &Game| {
        g.tree()
            .property(s, "region_rect")
            .and_then(Variant::as_rect)
            .map(|r| r[0])
    };
    game.update(0.15);
    assert_eq!(left(&game), Some(0.0));
    game.update(0.1);
    assert_eq!(left(&game), Some(8.0));
    game.update(0.5);
    assert_eq!(left(&game), Some(8.0));
    assert_eq!(
        game.tree().property(s, "playing"),
        Some(&Variant::Bool(false))
    );
}

#[test]
fn a_2d_sound_fades_with_distance_and_leans_to_its_side() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    for (name, x) in [("Right", 100.0), ("Far", 500.0)] {
        let p = t.add_child(root, name, "AudioStreamPlayer2D").unwrap();
        t.set_property(p, "position", Variant::Vec2(Vec2::new(x, 0.0)))
            .unwrap();
        t.set_property(p, "stream", Variant::Str("a.wav".into()))
            .unwrap();
        t.set_property(p, "max_distance", Variant::Float(200.0))
            .unwrap();
        t.set_property(p, "autoplay", Variant::Bool(true)).unwrap();
    }
    let mut game = Game::new(t, InputMap::default());
    game.see(Vec2::new(-200.0, -100.0), Vec2::new(200.0, 100.0));
    game.update(0.016);
    let sounds = game.take_sounds();
    let heard = |node: &str| sounds.iter().find(|s| s.node.ends_with(node)).unwrap();
    assert_eq!(
        (heard("Right").heard.volume, heard("Right").heard.pan),
        (0.5, 0.5)
    );
    assert_eq!(heard("Far").heard.volume, 0.0);
}

#[test]
fn a_current_audio_listener_hears_in_place_of_the_view() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let ear = t.add_child(root, "Ear", "AudioListener2D").unwrap();
    t.set_property(ear, "position", Variant::Vec2(Vec2::new(100.0, 0.0)))
        .unwrap();
    t.set_property(ear, "current", Variant::Bool(true)).unwrap();
    let p = t.add_child(root, "Here", "AudioStreamPlayer2D").unwrap();
    t.set_property(p, "position", Variant::Vec2(Vec2::new(100.0, 0.0)))
        .unwrap();
    t.set_property(p, "stream", Variant::Str("a.wav".into()))
        .unwrap();
    t.set_property(p, "autoplay", Variant::Bool(true)).unwrap();
    let mut game = Game::new(t, InputMap::default());
    game.see(Vec2::new(-200.0, -100.0), Vec2::new(200.0, 100.0));
    game.update(0.016);
    let sounds = game.take_sounds();
    assert_eq!((sounds[0].heard.volume, sounds[0].heard.pan), (1.0, 0.0));
}

#[test]
fn a_3d_sound_is_heard_by_the_camera() {
    let mut t = SceneTree::new("Root", "Node3D").unwrap();
    let root = t.root();
    let camera = t.add_child(root, "Eye", "Camera3D").unwrap();
    t.set_property(
        camera,
        "position",
        Variant::Vec3(orbe_math::Vec3::new(0.0, 0.0, 10.0)),
    )
    .unwrap();
    for (name, x, z) in [("Near", 0.0, 8.0), ("Side", 40.0, 10.0)] {
        let p = t.add_child(root, name, "AudioStreamPlayer3D").unwrap();
        t.set_property(
            p,
            "position",
            Variant::Vec3(orbe_math::Vec3::new(x, 0.0, z)),
        )
        .unwrap();
        t.set_property(p, "stream", Variant::Str("a.wav".into()))
            .unwrap();
        t.set_property(p, "autoplay", Variant::Bool(true)).unwrap();
    }
    let mut game = Game::new(t, InputMap::default());
    game.update(0.016);
    let sounds = game.take_sounds();
    let heard = |node: &str| sounds.iter().find(|s| s.node.ends_with(node)).unwrap();
    assert_eq!(
        (heard("Near").heard.volume, heard("Near").heard.pan),
        (1.0, 0.0)
    );
    assert_eq!(
        (heard("Side").heard.volume, heard("Side").heard.pan),
        (0.25, 1.0)
    );
}

#[test]
fn a_remote_transform_carries_its_target_and_a_spring_arm_stops_at_walls() {
    use orbe_math::Vec3;
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let remote = t.add_child(root, "Remote", "RemoteTransform2D").unwrap();
    let other = t.add_child(root, "Other", "Node2D").unwrap();
    t.set_property(remote, "position", Variant::Vec2(Vec2::new(30.0, 40.0)))
        .unwrap();
    t.set_property(remote, "remote_path", Variant::Str("../Other".into()))
        .unwrap();
    let mut game = Game::new(t, InputMap::default());
    game.update(0.016);
    assert_eq!(
        game.tree().property(other, "position"),
        Some(&Variant::Vec2(Vec2::new(30.0, 40.0)))
    );

    let mut t = SceneTree::new("World", "Node3D").unwrap();
    let root = t.root();
    let wall = t.add_child(root, "Wall", "StaticBody3D").unwrap();
    t.set_property(wall, "position", Variant::Vec3(Vec3::new(0.0, 0.0, 3.0)))
        .unwrap();
    let shape = t.add_child(wall, "Box", "CollisionShape3D").unwrap();
    for (key, value) in [
        ("shape", Variant::Str("box".into())),
        ("size", Variant::Vec3(Vec3::new(4.0, 4.0, 1.0))),
    ] {
        t.set_property(shape, key, value).unwrap();
    }
    let arm = t.add_child(root, "Arm", "SpringArm3D").unwrap();
    t.set_property(arm, "spring_length", Variant::Float(10.0))
        .unwrap();
    let eye = t.add_child(arm, "Eye", "Camera3D").unwrap();
    let mut game = Game::new(t, InputMap::default());
    for _ in 0..3 {
        game.update(0.02);
    }
    let Some(Variant::Vec3(at)) = game.tree().property(eye, "position") else {
        panic!("{:?}", game.failures());
    };
    // The wall's near face is 2.5 along +Z, less the margin.
    assert!((at.z - 2.49).abs() < 0.05, "{at:?}");
}

#[test]
fn an_area_sees_solid_tiles() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let area = area_at(&mut t, "Area2D", "Feet", (8.0, 8.0), (10.0, 10.0));
    let root = t.root();
    let map = t.add_child(root, "Map", "TileMapLayer").unwrap();
    let cells = [0, 0, 0, 0].map(Variant::Int).to_vec();
    t.set_property(map, "cells", Variant::Array(cells)).unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.update(0.0);
    let count = |g: &Game| g.tree().property(area, "overlap_count").cloned();
    assert_eq!(count(&g), Some(Variant::Int(0)), "not solid");
    g.tree_mut()
        .set_property(map, "solid", Variant::Bool(true))
        .unwrap();
    g.update(0.0);
    assert_eq!(count(&g), Some(Variant::Int(1)));
    g.tree_mut()
        .set_property(area, "position", Variant::Vec2(Vec2::new(80.0, 8.0)))
        .unwrap();
    g.update(0.0);
    assert_eq!(count(&g), Some(Variant::Int(0)));
}

#[test]
fn a_script_saves_a_value_and_reads_it_back() {
    let mut tree = SceneTree::new("Root", "Node2D").unwrap();
    let root = tree.root();
    let script = r#"
fn _ready() {
    print(load("best", 0))
    save("best", [12, "ana"])
    print(load("best"))
    save("best", nil)
    print(load("best", "none"))
}
"#;
    tree.set_property(root, "script", Variant::Str(script.into()))
        .unwrap();
    let mut game = Game::new(tree, InputMap::new());
    game.update(1.0 / 60.0);
    assert!(game.failures().is_empty(), "{:?}", game.failures());
    assert_eq!(game.log(), ["0", "[12, ana]", "none"]);
}

#[test]
fn a_script_changes_the_paint_a_node_wears() {
    let mut t = SceneTree::new("Root", "Node").unwrap();
    let root = t.root();
    let ball = t.add_child(root, "Ball", "CSGSphere3D").unwrap();
    let was = [("speed".to_string(), Variant::Float(1.0))];
    t.set_property(ball, "paint_values", Variant::Dict(was.into()))
        .unwrap();
    t.set_property(
        root,
        "script",
        Variant::from(
            "set_paint(\"Ball\", \"amount\", 0.5)\nset_paint(\"Ball\", \"speed\", nil)\nset_paint(\"Gone\", \"speed\", 1)\n",
        ),
    )
    .unwrap();
    let mut game = Game::new(t, InputMap::new());
    game.update(0.1);
    let now = [("amount".to_string(), Variant::Float(0.5))];
    let ball = game.tree().find(game.tree().root(), "Ball").unwrap();
    assert_eq!(
        game.tree().property(ball, "paint_values"),
        Some(&Variant::Dict(now.into()))
    );
    let said = &game.failures()[0].error.message;
    assert!(said.contains("no node at `Gone`"), "{said}");
}

#[test]
fn a_script_sets_the_volume_of_a_bus() {
    let mut t = SceneTree::new("Root", "Node").unwrap();
    let root = t.root();
    t.set_property(
        root,
        "script",
        Variant::from("set_bus_volume(\"Music\", 9)\nlet heard = bus_volume(\"Music\")\nlet other = bus_volume(\"Effects\")\n"),
    )
    .unwrap();
    let mut game = Game::new(t, InputMap::new());
    game.update(0.1);
    let buses = game.take_buses();
    assert_eq!((buses.len(), buses[0].volume), (1, 4.0));
    assert!(game.take_buses().is_empty());
}

#[test]
fn a_script_puts_effects_on_a_bus_and_the_front_end_takes_them() {
    let mut t = SceneTree::new("Root", "Node").unwrap();
    let root = t.root();
    t.set_property(
        root,
        "script",
        Variant::from("set_bus_effect(\"Music\", \"lowpass\", 800)\nset_bus_effect(\"Music\", \"lowpass\", 500)\nset_bus_effect(\"Master\", \"reverb\", {\"size\": 1})\nset_bus_into(\"Music\", \"Game\")\nprint(str(bus_level(\"Music\")))\n"),
    )
    .unwrap();
    let mut game = Game::new(t, InputMap::new());
    game.hear_buses(vec![("Music".into(), [0.125, 0.25])]);
    game.update(0.1);
    assert!(game.failures().is_empty(), "{:?}", game.failures());
    let buses: Vec<String> = game.take_buses().iter().map(|b| b.to_text()).collect();
    assert_eq!(
        buses,
        [
            "1; reverb 0.3 1 0.2",
            "1; into Game; lowpass 500 0.70710677"
        ]
    );
    assert_eq!(game.log(), ["0.25"]);
}

#[test]
fn a_script_makes_the_pads_vibrate() {
    let run = |script: &str| {
        let mut t = SceneTree::new("Root", "Node").unwrap();
        let root = t.root();
        t.set_property(root, "script", Variant::from(script))
            .unwrap();
        let mut game = Game::new(t, InputMap::new());
        game.update(0.1);
        game
    };
    let mut game = run("vibrate(1, 0.5, 0.25)\nvibrate(0, 0, 0, 2)\n");
    assert!(game.failures().is_empty(), "{:?}", game.failures());
    assert_eq!(
        game.take_vibrations(),
        [
            Vibration::new(None, 1.0, 0.5, 0.25).unwrap(),
            Vibration::new(Some(2), 0.0, 0.0, 0.0).unwrap(),
        ]
    );
    assert!(game.take_vibrations().is_empty());
    // One that asks without end keeps the last ones.
    let mut game = run("for i in range(100) {\n    vibrate(i / 100.0, 0, 1)\n}\n");
    assert!(game.failures().is_empty(), "{:?}", game.failures());
    let kept = game.take_vibrations();
    assert_eq!(
        (kept.len(), kept.last().map(|v| v.strong)),
        (16, Some(0.99))
    );
    for odd in [
        "vibrate(1, 1, 1, 9)",
        "vibrate(1, 1, 1, 0 - 1)",
        r#"vibrate("a", 1, 1)"#,
    ] {
        let mut game = run(odd);
        assert_eq!(game.failures().len(), 1, "{odd}");
        assert!(game.take_vibrations().is_empty(), "{odd}");
    }
}

#[test]
fn a_script_speaks_the_language_it_is_set_to() {
    let mut t = SceneTree::new("Root", "Node").unwrap();
    let root = t.root();
    t.set_property(
        root,
        "script",
        Variant::from("print(tr(\"HI\"))\nset_locale(\"es_ES\")\nprint(tr(\"HI\") + \" \" + locale())\nprint(tr(\"other\"))\n"),
    )
    .unwrap();
    let mut game = Game::new(t, InputMap::new());
    game.set_translations(Translations::parse("key,en,es\nHI,Hello,Hola\n").unwrap());
    game.set_locale("en");
    game.update(0.1);
    assert!(game.failures().is_empty(), "{:?}", game.failures());
    assert_eq!(game.log(), ["Hello", "Hola es_ES", "other"]);
}

#[test]
fn two_games_meet_over_the_network_and_talk() {
    let script = |body: &str| {
        let mut t = SceneTree::new("Root", "Node").unwrap();
        let root = t.root();
        t.set_property(root, "script", Variant::Str(body.to_string()))
            .unwrap();
        Game::new(t, InputMap::new())
    };
    let mut host = script(
        "fn _ready() {\n print(\"port \" + str(net_host(0)))\n}\n\
         fn _net_message(from, data) {\n print(str(from) + \" says \" + data)\n net_send(\"welcome\", from)\n}\n",
    );
    host.update(0.02);
    assert!(host.failures().is_empty(), "{:?}", host.failures());
    let port = host.log()[0].strip_prefix("port ").unwrap().to_string();
    let mut guest = script(&format!(
        "fn _ready() {{\n net_join(\"127.0.0.1\", {port})\n}}\n\
         fn _net_connected(id) {{\n net_send(\"hello from \" + str(net_id()))\n}}\n\
         fn _net_message(from, data) {{\n print(data)\n}}\n"
    ));
    for _ in 0..1000 {
        host.update(0.02);
        guest.update(0.02);
        if !guest.log().is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(host.failures().is_empty(), "{:?}", host.failures());
    assert!(guest.failures().is_empty(), "{:?}", guest.failures());
    assert_eq!(host.log()[1], "2 says hello from 2");
    assert_eq!(guest.log(), ["welcome"]);
}

#[test]
fn a_list_of_several_picks_rows_with_ctrl_shift_and_space() {
    let list = |mode: i64| {
        let mut t = SceneTree::new("List", "ItemList").unwrap();
        let r = t.root();
        t.set_property(r, "size", Variant::Vec2(Vec2::new(100.0, 200.0)))
            .unwrap();
        t.set_property(r, "item_count", Variant::Int(5)).unwrap();
        t.set_property(r, "select_mode", Variant::Int(mode))
            .unwrap();
        (Game::new(t, InputMap::new()), r)
    };
    let picked = |g: &Game, r| -> Vec<usize> {
        (0..5)
            .filter(|row| orbe_ui::row_is_picked(g.tree(), r, *row))
            .collect()
    };
    let (mut g, r) = list(1);
    // Rows are 26 high.
    click_at(&mut g, 10.0, 30.0);
    assert_eq!(picked(&g, r), [1]);
    key_down(&mut g, "ArrowDown");
    assert_eq!(picked(&g, r), [2], "the arrows move the mark");
    key_down(&mut g, "Space");
    assert_eq!(picked(&g, r), Vec::<usize>::new());

    let (mut g, r) = list(2);
    click_at(&mut g, 10.0, 30.0);
    click_at(&mut g, 10.0, 90.0);
    assert_eq!(picked(&g, r), [1, 3], "every click switches a row");
    click_at(&mut g, 10.0, 30.0);
    assert_eq!(picked(&g, r), [3]);
}

#[test]
fn a_pause_stops_the_game_but_not_the_nodes_that_answer_while_it_holds() {
    let mut t = SceneTree::new("Root", "Node").unwrap();
    let root = t.root();
    let world = t.add_child(root, "World", "Node2D").unwrap();
    t.set_property(
        world,
        "script",
        Variant::from("let n = 0\nfn _process(dt) { n += 1\n set(\".\", \"x\", n) }\n"),
    )
    .unwrap();
    let clock = t.add_child(world, "Clock", "Timer").unwrap();
    t.set_property(clock, "wait_time", Variant::Float(10.0))
        .unwrap();
    t.set_property(clock, "running", Variant::Bool(true))
        .unwrap();
    let menu = t.add_child(root, "Menu", "Node2D").unwrap();
    t.set_property(menu, "process_mode", Variant::Int(2))
        .unwrap();
    t.set_property(
        menu,
        "script",
        Variant::from(
            "let beats = 0\nfn _process(dt) {\n  beats += 1\n  if beats == 3 { pause(false) }\n  print(paused())\n}\n",
        ),
    )
    .unwrap();
    let switch = t.add_child(root, "Switch", "Node").unwrap();
    t.set_property(switch, "script", Variant::from("pause(true)\n"))
        .unwrap();

    let mut game = Game::new(t, InputMap::new());
    let x = |game: &Game| game.tree().property(world, "x").cloned();
    let left = |game: &Game| game.tree().property(clock, "time_left").cloned();
    // The first update runs the script that pauses; from the next one the world holds.
    game.update(1.0);
    let (held_x, held_left) = (x(&game), left(&game));
    game.update(1.0);
    game.update(1.0);
    assert!(game.failures().is_empty(), "{:?}", game.failures());
    assert_eq!((x(&game), left(&game)), (held_x.clone(), held_left.clone()));
    // The menu ran while paused and let the game go on.
    assert_eq!(game.log(), ["true", "true"]);
    game.update(1.0);
    assert_eq!(game.log(), ["true", "true", "false"]);
    game.update(1.0);
    assert_ne!((x(&game), left(&game)), (held_x, held_left));
    assert_eq!(game.log().len(), 3);
}

#[test]
fn a_disabled_node_and_what_hangs_from_it_never_move() {
    let mut t = SceneTree::new("Root", "Node").unwrap();
    let root = t.root();
    let off = t.add_child(root, "Off", "Node2D").unwrap();
    t.set_property(off, "process_mode", Variant::Int(4))
        .unwrap();
    let child = t.add_child(off, "Child", "Node2D").unwrap();
    t.set_property(
        child,
        "script",
        Variant::from("fn _process(dt) { print(\"moved\") }\n"),
    )
    .unwrap();
    let mut game = Game::new(t, InputMap::new());
    game.update(0.1);
    game.update(0.1);
    assert!(game.failures().is_empty(), "{:?}", game.failures());
    assert!(game.log().is_empty(), "{:?}", game.log());
}

#[test]
fn a_touch_button_holds_its_action_while_it_is_touched() {
    let mut t = SceneTree::new("Root", "Node").unwrap();
    let root = t.root();
    let hud = t.add_child(root, "Hud", "CanvasLayer").unwrap();
    let button = t.add_child(hud, "Jump", "TouchScreenButton").unwrap();
    t.set_property(button, "position", Variant::Vec2(Vec2::new(100.0, 100.0)))
        .unwrap();
    t.set_property(button, "action", Variant::from("jump"))
        .unwrap();
    t.set_property(button, "texture_normal", Variant::from("res://jump.png"))
        .unwrap();
    t.set_property(
        button,
        "script",
        Variant::from("fn _pressed() { print(\"down\") }\nfn _released() { print(\"up\") }\n"),
    )
    .unwrap();
    let watcher = t.add_child(root, "Watcher", "Node").unwrap();
    t.set_property(
        watcher,
        "script",
        Variant::from(
            "fn _process(dt) {\n if just_pressed(\"jump\") { print(\"jumped\") }\n if pressed(\"jump\") { print(\"held\") }\n if just_released(\"jump\") { print(\"landed\") }\n }\n",
        ),
    )
    .unwrap();
    let mut game = Game::new(t, InputMap::new());
    let click = |game: &mut Game, x: f32, down: bool| {
        game.handle(Event::MousePosition(Vec2::new(x, 110.0)));
        game.handle(Event::Button {
            input: Input::MouseButton(0),
            down,
        });
        game.update(0.1);
    };
    // A touch outside does nothing.
    click(&mut game, 90.0, true);
    click(&mut game, 90.0, false);
    assert!(game.log().is_empty(), "{:?}", game.log());
    // The picture is wider than the default side once the front end says so.
    game.set_picture_size("res://jump.png", 200.0, 64.0);
    click(&mut game, 250.0, true);
    assert_eq!(game.log(), ["down", "jumped", "held"]);
    game.update(0.1);
    click(&mut game, 250.0, false);
    assert!(game.failures().is_empty(), "{:?}", game.failures());
    assert_eq!(
        game.log(),
        ["down", "jumped", "held", "held", "up", "landed"]
    );
}

#[test]
fn a_color_picker_in_the_scene_is_dragged_like_a_slider() {
    let mut t = SceneTree::new("Root", "Control").unwrap();
    let root = t.root();
    let picker = t.add_child(root, "Picker", "ColorPicker").unwrap();
    t.set_property(picker, "edit_alpha", Variant::Bool(false))
        .unwrap();
    t.set_property(
        picker,
        "script",
        Variant::from("fn _color_changed(c) { print(\"changed\") }\n"),
    )
    .unwrap();
    let mut game = Game::new(t, InputMap::new());
    let drag = |game: &mut Game, x: f32, y: f32, down: bool| {
        game.handle(Event::MousePosition(Vec2::new(x, y)));
        game.handle(Event::Button {
            input: Input::MouseButton(0),
            down,
        });
        game.update(0.1);
    };
    // The square starts 8 in: its top right corner is pure red.
    drag(&mut game, 100.0, 100.0, true);
    drag(&mut game, 167.999, 8.0, true);
    drag(&mut game, 167.999, 8.0, false);
    // Once let go, moving the mouse changes nothing.
    drag(&mut game, 10.0, 100.0, false);
    assert!(game.failures().is_empty(), "{:?}", game.failures());
    assert_eq!(game.log(), ["changed", "changed"]);
    let color = game.tree().property(picker, "color").cloned();
    assert!(
        matches!(color, Some(Variant::Color(c)) if c.r > 0.99 && c.g < 0.01 && c.b < 0.01),
        "{color:?}"
    );
}

#[test]
fn a_node_turns_to_look_at_a_point() {
    use orbe_math::Vec3;
    use std::f32::consts::{FRAC_PI_2, PI};
    let mut t = SceneTree::new("Root", "Node3D").unwrap();
    let root = t.root();
    let holder = t.add_child(root, "Holder", "Node3D").unwrap();
    t.set_property(holder, "rotation", Variant::Vec3(Vec3::new(0.0, PI, 0.0)))
        .unwrap();
    let eye = t.add_child(holder, "Eye", "Node3D").unwrap();
    let flat = t.add_child(root, "Flat", "Node2D").unwrap();
    t.set_property(
        root,
        "script",
        Variant::from(
            "fn _ready() {\n look_at(\"Holder/Eye\", vec3(5, 0, 0))\n look_at(\"Flat\", vec2(0, 7))\n }\n",
        ),
    )
    .unwrap();
    let mut game = Game::new(t, InputMap::new());
    game.update(0.1);
    assert!(game.failures().is_empty(), "{:?}", game.failures());
    // Turned half round by its holder, it turns a quarter the other way to face +X.
    let Some(Variant::Vec3(r)) = game.tree().property(eye, "rotation") else {
        panic!("no rotation");
    };
    assert!((r.y - FRAC_PI_2).abs() < 1e-4 && r.x.abs() < 1e-4, "{r:?}");
    let Some(Variant::Float(a)) = game.tree().property(flat, "rotation") else {
        panic!("no rotation");
    };
    assert!((*a as f32 - FRAC_PI_2).abs() < 1e-4, "{a}");
}

#[test]
fn a_code_editor_indents_and_keeps_its_line_numbers_clear_of_the_text() {
    let props = [
        ("text", Variant::from("fn f() {")),
        ("indent_automatic", Variant::Bool(true)),
        ("indent_size", Variant::Int(2)),
        ("gutters_draw_line_numbers", Variant::Bool(true)),
    ];
    let (mut g, h) = control_game("CodeEdit", Vec2::new(300.0, 120.0), &props);
    // Past the numbers, far to the right of the first line: the caret goes to its end.
    click_at(&mut g, 250.0, 12.0);
    key_down(&mut g, "Enter");
    assert_eq!(field(&g, h).0, "fn f() {\n  ");
    g.type_text("x");
    g.update(0.016);
    key_down(&mut g, "Enter");
    assert_eq!(field(&g, h).0, "fn f() {\n  x\n  ");
    // Tab writes and the editor keeps the focus.
    key_down(&mut g, "Tab");
    g.type_text("y");
    g.update(0.016);
    assert_eq!(field(&g, h).0, "fn f() {\n  x\n    y");
}

#[test]
fn a_profiled_game_says_what_each_script_took() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let busy = t.add_child(root, "Busy", "Node2D").unwrap();
    t.set_property(
        busy,
        "script",
        Variant::from("fn _process(d) { let x = 0 }"),
    )
    .unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.update(0.02);
    assert!(g.take_profile().is_empty());
    g.set_profiling(true);
    g.update(0.02);
    let costs = g.take_profile();
    assert_eq!(
        costs.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(),
        ["Busy"]
    );
    assert!(g.take_profile().is_empty());
}

#[test]
fn a_game_starts_its_buses_at_the_project_volumes() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    t.set_property(
        root,
        "script",
        Variant::from("fn _ready() { print(str(bus_volume(\"Music\"))) }"),
    )
    .unwrap();
    let mut g = Game::new(t, InputMap::new());
    let music = orbe_audio::Bus::parse("Music", "0.5; echo").unwrap();
    g.set_buses(std::slice::from_ref(&music));
    g.update(0.02);
    assert_eq!(g.log(), ["0.5"]);
    assert_eq!(g.take_buses(), [music]);
}

#[test]
fn a_button_inside_a_viewport_is_not_pressed_where_it_is_not() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let holder = t.add_child(root, "Map", "SubViewportContainer").unwrap();
    let view = t.add_child(holder, "View", "SubViewport").unwrap();
    let button = t.add_child(view, "Go", "Button").unwrap();
    t.set_property(button, "size", Variant::Vec2(Vec2::new(40.0, 20.0)))
        .unwrap();
    t.set_property(
        button,
        "script",
        Variant::from("fn _pressed() { print(\"pressed\") }"),
    )
    .unwrap();
    let mut g = Game::new(t, InputMap::new());
    click_at(&mut g, 5.0, 5.0);
    assert!(g.log().is_empty(), "{:?}", g.log());
}

#[test]
fn a_button_in_a_sized_canvas_layer_is_pressed_where_it_shows() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let layer = t.add_child(root, "Hud", "CanvasLayer").unwrap();
    t.set_property(layer, "offset", Variant::Vec2(Vec2::new(100.0, 0.0)))
        .unwrap();
    t.set_property(layer, "scale", Variant::Vec2(Vec2::new(2.0, 2.0)))
        .unwrap();
    let button = t.add_child(layer, "Go", "Button").unwrap();
    t.set_property(button, "size", Variant::Vec2(Vec2::new(40.0, 20.0)))
        .unwrap();
    t.set_property(
        button,
        "script",
        Variant::from("fn _pressed() { print(\"pressed\") }"),
    )
    .unwrap();
    let mut g = Game::new(t, InputMap::new());
    click_at(&mut g, 50.0, 10.0);
    assert!(g.log().is_empty(), "{:?}", g.log());
    click_at(&mut g, 170.0, 30.0);
    assert_eq!(g.log(), ["pressed"]);
}

#[test]
fn a_link_of_a_rich_text_is_clicked_and_the_rest_lets_through() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let size = Variant::Vec2(Vec2::new(200.0, 40.0));
    let button = t.add_child(root, "Go", "Button").unwrap();
    t.set_property(button, "size", size.clone()).unwrap();
    let pressed = "fn _pressed() { print(\"under\") }";
    t.set_property(button, "script", Variant::from(pressed))
        .unwrap();
    let text = t.add_child(root, "Text", "RichTextLabel").unwrap();
    t.set_property(text, "size", size).unwrap();
    t.set_property(text, "font_size", Variant::Int(16)).unwrap();
    t.set_property(text, "bbcode_enabled", Variant::Bool(true))
        .unwrap();
    t.set_property(text, "text", Variant::from("[url=map]map[/url] rest"))
        .unwrap();
    let clicked = "fn _meta_clicked(meta) { print(meta) }";
    t.set_property(text, "script", Variant::from(clicked))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    click_at(&mut g, 5.0, 5.0);
    assert_eq!(g.log(), ["map"], "{:?}", g.failures());
    click_at(&mut g, 80.0, 5.0);
    assert_eq!(g.log(), ["map", "under"]);
}

#[test]
fn a_virtual_joystick_holds_its_actions_as_far_as_it_is_pushed() {
    let mut t = SceneTree::new("Root", "Node").unwrap();
    let root = t.root();
    let hud = t.add_child(root, "Hud", "CanvasLayer").unwrap();
    let stick = t.add_child(hud, "Stick", "VirtualJoystick").unwrap();
    t.set_property(stick, "size", Variant::Vec2(Vec2::new(200.0, 200.0)))
        .unwrap();
    let watcher = t.add_child(root, "Watcher", "Node").unwrap();
    t.set_property(
        watcher,
        "script",
        Variant::from(
            "fn _process(dt) {\n if pressed(\"ui_right\") { print(strength(\"ui_right\")) }\n }\n",
        ),
    )
    .unwrap();
    let mut game = Game::new(t, InputMap::new());
    let touch = |game: &mut Game, x: f32, y: f32, down: bool| {
        game.handle(Event::MousePosition(Vec2::new(x, y)));
        game.handle(Event::Button {
            input: Input::MouseButton(0),
            down,
        });
        game.update(0.1);
    };
    // The middle is at (100, 100) and the ring is 50 out: halfway is 25.
    touch(&mut game, 100.0, 100.0, true);
    assert!(game.log().is_empty(), "{:?}", game.log());
    touch(&mut game, 125.0, 100.0, true);
    // Far beyond the ring, even outside the node, it holds all the way.
    touch(&mut game, 500.0, 100.0, true);
    touch(&mut game, 500.0, 100.0, false);
    assert!(game.failures().is_empty(), "{:?}", game.failures());
    assert_eq!(game.log(), ["0.5", "1"]);
}

#[test]
fn a_wrapped_text_moves_and_answers_by_the_rows_it_shows() {
    let text = [("text", Variant::from("aaaa bbbb"))];
    // Room for five or six letters of 12 beside the bar, so the text shows in two rows.
    let (mut g, h) = control_game("TextEdit", Vec2::new(96.0, 80.0), &text);
    g.tree_mut()
        .set_property(h, "wrap_mode", Variant::Int(1))
        .unwrap();
    click_at(&mut g, 8.0, 12.0);
    key_down(&mut g, "ArrowDown");
    g.type_text("X");
    g.update(0.016);
    assert_eq!(field(&g, h).0, "aaaa Xbbbb");
    key_down(&mut g, "ArrowUp");
    g.type_text("Y");
    g.update(0.016);
    assert_eq!(field(&g, h).0, "aaaa Xbbbb".replacen("aaaa ", "aYaaa ", 1));
    // A click on the second row lands in it.
    click_at(&mut g, 8.0, 32.0);
    g.type_text("Z");
    g.update(0.016);
    assert_eq!(field(&g, h).0, "aYaaa ZXbbbb");
}

#[test]
fn a_foldable_container_folds_and_hides_what_it_holds() {
    let title = [("title", Variant::from("Options"))];
    let (mut g, h) = control_game("FoldableContainer", Vec2::new(160.0, 100.0), &title);
    let button = g.tree_mut().add_child(h, "Ok", "Button").unwrap();
    let pressed = |g: &Game| g.tree().property(button, "button_pressed").cloned();
    g.update(0.016);
    // The button fills the room under the title, which is 32 high.
    mouse(&mut g, 80.0, 60.0, Some(true));
    g.update(0.016);
    assert_eq!(pressed(&g), Some(Variant::Bool(true)));
    mouse(&mut g, 80.0, 60.0, Some(false));
    g.update(0.016);
    click_at(&mut g, 40.0, 12.0);
    assert_eq!(g.tree().property(h, "folded"), Some(&Variant::Bool(true)));
    mouse(&mut g, 80.0, 60.0, Some(true));
    g.update(0.016);
    assert_ne!(pressed(&g), Some(Variant::Bool(true)), "it is hidden");
    mouse(&mut g, 80.0, 60.0, Some(false));
    g.update(0.016);
    key_down(&mut g, "Enter");
    assert_eq!(g.tree().property(h, "folded"), Some(&Variant::Bool(false)));
}

#[test]
fn a_bone_remembers_where_it_started_so_its_skin_follows() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let skeleton = t.add_child(root, "Skeleton", "Skeleton2D").unwrap();
    let arm = t.add_child(skeleton, "Arm", "Bone2D").unwrap();
    t.set_property(arm, "position", Variant::Vec2(Vec2::new(10.0, 0.0)))
        .unwrap();
    let mut game = Game::new(t, InputMap::default());
    game.update(0.016);
    let rest = game.tree().property(arm, "rest").cloned().unwrap();
    let six = [1.0, 0.0, 0.0, 1.0, 10.0, 0.0].map(Variant::Float);
    assert_eq!(
        rest.get("$transform2d"),
        Some(&Variant::Array(six.to_vec()))
    );
}

#[test]
fn a_script_asks_a_web_server_and_hears_the_answer() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.read(&mut [0; 2048]).unwrap();
        let answer = "HTTP/1.1 200 OK\r\ncontent-length: 12\r\n\r\n{\"best\": 41}";
        stream.write_all(answer.as_bytes()).unwrap();
    });
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let ask = t.add_child(root, "Ask", "HTTPRequest").unwrap();
    let script = format!(
        "fn _ready() {{ request(\".\", \"{url}\") }}\n\
         fn _request_completed(reply) {{ \
         set(\".\", \"best\", parse_json(reply[\"body\"])[\"best\"] + 1) }}"
    );
    t.set_property(ask, "script", Variant::from(script.as_str()))
        .unwrap();
    let mut game = Game::new(t, InputMap::default());
    for _ in 0..500 {
        game.update(0.016);
        if game.tree().property(ask, "best").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        game.failures().is_empty(),
        "{:?}",
        game.failures().first().map(|f| &f.error)
    );
    assert_eq!(game.tree().property(ask, "best"), Some(&Variant::Int(42)));
    server.join().unwrap();
}

#[test]
fn a_menu_bar_opens_its_menus_and_moves_between_them() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let bar = t.add_child(root, "Bar", "MenuBar").unwrap();
    let set = |t: &mut SceneTree, h, k: &str, v: Variant| t.set_property(h, k, v).unwrap();
    set(&mut t, bar, "size", Variant::Vec2(Vec2::new(300.0, 32.0)));
    for name in ["File", "Edit"] {
        let menu = t.add_child(bar, name, "PopupMenu").unwrap();
        set(&mut t, menu, "item_count", Variant::Int(2));
        for i in 0..2 {
            let text = Variant::Str(format!("{name} {i}"));
            set(&mut t, menu, &format!("item_{i}/text"), text);
        }
        let script = format!("fn _id_pressed(i) {{ print(\"{name} \" + str(i)) }}");
        set(&mut t, menu, "script", Variant::Str(script));
    }
    let titles = orbe_ui::bar_titles(&t, bar);
    let (file, edit) = (titles[0].clone(), titles[1].clone());
    let mut g = Game::new(t, InputMap::new());
    let open = |g: &Game, m| g.tree().property(m, "popup_open") == Some(&Variant::Bool(true));
    click_at(&mut g, file.x + 5.0, 10.0);
    assert!(open(&g, file.menu) && !open(&g, edit.menu));
    // The pointer on the next title changes the menu.
    mouse(&mut g, edit.x + 5.0, 10.0, None);
    g.update(0.016);
    assert!(!open(&g, file.menu) && open(&g, edit.menu));
    // Its second row is picked.
    let row = orbe_ui::row_height(g.tree(), bar);
    click_at(&mut g, edit.x + 5.0, 32.0 + row * 1.5);
    assert_eq!(g.log(), ["Edit 1"]);
    assert!(!open(&g, edit.menu));
}

#[test]
fn a_colour_button_opens_a_panel_and_picks_from_it() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let b = t.add_child(root, "C", "ColorPickerButton").unwrap();
    let set = |t: &mut SceneTree, k: &str, v: Variant| t.set_property(b, k, v).unwrap();
    set(&mut t, "size", Variant::Vec2(Vec2::new(60.0, 32.0)));
    let script = "fn _color_changed(c) { print(\"changed\") }\n\
                  fn _popup_closed() { print(\"closed\") }";
    set(&mut t, "script", Variant::Str(script.into()));
    let mut g = Game::new(t, InputMap::new());
    click_at(&mut g, 10.0, 10.0);
    let size = Vec2::new(60.0, 32.0);
    let p = orbe_ui::picker(g.tree(), b, size).expect("open");
    // The top right corner of the square is the hue at full strength: red.
    let [x, y, w, _] = p.square;
    click_at(&mut g, x + w - 0.01, y);
    let color = orbe_ui::picker_color(g.tree(), b);
    assert!(
        color.r > 0.99 && color.g < 0.01 && color.b < 0.01,
        "{color:?}"
    );
    // A third of the way down the hues is green.
    let [x, y, w, h] = p.hue;
    click_at(&mut g, x + w / 2.0, y + h / 3.0);
    let color = orbe_ui::picker_color(g.tree(), b);
    assert!(color.g > 0.99 && color.r < 0.02, "{color:?}");
    let [x, y, w, h] = p.alpha.expect("alpha");
    click_at(&mut g, x + w / 2.0, y + h / 2.0);
    assert!((orbe_ui::picker_color(g.tree(), b).a - 0.5).abs() < 0.01);
    click_at(&mut g, 700.0, 500.0);
    assert!(orbe_ui::picker(g.tree(), b, size).is_none());
    assert_eq!(g.log(), ["changed", "changed", "changed", "closed"]);
}

#[test]
fn a_tab_bar_changes_tab_by_click_and_keys() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let b = t.add_child(root, "T", "TabBar").unwrap();
    let set = |t: &mut SceneTree, k: &str, v: Variant| t.set_property(b, k, v).unwrap();
    set(&mut t, "size", Variant::Vec2(Vec2::new(300.0, 32.0)));
    set(&mut t, "tab_count", Variant::Int(3));
    for i in 0..3 {
        let title = Variant::Str(format!("Tab {i}"));
        set(&mut t, &format!("tab_{i}/title"), title);
    }
    let script = "fn _tab_changed(i) { print(\"tab \" + str(i)) }";
    set(&mut t, "script", Variant::Str(script.into()));
    let second = orbe_ui::tabs(&t, b, 300.0)[1].clone();
    let mut g = Game::new(t, InputMap::new());
    click_at(&mut g, second.left + 5.0, 10.0);
    assert_eq!(g.log(), ["tab 1"]);
    key_down(&mut g, "ArrowRight");
    assert_eq!(g.log(), ["tab 1", "tab 2"]);
}

#[test]
fn a_3d_notifier_hears_the_camera_turn_to_it_and_away() {
    let mut t = SceneTree::new("Root", "Node3D").unwrap();
    let root = t.root();
    t.add_child(root, "Eye", "Camera3D").unwrap();
    let n = t.add_child(root, "N", "VisibleOnScreenNotifier3D").unwrap();
    let at = |z: f32| Variant::Vec3(orbe_math::Vec3::new(0.0, 0.0, z));
    t.set_property(n, "position", at(-10.0)).unwrap();
    let script = "fn _screen_entered() { print(\"in\") }\n\
                  fn _screen_exited() { print(\"out\") }";
    t.set_property(n, "script", Variant::Str(script.into()))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.see(Vec2::ZERO, Vec2::new(640.0, 360.0));
    g.update(0.016);
    assert_eq!(g.log(), ["in"]);
    // Behind the camera.
    g.tree_mut().set_property(n, "position", at(10.0)).unwrap();
    g.update(0.016);
    assert_eq!(g.log(), ["in", "out"]);
}

#[test]
fn a_3d_notifier_is_seen_as_wide_as_a_flat_camera_sees() {
    let mut t = SceneTree::new("Root", "Node3D").unwrap();
    let root = t.root();
    let eye = t.add_child(root, "Eye", "Camera3D").unwrap();
    t.set_property(eye, "projection", Variant::Int(1)).unwrap();
    t.set_property(eye, "size", Variant::Float(6.0)).unwrap();
    let n = t.add_child(root, "N", "VisibleOnScreenNotifier3D").unwrap();
    let at = |y: f32| Variant::Vec3(orbe_math::Vec3::new(0.0, y, -50.0));
    // Its box reaches one unit around it, and the camera three up.
    t.set_property(n, "position", at(4.5)).unwrap();
    let script = "fn _screen_entered() { print(\"in\") }\n\
                  fn _screen_exited() { print(\"out\") }";
    t.set_property(n, "script", Variant::Str(script.into()))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.see(Vec2::ZERO, Vec2::new(640.0, 360.0));
    g.update(0.016);
    assert!(g.log().is_empty(), "{:?}", g.log());
    g.tree_mut().set_property(n, "position", at(3.5)).unwrap();
    g.update(0.016);
    assert_eq!(g.log(), ["in"]);
}

#[test]
fn a_popup_goes_when_pressed_outside_or_escaped() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let p = t.add_child(root, "P", "PopupPanel").unwrap();
    let set = |t: &mut SceneTree, k: &str, v: Variant| t.set_property(p, k, v).unwrap();
    set(&mut t, "size", Variant::Vec2(Vec2::new(100.0, 60.0)));
    let script = "fn _popup_hide() { print(\"hidden\") }";
    set(&mut t, "script", Variant::Str(script.into()));
    let mut g = Game::new(t, InputMap::new());
    let shown = |g: &Game| g.tree().property(p, "visible") != Some(&Variant::Bool(false));
    click_at(&mut g, 20.0, 20.0);
    assert!(shown(&g));
    click_at(&mut g, 300.0, 200.0);
    assert!(!shown(&g));
    g.tree_mut()
        .set_property(p, "visible", Variant::Bool(true))
        .unwrap();
    g.update(0.016);
    key_down(&mut g, "Escape");
    assert!(!shown(&g));
    assert_eq!(g.log(), ["hidden", "hidden"]);
}

#[test]
fn a_synchronizer_keeps_the_guests_like_the_host() {
    let scene = |script: &str| {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let ball = t.add_child(root, "Ball", "Node2D").unwrap();
        t.set_property(ball, "position", Variant::Vec2(Vec2::ZERO))
            .unwrap();
        let sync = t
            .add_child(ball, "Sync", "MultiplayerSynchronizer")
            .unwrap();
        let names = vec![Variant::Str("position".into())];
        t.set_property(sync, "properties", Variant::Array(names))
            .unwrap();
        t.set_property(root, "script", Variant::Str(script.into()))
            .unwrap();
        (Game::new(t, InputMap::new()), ball)
    };
    let (mut host, moved) = scene("fn _ready() { print(str(net_host(0))) }");
    host.update(0.02);
    let port = host.log()[0].clone();
    let (mut guest, seen) = scene(&format!(
        "fn _ready() {{ net_join(\"127.0.0.1\", {port}) }}\n\
         fn _net_message(from, data) {{ print(\"script heard\") }}"
    ));
    let there = Variant::Vec2(Vec2::new(40.0, 7.0));
    host.tree_mut()
        .set_property(moved, "position", there.clone())
        .unwrap();
    for _ in 0..1000 {
        host.update(0.02);
        guest.update(0.02);
        if guest.tree().property(seen, "position") == Some(&there) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(guest.tree().property(seen, "position"), Some(&there));
    assert!(guest.log().is_empty());
}

#[test]
fn a_spawner_makes_on_the_guest_what_the_host_spawns() {
    let game = |script: String| {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let spawner = t.add_child(root, "Spawner", "MultiplayerSpawner").unwrap();
        let scenes = vec![Variant::Str("res://coin.orbe".into())];
        t.set_property(spawner, "spawnable_scenes", Variant::Array(scenes))
            .unwrap();
        t.set_property(root, "script", Variant::Str(script))
            .unwrap();
        Game::with_scenes(
            t,
            InputMap::new(),
            Box::new(|_| SceneTree::new("Coin", "Node2D").map_err(|e| e.to_string())),
        )
    };
    let mut host = game(
        "fn _ready() { print(str(net_host(0))) }\n\
         fn _peer_joined(id) { spawn(\"res://coin.orbe\", \".\", vec2(5, 6)) }"
            .to_string(),
    );
    host.update(0.02);
    let port = host.log()[0].clone();
    let mut guest = game(format!("fn _ready() {{ net_join(\"127.0.0.1\", {port}) }}"));
    let coin = |g: &Game| g.tree().find(g.tree().root(), "Coin");
    for _ in 0..1000 {
        host.update(0.02);
        guest.update(0.02);
        if coin(&guest).is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let c = coin(&guest).expect("the coin");
    assert_eq!(
        guest.tree().property(c, "position"),
        Some(&Variant::Vec2(Vec2::new(5.0, 6.0)))
    );
}

#[test]
fn a_player_calls_a_remote_function_and_no_other() {
    let game = |script: String| {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        t.set_property(root, "script", Variant::Str(script))
            .unwrap();
        Game::new(t, InputMap::new())
    };
    let mut host = game(
        "fn _ready() { print(str(net_host(0))) }\n\
         fn rpc_hit(from, damage) { print(str(from) + \" \" + str(damage)) }\n\
         fn secret(from) { print(\"no\") }"
            .to_string(),
    );
    host.update(0.02);
    let port = host.log()[0].clone();
    let mut guest = game(format!(
        "fn _ready() {{ net_join(\"127.0.0.1\", {port}) }}\n\
         fn _net_connected(id) {{ net_send({{\"$call\": \".\", \"function\": \"secret\", \"args\": []}})\n \
         net_call(\".\", \"rpc_hit\", [3]) }}"
    ));
    for _ in 0..1000 {
        host.update(0.02);
        guest.update(0.02);
        if host.log().len() > 1 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(host.failures().is_empty(), "{:?}", host.failures());
    assert!(guest.failures().is_empty(), "{:?}", guest.failures());
    assert_eq!(host.log().get(1..), Some(&["2 3".to_string()][..]));
}

#[test]
fn a_paused_game_holds_its_sounds() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    t.add_child(root, "Music", "AudioStreamPlayer").unwrap();
    t.set_property(
        root,
        "script",
        Variant::Str("fn _ready() { pause(true) }".into()),
    )
    .unwrap();
    let mut g = Game::new(t, InputMap::new());
    assert!(g.held_sounds().is_empty());
    g.update(0.02);
    assert_eq!(g.held_sounds(), ["Music"]);
}

#[test]
fn a_link_button_opens_web_pages_only() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let l = t.add_child(root, "Site", "LinkButton").unwrap();
    t.set_property(l, "size", Variant::Vec2(Vec2::new(100.0, 30.0)))
        .unwrap();
    t.set_property(l, "uri", Variant::Str("https://example.org".into()))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    click_at(&mut g, 20.0, 10.0);
    assert_eq!(g.take_links(), ["https://example.org"]);
    for odd in ["file:///etc/passwd", "https://a b", "javascript:alert(1)"] {
        g.tree_mut()
            .set_property(l, "uri", Variant::Str(odd.into()))
            .unwrap();
        click_at(&mut g, 20.0, 10.0);
        assert!(g.take_links().is_empty(), "{odd}");
    }
}

#[test]
fn scripts_hear_each_input_event_as_it_was() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let script =
        "fn _input(e) {\n if e.type == \"key\" { print(e.key + \" \" + str(e.pressed)) }\n \
                  if e.type == \"mouse_motion\" { print(str(e.relative.x)) }\n}";
    t.set_property(root, "script", Variant::Str(script.into()))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.update(0.02);
    key_down(&mut g, "A");
    g.handle(Event::MousePosition(Vec2::new(7.0, 0.0)));
    g.update(0.02);
    assert!(g.failures().is_empty(), "{:?}", g.failures());
    assert_eq!(g.log(), ["A true", "A false", "7"]);
}

#[test]
fn controls_show_their_texts_in_the_language_being_played() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let l = t.add_child(root, "Title", "Label").unwrap();
    t.set_property(
        root,
        "script",
        Variant::Str("fn _ready() { set_locale(\"es\") }".into()),
    )
    .unwrap();
    let mut g = Game::new(t, InputMap::new());
    g.set_translations(Translations::parse("key,en,es\nPLAY,Play,Jugar\n").unwrap());
    assert_eq!(g.tree().said(l, "PLAY"), "Play");
    g.update(0.02);
    assert_eq!(g.tree().said(l, "PLAY"), "Jugar");
    assert_eq!(g.tree().said(l, "Other"), "Other");
    g.tree_mut()
        .set_property(root, "auto_translate_mode", Variant::Int(2))
        .unwrap();
    assert_eq!(g.tree().said(l, "PLAY"), "PLAY");
}

#[test]
fn a_grid_map_can_be_stood_on() {
    let mut t = SceneTree::new("Root", "Node3D").unwrap();
    let root = t.root();
    let g = t.add_child(root, "Floor", "GridMap").unwrap();
    let mut game = Game::new(t, InputMap::new());
    game.set_shaper(Box::new(|_, _| {
        vec![[
            orbe_math::Vec3::ZERO,
            orbe_math::Vec3::X,
            orbe_math::Vec3::Y,
        ]]
    }));
    assert!(game.tree().find(g, "CSGSolid").is_some());
}

#[test]
fn a_script_builds_a_grid_and_its_bodies_follow() {
    let mut t = SceneTree::new("Root", "Node3D").unwrap();
    let root = t.root();
    let g = t.add_child(root, "Floor", "GridMap").unwrap();
    t.add_child(g, "Wall", "MeshInstance3D").unwrap();
    let code = "fn _process(d) {\n if time() < 0.15 {\n  set_cell(\"Floor\", vec3(1, 0, -2), \"Wall\", 5)\n  set_cell(\"Floor\", vec3(0, 0, 0), \"\")\n  print(get_cell(\"Floor\", vec3(1, 0, -2)))\n  print(get_cell(\"Floor\", vec3(9, 9, 9)))\n } else {\n  erase_cell(\"Floor\", vec3(1, 0, -2))\n  erase_cell(\"Floor\", vec3(0, 0, 0))\n }\n}";
    t.set_property(root, "script", Variant::Str(code.into()))
        .unwrap();
    let mut game = Game::new(t, InputMap::new());
    game.set_shaper(Box::new(|tree, h| {
        let filled = orbe_tiles::grid::filled(tree, h);
        filled.map(|_| [orbe_math::Vec3::ZERO; 3]).collect()
    }));
    assert!(game.tree().find(g, "CSGSolid").is_none());
    game.update(0.1);
    assert_eq!(game.log(), ["Wall", "nil"]);
    let cells = orbe_tiles::grid::cells(game.tree(), g);
    assert_eq!(cells.len(), 2);
    assert_eq!(cells[&(1, 0, -2)].turns, 1);
    assert!(game.tree().find(g, "CSGSolid").is_some());
    game.update(0.1);
    assert!(orbe_tiles::grid::cells(game.tree(), g).is_empty());
    assert!(game.tree().find(g, "CSGSolid").is_none());
}

#[test]
fn a_grid_takes_only_pieces_it_has() {
    let mut t = SceneTree::new("Root", "Node3D").unwrap();
    let root = t.root();
    t.add_child(root, "Floor", "GridMap").unwrap();
    let code = "fn _ready() {\n set_cell(\"Floor\", vec3(0, 0, 0), \"Gate\")\n}";
    t.set_property(root, "script", Variant::Str(code.into()))
        .unwrap();
    let mut game = Game::new(t, InputMap::new());
    game.update(0.1);
    let error = game.failures()[0].error.to_string();
    assert!(error.contains("no piece `Gate`"), "{error}");
}

#[test]
fn tiles_block_with_their_own_shape_and_scripts_know_them() {
    use orbe_tiles::rules::{Blocks, Rules, RULES};
    let mut rules = Rules::default();
    // Water that is only drawn, a slab one can jump up through and a land of three by three.
    rules.change((1, 0), |r| {
        r.blocks = Blocks::Nothing;
        r.name = "water".into();
    });
    rules.change((2, 0), |r| {
        let half = [(0.0, 0.5), (1.0, 0.5), (1.0, 1.0), (0.0, 1.0)];
        r.blocks = Blocks::Inside(half.map(|(x, y)| Vec2::new(x, y)).to_vec());
        r.one_way = true;
    });
    rules.block((4, 0), 3);
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let map = t.add_child(root, "Map", "TileMapLayer").unwrap();
    let mut cells = orbe_tiles::Cells::new();
    for (x, tile) in [(0, 0), (4, 1), (8, 2)] {
        for i in 0..3 {
            cells.insert((x + i, 5), (tile, 0));
        }
    }
    for (key, v) in [
        ("tile_size", Variant::Vec2(Vec2::new(20.0, 20.0))),
        ("solid", Variant::Bool(true)),
        (orbe_tiles::CELLS, orbe_tiles::encode(&cells)),
        (RULES, rules.encode().unwrap()),
    ] {
        t.set_property(map, key, v).unwrap();
    }
    let mut fall = |name: &str, x: f32, y: f32| {
        let b = body(&mut t, name, "RigidBody2D", Vec2::new(x, y));
        t.set_property(b, "size", Variant::Vec2(Vec2::new(10.0, 10.0)))
            .unwrap();
        b
    };
    let whole = fall("Whole", 30.0, 60.0);
    let wet = fall("Wet", 110.0, 60.0);
    let slab = fall("Slab", 200.0, 60.0);
    let below = fall("Below", 170.0, 140.0);
    let up = Variant::Vec2(Vec2::new(0.0, -500.0));
    t.set_property(below, "linear_velocity", up).unwrap();
    let code = r#"fn _ready() {
        print(cell_name("Map", vec2(4, 5)))
        print(cell_name("Map", vec2(0, 5)))
        print(cell_at("Map", vec2(105, 110)))
        for x in range(3) {
            set_land("Map", vec2(x, 20), 3)
            set_land("Map", vec2(x, 21), 3)
        }
        print(get_cell("Map", vec2(0, 20)))
        print(get_cell("Map", vec2(1, 21)))
        erase_cell("Map", vec2(0, 20))
        erase_cell("Map", vec2(0, 21))
        print(get_cell("Map", vec2(1, 20)))
        set_land("Map", vec2(9, 9), 5)
    }"#;
    t.set_property(root, "script", Variant::from(code)).unwrap();
    let mut g = Game::new(t, InputMap::new());
    let mut highest = f32::MAX;
    for _ in 0..180 {
        g.update(1.0 / 60.0);
        highest = highest.min(position(&g, below).y);
    }
    let y = |h| position(&g, h).y;
    assert!((y(whole) - 95.0).abs() < 1.0, "{}", y(whole));
    assert!(y(wet) > 200.0);
    assert!((y(slab) - 105.0).abs() < 1.0, "{}", y(slab));
    // It went up through the slab and came to rest on it.
    assert!(highest < 100.0, "{highest}");
    assert!((y(below) - 105.0).abs() < 1.0, "{}", y(below));
    assert_eq!(
        g.log(),
        ["water", "nil", "(5, 5)", "(4, 0)", "(5, 2)", "(4, 0)"]
    );
    let failure = &g.failures()[0].error.message;
    assert!(failure.contains("no land 5"), "{failure}");
}

#[test]
fn a_script_asks_a_path_how_long_it_is_and_where_things_are() {
    let mut t = SceneTree::from_text(
        "orbe_scene 1\nnode \"W\" \"Node\"\nnode \"A\" \"Path2D\" parent \".\"\n\
         position = vec2(100, 0)\npoints = [vec2(0, 0), vec2(30, 0), vec2(30, 40)]\n\
         node \"B\" \"Path3D\" parent \".\"\nposition = vec3(0, 5, 0)\n\
         points = [vec3(0, 0, 0), vec3(0, 0, 9)]\n",
    )
    .unwrap();
    let root = t.root();
    let code = "fn _ready() {\n print(path_length(\"A\"))\n print(path_point(\"A\", 40))\n\
         print(path_nearest(\"A\", vec2(170, 20)))\n print(path_point(\"B\", 100.0))\n\
         print(path_nearest(\"B\", vec3(3, 5, 4)))\n path_length(\"C\")\n}";
    t.set_property(root, "script", Variant::from(code)).unwrap();
    let mut game = Game::new(t, InputMap::new());
    game.update(0.01);
    assert_eq!(game.log(), ["70", "(130, 10)", "50", "(0, 5, 9)", "4"]);
    let told = game.failures().first().map(|f| f.error.message.clone());
    assert_eq!(told.as_deref(), Some("no path at `C`"));
}
