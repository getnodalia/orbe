// SPDX-License-Identifier: MIT
//! Scenes with animations made for the upstream engine, imported and played. What each frame must
//! give is worked out by hand from the keys.

#![allow(clippy::unwrap_used, clippy::panic)]

use orbe_core::Variant;
use orbe_import::{externals_to_paths, import_scene, resources_to_properties};
use orbe_input::InputMap;
use orbe_math::{Color, Quat, Vec2, Vec3};
use orbe_runtime::Game;

struct Stage {
    game: Game,
    notes: Vec<String>,
}

impl Stage {
    fn new(text: &str) -> Stage {
        let text = format!("[gd_scene format=3]\n{text}");
        let mut s = import_scene(&text).unwrap();
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);
        externals_to_paths(&mut s.tree);
        let notes = resources_to_properties(&mut s.tree, &s.sub_resources);
        Stage {
            game: Game::new(s.tree, InputMap::new()),
            notes,
        }
    }

    /// One animation `move` with these tracks, played by itself.
    fn playing(more: &str, tracks: &str, sprite: &str) -> Stage {
        Stage::new(&format!(
            "[sub_resource type=\"Animation\" id=\"a\"]\nresource_name = \"move\"\n{more}{tracks}\
             [sub_resource type=\"AnimationLibrary\" id=\"lib\"]\n_data = {{\n&\"move\": SubResource(\"a\")\n}}\n\
             [node name=\"Root\" type=\"Node2D\"]\n{sprite}\
             [node name=\"Player\" type=\"AnimationPlayer\" parent=\".\"]\n\
             libraries = {{\n&\"\": SubResource(\"lib\")\n}}\nautoplay = \"move\"\n"
        ))
    }

    fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds * 64.0).round() as usize {
            self.game.update(1.0 / 64.0);
        }
    }

    /// One step: what begins in it shows its start.
    fn step(&mut self) {
        self.game.update(1.0 / 64.0);
    }

    fn get(&self, node: &str, key: &str) -> Variant {
        let t = self.game.tree();
        let h = t.find(t.root(), node).unwrap();
        t.property(h, key).cloned().unwrap_or_default()
    }

    fn set(&mut self, node: &str, key: &str, value: Variant) {
        let t = self.game.tree_mut();
        let h = t.find(t.root(), node).unwrap();
        t.set_property(h, key, value).unwrap();
    }

    fn place(&self) -> Vec2 {
        match self.get("Sprite", "position") {
            Variant::Vec2(v) => v,
            other => panic!("no position: {other:?}"),
        }
    }

    fn x_is(&self, x: f32) {
        let at = self.place().x;
        assert!((at - x).abs() < 0.1, "{at} is not {x}");
    }
}

const SPRITE: &str =
    "[node name=\"Sprite\" type=\"Sprite2D\" parent=\".\"]\nposition = Vector2(0, 7)\n";

fn track(i: usize, path: &str, interp: i32, keys: &str) -> String {
    format!(
        "tracks/{i}/type = \"value\"\ntracks/{i}/imported = false\ntracks/{i}/enabled = true\n\
         tracks/{i}/path = NodePath(\"{path}\")\ntracks/{i}/interp = {interp}\n\
         tracks/{i}/loop_wrap = true\ntracks/{i}/keys = {{\n{keys}\n}}\n"
    )
}

fn slide(ease: &str, update: i32) -> String {
    format!(
        "\"times\": PackedFloat32Array(0, 1),\n\"transitions\": PackedFloat32Array({ease}, 1),\n\
         \"update\": {update},\n\"values\": [Vector2(0, 0), Vector2(100, 0)]"
    )
}

#[test]
fn a_track_of_values_plays_as_it_did() {
    let tracks = track(0, "Sprite:position", 1, &slide("1", 0))
        + &track(
            1,
            "Sprite:frame",
            1,
            "\"times\": PackedFloat32Array(0, 0.5),\n\"transitions\": PackedFloat32Array(1, 1),\n\
             \"update\": 1,\n\"values\": [2, 5]",
        );
    let mut s = Stage::playing("length = 1.0\n", &tracks, SPRITE);
    assert_eq!(s.notes, Vec::<String>::new());
    s.run(0.25);
    s.x_is(25.0);
    assert_eq!(s.get("Sprite", "frame"), Variant::Int(2));
    s.run(0.5);
    s.x_is(75.0);
    assert_eq!(s.get("Sprite", "frame"), Variant::Int(5));
    s.run(1.0);
    s.x_is(100.0);
    assert_eq!(s.get("Player", "is_playing"), Variant::Bool(false));
    assert_eq!(s.get("Player", "libraries"), Variant::Nil);
}

#[test]
fn easing_and_jumps_are_kept() {
    let mut s = Stage::playing("", &track(0, "Sprite:position", 1, &slide("2", 0)), SPRITE);
    s.run(0.5);
    s.x_is(25.0);
    let mut s = Stage::playing("", &track(0, "Sprite:position", 1, &slide("-2", 0)), SPRITE);
    s.run(0.25);
    s.x_is(12.5);
    s.run(0.5);
    s.x_is(87.5);
    let mut s = Stage::playing(
        "",
        &track(0, "Sprite:position", 1, &slide("0.5", 0)),
        SPRITE,
    );
    s.run(0.5);
    s.x_is(75.0);
    let mut s = Stage::playing("", &track(0, "Sprite:position", 0, &slide("1", 0)), SPRITE);
    s.run(0.75);
    s.x_is(0.0);
}

#[test]
fn keys_past_the_end_are_not_a_part_of_it() {
    let tracks = track(0, "Sprite:position", 1, &slide("1", 0));
    let mut s = Stage::playing("length = 0.5\n", &tracks, SPRITE);
    s.run(0.25);
    s.x_is(0.0);
}

#[test]
fn a_track_that_jumps_waits_for_its_first_key() {
    let keys = "\"times\": PackedFloat32Array(0.5),\n\"transitions\": PackedFloat32Array(1),\n\
                \"update\": 1,\n\"values\": [4]";
    let mut s = Stage::playing("", &track(0, "Sprite:frame", 1, keys), SPRITE);
    s.set("Sprite", "frame", Variant::Int(1));
    s.run(0.25);
    assert_eq!(s.get("Sprite", "frame"), Variant::Int(1));
    s.run(0.5);
    assert_eq!(s.get("Sprite", "frame"), Variant::Int(4));
}

#[test]
fn a_loop_goes_on_from_its_last_key_to_its_first() {
    // From 100 at 1 s to 0 at 2 s, which is the start again.
    let tracks = track(0, "Sprite:position", 1, &slide("1", 0));
    let mut s = Stage::playing("length = 2.0\nloop_mode = 1\n", &tracks, SPRITE);
    s.run(1.5);
    s.x_is(50.0);
    s.run(1.0);
    s.x_is(50.0);
    let tracks = tracks.replace("loop_wrap = true", "loop_wrap = false");
    let mut s = Stage::playing("length = 2.0\nloop_mode = 1\n", &tracks, SPRITE);
    s.run(1.5);
    s.x_is(100.0);
    // A first key later than the start: the way there began before the end.
    let keys =
        "\"times\": PackedFloat32Array(0.5, 1),\n\"transitions\": PackedFloat32Array(1, 2),\n\
                \"update\": 0,\n\"values\": [Vector2(0, 0), Vector2(100, 0)]";
    let tracks = track(0, "Sprite:position", 1, keys);
    let mut s = Stage::playing("length = 1.5\nloop_mode = 1\n", &tracks, SPRITE);
    // Eased: a quarter of the way after half of the time from 1 to 2.
    s.run(1.25);
    s.x_is(100.0 - 6.25);
    s.run(0.5);
    s.x_is(100.0 - 56.25);
}

#[test]
fn back_and_forth_takes_twice_as_long() {
    let tracks = track(0, "Sprite:position", 1, &slide("2", 0))
        + &track(
            1,
            "Sprite:frame",
            1,
            "\"times\": PackedFloat32Array(0, 0.75),\n\"transitions\": PackedFloat32Array(1, 1),\n\
             \"update\": 1,\n\"values\": [2, 5]",
        );
    let mut s = Stage::playing("length = 1.0\nloop_mode = 2\n", &tracks, SPRITE);
    s.run(0.5);
    s.x_is(25.0);
    s.run(0.625);
    assert_eq!(s.get("Sprite", "frame"), Variant::Int(5));
    s.run(0.375);
    s.x_is(25.0);
    // It comes by the key at 0.75 again, and then by the one at the start.
    assert_eq!(s.get("Sprite", "frame"), Variant::Int(5));
    s.run(1.0);
    s.x_is(25.0);
    assert_eq!(s.get("Sprite", "frame"), Variant::Int(2));
}

#[test]
fn tracks_of_components_move_only_theirs() {
    let bezier = "tracks/0/type = \"bezier\"\ntracks/0/path = NodePath(\"Sprite:position:x\")\n\
         tracks/0/interp = 1\ntracks/0/keys = {\n\"handle_modes\": PackedInt32Array(0, 0),\n\
         \"points\": PackedFloat32Array(0, -0.25, 0, 0.5, 0, 100, -0.5, 0, 0.25, 0),\n\
         \"times\": PackedFloat32Array(0, 1)\n}\n";
    let alpha = track(
        1,
        "Sprite:modulate:a",
        1,
        "\"times\": PackedFloat32Array(0, 1),\n\"transitions\": PackedFloat32Array(1, 1),\n\
         \"update\": 0,\n\"values\": [1.0, 0.0]",
    );
    let mut s = Stage::playing("", &(bezier.to_string() + &alpha), SPRITE);
    assert_eq!(s.notes, Vec::<String>::new());
    s.run(0.5);
    s.x_is(50.0);
    assert_eq!(s.place().y, 7.0);
    let Variant::Color(c) = s.get("Sprite", "modulate") else {
        panic!("no colour");
    };
    assert!((c.a - 0.5).abs() < 1e-3 && c.r == 1.0, "{c:?}");
    // With x(s) = 1.5 s(1-s) + s^3 and y(s) = 300 (1-s) s^2 + 100 s^3, at x = 0.75:
    s.run(0.25);
    let (mut low, mut high) = (0.0f64, 1.0f64);
    for _ in 0..40 {
        let m = (low + high) / 2.0;
        let x = 1.5 * m * (1.0 - m) + m * m * m;
        if x < 0.75 {
            low = m;
        } else {
            high = m;
        }
    }
    let y = 300.0 * (1.0 - low) * low * low + 100.0 * low * low * low;
    let at = f64::from(s.place().x);
    assert!((at - y).abs() < 0.3, "{at} is not {y}");
}

#[test]
fn turns_in_space_take_the_short_way() {
    // From 170 degrees around y to -170: twenty degrees, not three hundred and forty.
    let of = |degrees: f32| {
        let half = degrees.to_radians() / 2.0;
        format!("0, {}, 0, {}", half.sin(), half.cos())
    };
    let tracks = format!(
        "tracks/0/type = \"rotation_3d\"\ntracks/0/path = NodePath(\"Box\")\ntracks/0/interp = 1\n\
         tracks/0/keys = PackedFloat32Array(0, 1, {}, 1, 1, {})\n\
         tracks/1/type = \"position_3d\"\ntracks/1/path = NodePath(\"Box\")\ntracks/1/interp = 1\n\
         tracks/1/keys = PackedFloat32Array(0, 1, 0, 0, 0, 1, 1, 2, 4, 6)\n\
         tracks/2/type = \"value\"\ntracks/2/path = NodePath(\"Box:material_override:albedo_color\")\n\
         tracks/2/keys = {{\n\"times\": PackedFloat32Array(0),\n\"values\": [Color(0.5, 0.5, 0.5, 1)]\n}}\n",
        of(170.0),
        of(-170.0)
    );
    let node = "[node name=\"Box\" type=\"MeshInstance3D\" parent=\".\"]\n";
    let mut s = Stage::playing("", &tracks, node);
    assert_eq!(s.notes, Vec::<String>::new());
    s.run(0.5);
    let Variant::Vec3(angles) = s.get("Box", "rotation") else {
        panic!("no turn");
    };
    let ahead = Quat::from_euler(angles).unwrap().rotate(Vec3::Z);
    assert!((ahead + Vec3::Z).length() < 1e-2, "{ahead:?}");
    assert_eq!(
        s.get("Box", "position"),
        Variant::Vec3(Vec3::new(1.0, 2.0, 3.0))
    );
    let grey = Color::new(0.5, 0.5, 0.5, 1.0).to_linear();
    assert_eq!(s.get("Box", "albedo"), Variant::Color(grey));
}

#[test]
fn what_orbe_cannot_play_is_said() {
    let tracks = "tracks/0/type = \"animation\"\ntracks/0/path = NodePath(\"Sprite\")\ntracks/0/keys = {\n\"times\": PackedFloat32Array(0),\n\"clips\": []\n}\n\
         tracks/1/type = \"position_3d\"\ntracks/1/path = NodePath(\"Skeleton3D:Hand\")\ntracks/1/keys = PackedFloat32Array(0, 1, 0, 0, 0)\n"
        .to_string()
        + &track(2, "Sprite:position", 1, &slide("1", 0));
    let mut s = Stage::playing("", &tracks, SPRITE);
    assert_eq!(s.notes.len(), 2, "{:?}", s.notes);
    assert!(s.notes.iter().any(|n| n.contains("bone")));
    s.run(0.5);
    s.x_is(50.0);
}

/// The calls `[0]`, `[0.5]` and `[1]` at those times.
const CALLS: &str = "tracks/0/type = \"method\"\ntracks/0/path = NodePath(\"Sprite\")\ntracks/0/keys = {\n\
     \"times\": PackedFloat32Array(0, 0.5, 1),\n\"transitions\": PackedFloat32Array(1, 1, 1),\n\
     \"values\": [{\n\"args\": [0.0],\n\"method\": &\"hit\"\n}, {\n\"args\": [0.5],\n\"method\": &\"hit\"\n}, {\n\"args\": [1.0],\n\"method\": &\"hit\"\n}]\n}\n";

/// A step and what was said in it.
type Said = (usize, Vec<String>);

/// What each of `steps` steps of a fifth of a second calls.
fn heard(s: &mut Stage, steps: usize) -> Vec<Said> {
    let mut out = Vec::new();
    for i in 0..steps {
        let before = s.game.log().len();
        s.game.update(0.2);
        let new: Vec<String> = s.game.log().iter().skip(before).cloned().collect();
        if !new.is_empty() {
            out.push((i, new));
        }
    }
    assert!(s.game.failures().is_empty(), "{:?}", s.game.failures());
    out
}

fn steps(all: &[(usize, &[&str])]) -> Vec<Said> {
    all.iter()
        .map(|(i, said)| (*i, said.iter().map(|s| s.to_string()).collect()))
        .collect()
}

#[test]
fn calls_happen_when_the_animation_comes_by_them() {
    let sprite = format!("{SPRITE}script = \"fn hit(n) {{ print(n) }}\"\n");
    // What the C++ editor called in the same steps.
    let once = steps(&[(0, &["0"]), (2, &["0.5"]), (4, &["1"])]);
    let around = steps(&[
        (0, &["0"]),
        (2, &["0.5"]),
        (4, &["1", "0"]),
        (7, &["0.5"]),
        (9, &["1", "0"]),
        (12, &["0.5"]),
    ]);
    let back = steps(&[
        (0, &["0"]),
        (2, &["0.5"]),
        (5, &["1"]),
        (7, &["0.5"]),
        (10, &["0"]),
        (12, &["0.5"]),
    ]);
    for (mode, want) in [(0, once), (1, around), (2, back)] {
        let more = format!("length = 1.0\nloop_mode = {mode}\n");
        let mut s = Stage::playing(&more, CALLS, &sprite);
        assert_eq!(s.notes, Vec::<String>::new());
        let got = heard(&mut s, 13);
        // At the turn of a round the last digit of the time decides between two steps.
        let near = |(a, b): (&Said, &Said)| {
            a.1 == b.1 && (a.0 == b.0 || mode == 2 && a.0.abs_diff(b.0) == 1)
        };
        assert_eq!(got.len(), want.len(), "{mode}: {got:?}");
        assert!(got.iter().zip(&want).all(near), "{mode}: {got:?}");
    }
}

#[test]
fn a_sound_of_an_animation_is_played_by_its_node() {
    let text = "[ext_resource type=\"AudioStream\" path=\"res://step.wav\" id=\"1\"]\n\
         [sub_resource type=\"Animation\" id=\"a\"]\nlength = 1.0\n\
         tracks/0/type = \"audio\"\ntracks/0/path = NodePath(\"Voice\")\ntracks/0/keys = {\n\
         \"clips\": [{\n\"end_offset\": 0.0,\n\"start_offset\": 0.1,\n\"stream\": ExtResource(\"1\")\n}],\n\"times\": PackedFloat32Array(0.5)\n}\n\
         [sub_resource type=\"AnimationLibrary\" id=\"lib\"]\n_data/move = SubResource(\"a\")\n\
         [node name=\"Root\" type=\"Node2D\"]\n\
         [node name=\"Voice\" type=\"AudioStreamPlayer\" parent=\".\"]\n\
         [node name=\"Player\" type=\"AnimationPlayer\" parent=\".\"]\n\
         libraries/ = SubResource(\"lib\")\nautoplay = &\"move\"\n";
    let mut s = Stage::new(text);
    assert_eq!(s.notes.len(), 1, "{:?}", s.notes);
    s.run(0.25);
    assert!(s.game.take_sounds().is_empty());
    s.run(0.5);
    let sounds = s.game.take_sounds();
    assert_eq!(sounds.len(), 1);
    assert_eq!(sounds[0].stream, "res://step.wav");
    s.run(1.0);
    assert!(s.game.take_sounds().is_empty());
}

#[test]
fn a_root_somewhere_else_is_followed() {
    let text = format!(
        "[sub_resource type=\"Animation\" id=\"a\"]\n{}\
         [sub_resource type=\"AnimationLibrary\" id=\"lib\"]\n_data/move = SubResource(\"a\")\n\
         [node name=\"Root\" type=\"Node2D\"]\n{SPRITE}\
         [node name=\"Inner\" type=\"Node2D\" parent=\".\"]\n\
         [node name=\"Player\" type=\"AnimationPlayer\" parent=\"Inner\"]\n\
         root_node = NodePath(\"../..\")\nlibraries/moves = SubResource(\"lib\")\nautoplay = &\"moves/move\"\n",
        track(0, "Sprite:position", 1, &slide("1", 0))
    );
    let mut s = Stage::new(&text);
    s.run(0.5);
    s.x_is(50.0);
}

/// Three animations that keep the sprite at 0, 10 and 40, and one that goes from 100 to 200.
fn graph(resources: &str, more: &str) -> Stage {
    let mut text = String::new();
    let mut names = String::new();
    for (name, from, to, looping) in [
        ("idle", 0, 0, 1),
        ("walk", 10, 10, 1),
        ("run", 40, 40, 1),
        ("hit", 100, 200, 0),
    ] {
        text += &format!(
            "[sub_resource type=\"Animation\" id=\"{name}\"]\nlength = 1.0\nloop_mode = {looping}\n{}",
            track(
                0,
                "Sprite:position",
                1,
                &format!("\"times\": PackedFloat32Array(0, 1),\n\"transitions\": PackedFloat32Array(1, 1),\n\"update\": 0,\n\"values\": [Vector2({from}, 0), Vector2({to}, 0)]")
            )
        );
        text += &format!("[sub_resource type=\"AnimationNodeAnimation\" id=\"node_{name}\"]\nanimation = &\"{name}\"\n");
        names += &format!("&\"{name}\": SubResource(\"{name}\"),\n");
    }
    Stage::new(&format!(
        "{text}[sub_resource type=\"AnimationLibrary\" id=\"lib\"]\n_data = {{\n{}\n}}\n{resources}\
         [node name=\"Root\" type=\"Node2D\"]\n{SPRITE}\
         [node name=\"Player\" type=\"AnimationPlayer\" parent=\".\"]\nlibraries = {{\n\"\": SubResource(\"lib\")\n}}\n\
         [node name=\"Tree\" type=\"AnimationTree\" parent=\".\"]\n\
         libraries = {{\n&\"\": SubResource(\"lib\")\n}}\n\
         tree_root = SubResource(\"root\")\nanim_player = NodePath(\"../Player\")\nactive = true\n{more}",
        names.trim_end().trim_end_matches(',')
    ))
}

#[test]
fn a_state_machine_with_a_blend_space_plays() {
    let resources = "[sub_resource type=\"AnimationNodeBlendSpace1D\" id=\"space\"]\n\
         blend_point_0/node = SubResource(\"node_walk\")\nblend_point_0/pos = 0.0\n\
         blend_point_1/node = SubResource(\"node_run\")\nblend_point_1/pos = 1.0\n\
         [sub_resource type=\"AnimationNodeStateMachineTransition\" id=\"first\"]\nadvance_mode = 2\n\
         [sub_resource type=\"AnimationNodeStateMachineTransition\" id=\"go\"]\nxfade_time = 0.5\nadvance_mode = 2\nadvance_condition = &\"moving\"\n\
         [sub_resource type=\"AnimationNodeStateMachineTransition\" id=\"asked\"]\n\
         [sub_resource type=\"AnimationNodeStateMachine\" id=\"root\"]\n\
         states/idle/node = SubResource(\"node_idle\")\nstates/idle/position = Vector2(300, 100)\n\
         states/Move/node = SubResource(\"space\")\nstates/hit/node = SubResource(\"node_hit\")\n\
         transitions = [\"Start\", \"idle\", SubResource(\"first\"), \"idle\", \"hit\", SubResource(\"asked\"), \"idle\", \"Move\", SubResource(\"go\")]\n\
         graph_offset = Vector2(0, 0)\n";
    let more = "parameters/conditions/moving = false\nparameters/Move/blend_position = 0.5\n";
    let mut s = graph(resources, more);
    assert_eq!(s.notes, Vec::<String>::new());
    s.run(0.5);
    s.x_is(0.0);
    assert_eq!(s.get("Tree", "current_state"), "idle".into());
    assert_eq!(s.get("Tree", "animations"), Variant::Nil);
    s.set("Tree", "parameters/conditions/moving", Variant::Bool(true));
    s.step();
    s.run(0.25);
    s.x_is(12.5);
    s.run(0.5);
    s.x_is(25.0);
    s.set(
        "Tree",
        "parameters/Move/blend_position",
        Variant::Float(1.0),
    );
    s.run(0.1);
    s.x_is(40.0);
    s.set("Tree", "travel", "hit".into());
    s.step();
    s.step();
    s.x_is(100.0);
    s.run(0.5);
    s.x_is(150.0);
}

#[test]
fn a_blend_tree_is_followed_back_from_its_output() {
    let resources = "[sub_resource type=\"AnimationNodeBlend2\" id=\"mix\"]\n\
         [sub_resource type=\"AnimationNodeOneShot\" id=\"shot\"]\n\
         [sub_resource type=\"AnimationNodeTimeScale\" id=\"scale\"]\n\
         [sub_resource type=\"AnimationNodeBlendTree\" id=\"root\"]\n\
         nodes/Idle/node = SubResource(\"node_idle\")\nnodes/Run/node = SubResource(\"node_run\")\n\
         nodes/Hit/node = SubResource(\"node_hit\")\nnodes/Mix/node = SubResource(\"mix\")\n\
         nodes/Shot/node = SubResource(\"shot\")\nnodes/Fast/node = SubResource(\"scale\")\n\
         nodes/output/position = Vector2(900, 100)\n\
         node_connections = [&\"output\", 0, &\"Shot\", &\"Shot\", 0, &\"Mix\", &\"Shot\", 1, &\"Fast\", &\"Fast\", 0, &\"Hit\", &\"Mix\", 0, &\"Idle\", &\"Mix\", 1, &\"Run\"]\n";
    let more = "parameters/Mix/blend_amount = 0.25\nparameters/Fast/scale = 2.0\n\
                parameters/Shot/request = 0\n";
    let mut s = graph(resources, more);
    assert_eq!(s.notes, Vec::<String>::new());
    s.run(0.25);
    s.x_is(10.0);
    s.set("Tree", "parameters/Shot/request", Variant::Int(1));
    s.step();
    s.run(0.25);
    s.x_is(150.0);
    assert_eq!(s.get("Tree", "parameters/Shot/request"), Variant::Int(0));
    s.run(0.5);
    s.x_is(10.0);
    s.set("Tree", "parameters/Shot/request", Variant::Int(1));
    s.run(0.1);
    s.set("Tree", "parameters/Shot/request", Variant::Int(2));
    s.run(0.1);
    s.x_is(10.0);
}

#[test]
fn settings_of_a_tree_that_are_not_followed_are_said() {
    let resources = "[sub_resource type=\"Curve\" id=\"ease\"]\n\
         [sub_resource type=\"AnimationNodeStateMachineTransition\" id=\"go\"]\nxfade_curve = SubResource(\"ease\")\nbreak_loop_at_end = true\n\
         [sub_resource type=\"AnimationNodeOneShot\" id=\"shot\"]\nabort_on_reset = true\nbreak_loop_at_end = false\n\
         [sub_resource type=\"AnimationNodeBlendTree\" id=\"tree\"]\n\
         nodes/Shot/node = SubResource(\"shot\")\nnode_connections = [&\"output\", 0, &\"Shot\"]\n\
         [sub_resource type=\"AnimationNodeStateMachine\" id=\"root\"]\n\
         states/idle/node = SubResource(\"node_idle\")\nstates/tree/node = SubResource(\"tree\")\n\
         transitions = [\"Start\", \"idle\", SubResource(\"go\")]\n";
    let s = graph(resources, "");
    assert_eq!(s.notes.len(), 3, "{:?}", s.notes);
    for setting in ["xfade_curve", "break_loop_at_end", "abort_on_reset"] {
        assert!(s.notes.iter().any(|n| n.contains(setting)), "{setting}");
    }
}

#[test]
fn a_tree_that_holds_itself_ends() {
    let resources = "[sub_resource type=\"AnimationNodeBlendTree\" id=\"root\"]\n\
         nodes/A/node = SubResource(\"mix\")\nnodes/B/node = SubResource(\"root\")\n\
         node_connections = [&\"output\", 0, &\"A\", &\"A\", 0, &\"A\", &\"A\", 1, &\"B\"]\n\
         [sub_resource type=\"AnimationNodeBlend2\" id=\"mix\"]\n";
    let mut s = graph(resources, "");
    assert!(
        s.notes.iter().any(|n| n.contains("too many")),
        "{:?}",
        s.notes
    );
    s.run(0.1);
}
