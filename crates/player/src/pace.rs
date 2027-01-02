// SPDX-License-Identifier: MIT
//! How finely a game in 3D is drawn, so that it keeps moving on a slow graphics card.
//!
//! When frames take too long the picture gets coarser step by step, and finer again once there is
//! room. What makes no difference is undone: a game held back by its own scripts, or by a screen
//! that shows thirty pictures a second, keeps its best picture.

/// The seconds a frame may take, on average, before the picture gets coarser.
const SLOW: f32 = 1.0 / 45.0;
/// Pictures looked at before deciding, and the least of them when each takes long.
const MANY: usize = 30;
const FEW: usize = 6;
/// The seconds that `FEW` pictures have to fill.
const SPAN: f32 = 0.8;
/// Pictures left out after a change, while the card gets ready for it.
const SETTLE: u8 = 3;
/// A longer wait is a hidden window or a scene that was loading.
const PAUSE: f32 = 1.5;
/// How much faster a coarser picture has to be to be worth it.
const WORTH: f32 = 0.88;
/// Seconds to wait before trying again, at first and at most.
const FIRST_REST: f32 = 12.0;
const LONGEST_REST: f32 = 300.0;

/// A way of drawing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grain {
    /// How much of the screen's own size is drawn.
    pub size: f32,
    /// Whether each dot is the mean of four.
    pub smooth: bool,
}

/// From the best picture to the quickest.
const GRAINS: [Grain; 5] = [
    Grain {
        size: 1.0,
        smooth: true,
    },
    Grain {
        size: 1.0,
        smooth: false,
    },
    Grain {
        size: 0.8,
        smooth: false,
    },
    Grain {
        size: 0.65,
        smooth: false,
    },
    Grain {
        size: 0.5,
        smooth: false,
    },
];

/// Chooses the [`Grain`] from how long frames take.
pub struct Pace {
    step: usize,
    frames: Vec<f32>,
    settle: u8,
    /// What each step took while looking for one that is quick enough.
    tried: [Option<f32>; GRAINS.len()],
    /// Whether the step in use is a finer one on trial.
    trial: bool,
    /// Seconds left before anything is tried again.
    rest: f32,
    next_rest: f32,
}

impl Default for Pace {
    fn default() -> Pace {
        Pace {
            step: 0,
            frames: Vec::with_capacity(MANY),
            // The first pictures of a game wait for its meshes and pictures.
            settle: 10,
            tried: [None; GRAINS.len()],
            trial: false,
            rest: 0.0,
            next_rest: FIRST_REST,
        }
    }
}

impl Pace {
    /// How to draw now.
    pub fn grain(&self) -> Grain {
        GRAINS.get(self.step).copied().unwrap_or(GRAINS[0])
    }

    /// Hears that the last frame took `seconds`.
    pub fn frame(&mut self, seconds: f32) {
        if !(seconds > 0.0 && seconds <= PAUSE) {
            return;
        }
        self.rest = (self.rest - seconds).max(0.0);
        if self.settle > 0 {
            self.settle -= 1;
            return;
        }
        self.frames.push(seconds);
        let span: f32 = self.frames.iter().sum();
        if self.frames.len() < FEW || (self.frames.len() < MANY && span < SPAN) {
            return;
        }
        let took = typical(&mut self.frames);
        self.frames.clear();
        self.decide(took);
    }

    fn decide(&mut self, took: f32) {
        let slow = took > SLOW;
        if self.trial {
            self.trial = false;
            if slow {
                // Too fine after all: back to what worked, and longer before trying again.
                self.go(self.step + 1);
                self.wait();
            } else {
                self.next_rest = FIRST_REST;
                self.rest = FIRST_REST / 4.0;
            }
            return;
        }
        let looking = self.tried.iter().any(Option::is_some);
        if !slow {
            if looking {
                self.tried = [None; GRAINS.len()];
                self.rest = self.next_rest;
            } else if self.step > 0 && self.rest <= 0.0 {
                self.trial = true;
                self.go(self.step - 1);
            }
            return;
        }
        if !looking && self.rest > 0.0 {
            return;
        }
        if let Some(t) = self.tried.get_mut(self.step) {
            *t = Some(took);
        }
        if self.step + 1 < GRAINS.len() {
            self.go(self.step + 1);
            return;
        }
        // None is quick enough: the finest of those that are about as quick as the quickest.
        let best = self.tried.iter().flatten().copied().fold(took, f32::min);
        let good = |t: &Option<f32>| t.is_some_and(|t| t * WORTH <= best);
        let step = self.tried.iter().position(good).unwrap_or(self.step);
        self.tried = [None; GRAINS.len()];
        self.go(step);
        self.wait();
    }

    fn go(&mut self, step: usize) {
        self.step = step.min(GRAINS.len() - 1);
        self.settle = SETTLE;
        self.frames.clear();
    }

    fn wait(&mut self) {
        self.rest = self.next_rest;
        self.next_rest = (self.next_rest * 2.0).min(LONGEST_REST);
    }
}

/// The mean of `frames` without the longest quarter, which are hitches of something else.
fn typical(frames: &mut [f32]) -> f32 {
    frames.sort_by(f32::total_cmp);
    let keep = (frames.len() - frames.len() / 4).max(1);
    let kept = frames.get(..keep).unwrap_or(frames);
    kept.iter().sum::<f32>() / kept.len().max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays `seconds` of a game whose frames take `cost` of the way it is drawn, as a screen that
    /// shows sixty pictures a second would. How many times the way changed.
    fn play(pace: &mut Pace, seconds: f32, cost: impl Fn(Grain) -> f32) -> usize {
        let (mut left, mut changes) = (seconds, 0);
        while left > 0.0 {
            let before = pace.grain();
            let turns = (cost(before) * 60.0).ceil().max(1.0);
            pace.frame(turns / 60.0);
            changes += usize::from(pace.grain() != before);
            left -= turns / 60.0;
        }
        changes
    }

    /// A card that takes `full` seconds for the best picture.
    fn card(full: f32) -> impl Fn(Grain) -> f32 {
        move |g| full * g.size * g.size * if g.smooth { 1.0 } else { 0.25 }
    }

    #[test]
    fn a_quick_game_is_left_alone() {
        let mut pace = Pace::default();
        assert_eq!(play(&mut pace, 120.0, card(0.01)), 0);
        assert_eq!(pace.grain(), GRAINS[0]);
    }

    #[test]
    fn a_slow_card_draws_coarser_until_it_keeps_up() {
        for (full, step) in [(0.05, 1), (0.1, 2), (0.15, 3), (0.24, 4)] {
            let mut pace = Pace::default();
            play(&mut pace, 11.0, card(full));
            assert_eq!(pace.grain(), GRAINS[step], "{full}");
            assert!(card(full)(pace.grain()) <= 1.0 / 60.0);
        }
    }

    #[test]
    fn it_gets_finer_when_there_is_room_and_does_not_flicker_when_there_is_not() {
        let mut pace = Pace::default();
        play(&mut pace, 20.0, card(0.1));
        let changes = play(&mut pace, 600.0, card(0.1));
        assert!(changes <= 14, "{changes} changes in ten minutes");
        assert_eq!(pace.grain(), GRAINS[2]);
        play(&mut pace, 400.0, card(0.01));
        assert_eq!(pace.grain(), GRAINS[0]);
    }

    #[test]
    fn what_makes_no_difference_is_undone() {
        // Slow scripts, and a screen of thirty pictures a second.
        for cost in [0.2, 1.0 / 30.0] {
            let mut pace = Pace::default();
            play(&mut pace, 40.0, |_| cost);
            assert_eq!(pace.grain(), GRAINS[0], "{cost}");
        }
        // A very slow card is better off at the bottom, though it never keeps up.
        let mut pace = Pace::default();
        play(&mut pace, 60.0, card(1.2));
        assert_eq!(pace.grain(), GRAINS[4]);
    }

    #[test]
    fn hitches_hidden_windows_and_nonsense_are_passed_over() {
        let mut pace = Pace::default();
        for i in 0..3000 {
            pace.frame(match i % 20 {
                0 => 0.3,
                1 => 40.0,
                2 => f32::NAN,
                3 => -1.0,
                _ => 1.0 / 60.0,
            });
        }
        assert_eq!(pace.grain(), GRAINS[0]);
    }
}
