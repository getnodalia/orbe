// SPDX-License-Identifier: MIT
//! What a script asks of the game as a whole: to close, to fill the screen or to go slower or
//! faster.

use orbe_core::Variant;

/// The fastest a game goes, as times its own pace.
pub(crate) const FASTEST: f64 = 10.0;

/// What the scripts asked of the whole game, and what the front end said of its window.
pub(crate) struct Whole {
    /// Whether it is to close.
    pub(crate) quit: bool,
    /// What was asked of the window since the front end last looked.
    pub(crate) asked: Option<bool>,
    /// Whether its window fills the screen.
    pub(crate) full: bool,
    /// How fast it goes: 1 as it was made.
    pub(crate) speed: f64,
}

impl Default for Whole {
    fn default() -> Whole {
        Whole {
            quit: false,
            asked: None,
            full: false,
            speed: 1.0,
        }
    }
}

/// Answers the calls of this module; `None` for any other name.
pub(crate) fn call(
    name: &str,
    args: &[Variant],
    whole: &mut Whole,
) -> Option<Result<Variant, String>> {
    Some(match (name, args) {
        ("quit", []) => {
            whole.quit = true;
            Ok(Variant::Nil)
        }
        ("fullscreen", []) => Ok(Variant::Bool(whole.asked.unwrap_or(whole.full))),
        ("fullscreen", [Variant::Bool(on)]) => {
            whole.asked = Some(*on);
            Ok(Variant::Nil)
        }
        ("time_scale", []) => Ok(Variant::Float(whole.speed)),
        ("time_scale", [Variant::Float(_) | Variant::Int(_)]) => {
            let speed = match args.first() {
                Some(Variant::Float(speed)) => *speed,
                Some(Variant::Int(speed)) => *speed as f64,
                _ => f64::NAN,
            };
            if (0.0..=FASTEST).contains(&speed) {
                whole.speed = speed;
                Ok(Variant::Nil)
            } else {
                Err(format!("time_scale: it goes from 0 to {FASTEST}"))
            }
        }
        ("fullscreen" | "time_scale", [_]) => Err(format!("{name}: wrong arguments")),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use crate::Game;
    use orbe_core::Variant;
    use orbe_input::InputMap;
    use orbe_scene::SceneTree;

    fn run(script: &str) -> Game {
        let mut tree = SceneTree::new("Root", "Node2D").unwrap();
        let root = tree.root();
        tree.set_property(root, "script", Variant::from(script))
            .unwrap();
        let clock = tree.add_child(root, "Clock", "Timer").unwrap();
        for (key, value) in [
            ("wait_time", Variant::Float(1.0)),
            ("running", Variant::Bool(true)),
            ("one_shot", Variant::Bool(true)),
            ("script", Variant::from("fn _timeout() { print(\"late\") }")),
        ] {
            tree.set_property(clock, key, value).unwrap();
        }
        Game::new(tree, InputMap::new())
    }

    #[test]
    fn a_script_closes_the_game() {
        let mut game = run("let n = 0\nfn _process(dt) {\n n += 1\n if n == 3 { quit() }\n}\n");
        for quits in [false, false, true] {
            game.update(0.1);
            assert_eq!(game.quits(), quits);
        }
        assert!(game.failures().is_empty(), "{:?}", game.failures());
    }

    #[test]
    fn a_script_fills_the_screen_and_is_told_what_came_of_it() {
        let mut game = run(
            "fn _ready() { print(fullscreen())\n fullscreen(true)\n print(fullscreen()) }\n\
             fn _process(dt) { print(fullscreen()) }\n",
        );
        game.update(0.1);
        assert_eq!(game.log(), ["false", "true", "true"]);
        assert_eq!(game.take_fullscreen(), Some(true));
        assert_eq!(game.take_fullscreen(), None);
        // The system did not let it, and then it did.
        game.fills_screen(false);
        game.update(0.1);
        game.fills_screen(true);
        game.update(0.1);
        assert_eq!(game.log().get(3..).unwrap(), ["false", "true"]);
    }

    #[test]
    fn a_slow_game_takes_longer_over_everything() {
        let late = |script: &str| {
            let mut game = run(script);
            let count = (1..200).find(|_| {
                game.update(0.1);
                game.log().iter().any(|l| l == "late")
            });
            assert!(game.failures().is_empty(), "{:?}", game.failures());
            (count, game.time())
        };
        let (own, _) = late("let a = 1\n");
        let (slow, slow_time) = late("time_scale(0.5)\n");
        let (fast, fast_time) = late("time_scale(2)\n");
        let (own, slow, fast) = (own.unwrap(), slow.unwrap(), fast.unwrap());
        assert!((9..=11).contains(&own), "{own}");
        assert!((18..=22).contains(&slow), "{slow}");
        assert!((4..=6).contains(&fast), "{fast}");
        // Its clock says what has gone by in it.
        assert!((slow_time - 1.0).abs() < 0.11, "{slow_time}");
        assert!((fast_time - 1.0).abs() < 0.21, "{fast_time}");
        // Standing still, it still hears its scripts.
        let mut game = run("time_scale(0)\nfn _process(dt) { print(dt)\n print(time_scale()) }\n");
        game.update(0.1);
        game.update(0.1);
        let last: Vec<&str> = game
            .log()
            .iter()
            .rev()
            .take(2)
            .map(|l| l.as_str())
            .collect();
        assert_eq!(last, ["0", "0"]);
    }

    #[test]
    fn what_cannot_be_asked_says_so() {
        for (script, why) in [
            ("time_scale(0 - 1)", "from 0 to 10"),
            ("time_scale(11)", "from 0 to 10"),
            ("time_scale(\"fast\")", "wrong arguments"),
            ("fullscreen(1)", "wrong arguments"),
        ] {
            let mut game = run(script);
            game.update(0.1);
            let said = &game.failures().first().unwrap().error.to_string();
            assert!(said.contains(why), "{script}: {said}");
        }
    }
}
