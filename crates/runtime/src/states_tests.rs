// SPDX-License-Identifier: MIT
//! Models that go through states: `idle` and `walk` last 1 second, `run` 0.5 and `jump` 0.4.

use crate::{Ask, Change, Game, Group, MixSpace, ModelClips, State, States, Test, STATE, STATES};
use orbe_core::{Handle, Variant};
use orbe_input::InputMap;
use orbe_math::{Vec2, Vec3};
use orbe_scene::{Node, SceneTree};

fn plays(clip: &str, repeats: bool) -> State {
    State {
        clip: clip.into(),
        repeats,
        ..State::default()
    }
}

fn when(value: &str, is: Ask, than: f64) -> Vec<Test> {
    vec![Test {
        value: value.into(),
        is,
        than,
    }]
}

/// Standing, going (a walk with a run mixed in from 2 to 6 units a second) and jumping.
fn hero_states() -> States {
    let going = State {
        mix: "run".into(),
        mix_by: "ground_speed".into(),
        mix_from: 2.0,
        mix_to: 6.0,
        ..plays("walk", true)
    };
    States {
        start: "stand".into(),
        states: [
            ("stand".to_string(), plays("idle", true)),
            ("go".to_string(), going),
            ("jump".to_string(), plays("jump", false)),
        ]
        .into(),
        changes: vec![
            Change {
                when: when("on_floor", Ask::Off, 0.0),
                fade: 0.0,
                ..Change::new("", "jump")
            },
            Change {
                when: when("ground_speed", Ask::Over, 0.1),
                ..Change::new("stand", "go")
            },
            Change {
                when: when("ground_speed", Ask::Under, 0.1),
                ..Change::new("go", "stand")
            },
            Change {
                when: when("on_floor", Ask::On, 0.0),
                at_end: true,
                fade: 0.0,
                ..Change::new("jump", "stand")
            },
        ],
    }
}

fn game_of(states: &States) -> (Game, Handle<Node>, Handle<Node>) {
    let mut tree = SceneTree::new("Main", "Node3D").unwrap();
    let root = tree.root();
    let body = tree.add_child(root, "Body", "CharacterBody3D").unwrap();
    tree.set_property(body, "shape", "capsule".into()).unwrap();
    let skin = tree.add_child(body, "Skin", "Node3D").unwrap();
    let h = tree.add_child(skin, "Hero", "MeshInstance3D").unwrap();
    tree.set_property(h, "mesh", "hero.glb".into()).unwrap();
    tree.set_property(h, STATES, states.write()).unwrap();
    let mut game = Game::new(tree, InputMap::default());
    let lengths = [("idle", 1.0), ("walk", 1.0), ("run", 0.5), ("jump", 0.4)];
    let lengths = lengths.map(|(name, length)| (name.to_string(), length));
    game.set_model_clips(ModelClips {
        lengths: [("hero.glb".to_string(), lengths.into())].into(),
        carrier: None,
    });
    (game, body, h)
}

fn play(game: &mut Game, seconds: f64) {
    for _ in 0..(seconds * 60.0).round() as usize {
        game.update(1.0 / 60.0);
    }
}

fn word(game: &Game, h: Handle<Node>, key: &str) -> String {
    match game.tree().property(h, key) {
        Some(Variant::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

fn number(game: &Game, h: Handle<Node>, key: &str) -> f64 {
    match game.tree().property(h, key) {
        Some(Variant::Float(v)) => *v,
        _ => f64::NAN,
    }
}

fn set(game: &mut Game, h: Handle<Node>, key: &str, value: impl Into<Variant>) {
    game.tree_mut().set_property(h, key, value.into()).unwrap();
}

fn pace(game: &mut Game, body: Handle<Node>, z: f32) {
    set(
        game,
        body,
        "velocity",
        Variant::Vec3(Vec3::new(0.0, 0.0, z)),
    );
}

#[test]
fn states_are_read_as_they_are_written() {
    let states = hero_states();
    assert_eq!(States::read(&states.write()), Some(states));
    assert_eq!(States::read(&Variant::Nil), None);
    assert_eq!(States::read(&States::default().write()), None);
}

#[test]
fn a_change_with_a_condition_that_makes_no_sense_is_left_out() {
    let text = r#"{ "states": { "a": {}, "b": 3 }, "changes": [
        { "from": "a", "to": "b", "when": [{ "value": "x", "is": "near" }] },
        { "from": "b", "to": "a", "when": [{ "value": "x", "is": "on" }], "fade": -4 }, 7] }"#;
    let states = States::read(&Variant::parse(text).unwrap()).unwrap();
    assert_eq!(states.states["b"], State::default());
    assert_eq!(states.changes.len(), 1);
    assert_eq!(states.changes[0].fade, 0.0);
    assert_eq!(states.first(), Some("a"));
}

#[test]
fn a_character_stands_goes_and_jumps_with_no_script() {
    let (mut game, body, h) = game_of(&hero_states());
    play(&mut game, 0.5);
    assert_eq!(word(&game, h, STATE), "stand");
    assert_eq!(word(&game, h, "model_animation"), "idle");
    pace(&mut game, body, 4.0);
    play(&mut game, 1.0);
    assert_eq!(word(&game, h, STATE), "go");
    assert_eq!(word(&game, h, "model_animation"), "walk");
    let mixed = number(&game, h, "model_mix_amount");
    assert!((mixed - 0.5).abs() < 0.01, "{mixed}");
    set(&mut game, body, "on_floor", false);
    play(&mut game, 1.0);
    assert_eq!(word(&game, h, STATE), "jump");
    assert_eq!(
        game.tree().property(h, "model_playing"),
        Some(&Variant::Bool(false))
    );
    pace(&mut game, body, 0.0);
    set(&mut game, body, "on_floor", true);
    play(&mut game, 0.1);
    assert_eq!(word(&game, h, STATE), "stand");
    assert_eq!(
        game.tree().property(h, "model_playing"),
        Some(&Variant::Bool(true))
    );
}

#[test]
fn a_mix_follows_its_value_without_a_jerk() {
    let (mut game, body, h) = game_of(&hero_states());
    play(&mut game, 0.1);
    pace(&mut game, body, 2.0);
    play(&mut game, 1.0);
    assert!(number(&game, h, "model_mix_amount") < 0.01);
    pace(&mut game, body, 6.0);
    game.update(1.0 / 60.0);
    let first = number(&game, h, "model_mix_amount");
    assert!(first > 0.05 && first < 0.3, "{first}");
    play(&mut game, 1.0);
    assert!(number(&game, h, "model_mix_amount") > 0.99);
}

#[test]
fn a_change_ends_before_another_begins() {
    let (mut game, body, h) = game_of(&hero_states());
    play(&mut game, 0.1);
    pace(&mut game, body, 3.0);
    play(&mut game, 0.05);
    assert_eq!(word(&game, h, STATE), "go");
    pace(&mut game, body, 0.0);
    play(&mut game, 0.05);
    assert_eq!(word(&game, h, STATE), "go");
    play(&mut game, 0.2);
    assert_eq!(word(&game, h, STATE), "stand");
}

#[test]
fn what_is_asked_once_is_turned_off_again() {
    let mut states = hero_states();
    states.changes = vec![
        Change {
            when: when("hit", Ask::Once, 0.0),
            fade: 0.0,
            ..Change::new("", "jump")
        },
        Change {
            at_end: true,
            fade: 0.0,
            ..Change::new("jump", "stand")
        },
    ];
    let (mut game, _, h) = game_of(&states);
    play(&mut game, 0.1);
    set(&mut game, h, "hit", true);
    game.update(1.0 / 60.0);
    assert_eq!(word(&game, h, STATE), "jump");
    assert_eq!(game.tree().property(h, "hit"), Some(&Variant::Bool(false)));
    play(&mut game, 0.35);
    assert_eq!(word(&game, h, STATE), "jump");
    play(&mut game, 0.1);
    assert_eq!(word(&game, h, STATE), "stand");
}

#[test]
fn a_repeating_state_waits_for_its_round_to_end() {
    let mut states = hero_states();
    states.changes = vec![Change {
        at_end: true,
        ..Change::new("stand", "go")
    }];
    let (mut game, _, h) = game_of(&states);
    play(&mut game, 0.75);
    assert_eq!(word(&game, h, STATE), "stand");
    play(&mut game, 0.1);
    assert_eq!(word(&game, h, STATE), "go");
}

#[test]
fn a_change_in_step_goes_on_from_the_same_part() {
    let states = States {
        start: "walk".into(),
        states: [
            ("walk".to_string(), plays("walk", true)),
            ("run".to_string(), plays("run", true)),
        ]
        .into(),
        changes: vec![Change {
            when: when("fast", Ask::On, 0.0),
            in_step: true,
            ..Change::new("walk", "run")
        }],
    };
    let (mut game, _, h) = game_of(&states);
    play(&mut game, 0.6);
    set(&mut game, h, "fast", true);
    game.update(0.0);
    assert_eq!(word(&game, h, "model_animation"), "run");
    let time = number(&game, h, "model_time");
    assert!((time - 0.3).abs() < 0.01, "{time}");
}

#[test]
fn a_script_sends_a_model_to_a_state_and_hears_of_it() {
    let (mut game, _, h) = game_of(&hero_states());
    set(
        &mut game,
        h,
        "script",
        r#"fn _ready() { set(".", "model_state", "jump") }
fn _state_changed() { print(get(".", "model_state")) }"#,
    );
    let tree = game.tree().clone();
    let mut again = Game::new(tree, InputMap::default());
    again.update(1.0 / 60.0);
    again.update(1.0 / 60.0);
    assert!(again.failures().is_empty(), "{:?}", again.failures());
    // It was asked for before the first moment, so it starts there.
    assert_eq!(word(&again, h, STATE), "jump");
    set(&mut again, h, STATE, "go");
    again.update(1.0 / 60.0);
    assert_eq!(word(&again, h, "model_animation"), "walk");
    let log: Vec<String> = again.log().iter().map(ToString::to_string).collect();
    assert!(log.iter().any(|l| l.contains("go")), "{log:?}");
    // One there is not stays where it was.
    set(&mut again, h, STATE, "swim");
    again.update(1.0 / 60.0);
    assert_eq!(word(&again, h, "model_animation"), "walk");
}

#[test]
fn a_state_is_renamed_and_removed_with_its_ways() {
    let mut states = hero_states();
    assert!(!states.rename("go", "jump"));
    assert!(states.rename("stand", "wait"));
    assert_eq!(states.start, "wait");
    assert!(states
        .changes
        .iter()
        .all(|c| c.from != "stand" && c.to != "stand"));
    states.remove("wait");
    assert_eq!(states.changes.len(), 1);
    assert_eq!(states.start, "go");
}

/// The same hero with its standing and going in a group on the ground, which it falls out of once
/// for both, and one in the air of a jump and a fall.
fn grouped() -> States {
    let mut all = hero_states();
    let group = |starts: &str, returns| State {
        group: Some(Group {
            starts: starts.into(),
            returns,
        }),
        ..State::default()
    };
    all.states.insert("ground".into(), group("", false));
    all.states.insert("air".into(), group("jump", false));
    all.states.insert("fall".into(), plays("idle", true));
    for (name, home) in [("stand", "ground"), ("go", "ground"), ("fall", "air")] {
        assert!(all.put(name, home), "{name}");
    }
    assert!(all.put("jump", "air"));
    all.start = "ground".into();
    all.changes = vec![
        Change {
            when: when("on_floor", Ask::Off, 0.0),
            fade: 0.0,
            ..Change::new("ground", "air")
        },
        Change {
            when: when("on_floor", Ask::On, 0.0),
            fade: 0.0,
            ..Change::new("air", "ground")
        },
        Change {
            when: when("ground_speed", Ask::Over, 0.1),
            fade: 0.0,
            ..Change::new("stand", "go")
        },
        Change {
            at_end: true,
            fade: 0.0,
            ..Change::new("jump", "fall")
        },
    ];
    all
}

#[test]
fn a_change_of_a_group_happens_from_any_state_in_it() {
    let all = grouped();
    assert_eq!(States::read(&all.write()), Some(all.clone()));
    let (mut game, body, h) = game_of(&all);
    set(&mut game, body, "on_floor", true);
    play(&mut game, 0.05);
    assert_eq!(word(&game, h, STATE), "stand");
    assert_eq!(word(&game, h, "model_group"), "ground");
    pace(&mut game, body, 3.0);
    play(&mut game, 0.05);
    assert_eq!(word(&game, h, STATE), "go");
    set(&mut game, body, "on_floor", false);
    play(&mut game, 0.05);
    assert_eq!(word(&game, h, STATE), "jump");
    assert_eq!(word(&game, h, "model_animation"), "jump");
    assert_eq!(word(&game, h, "model_group"), "air");
    // What is within goes on by itself, and the change into the group it is in does not send it
    // back to its start.
    play(&mut game, 0.6);
    assert_eq!(word(&game, h, STATE), "fall");
    set(&mut game, body, "on_floor", true);
    pace(&mut game, body, 0.0);
    play(&mut game, 0.05);
    assert_eq!(word(&game, h, STATE), "stand");
}

#[test]
fn a_group_goes_back_to_where_it_was_when_told_to() {
    let mut all = grouped();
    for returns in [false, true] {
        if let Some(group) = all.states.get_mut("ground").and_then(|s| s.group.as_mut()) {
            group.returns = returns;
        }
        all.changes.clear();
        let (mut game, _, h) = game_of(&all);
        play(&mut game, 0.05);
        for (to, there) in [
            ("go", "go"),
            // The group it is in already.
            ("ground", "go"),
            ("air", "jump"),
            ("ground", if returns { "go" } else { "stand" }),
        ] {
            set(&mut game, h, STATE, to);
            play(&mut game, 0.3);
            assert_eq!(word(&game, h, STATE), there, "to {to}, returns {returns}");
        }
    }
}

#[test]
fn groups_hold_groups_but_never_themselves() {
    let none = std::collections::BTreeMap::new();
    let mut all = grouped();
    assert!(all.put("ground", "air"));
    assert_eq!(all.around("go"), ["go", "ground", "air"]);
    assert!(!all.put("air", "ground") && !all.put("air", "air"));
    assert!(!all.put("fall", "jump"), "not a group");
    assert_eq!(all.entered("air", &none), Some("jump"));
    // The one it began with leaves, so it begins with another.
    assert!(all.put("jump", ""));
    assert_ne!(all.entered("air", &none), Some("jump"));
    assert!(all.rename("air", "sky"));
    assert_eq!(all.around("go"), ["go", "ground", "sky"]);
    all.remove("ground");
    assert_eq!(all.around("go"), ["go", "sky"]);
    // A file may say anything.
    for name in ["go", "sky"] {
        if let Some(state) = all.states.get_mut(name) {
            state.group = Some(Group::default());
            state.within = if name == "go" { "sky" } else { "go" }.into();
        }
    }
    assert_eq!(all.around("go"), ["go", "sky"]);
    assert!(all.entered("go", &none).is_some());
    let (mut game, _, _) = game_of(&all);
    play(&mut game, 0.1);
}

#[test]
fn a_state_mixes_animations_over_two_values() {
    let at = |x: f32, y: f32| Vec2::new(x, y);
    let mut states = hero_states();
    let go = states.states.get_mut("go").unwrap();
    go.space = Some(MixSpace {
        across: "side_speed".into(),
        up: "forward_speed".into(),
        home: at(0.0, 2.0),
        points: vec![("run".into(), at(0.0, 6.0)), ("jump".into(), at(4.0, 2.0))],
    });
    assert_eq!(States::read(&states.write()), Some(states.clone()));
    let (mut game, body, h) = game_of(&states);
    let share = |game: &Game, n: usize| match game.tree().property(h, "model_mixes") {
        Some(Variant::Array(all)) => match &all[n] {
            Variant::Array(pair) => match pair[1] {
                Variant::Float(v) => v,
                _ => f64::NAN,
            },
            _ => f64::NAN,
        },
        _ => f64::NAN,
    };
    let go = |game: &mut Game, x: f32, z: f32| {
        for _ in 0..60 {
            set(game, body, "velocity", Vec3::new(x, 0.0, z));
            game.update(1.0 / 60.0);
        }
    };
    game.update(1.0 / 60.0);
    go(&mut game, 0.0, 2.0);
    assert_eq!(word(&game, h, "model_state"), "go");
    assert!(share(&game, 0) < 0.01 && share(&game, 1) < 0.01);
    go(&mut game, 0.0, 6.0);
    assert!(share(&game, 0) > 0.99 && share(&game, 1) < 0.01);
    // To the right of who looks along +Z is -X.
    go(&mut game, -4.0, 2.0);
    assert!(share(&game, 0) < 0.01 && share(&game, 1) > 0.99);
    // The other way there is nothing further than the walk.
    go(&mut game, 4.0, 2.0);
    assert!(share(&game, 0) < 0.01 && share(&game, 1) < 0.01);
    // One turned to the right goes ahead with what was to its side.
    set(
        &mut game,
        h,
        "rotation",
        Vec3::new(0.0, -90.0_f32.to_radians(), 0.0),
    );
    let right = crate::state_value(game.tree(), h, "forward_speed");
    assert!((right + 4.0).abs() < 0.1, "{right}");
    // Another state leaves the list behind.
    go(&mut game, 0.0, 0.0);
    assert_eq!(word(&game, h, "model_state"), "stand");
    assert_eq!(
        game.tree().property(h, "model_mixes"),
        Some(&Variant::Array(Vec::new()))
    );
}

#[test]
fn a_space_counts_each_value_by_how_far_it_goes() {
    let space = MixSpace {
        points: vec![
            ("left".into(), Vec2::new(-90.0, 0.0)),
            ("right".into(), Vec2::new(90.0, 0.0)),
            ("run".into(), Vec2::new(0.0, 2.0)),
        ],
        ..MixSpace::default()
    };
    let near = |at: Vec2, want: [f32; 4]| {
        let got = space.shares(at);
        for (a, b) in got.iter().zip(want) {
            assert!((a - b).abs() < 1e-4, "{at:?}: {got:?}");
        }
    };
    near(Vec2::ZERO, [1.0, 0.0, 0.0, 0.0]);
    near(Vec2::new(45.0, 0.0), [0.5, 0.0, 0.5, 0.0]);
    near(Vec2::new(0.0, 1.0), [0.5, 0.0, 0.0, 0.5]);
    near(Vec2::new(500.0, 0.0), [0.0, 0.0, 1.0, 0.0]);
    assert!((space.shares(Vec2::new(45.0, 1.0)).iter().sum::<f32>() - 1.0).abs() < 1e-4);
    // Alone there is nothing to mix, wherever the values are.
    assert_eq!(MixSpace::default().shares(Vec2::new(3.0, f32::NAN)), [1.0]);
}
