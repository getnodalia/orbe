// SPDX-License-Identifier: MIT
use super::*;

fn studio() -> Studio {
    let mut studio = Studio::new(&egui::Context::default()).expect("a new editor");
    studio.set_assistant(Assistant::with_settings(
        Default::default(),
        Arc::new(|| {}),
    ));
    studio
}

fn run(studio: &mut Studio, tool: &str, input: Value) -> Result<Value, String> {
    Host::call(studio, tool, &input)
}

#[test]
fn a_node_with_properties_and_a_script_is_one_undo_step() {
    let mut s = studio();
    let added = run(
        &mut s,
        "node_add",
        json!({"type": "Node2D", "name": "Player", "properties": {"position": "vec2(10, 20)"},
               "script": "fn _ready() {\n    print(\"hello\")\n}\n"}),
    )
    .expect("added");
    assert_eq!(added["added"], "Player");
    assert_eq!(s.editor.undo_depth(), 1);
    let ran = s
        .call_rich("game_run", &json!({"seconds": 0.2}))
        .expect("run");
    assert_eq!(ran.value["output"][0], "hello", "{}", ran.value);
    assert_eq!(ran.images.len(), 1);
    assert_eq!(s.editor.undo_depth(), 1, "running changes nothing");
    s.undo(1).expect("undo");
    assert_eq!(s.editor.tree().len(), 1);
}

#[test]
fn a_call_that_fails_leaves_the_scene_as_it_was() {
    let mut s = studio();
    let before = s.editor.to_text();
    let got = run(
        &mut s,
        "node_add",
        json!({"type": "Node2D", "script": "fn ("}),
    );
    assert!(got.is_err_and(|e| e.contains("does not parse")));
    let got = run(&mut s, "node_add", json!({"type": "NoSuchThing"}));
    assert!(got.is_err());
    let got = run(&mut s, "node_set", json!({"path": "Nowhere"}));
    assert!(got.is_err());
    assert_eq!(s.editor.to_text(), before);
    assert_eq!(s.editor.undo_depth(), 0);
}

#[test]
fn signals_are_wired_between_paths() {
    let mut s = studio();
    run(
        &mut s,
        "node_add",
        json!({"type": "Button", "name": "Start"}),
    )
    .expect("button");
    run(
        &mut s,
        "node_add",
        json!({"type": "Node", "name": "Game", "script": "fn _pressed() {\n}\n"}),
    )
    .expect("game");
    run(
        &mut s,
        "signal_connect",
        json!({"from": "Start", "signal": "pressed", "to": "Game", "function": "_pressed"}),
    )
    .expect("connected");
    let tree = run(&mut s, "scene_tree", json!({})).expect("tree");
    assert_eq!(
        tree["nodes"][1]["signals"][0], "pressed -> ../Game._pressed",
        "{tree}"
    );
}

#[test]
fn there_is_no_tool_that_touches_files() {
    let mut s = studio();
    for tool in ["save", "open", "export", "file_save"] {
        assert!(
            run(&mut s, tool, json!({"path": "/tmp/x"})).is_err(),
            "{tool}"
        );
    }
    assert!(specs()
        .iter()
        .all(|t| !t.name.contains("save") && !t.name.contains("file")));
}

#[test]
fn every_tool_answers_on_a_new_scene() {
    let mut s = studio();
    for tool in ["scene_tree", "script_reference", "class_list", "scene_view"] {
        assert!(run(&mut s, tool, json!({})).is_ok(), "{tool}");
    }
    assert!(run(&mut s, "class_info", json!({"type": "Sprite2D"})).is_ok());
    assert!(run(&mut s, "node_get", json!({"path": "."})).is_ok());
    assert!(s.context().is_ok());
}

#[test]
fn a_name_already_taken_gets_a_number() {
    let mut s = studio();
    let add = json!({"type": "Node2D", "name": "Coin"});
    assert_eq!(
        run(&mut s, "node_add", add.clone()).expect("one")["added"],
        "Coin"
    );
    assert_eq!(run(&mut s, "node_add", add).expect("two")["added"], "Coin2");
    let odd = run(&mut s, "node_add", json!({"type": "Node2D", "name": "a/b"})).expect("cleaned");
    assert!(!odd["added"].as_str().unwrap_or("/").contains('/'));
}
