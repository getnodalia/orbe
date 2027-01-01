// SPDX-License-Identifier: MIT
//! What the pointer, the arrows and a pad reach.

use crate::Game;
use orbe_core::{Handle, Variant};
use orbe_input::{key_code, Event, Input, InputMap, MouseMode};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};

const DT: f64 = 0.016;

fn vec(x: f32, y: f32) -> Variant {
    Variant::Vec2(Vec2::new(x, y))
}

fn set(t: &mut SceneTree, h: Handle<Node>, key: &str, value: Variant) {
    t.set_property(h, key, value).unwrap();
}

fn put(
    t: &mut SceneTree,
    parent: Handle<Node>,
    (name, kind): (&str, &str),
    [x, y, w, h]: [f32; 4],
) -> Handle<Node> {
    let c = t.add_child(parent, name, kind).unwrap();
    set(t, c, "position", vec(x, y));
    set(t, c, "size", vec(w, h));
    let script = format!("fn _pressed() {{ print(\"{name}\") }}");
    set(t, c, "script", Variant::Str(script));
    c
}

fn point(g: &mut Game, x: f32, y: f32) {
    g.handle(Event::MousePosition(Vec2::new(x, y)));
    g.update(DT);
}

fn tap(g: &mut Game, input: Input) {
    for down in [true, false] {
        g.handle(Event::Button { input, down });
        g.update(DT);
    }
}

fn click(g: &mut Game, x: f32, y: f32) {
    point(g, x, y);
    tap(g, Input::MouseButton(0));
    g.update(DT);
}

fn key(g: &mut Game, name: &str) {
    tap(g, Input::Key(key_code(name).unwrap()));
}

fn focus(g: &Game) -> String {
    let all = g.tree().subtree(g.tree().root());
    let on = all
        .into_iter()
        .find(|h| g.tree().property(*h, "focused") == Some(&Variant::Bool(true)));
    on.and_then(|h| g.tree().node(h))
        .map_or(String::new(), |n| n.name().to_string())
}

#[test]
fn a_turned_and_enlarged_button_answers_where_it_is_drawn() {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let b = put(&mut t, root, ("B", "Button"), [100.0, 100.0, 40.0, 20.0]);
    set(
        &mut t,
        b,
        "rotation",
        Variant::Float(std::f64::consts::FRAC_PI_2),
    );
    set(&mut t, b, "scale", vec(2.0, 2.0));
    let mut g = Game::new(t, InputMap::new());
    // It goes 80 down and 40 to the left of its corner.
    click(&mut g, 110.0, 110.0);
    assert!(g.log().is_empty());
    click(&mut g, 70.0, 170.0);
    assert_eq!(g.log(), ["B"]);
}

#[test]
fn what_is_painted_over_answers_first() {
    let mut t = SceneTree::new("Root", "Control").unwrap();
    let root = t.root();
    let at = [0.0, 0.0, 50.0, 50.0];
    let low = put(&mut t, root, ("Low", "Button"), at);
    let high = put(&mut t, root, ("High", "Button"), at);
    let mut g = Game::new(t.clone(), InputMap::new());
    click(&mut g, 10.0, 10.0);
    assert_eq!(g.log(), ["High"]);
    assert_eq!(
        g.tree().property(low, "hovered"),
        Some(&Variant::Bool(false))
    );
    set(&mut t, low, "z_index", Variant::Int(1));
    let mut g = Game::new(t.clone(), InputMap::new());
    click(&mut g, 10.0, 10.0);
    assert_eq!(g.log(), ["Low"]);
    // One that is off covers all the same, unless it lets the mouse through.
    set(&mut t, low, "disabled", Variant::Bool(true));
    let mut g = Game::new(t.clone(), InputMap::new());
    click(&mut g, 10.0, 10.0);
    assert!(g.log().is_empty());
    set(&mut t, low, "mouse_filter", Variant::Int(2));
    let mut g = Game::new(t.clone(), InputMap::new());
    click(&mut g, 10.0, 10.0);
    assert_eq!(g.log(), ["High"]);
    let _ = high;
}

#[test]
fn a_panel_keeps_the_mouse_from_what_is_behind_and_not_from_what_it_holds() {
    let mut t = SceneTree::new("Root", "Control").unwrap();
    let root = t.root();
    let at = [0.0, 0.0, 50.0, 50.0];
    put(&mut t, root, ("Behind", "Button"), at);
    let p = put(&mut t, root, ("P", "Panel"), at);
    put(&mut t, p, ("In", "Button"), [0.0, 0.0, 20.0, 20.0]);
    let mut g = Game::new(t.clone(), InputMap::new());
    click(&mut g, 40.0, 40.0);
    click(&mut g, 10.0, 10.0);
    assert_eq!(g.log(), ["In"]);
    set(&mut t, p, "mouse_filter", Variant::Int(1));
    let mut g = Game::new(t, InputMap::new());
    click(&mut g, 40.0, 40.0);
    assert_eq!(g.log(), ["Behind"]);
}

#[test]
fn what_is_cut_away_does_not_answer() {
    let mut t = SceneTree::new("Root", "Control").unwrap();
    let root = t.root();
    let c = put(&mut t, root, ("C", "Control"), [0.0, 0.0, 20.0, 20.0]);
    set(&mut t, c, "clip_contents", Variant::Bool(true));
    put(&mut t, c, ("B", "Button"), [0.0, 0.0, 60.0, 20.0]);
    let mut g = Game::new(t, InputMap::new());
    click(&mut g, 40.0, 10.0);
    assert!(g.log().is_empty());
    click(&mut g, 10.0, 10.0);
    assert_eq!(g.log(), ["B"]);
}

#[test]
fn coming_and_going_is_told() {
    let mut t = SceneTree::new("Root", "Control").unwrap();
    let root = t.root();
    let b = put(&mut t, root, ("B", "Button"), [0.0, 0.0, 20.0, 20.0]);
    let script = "fn _mouse_entered() { print(\"in \" + str(mouse_over())) }\n\
                  fn _mouse_exited() { print(\"out\") }\n\
                  fn _focus_entered() { print(\"focus \" + str(focused())) }\n\
                  fn _focus_exited() { print(\"blur\") }";
    set(&mut t, b, "script", Variant::Str(script.into()));
    let script = "fn _process(dt) { if just_pressed(\"off\") { focus(nil) } }";
    set(&mut t, root, "script", Variant::Str(script.into()));
    let mut map = InputMap::new();
    map.bind("off", Input::PadButton(9)).unwrap();
    let mut g = Game::new(t, map);
    point(&mut g, 10.0, 10.0);
    point(&mut g, 11.0, 10.0);
    point(&mut g, 90.0, 10.0);
    key(&mut g, "Tab");
    tap(&mut g, Input::PadButton(9));
    g.update(DT);
    assert_eq!(g.log(), ["in /B", "out", "focus /B", "blur"]);
    assert!(g.failures().is_empty());
}

#[test]
fn a_hint_shows_once_the_pointer_rests() {
    let mut t = SceneTree::new("Root", "Control").unwrap();
    let root = t.root();
    t.set_screen(Vec2::new(300.0, 100.0));
    let b = put(&mut t, root, ("B", "Label"), [250.0, 70.0, 40.0, 20.0]);
    set(&mut t, b, "tooltip_text", Variant::from("Hello there"));
    let mut g = Game::new(t, InputMap::new());
    g.see(Vec2::ZERO, Vec2::new(300.0, 100.0));
    let rest = |g: &mut Game| {
        for _ in 0..40 {
            g.update(DT);
        }
    };
    point(&mut g, 260.0, 80.0);
    assert_eq!(orbe_ui::tip(g.tree(), b), None);
    rest(&mut g);
    let tip = orbe_ui::tip(g.tree(), b).unwrap();
    // It stays on the screen, over the pointer when there is no room under it.
    assert!(tip.at.x + tip.size.x <= 300.0 + 0.01, "{tip:?}");
    assert!(tip.at.y + tip.size.y <= 80.0, "{tip:?}");
    point(&mut g, 10.0, 10.0);
    assert_eq!(orbe_ui::tip(g.tree(), b), None);
    point(&mut g, 260.0, 80.0);
    rest(&mut g);
    assert!(orbe_ui::tip(g.tree(), b).is_some());
    tap(&mut g, Input::MouseButton(0));
    assert_eq!(orbe_ui::tip(g.tree(), b), None);
}

#[test]
fn a_hint_stands_under_the_pointer_whatever_turns_its_control() {
    let mut t = SceneTree::new("Root", "Control").unwrap();
    let root = t.root();
    let b = put(&mut t, root, ("B", "Label"), [100.0, 40.0, 40.0, 20.0]);
    set(&mut t, b, "tooltip_text", Variant::from("Hi"));
    set(&mut t, b, "rotation", Variant::Float(1.2));
    set(&mut t, b, "scale", Variant::Vec2(Vec2::new(2.0, 2.0)));
    let mut g = Game::new(t, InputMap::new());
    g.see(Vec2::ZERO, Vec2::new(300.0, 200.0));
    let at = Vec2::new(105.0, 70.0);
    point(&mut g, at.x, at.y);
    for _ in 0..40 {
        g.update(DT);
    }
    let tip = orbe_ui::tip(g.tree(), b).unwrap();
    assert!((tip.at.x - at.x).abs() < 0.01, "{tip:?}");
    assert!(
        tip.at.y > at.y && tip.at.y < at.y + 40.0 && tip.size.y < 40.0,
        "{tip:?}"
    );
}

#[test]
fn a_hint_of_something_covered_does_not_show() {
    let mut t = SceneTree::new("Root", "Control").unwrap();
    let root = t.root();
    let at = [0.0, 0.0, 50.0, 50.0];
    let l = put(&mut t, root, ("L", "Label"), at);
    set(&mut t, l, "tooltip_text", Variant::from("Hidden"));
    put(&mut t, root, ("P", "Panel"), at);
    let mut g = Game::new(t, InputMap::new());
    point(&mut g, 10.0, 10.0);
    for _ in 0..40 {
        g.update(DT);
    }
    assert_eq!(orbe_ui::tip(g.tree(), l), None);
}

/// Two columns of three buttons and one alone at the side.
fn grid() -> SceneTree {
    let mut t = SceneTree::new("Root", "Control").unwrap();
    let root = t.root();
    for (i, name) in ["A", "B", "C", "D", "E", "F"].into_iter().enumerate() {
        // By columns, so that the order of the tree is not that of the rows.
        let (x, y) = ((i / 3) as f32 * 100.0, (i % 3) as f32 * 30.0);
        put(&mut t, root, (name, "Button"), [x, y, 80.0, 20.0]);
    }
    t
}

#[test]
fn the_arrows_go_to_the_nearest_on_their_side() {
    let mut g = Game::new(grid(), InputMap::new());
    let mut went = Vec::new();
    for k in [
        "ArrowDown",
        "ArrowRight",
        "ArrowDown",
        "ArrowDown",
        "ArrowDown",
        "ArrowUp",
        "ArrowLeft",
        "ArrowUp",
    ] {
        key(&mut g, k);
        went.push(focus(&g));
    }
    assert_eq!(went, ["A", "D", "E", "F", "D", "F", "C", "B"]);
}

#[test]
fn a_control_may_name_its_neighbours() {
    let mut t = grid();
    let a = t.find(t.root(), "A").unwrap();
    set(&mut t, a, "focus_neighbor_right", Variant::from("../F"));
    set(&mut t, a, "focus_next", Variant::from("../C"));
    set(&mut t, a, "focus_previous", Variant::from("../nobody"));
    let mut g = Game::new(t, InputMap::new());
    key(&mut g, "Tab");
    key(&mut g, "ArrowRight");
    assert_eq!(focus(&g), "F");
    key(&mut g, "Tab");
    assert_eq!(focus(&g), "A", "past the last comes the first");
    key(&mut g, "Tab");
    assert_eq!(focus(&g), "C");
}

#[test]
fn a_pad_goes_around_and_presses() {
    let mut g = Game::new(grid(), InputMap::new());
    tap(&mut g, Input::PadButton(12));
    tap(&mut g, Input::PadButton(14));
    assert_eq!(focus(&g), "D");
    let push = |g: &mut Game, value: f32| {
        g.handle(Event::Axis { axis: 1, value });
        g.update(DT);
    };
    push(&mut g, 0.9);
    push(&mut g, 1.0);
    assert_eq!(focus(&g), "E", "held, it is one step");
    push(&mut g, 0.0);
    tap(&mut g, Input::PadButton(0));
    g.update(DT);
    assert_eq!(g.log(), ["E"]);
    // A game that uses the cross keeps it until something has the keyboard.
    let mut map = InputMap::new();
    map.bind("jump", Input::PadButton(12)).unwrap();
    let mut g = Game::new(grid(), map);
    tap(&mut g, Input::PadButton(12));
    assert_eq!(focus(&g), "");
}

#[test]
fn the_pointer_takes_its_shape_from_what_is_under_it() {
    let mut t = SceneTree::new("Root", "Control").unwrap();
    let root = t.root();
    put(&mut t, root, ("E", "LineEdit"), [0.0, 0.0, 50.0, 20.0]);
    let b = put(&mut t, root, ("B", "Button"), [0.0, 30.0, 50.0, 20.0]);
    set(&mut t, b, "mouse_default_cursor_shape", Variant::Int(16));
    let script = "fn _pressed() { set_cursor(\"crosshair\") }";
    set(&mut t, b, "script", Variant::Str(script.into()));
    let mut g = Game::new(t, InputMap::new());
    let mut at = |y: f32| {
        point(&mut g, 10.0, y);
        g.cursor()
    };
    assert_eq!([at(10.0), at(40.0), at(90.0)], ["text", "help", "default"]);
    click(&mut g, 10.0, 40.0);
    point(&mut g, 10.0, 10.0);
    assert_eq!(g.cursor(), "crosshair");
}

#[test]
fn a_captured_pointer_is_over_nothing_and_says_how_far_it_went() {
    let mut t = SceneTree::new("Root", "Control").unwrap();
    let root = t.root();
    put(&mut t, root, ("B", "Button"), [0.0, 0.0, 50.0, 20.0]);
    let script = "fn _ready() { mouse_mode(\"captured\") }\n\
                  fn _input(e) { if e.type == \"mouse_motion\" { print(e.relative) } }\n\
                  fn _process(dt) { if mouse_moved().x > 0 { print(mouse_mode()) } }";
    set(&mut t, root, "script", Variant::Str(script.into()));
    let mut g = Game::new(t, InputMap::new());
    g.handle(Event::MousePosition(Vec2::new(10.0, 10.0)));
    g.update(DT);
    assert_eq!(g.mouse_mode(), MouseMode::Captured);
    let before = g.log().len();
    g.handle(Event::MouseMoved(Vec2::new(3.0, -1.0)));
    g.update(DT);
    tap(&mut g, Input::MouseButton(0));
    g.update(DT);
    assert!(g.failures().is_empty(), "{:?}", g.failures());
    let said = g.log().get(before..).unwrap();
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said.contains(&"captured".to_string()), "{said:?}");
}

#[test]
fn a_wrong_mode_shape_or_control_is_told() {
    for call in [
        "mouse_mode(\"gone\")",
        "set_cursor(\"hand\")",
        "focus(\"nobody\")",
        "focus(\"/\")",
    ] {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let script = format!("fn _ready() {{ {call} }}");
        set(&mut t, root, "script", Variant::Str(script));
        let mut g = Game::new(t, InputMap::new());
        g.update(DT);
        assert_eq!(g.failures().len(), 1, "{call}");
    }
}
