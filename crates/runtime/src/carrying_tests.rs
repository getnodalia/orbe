// SPDX-License-Identifier: MIT
//! Models that go along with their animations. `walk` goes 2 units along z in its second and `run`
//! 6 in its half; `turn` turns a quarter round in one.

use crate::{Game, ModelClips};
use orbe_core::{Handle, Variant};
use orbe_input::InputMap;
use orbe_math::{Mat4, Quat, Vec3};
use orbe_scene::{Node, SceneTree};
use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;

const WALKER: &str = r#"fn _physics_process(delta) {
    set(".", "velocity", get("Hero", "model_velocity"))
    move_and_slide()
}"#;

fn clips() -> ModelClips {
    let lengths = [("walk", 1.0), ("run", 0.5), ("turn", 1.0)];
    let lengths = lengths.map(|(name, length)| (name.to_string(), length));
    ModelClips {
        lengths: [("hero.glb".to_string(), lengths.into())].into(),
        carrier: Some(Arc::new(|mesh, clip, bone, turns, time| {
            assert_eq!((mesh, bone), ("hero.glb", "hips"));
            let along = |v: f32, end: f32| {
                Some(Mat4::from_translation(Vec3::new(
                    0.0,
                    0.0,
                    v * time.min(end),
                )))
            };
            match clip {
                "walk" => along(2.0, 1.0),
                "run" => along(12.0, 0.5),
                "turn" if turns => Some(Mat4::from_quat(
                    Quat::from_axis_angle(Vec3::Y, FRAC_PI_2 * time.min(1.0)).unwrap(),
                )),
                _ => None,
            }
        })),
    }
}

fn hero(parent: &str, set: &[(&str, Variant)]) -> (Game, Handle<Node>) {
    let mut tree = SceneTree::new("Main", "Node3D").unwrap();
    let root = tree.root();
    let body = tree.add_child(root, "Body", parent).unwrap();
    let h = tree.add_child(body, "Hero", "MeshInstance3D").unwrap();
    if parent == "CharacterBody3D" {
        tree.set_property(body, "shape", "capsule".into()).unwrap();
        tree.set_property(body, "script", WALKER.into()).unwrap();
    }
    let base = [
        ("mesh", "hero.glb".into()),
        ("model_animation", "walk".into()),
        ("model_root", "hips".into()),
    ];
    for (key, value) in base.iter().chain(set) {
        tree.set_property(h, key, value.clone()).unwrap();
    }
    let mut game = Game::new(tree, InputMap::default());
    game.set_model_clips(clips());
    (game, h)
}

fn vector(game: &Game, h: Handle<Node>, key: &str) -> Vec3 {
    match game.tree().property(h, key) {
        Some(Variant::Vec3(v)) => *v,
        _ => Vec3::ZERO,
    }
}

fn near(a: Vec3, b: Vec3) {
    assert!((a - b).length() < 2e-3, "{a:?} {b:?}");
}

fn play(game: &mut Game, seconds: f64) {
    for _ in 0..(seconds * 20.0).round() as u32 {
        game.update(0.05);
    }
}

#[test]
fn a_walk_covers_the_ground_its_steps_do() {
    let turned = Variant::Vec3(Vec3::new(0.0, FRAC_PI_2, 0.0));
    let sized = Variant::Vec3(Vec3::new(0.5, 0.5, 0.5));
    let (mut game, h) = hero("Node3D", &[("rotation", turned), ("scale", sized)]);
    // Two rounds and a half, the way it faces and at its size.
    play(&mut game, 2.5);
    near(vector(&game, h, "position"), Vec3::new(2.5, 0.0, 0.0));
    near(vector(&game, h, "model_velocity"), Vec3::new(1.0, 0.0, 0.0));
    game.tree_mut()
        .set_property(h, "model_speed", Variant::Float(-1.0))
        .unwrap();
    play(&mut game, 2.5);
    near(vector(&game, h, "position"), Vec3::ZERO);
    game.tree_mut()
        .set_property(h, "model_playing", Variant::Bool(false))
        .unwrap();
    play(&mut game, 0.2);
    near(vector(&game, h, "position"), Vec3::ZERO);
    near(vector(&game, h, "model_velocity"), Vec3::ZERO);
}

#[test]
fn a_run_half_mixed_in_goes_at_a_pace_between() {
    let mix = [
        ("model_mix", "run".into()),
        ("model_mix_amount", Variant::Float(0.5)),
    ];
    let (mut game, h) = hero("Node3D", &mix);
    // One round takes 0.75 seconds, half way between both, and covers 4 units.
    play(&mut game, 1.5);
    near(vector(&game, h, "position"), Vec3::new(0.0, 0.0, 8.0));
}

#[test]
fn an_animation_that_does_not_repeat_stops_where_it_ends() {
    let (mut game, h) = hero("Node3D", &[("model_loop", Variant::Bool(false))]);
    play(&mut game, 3.0);
    near(vector(&game, h, "position"), Vec3::new(0.0, 0.0, 2.0));
}

#[test]
fn a_turn_turns_the_node_when_asked() {
    let turn = [
        ("model_animation", "turn".into()),
        ("model_root_turns", Variant::Bool(true)),
    ];
    let (mut game, h) = hero("Node3D", &turn);
    play(&mut game, 0.5);
    let y = vector(&game, h, "rotation").y;
    assert!((y - FRAC_PI_2 / 2.0).abs() < 1e-3, "{y}");
    // What it does next goes the way it faces now.
    play(&mut game, 0.5);
    game.tree_mut()
        .set_property(h, "model_animation", "walk".into())
        .unwrap();
    play(&mut game, 1.0);
    near(vector(&game, h, "position"), Vec3::new(2.0, 0.0, 0.0));
}

#[test]
fn a_script_moves_its_body_with_the_steps() {
    let (mut game, h) = hero("CharacterBody3D", &[]);
    let body = game.tree().node(h).and_then(Node::parent).unwrap();
    play(&mut game, 2.0);
    assert!(game.failures().is_empty(), "{:?}", game.failures());
    near(vector(&game, h, "position"), Vec3::ZERO);
    near(vector(&game, h, "model_velocity"), Vec3::new(0.0, 0.0, 2.0));
    let z = vector(&game, body, "position").z;
    assert!((3.7..=4.1).contains(&z), "{z}");
}

#[test]
fn a_change_between_animations_changes_the_pace_little_by_little() {
    let (mut game, h) = hero("Node3D", &[("model_blend", Variant::Float(1.0))]);
    play(&mut game, 0.25);
    let before = vector(&game, h, "position").z;
    game.tree_mut()
        .set_property(h, "model_animation", "run".into())
        .unwrap();
    let mut pace = 2.0;
    for _ in 0..20 {
        game.update(0.05);
        let now = vector(&game, h, "model_velocity").z;
        assert!(now > pace && now < pace + 1.0, "{pace} {now}");
        pace = now;
    }
    // Half way between both all in all: 7 a second, a little more as it is measured in steps.
    let gone = vector(&game, h, "position").z - before;
    assert!((gone - 7.25).abs() < 0.01, "{gone}");
}
