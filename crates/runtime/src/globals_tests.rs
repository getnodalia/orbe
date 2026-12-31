// SPDX-License-Identifier: MIT
use crate::Game;
use orbe_core::Variant;
use orbe_input::InputMap;
use orbe_scene::SceneTree;

fn scene(body: &str) -> SceneTree {
    SceneTree::from_text(&format!("orbe_scene 1\n{body}")).unwrap()
}

fn script(source: &str) -> String {
    format!("script = {}\n", Variant::from(source).to_text())
}

fn game(main: &str, files: Vec<(&'static str, String)>, globals: &[(&str, &str)]) -> Game {
    let globals: Vec<(String, String)> = globals
        .iter()
        .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
        .collect();
    Game::with_globals(
        scene(main),
        InputMap::new(),
        Box::new(move |path| {
            files
                .iter()
                .find(|(name, _)| *name == path)
                .map(|(_, text)| scene(text))
                .ok_or_else(|| "there is no such file".to_string())
        }),
        &globals,
    )
}

#[test]
fn an_autoload_lives_on_across_scenes_with_what_it_holds() {
    let keeper = format!(
        "node \"K\" \"Node\"\n{}node \"Beat\" \"Timer\" parent \".\"\nwait_time = 0.25\n\
         autostart = true\n{}",
        script(
            "let seen = 0\n\
             fn _ready() { print(\"keeper\") }\n\
             fn visit(name) { seen = seen + 1\n print(name)\n print(seen) }"
        ),
        script("fn _timeout() { print(\"beat\") }"),
    );
    let one = script(
        "fn _ready() { send(\"/State\", \"visit\", \"one\") }\n\
         fn _process(dt) { change_scene(\"two\") }",
    );
    let two = format!(
        "node \"Two\" \"Node\"\n{}",
        script("fn _ready() { send(\"/State\", \"visit\", \"two\") }")
    );
    let mut g = game(
        &format!("node \"One\" \"Node\"\n{one}"),
        vec![("keeper", keeper), ("two", two)],
        &[("State", "keeper")],
    );
    let first = g.scene_number();
    for _ in 0..4 {
        g.update(0.1);
    }
    assert_ne!(g.scene_number(), first);
    assert!(g.failures().is_empty(), "{:?}", g.failures());
    // Ready once, its count goes on, and the timer keeps the time it had.
    assert_eq!(g.log(), ["keeper", "one", "1", "two", "2", "beat"]);
    let root = g.tree().root();
    assert_eq!(g.tree().node(root).unwrap().name(), "Two");
    assert!(g.tree().find(root, "State/Beat").is_some());
}

#[test]
fn an_autoload_keeps_its_name_and_a_missing_one_is_told() {
    let mut g = game(
        "node \"Main\" \"Node\"\nnode \"State\" \"Node2D\" parent \".\"\n",
        vec![("keeper", "node \"K\" \"Node\"\n".to_string())],
        &[("State", "keeper"), ("Gone", "nope")],
    );
    g.update(0.1);
    let root = g.tree().root();
    let kind = |path: &str| {
        g.tree()
            .find(root, path)
            .and_then(|h| g.tree().node(h))
            .map(|n| n.kind().to_string())
    };
    assert_eq!(kind("State").as_deref(), Some("Node"));
    assert_eq!(kind("State2").as_deref(), Some("Node2D"));
    assert_eq!(g.failures().len(), 2);
}

#[test]
fn a_class_of_an_autoload_serves_every_script() {
    let library = format!(
        "node \"L\" \"Node\"\n{}",
        script("class Coin {\n let worth = 5\n fn double() { return self.worth * 2 }\n }")
    );
    let main = format!(
        "node \"Main\" \"Node\"\n{}",
        script("fn _ready() { print(str(Coin().double())) }")
    );
    let mut g = game(&main, vec![("lib", library)], &[("Lib", "lib")]);
    g.update(0.02);
    assert!(g.failures().is_empty(), "{:?}", g.failures());
    assert_eq!(g.log(), ["10"]);
}

#[test]
fn a_breakpoint_waits_for_its_condition_and_a_failure_is_told_too() {
    let main = format!(
        "node \"Main\" \"Node2D\"\nposition = vec2(1, 2)\n{}",
        script(
            "let n = 0\nfn _process(dt) {\n    n += 1\n    position.x += n\n\
             \x20   if n == 5 { oops() }\n}"
        )
    );
    let mut g = game(&main, vec![], &[]);
    let lines = [(4, "n == 3".to_string())].into();
    g.set_breakpoints([(".".to_string(), lines)].into());
    let mut stops = Vec::new();
    for turn in 1..=7 {
        g.update(0.1);
        stops.extend(g.take_stop().map(|(node, stop)| (turn, node, stop)));
    }
    let [(3, node, asked), (5, _, failed)] = &stops[..] else {
        panic!("{stops:?}")
    };
    assert_eq!((node.as_str(), asked.line(), &asked.error), (".", 4, &None));
    let place = asked.steps[0].evaluate(0, "position.x");
    assert_eq!(place, Ok(Variant::Float(4.0)));
    assert_eq!(failed.line(), 5);
    assert!(failed.error.as_ref().unwrap().contains("oops"));
}
