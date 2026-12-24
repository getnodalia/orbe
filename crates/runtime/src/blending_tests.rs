// SPDX-License-Identifier: MIT
//! Trees of animations, played in whole scenes. Every animation here moves `Sprite` along x in a
//! straight line, so what a mix must give can be worked out by hand.

use crate::Game;
use orbe_core::{Handle, Variant};
use orbe_input::InputMap;
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};

fn dict<const N: usize>(pairs: [(&str, Variant); N]) -> Variant {
    Variant::Dict(pairs.map(|(k, v)| (k.to_string(), v)).into())
}

fn at(x: f32) -> Variant {
    Variant::Vec2(Vec2::new(x, 0.0))
}

fn float(x: f64) -> Variant {
    Variant::Float(x)
}

/// From x = `from` to x = `to` in `length` seconds.
fn slide(from: f32, to: f32, length: f64, looping: bool) -> Variant {
    let key = |t: f64, x: f32| dict([("time", float(t)), ("value", at(x))]);
    let track = dict([
        ("node", "Sprite".into()),
        ("property", "position".into()),
        (
            "keys",
            Variant::Array(vec![key(0.0, from), key(length, to)]),
        ),
    ]);
    dict([
        ("length", float(length)),
        ("loop", Variant::Bool(looping)),
        ("tracks", Variant::Array(vec![track])),
    ])
}

struct Stage {
    game: Game,
    sprite: Handle<Node>,
    player: Handle<Node>,
    tree: Handle<Node>,
}

impl Stage {
    fn new(root: Variant) -> Stage {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let top = t.root();
        let sprite = t.add_child(top, "Sprite", "Node2D").unwrap();
        let player = t.add_child(top, "Player", "AnimationPlayer").unwrap();
        let tree = t.add_child(top, "Tree", "AnimationTree").unwrap();
        let animations = dict([
            ("zero", slide(0.0, 0.0, 1.0, true)),
            ("ten", slide(10.0, 10.0, 1.0, true)),
            ("forty", slide(40.0, 40.0, 1.0, true)),
            ("walk", slide(0.0, 100.0, 1.0, true)),
            ("run", slide(0.0, 100.0, 0.5, true)),
            ("hit", slide(100.0, 200.0, 1.0, false)),
        ]);
        t.set_property(player, "animations", animations).unwrap();
        t.set_property(tree, "anim_player", "../Player".into())
            .unwrap();
        t.set_property(tree, "tree_root", root).unwrap();
        let game = Game::new(t, InputMap::new());
        Stage {
            game,
            sprite,
            player,
            tree,
        }
    }

    fn set(&mut self, key: &str, value: Variant) {
        let tree = self.tree;
        self.game.tree_mut().set_property(tree, key, value).unwrap();
    }

    /// Lets `seconds` go by in steps of a sixtieth.
    fn run(&mut self, seconds: f32) {
        for _ in 0..(seconds * 60.0).round() as usize {
            self.game.update(1.0 / 60.0);
        }
    }

    /// One step: what begins in it shows its start.
    fn step(&mut self) {
        self.game.update(1.0 / 60.0);
    }

    fn x(&self) -> f32 {
        match self.game.tree().property(self.sprite, "position") {
            Some(Variant::Vec2(v)) => v.x,
            other => panic!("no position: {other:?}"),
        }
    }

    fn is_at(&self, x: f32) {
        assert!((self.x() - x).abs() < 0.05, "{} is not {x}", self.x());
    }

    fn state(&self, key: &str) -> Option<&Variant> {
        self.game.tree().property(self.tree, key)
    }
}

#[test]
fn a_blend_goes_from_one_animation_to_the_other_as_its_parameter_says() {
    let mut s = Stage::new(dict([
        ("type", "blend".into()),
        ("a", "zero".into()),
        ("b", "ten".into()),
        ("amount", "speed".into()),
    ]));
    s.run(0.1);
    s.is_at(0.0);
    s.set("parameters/speed", float(0.25));
    s.run(0.1);
    s.is_at(2.5);
    s.set("parameters/speed", float(9.0));
    s.run(0.1);
    s.is_at(10.0);
}

#[test]
fn an_added_animation_moves_what_is_under_it() {
    let mut s = Stage::new(dict([
        ("type", "add".into()),
        ("a", "ten".into()),
        ("b", "hit".into()),
        ("amount", float(0.5)),
    ]));
    // `hit` has moved 50 from its own start, which is not zero.
    s.step();
    s.is_at(10.0);
    s.run(0.5);
    s.is_at(10.0 + 25.0);
}

#[test]
fn a_space_mixes_the_points_around_its_position() {
    let point = |at: Variant, node: &str| dict([("at", at), ("node", node.into())]);
    let mut s = Stage::new(dict([
        ("type", "space".into()),
        ("position", "speed".into()),
        (
            "points",
            Variant::Array(vec![
                point(float(0.0), "zero"),
                point(float(1.0), "ten"),
                point(float(3.0), "forty"),
            ]),
        ),
    ]));
    for (at, x) in [(0.5, 5.0), (1.0, 10.0), (2.0, 25.0), (8.0, 40.0)] {
        s.set("parameters/speed", float(at));
        s.run(0.05);
        s.is_at(x);
    }
    let mut s = Stage::new(dict([
        ("type", "space".into()),
        ("position", "way".into()),
        (
            "points",
            Variant::Array(vec![
                point(Variant::Vec2(Vec2::new(-1.0, 0.0)), "zero"),
                point(Variant::Vec2(Vec2::new(1.0, 0.0)), "ten"),
                point(Variant::Vec2(Vec2::new(0.0, 1.0)), "forty"),
            ]),
        ),
    ]));
    s.set("parameters/way", Variant::Vec2(Vec2::new(0.0, 1.0)));
    s.run(0.05);
    s.is_at(40.0);
    s.set("parameters/way", Variant::Vec2(Vec2::new(0.0, 0.0)));
    s.run(0.05);
    // As much of the one to the left as of the one to the right.
    assert!(s.x() > 5.0 && s.x() < 40.0);
}

#[test]
fn a_space_in_step_keeps_long_and_short_animations_together() {
    let space = |in_step: bool| {
        let point = |at: f64, node: &str| dict([("at", float(at)), ("node", node.into())]);
        dict([
            ("type", "space".into()),
            ("position", float(0.5)),
            ("in_step", Variant::Bool(in_step)),
            (
                "points",
                Variant::Array(vec![point(0.0, "walk"), point(1.0, "run")]),
            ),
        ])
    };
    // Both take 0.75 s, the average of 1 and 0.5, and are always as far.
    let mut s = Stage::new(space(true));
    s.step();
    s.run(0.6);
    s.is_at(80.0);
    // Each at its own pace: 60 of the one, 20 of the other's second round.
    let mut s = Stage::new(space(false));
    s.step();
    s.run(0.6);
    s.is_at(40.0);
}

#[test]
fn a_shot_plays_once_over_what_goes_on() {
    let mut s = Stage::new(dict([
        ("type", "once".into()),
        ("a", "zero".into()),
        ("shot", "hit".into()),
        ("fire", "hurt".into()),
        ("fade_in", float(0.2)),
        ("fade_out", float(0.2)),
    ]));
    s.run(0.2);
    s.is_at(0.0);
    s.set("parameters/hurt", Variant::Bool(true));
    s.step();
    assert_eq!(s.state("parameters/hurt"), Some(&Variant::Bool(false)));
    s.is_at(0.0);
    s.run(0.1);
    // A tenth of the way, and five of twelve steps in: how loud it is comes from the step before.
    s.is_at(110.0 * 5.0 / 12.0);
    s.run(0.4);
    s.is_at(150.0);
    s.run(0.4);
    // Nine tenths of the way, with seven of twelve steps to go out.
    s.is_at(190.0 * 7.0 / 12.0);
    s.run(0.2);
    s.is_at(0.0);
    // Again, from its start.
    s.set("parameters/hurt", Variant::Bool(true));
    s.step();
    s.run(0.5);
    s.is_at(150.0);
    // Once more while it goes: from its start, and as loud as it was.
    s.set("parameters/hurt", Variant::Bool(true));
    s.step();
    s.is_at(100.0);
}

#[test]
fn what_is_not_heard_stands_still_unless_it_is_in_sync() {
    let blend = |sync: bool, b: Variant| {
        dict([
            ("type", "blend".into()),
            ("a", "zero".into()),
            ("b", b),
            ("amount", "speed".into()),
            ("sync", Variant::Bool(sync)),
        ])
    };
    let after = |root: Variant| {
        let mut s = Stage::new(root);
        s.step();
        s.run(0.5);
        s.set("parameters/speed", float(1.0));
        s.run(0.1);
        s.x()
    };
    let near = |x: f32, y: f32| assert!((x - y).abs() < 0.05, "{x} is not {y}");
    near(after(blend(false, "walk".into())), 10.0);
    near(after(blend(true, "walk".into())), 60.0);
    // Nor is anything inside it heard, however much of it that takes.
    let inside = dict([
        ("type", "blend".into()),
        ("a", "zero".into()),
        ("b", "walk".into()),
        ("amount", float(1.0)),
    ]);
    near(after(blend(false, inside.clone())), 10.0);
    near(after(blend(true, inside)), 10.0);
}

#[test]
fn a_space_in_step_can_have_its_own_cycle() {
    let point = |at: f64, node: &str| dict([("at", float(at)), ("node", node.into())]);
    let mut s = Stage::new(dict([
        ("type", "space".into()),
        ("position", float(0.5)),
        ("in_step", Variant::Bool(true)),
        ("cycle", float(2.0)),
        (
            "points",
            Variant::Array(vec![point(0.0, "walk"), point(1.0, "run")]),
        ),
    ]));
    s.step();
    s.run(0.5);
    s.is_at(25.0);
}

#[test]
fn what_is_added_can_count_from_another_animation() {
    let mut s = Stage::new(dict([
        ("type", "add".into()),
        ("a", "ten".into()),
        ("b", "hit".into()),
        ("rest", "forty".into()),
        ("amount", float(0.5)),
    ]));
    s.step();
    s.is_at(10.0 + 30.0);
}

#[test]
fn a_change_waits_until_the_one_before_is_done() {
    let mut s = Stage::new(dict([
        ("start", "a".into()),
        (
            "states",
            dict([
                ("a", "zero".into()),
                ("b", "ten".into()),
                ("c", "forty".into()),
            ]),
        ),
        (
            "transitions",
            Variant::Array(vec![way(
                "a",
                "b",
                vec![("fade", float(0.4)), ("auto", Variant::Bool(false))],
            )]),
        ),
    ]));
    s.set("travel", "b".into());
    s.step();
    s.is_at(0.0);
    s.set("travel", "c".into());
    s.run(0.2);
    s.is_at(5.0);
    assert_eq!(s.state("travel"), Some(&"c".into()));
    s.run(0.2);
    s.is_at(10.0);
    assert_eq!(s.state("travel"), Some(&"".into()));
    s.step();
    s.is_at(40.0);
}

#[test]
fn speed_changes_how_fast_what_is_inside_goes() {
    let mut s = Stage::new(dict([
        ("type", "speed".into()),
        ("a", "walk".into()),
        ("by", "pace".into()),
    ]));
    s.set("parameters/pace", float(0.5));
    s.step();
    s.run(1.0);
    s.is_at(50.0);
    s.set("parameters/pace", float(-0.5));
    s.run(0.5);
    s.is_at(25.0);
}

fn way(from: &str, to: &str, more: Vec<(&str, Variant)>) -> Variant {
    let ends = [("from", from.into()), ("to", to.into())];
    let all = ends.into_iter().chain(more);
    Variant::Dict(all.map(|(k, v)| (k.to_string(), v)).collect())
}

#[test]
fn a_transition_mixes_the_two_states_for_as_long_as_it_takes() {
    let on = |c: &str| ("condition", c.into());
    let mut s = Stage::new(dict([
        ("start", "still".into()),
        (
            "states",
            dict([
                ("still", "zero".into()),
                ("up", "ten".into()),
                ("hurt", "hit".into()),
            ]),
        ),
        (
            "transitions",
            Variant::Array(vec![
                way("still", "up", vec![on("go"), ("fade", float(0.4))]),
                way("still", "hurt", vec![on("ouch")]),
                way(
                    "hurt",
                    "still",
                    vec![("at_end", Variant::Bool(true)), ("fade", float(0.2))],
                ),
            ]),
        ),
    ]));
    s.run(0.1);
    s.set("conditions/go", Variant::Bool(true));
    // It decides in one step and shows it from the next on.
    s.step();
    s.is_at(0.0);
    s.run(0.1);
    assert_eq!(s.state("current_state"), Some(&"up".into()));
    s.is_at(2.5);
    s.run(0.1);
    s.is_at(5.0);
    s.run(0.3);
    s.is_at(10.0);
    let playing = s.game.tree().property(s.player, "current_animation");
    assert_eq!(playing, Some(&"ten".into()));
    // Leaving at the end begins early enough to be done by then.
    s.set("conditions/go", Variant::Bool(false));
    s.set("travel", "still".into());
    s.run(0.1);
    s.is_at(0.0);
    s.set("conditions/ouch", Variant::Bool(true));
    s.step();
    s.step();
    s.is_at(100.0);
    s.run(0.5);
    s.set("conditions/ouch", Variant::Bool(false));
    s.is_at(150.0);
    s.run(0.25);
    assert_eq!(s.state("current_state"), Some(&"hurt".into()));
    s.run(0.15);
    assert_eq!(s.state("current_state"), Some(&"still".into()));
    assert!(s.x() > 40.0 && s.x() < 170.0, "{}", s.x());
    s.run(0.15);
    s.is_at(0.0);
}

#[test]
fn a_machine_inside_a_blend_answers_to_its_name() {
    let legs = dict([
        ("name", "legs".into()),
        ("start", "still".into()),
        (
            "states",
            dict([("still", "zero".into()), ("up", "ten".into())]),
        ),
    ]);
    let mut s = Stage::new(dict([
        ("type", "blend".into()),
        ("a", legs),
        ("b", "forty".into()),
        ("amount", float(0.5)),
    ]));
    s.run(0.1);
    s.is_at(20.0);
    assert_eq!(s.state("current_state/legs"), Some(&"still".into()));
    s.set("travel/legs", "up".into());
    s.run(0.1);
    s.is_at(25.0);
    assert_eq!(s.state("travel/legs"), Some(&"".into()));
}

#[test]
fn a_tree_that_is_not_active_leaves_its_player_alone() {
    let mut s = Stage::new("ten".into());
    s.run(0.1);
    s.is_at(10.0);
    s.set("active", Variant::Bool(false));
    let player = s.player;
    let tree = s.game.tree_mut();
    tree.set_property(player, "current_animation", "forty".into())
        .unwrap();
    s.run(0.1);
    s.is_at(40.0);
}

#[test]
fn a_player_brings_a_new_animation_in_over_its_blend_time() {
    let mut s = Stage::new(Variant::Nil);
    let player = s.player;
    let play = |s: &mut Stage, name: &str| {
        let tree = s.game.tree_mut();
        tree.set_property(player, "current_animation", name.into())
            .unwrap();
    };
    let tree = s.game.tree_mut();
    tree.set_property(player, "playback_default_blend_time", float(0.4))
        .unwrap();
    play(&mut s, "zero");
    s.run(0.1);
    s.is_at(0.0);
    play(&mut s, "ten");
    s.run(0.1);
    s.is_at(2.5);
    s.run(0.4);
    s.is_at(10.0);
}

#[test]
fn trees_that_make_no_sense_play_nothing_and_do_no_harm() {
    let junk = [
        Variant::Nil,
        Variant::Int(4),
        "nothing".into(),
        dict([]),
        dict([("type", "unheard of".into())]),
        dict([("type", "blend".into()), ("amount", float(f64::NAN))]),
        dict([
            ("type", "space".into()),
            ("points", Variant::Array(vec![Variant::Nil; 200])),
        ]),
        dict([
            ("type", "speed".into()),
            ("by", float(f64::INFINITY)),
            ("a", "walk".into()),
        ]),
        dict([
            ("type", "once".into()),
            ("fire", "no such name!".into()),
            ("shot", Variant::Int(1)),
        ]),
        dict([("start", "gone".into()), ("states", dict([]))]),
    ];
    for root in junk {
        let mut s = Stage::new(root);
        s.set("travel", "nowhere".into());
        s.run(0.2);
    }
    // So many nodes inside each other that nobody would come back from them.
    let mut deep: Variant = "ten".into();
    for _ in 0..40 {
        deep = dict([("type", "speed".into()), ("a", deep)]);
    }
    let mut s = Stage::new(deep);
    s.run(0.1);
    // A state that leads to itself and one that comes back at once.
    let mut s = Stage::new(dict([
        ("start", "a".into()),
        ("states", dict([("a", "zero".into()), ("b", "ten".into())])),
        (
            "transitions",
            Variant::Array(vec![
                way("a", "b", vec![("fade", float(1e30))]),
                way("b", "a", vec![("fade", float(-1.0))]),
            ]),
        ),
    ]));
    s.run(0.2);
}

#[test]
fn only_what_is_heard_calls_and_a_fade_calls_from_both() {
    let calls = |name: &str, looping: bool| {
        let key = |t: f64| {
            dict([
                ("time", float(t)),
                ("call", "hit".into()),
                (
                    "args",
                    Variant::Array(vec![Variant::Str(format!("{name}{t}"))]),
                ),
            ])
        };
        let keys = [0.0, 0.5, 1.0].map(key).to_vec();
        let track = dict([("node", "Sprite".into()), ("keys", Variant::Array(keys))]);
        dict([
            ("length", float(1.0)),
            ("loop", Variant::Bool(looping)),
            ("tracks", Variant::Array(vec![track])),
        ])
    };
    let stage = |root: Variant| {
        let mut s = Stage::new(root);
        let (player, sprite) = (s.player, s.sprite);
        let mut tree = s.game.tree().clone();
        let all = dict([("a", calls("a", false)), ("l", calls("l", true))]);
        tree.set_property(player, "animations", all).unwrap();
        tree.set_property(sprite, "script", "fn hit(n) { print(n) }".into())
            .unwrap();
        s.game = Game::new(tree, InputMap::new());
        s
    };
    // What the C++ editor called in eight steps of a quarter.
    let mixes: [(f64, &[&str]); 3] = [
        (0.0, &["l0", "l0.5", "l1", "l0", "l0.5"]),
        (0.3, &["l0", "a0", "l0.5", "a0.5", "l1", "l0", "a1", "l0.5"]),
        (1.0, &["a0", "a0.5", "a1"]),
    ];
    for (amount, want) in mixes {
        for sync in [false, true] {
            let mut s = stage(dict([
                ("type", "blend".into()),
                ("a", "l".into()),
                ("b", "a".into()),
                ("amount", float(amount)),
                ("sync", Variant::Bool(sync)),
            ]));
            for _ in 0..8 {
                s.game.update(0.25);
            }
            assert_eq!(s.game.log(), want, "{amount} {sync}");
        }
    }
    let mut s = stage(Variant::Nil);
    let player = s.player;
    let mut set = |key: &str, value: Variant| {
        let tree = s.game.tree_mut();
        tree.set_property(player, key, value).unwrap();
    };
    set("playback_default_blend_time", float(1.0));
    set("current_animation", "l".into());
    s.game.update(0.25);
    let tree = s.game.tree_mut();
    tree.set_property(player, "current_animation", "a".into())
        .unwrap();
    s.game.update(0.25);
    s.game.update(0.25);
    assert_eq!(s.game.log(), ["l0", "l0.5", "a0", "a0.5"]);
}
