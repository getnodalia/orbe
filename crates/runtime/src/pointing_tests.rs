// SPDX-License-Identifier: MIT
use super::*;
use orbe_input::Input;

const TELLS: &str = "fn _mouse_entered() { print(\\\"in\\\") }\\nfn _mouse_exited() { print(\\\"out\\\") }\\nfn _input_event(e) { if e.type == \\\"mouse_button\\\" { print([e.pressed, e.place, e.normal]) } }";

/// A screen of 400 by 200 with a camera at the origin that looks down -Z, as far to each side up
/// and down as it goes away, and a ball of one unit, ten away from it.
fn game(eye: &str, more: &str) -> Game {
    let scene = format!(
        r#"orbe_scene 1
node "Root" "Node3D"
node "Eye" "Camera3D" parent "."
fov = 90.0
{eye}
node "Ball" "StaticBody3D" parent "."
position = vec3(0.0, 0.0, -10.0)
shape = "sphere"
radius = 1.0
script = "{TELLS}"
{more}
"#
    );
    let mut t = SceneTree::from_text(&scene).unwrap();
    t.set_screen(Vec2::new(400.0, 200.0));
    let mut g = Game::new(t, InputMap::new());
    g.update(1.0 / 60.0);
    g
}

fn point(g: &mut Game, x: f32, y: f32) {
    g.handle(Event::MousePosition(Vec2::new(x, y)));
    g.update(1.0 / 60.0);
}

fn press(g: &mut Game, down: bool) {
    let input = Input::MouseButton(1);
    g.handle(Event::Button { input, down });
    g.update(1.0 / 60.0);
}

fn log(g: &Game) -> String {
    assert!(g.failures().is_empty(), "{:?}", g.failures()[0].error);
    g.log().join(" ")
}

fn set(g: &mut Game, path: &str, key: &str, value: Variant) {
    let t = g.tree_mut();
    let h = t.find(t.root(), path).unwrap();
    t.set_property(h, key, value).unwrap();
}

#[test]
fn a_body_feels_the_pointer_come_press_and_go() {
    let mut g = game("", "");
    point(&mut g, 300.0, 100.0);
    assert_eq!(log(&g), "");
    point(&mut g, 200.0, 100.0);
    press(&mut g, true);
    let told = log(&g);
    assert!(told.starts_with("in [true, (0, 0, -9"), "{told}");
    assert!(told.ends_with(", 1)]"), "{told}");
    point(&mut g, 300.0, 100.0);
    press(&mut g, false);
    assert_eq!(log(&g), format!("{told} out"));
}

#[test]
fn what_a_press_holds_is_told_of_its_end_anywhere() {
    let mut g = game("", "");
    set(&mut g, "Ball", "input_capture_on_drag", Variant::Bool(true));
    point(&mut g, 200.0, 100.0);
    press(&mut g, true);
    point(&mut g, 300.0, 100.0);
    press(&mut g, false);
    assert!(log(&g).ends_with("out [false, nil, nil]"), "{}", log(&g));
    press(&mut g, true);
    assert!(log(&g).ends_with("nil]"), "it is let go");
}

#[test]
fn the_nearest_that_feels_it_takes_the_pointer() {
    let near = r#"node "Near" "Area3D" parent "."
position = vec3(0.0, 0.0, -5.0)
shape = "box"
size = vec3(1.0, 1.0, 1.0)"#;
    let mut g = game("", near);
    point(&mut g, 200.0, 100.0);
    assert_eq!(log(&g), "", "the area is before it");
    for (key, no) in [("input_ray_pickable", false), ("visible", false)] {
        set(&mut g, "Near", key, Variant::Bool(no));
        point(&mut g, 200.0, 100.0);
        assert!(log(&g).ends_with("in"));
        set(&mut g, "Near", key, Variant::Bool(true));
        point(&mut g, 200.0, 100.0);
        assert!(log(&g).ends_with("out"));
    }
    // The camera being inside of an area does not keep it from the rest.
    set(
        &mut g,
        "Near",
        "size",
        Variant::Vec3(orbe_math::Vec3::ONE * 30.0),
    );
    point(&mut g, 200.0, 100.0);
    assert!(log(&g).ends_with("in"));
}

#[test]
fn a_flat_body_and_a_control_go_before_the_deep_ones() {
    let more = format!(
        r#"node "Coin" "Area2D" parent "."
position = vec2(200.0, 100.0)
shape = "circle"
radius = 20.0
input_pickable = true
script = "{TELLS}"
node "Button" "Button" parent "."
position = vec2(100.0, 85.0)
size = vec2(88.0, 30.0)"#
    );
    let mut g = game("", &more);
    point(&mut g, 200.0, 100.0);
    press(&mut g, true);
    assert_eq!(log(&g), "in [true, (200, 100), (0, 0)]");
    // On the button, which keeps it.
    point(&mut g, 185.0, 100.0);
    assert!(log(&g).ends_with("] out"), "{}", log(&g));
    point(&mut g, 200.0, 100.0);
    set(&mut g, "Coin", "input_pickable", Variant::Bool(false));
    point(&mut g, 200.0, 100.0);
    assert!(log(&g).ends_with("out in in out"), "{}", log(&g));
}

#[test]
fn whoever_is_connected_hears_it_too() {
    let more = r#"node "Ear" "Node" parent "."
script = "fn _ready() { connect(\"../Ball\", \"input_event\", \"hear\") }\nfn hear(e) { print(e.type) }""#;
    let mut g = game("", more);
    point(&mut g, 200.0, 100.0);
    assert!(log(&g).contains("mouse_motion"), "{}", log(&g));
}

/// What a script says of `code`.
fn says(eye: &str, code: &str) -> String {
    let more = format!("node \"S\" \"Node\" parent \".\"\nscript = \"fn _ready() {{ {code} }}\"");
    log(&game(eye, &more))
}

#[test]
fn a_script_looks_through_the_screen_and_back() {
    let hit = "let r = screen_ray(vec2(200, 100))\\nprint(ray(r.from, r.to).node)";
    assert!(says("", hit).contains("Ball"));
    let ends = "let r = screen_ray(vec2(300, 50))\\nlet p = on_screen(r.to)\\nprint([round(p.x), round(p.y)])";
    let eyes = [
        "",
        "keep_aspect = 0",
        "h_offset = 3.0\nv_offset = -2.0",
        "projection = 1\nsize = 6.0\nposition = vec3(3.0, 1.0, 2.0)",
        "projection = 2\nsize = 0.1\nfrustum_offset = vec2(0.05, 0.02)",
        "projection = 2\nfrustum_offset = vec2(0.05, 0.02)",
    ];
    for eye in eyes {
        assert_eq!(says(eye, ends), "[300, 50]", "{eye}");
    }
    assert_eq!(says("", "print(on_screen(vec3(0, 0, 5)))"), "nil");
    // One unit to the right, seen from two away with half a right angle to each side up.
    let places = [
        ("", "[250, 100]"),
        ("keep_aspect = 0", "[300, 100]"),
        ("h_offset = 1.0", "[200, 100]"),
        (
            "projection = 2\nfrustum_offset = vec2(0.025, 0.0)",
            "[200, 100]",
        ),
    ];
    for (eye, at) in places {
        let code = "let p = on_screen(vec3(1, 0, -2))\\nprint([round(p.x), round(p.y)])";
        assert_eq!(says(eye, code), at, "{eye}");
    }
    assert_eq!(says("enabled = false", "print(screen_ray())"), "nil");
}

#[test]
fn a_notifier_is_seen_as_the_camera_is_moved_aside() {
    let more = r#"node "N" "VisibleOnScreenNotifier3D" parent "."
position = vec3(-24.0, 0.0, -10.0)
script = "fn _screen_entered() { print(\"in\") }""#;
    for (eye, seen) in [
        ("", ""),
        ("h_offset = -5.0", "in"),
        ("frustum_offset = vec2(-0.05, 0.0)", ""),
        ("projection = 2\nfrustum_offset = vec2(-0.05, 0.0)", "in"),
    ] {
        let mut g = game(eye, more);
        g.see(Vec2::ZERO, Vec2::new(400.0, 200.0));
        g.update(1.0 / 60.0);
        g.update(1.0 / 60.0);
        assert_eq!(log(&g), seen, "{eye}");
    }
}
