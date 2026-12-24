// SPDX-License-Identifier: MIT
//! What an animation makes happen besides moving properties: calls and sounds, each at its time.

use crate::{AnimError, Animation, MAX_KEYS};
use orbe_core::Variant;

/// What happens.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// A function of the node's script is called.
    Call {
        /// The function.
        name: String,
        /// Its arguments.
        args: Vec<Variant>,
    },
    /// The node, which plays sounds, plays this file.
    Play(String),
}

/// Something that happens to a node when an animation comes by `time`.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// Seconds from the start of the animation.
    pub time: f32,
    /// The node, by its path from the animated root.
    pub node: String,
    /// What happens to it.
    pub what: What,
}

impl Animation {
    /// Adds something that happens. Events of the same time happen in the order they were added.
    pub fn add_event(&mut self, event: Event) -> Result<(), AnimError> {
        if self.events.len() >= MAX_KEYS {
            return Err(AnimError::InvalidKeyCount);
        }
        if !(0.0..=self.length()).contains(&event.time) {
            return Err(AnimError::InvalidKeyTime);
        }
        let after = self.events.partition_point(|e| e.time <= event.time);
        self.events.insert(after, event);
        Ok(())
    }

    /// What happens, in order of time.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// What happens when the animation moves on by `by` seconds (back when it is negative) from
    /// `from`, a time inside it. What is right at `from` happened when it got there, unless it
    /// `starts` there. A loop that comes to its end does what is at its end and what is at its start;
    /// however many rounds one move takes, only the first and the last of them are played.
    pub fn passed(&self, from: f32, by: f32, starts: bool) -> Vec<&Event> {
        if self.events.is_empty() || !from.is_finite() || !by.is_finite() {
            return Vec::new();
        }
        let (to, length) = (from + by, self.length());
        let first = |t: f32| starts && t == from;
        let mut out: Vec<&Event> = Vec::new();
        if by >= 0.0 {
            let here = |e: &&Event| first(e.time) || (e.time > from && e.time <= to);
            out.extend(self.events.iter().filter(here));
            if self.looping() && to >= length {
                let rest = to.rem_euclid(length);
                out.extend(self.events.iter().filter(|e| e.time <= rest));
            }
        } else {
            let here = |e: &&Event| first(e.time) || (e.time < from && e.time >= to);
            out.extend(self.events.iter().rev().filter(here));
            if self.looping() && to < 0.0 {
                let rest = to.rem_euclid(length);
                out.extend(self.events.iter().rev().filter(|e| e.time >= rest));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(looping: bool, times: &[f32]) -> Animation {
        let mut a = Animation::new("a", 1.0, looping).unwrap();
        for t in times {
            a.add_event(Event {
                time: *t,
                node: ".".into(),
                what: What::Play(t.to_string()),
            })
            .unwrap();
        }
        a
    }

    fn times(a: &Animation, from: f32, by: f32, starts: bool) -> Vec<f32> {
        a.passed(from, by, starts).iter().map(|e| e.time).collect()
    }

    #[test]
    fn events_happen_once_when_they_are_passed() {
        let a = at(false, &[0.5, 0.0, 1.0]);
        assert_eq!(times(&a, 0.0, 0.25, true), [0.0]);
        assert_eq!(times(&a, 0.25, 0.25, false), [0.5]);
        assert_eq!(times(&a, 0.5, 0.25, false), []);
        assert_eq!(times(&a, 0.75, 5.0, false), [1.0]);
        assert_eq!(times(&a, 1.0, 0.25, false), []);
        assert_eq!(times(&a, 0.0, 0.0, true), [0.0]);
        // Backwards.
        assert_eq!(times(&a, 1.0, -0.25, true), [1.0]);
        assert_eq!(times(&a, 0.75, -0.25, false), [0.5]);
        assert_eq!(times(&a, 0.25, -5.0, false), [0.0]);
    }

    #[test]
    fn a_loop_passes_its_end_and_its_start() {
        let a = at(true, &[0.0, 0.5, 1.0]);
        assert_eq!(times(&a, 0.75, 0.25, false), [1.0, 0.0]);
        assert_eq!(times(&a, 0.75, 0.75, false), [1.0, 0.0, 0.5]);
        assert_eq!(times(&a, 0.25, -0.25, false), [0.0]);
        assert_eq!(times(&a, 0.0, -0.25, false), [1.0]);
        assert_eq!(times(&a, 0.75, 1000.0, false), [1.0, 0.0, 0.5]);
    }

    #[test]
    fn events_outside_and_moves_that_make_no_sense_do_nothing() {
        let mut a = at(true, &[0.5]);
        for time in [-0.1, 1.1, f32::NAN] {
            let what = What::Play(String::new());
            let node = String::new();
            assert_eq!(
                a.add_event(Event { time, node, what }),
                Err(AnimError::InvalidKeyTime)
            );
        }
        assert_eq!(times(&a, f32::NAN, 1.0, true), []);
        assert_eq!(times(&a, 0.0, f32::INFINITY, true), []);
    }
}
