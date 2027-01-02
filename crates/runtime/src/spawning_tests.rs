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

fn game(main: &str, files: &[(&str, String)]) -> Game {
    let files: Vec<(String, String)> = files
        .iter()
        .map(|(a, b)| ((*a).to_string(), b.clone()))
        .collect();
    Game::with_scenes(
        scene(main),
        InputMap::new(),
        Box::new(move |path| {
            files
                .iter()
                .find(|(name, _)| name == path)
                .map(|(_, text)| scene(text))
                .ok_or_else(|| "there is no such file".to_string())
        }),
    )
}

fn bullet() -> String {
    format!(
        "node \"Bullet\" \"Node2D\"\ngroups = [\"shots\"]\n{}node \"Life\" \"Timer\" parent \".\"\n\
         wait_time = 0.5\nautostart = true\n{}",
        script("fn _ready() { print(\"born\") }"),
        script("fn _timeout() { destroy(\"..\") }"),
    )
}

#[test]
fn what_is_spawned_runs_and_what_is_destroyed_goes() {
    let main = format!(
        "node \"W\" \"Node2D\"\n{}",
        script(
            "let first = true\n\
             fn _process(dt) {\n\
               if first {\n\
                 first = false\n\
                 let a = spawn(\"b\", \".\", vec2(3, 4))\n\
                 let b = spawn(\"b\")\n\
                 print(a)\n\
                 print(b)\n\
                 print(get(a, \"position\"))\n\
               }\n\
             }"
        )
    );
    let mut g = game(&main, &[("b", bullet())]);
    g.update(0.1);
    assert!(g.failures().is_empty(), "{:?}", g.failures());
    assert_eq!(g.log(), ["/Bullet", "/Bullet1", "(3, 4)"]);
    assert_eq!(g.tree().len(), 5);
    g.update(0.1);
    assert_eq!(g.log().iter().filter(|l| *l == "born").count(), 2);
    assert_eq!(g.script_count(), 5);
    for _ in 0..8 {
        g.update(0.1);
    }
    assert!(g.failures().is_empty(), "{:?}", g.failures());
    assert_eq!(g.tree().len(), 1);
    assert_eq!(g.script_count(), 1);
}

#[test]
fn messages_reach_a_group_and_levels_change() {
    let main = format!(
        "node \"One\" \"Node2D\"\n{}node \"Door\" \"Node2D\" parent \".\"\ngroups = [\"doors\"]\n{}",
        script(
            "fn _ready() { for d in group(\"doors\") { send(d, \"open\", 7) } }\n\
             fn opened(n) { print(n)\n change_scene(\"two\") }"
        ),
        script("fn open(n) { send(\"/\", \"opened\", n + 1) }"),
    );
    let two = format!(
        "node \"Two\" \"Node2D\"\n{}node \"Inner\" \"SceneInstance\" parent \".\"\ninstance = \"b\"\n",
        script("fn _ready() { print(\"level two\") }")
    );
    let mut g = game(&main, &[("two", two), ("b", bullet())]);
    for _ in 0..4 {
        g.update(0.01);
    }
    assert!(g.failures().is_empty(), "{:?}", g.failures());
    assert_eq!(g.log()[..2], ["8".to_string(), "level two".to_string()]);
    let root = g.tree().root();
    assert_eq!(g.tree().node(root).unwrap().name(), "Two");
    assert!(g.tree().find(root, "Inner/Life").is_some());
}

#[test]
fn a_script_knows_the_screen_and_the_next_level_has_it_too() {
    let main = format!(
        "node \"One\" \"Node2D\"\n{}",
        script("fn _process(dt) { print(screen_size())\n change_scene(\"two\") }")
    );
    let two = format!(
        "node \"Two\" \"Node2D\"\n{}",
        script("fn _ready() { print(screen_size()) }")
    );
    let mut g = game(&main, &[("two", two)]);
    g.set_screen(orbe_math::Vec2::new(320.0, 200.0));
    for _ in 0..4 {
        g.update(0.01);
    }
    assert!(g.failures().is_empty(), "{:?}", g.failures());
    assert_eq!(g.log().len(), 2, "{:?}", g.log());
    assert_eq!(g.log()[0], g.log()[1]);
    assert!(g.log()[0].contains("320") && g.log()[0].contains("200"));
}

#[test]
fn bad_requests_say_why_and_change_nothing() {
    for (source, wanted) in [
        ("spawn(\"nope\")", "there is no such file"),
        ("spawn(\"b\", \"/Gone\")", "no node at"),
        ("spawn(\"b\", \".\", 3)", "vector"),
        ("destroy(\".\")", "root"),
        ("change_scene(\"nope\")", "there is no such file"),
        ("send(\"Gone\", \"f\")", "no node at"),
        ("spawn(\"self\")", "holds itself"),
    ] {
        let main = format!("node \"W\" \"Node2D\"\n{}", script(source));
        let own =
            "node \"A\" \"Node2D\"\nnode \"B\" \"Node2D\" parent \".\"\ninstance = \"self\"\n";
        let mut g = game(&main, &[("b", bullet()), ("self", own.to_string())]);
        g.update(0.1);
        let why = &g.failures().first().expect(source).error.message;
        assert!(why.contains(wanted), "{source}: {why}");
        assert_eq!(g.tree().len(), 1, "{source}");
    }
}

#[test]
fn a_script_that_spawns_without_end_is_stopped() {
    let main = format!(
        "node \"W\" \"Node2D\"\n{}",
        script("fn _process(dt) { for i in range(100000) { spawn(\"b\") } }")
    );
    let mut g = game(&main, &[("b", bullet())]);
    g.update(0.1);
    assert!(!g.failures().is_empty());
    assert!(g.tree().len() <= crate::MAX_GAME_NODES);
}

#[test]
fn a_signal_reaches_whoever_is_connected_to_it() {
    let main = format!(
        "node \"W\" \"Node2D\"\n\
         node \"Clock\" \"Timer\" parent \".\"\n\
         wait_time = 0.1\nautostart = true\none_shot = true\n\
         connections = [[\"timeout\", \"../Door\", \"ring\"]]\n\
         node \"Door\" \"Node2D\" parent \".\"\n{}\
         node \"Lever\" \"Node2D\" parent \".\"\n{}",
        script(
            "fn ring() { print(\"ring\") }\n\
             fn opened(by) { print(\"opened \" + str(by)) }\n\
             fn _ready() { connect(\"../Lever\", \"pulled\", \"opened\") }"
        ),
        script(
            "let n = 0\n\
             fn _process(dt) {\n\
               n += 1\n\
               if n == 2 { emit(\"pulled\", 7) }\n\
               if n == 4 { disconnect(\"/Lever\", \"pulled\", \"opened\") }\n\
             }"
        )
    );
    let mut g = game(&main, &[]);
    for _ in 0..10 {
        g.update(0.05);
    }
    assert!(g.failures().is_empty(), "{:?}", g.failures());
    assert_eq!(g.log(), ["ring", "opened 7"]);
}

#[test]
fn ready_is_a_signal_too_also_for_what_is_spawned() {
    let main = format!(
        "node \"W\" \"Node2D\"\n{}",
        script("fn born() { print(\"born\") }\nfn _ready() { spawn(\"b\") }")
    );
    let child = "node \"B\" \"Node2D\"\nconnections = [[\"ready\", \"..\", \"born\"]]\n";
    let mut g = game(&main, &[("b", child.to_string())]);
    for _ in 0..4 {
        g.update(0.05);
    }
    assert!(g.failures().is_empty(), "{:?}", g.failures());
    assert_eq!(g.log(), ["born"]);
}

#[test]
fn a_script_goes_through_the_children_of_a_node() {
    let main = format!(
        "node \"W\" \"Node2D\"\n{}node \"Bag\" \"Node2D\" parent \".\"\n\
         node \"Coin\" \"Node2D\" parent \"Bag\"\nnode \"Key\" \"Node2D\" parent \"Bag\"\n",
        script("fn _ready() { print(str(children(\"Bag\")))\n print(str(len(children(\"Bag/Coin\")))) }")
    );
    let mut g = game(&main, &[]);
    g.update(0.05);
    assert!(g.failures().is_empty(), "{:?}", g.failures());
    assert_eq!(g.log(), ["[/Bag/Coin, /Bag/Key]", "0"]);
}
