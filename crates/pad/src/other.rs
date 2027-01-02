// SPDX-License-Identifier: MIT
//! What a pad read through the system's gamepad support says, in the numbers of input maps. The
//! system has already put every maker's buttons in the same places.

use orbe_input::{Event, Input};
use std::collections::{BTreeMap, BTreeSet};

use crate::share::Shared;

/// A part of a pad that is either down or up, by where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Key {
    South,
    East,
    West,
    North,
    Back,
    Guide,
    Start,
    LeftStick,
    RightStick,
    LeftShoulder,
    RightShoulder,
    Up,
    Down,
    Left,
    Right,
}

impl Key {
    fn number(self) -> u8 {
        match self {
            Key::South => 0,
            Key::East => 1,
            Key::West => 2,
            Key::North => 3,
            Key::Back => 4,
            Key::Guide => 5,
            Key::Start => 6,
            Key::LeftStick => 7,
            Key::RightStick => 8,
            Key::LeftShoulder => 9,
            Key::RightShoulder => 10,
            Key::Up => 11,
            Key::Down => 12,
            Key::Left => 13,
            Key::Right => 14,
        }
    }
}

/// A part of a pad that moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Move {
    /// Sticks go from -1 to 1, and up is positive (as the system says it).
    LeftX,
    LeftY,
    RightX,
    RightY,
    /// Triggers go from 0 to 1.
    LeftTrigger,
    RightTrigger,
    /// A cross reported as two axes.
    CrossX,
    CrossY,
}

/// What one pad did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Report {
    Key(Key, bool),
    Move(Move, f32),
}

/// What each pad holds, to let go of when it is taken away.
#[derive(Default)]
struct Held {
    slot: u8,
    keys: BTreeSet<u8>,
    axes: BTreeSet<u8>,
}

/// The pads by the number the system gives them.
#[derive(Default)]
pub(crate) struct Board {
    pads: BTreeMap<usize, Held>,
    shared: Shared,
}

impl Board {
    /// Adds to `out` what a report of the pad `id` means. A pad takes the first free place (from
    /// 1) the first time it says something.
    pub(crate) fn report(&mut self, id: usize, report: Report, out: &mut Vec<Event>) {
        let slot = match self.pads.get(&id) {
            Some(held) => held.slot,
            None => {
                let taken: BTreeSet<u8> = self.pads.values().map(|p| p.slot).collect();
                let free = (1..=u8::MAX).find(|n| !taken.contains(n));
                let Some(slot) = free else { return };
                self.pads.entry(id).or_default().slot = slot;
                slot
            }
        };
        let mut events = Vec::new();
        match report {
            Report::Key(key, down) => events.push(button(key.number(), down)),
            Report::Move(part, value) if value.is_finite() => {
                let value = value.clamp(-1.0, 1.0);
                let axis = |axis, value| Event::Axis { axis, value };
                match part {
                    Move::LeftX => events.push(axis(0, value)),
                    Move::LeftY => events.push(axis(1, -value)),
                    Move::RightX => events.push(axis(2, value)),
                    Move::RightY => events.push(axis(3, -value)),
                    Move::LeftTrigger => events.push(axis(4, value.max(0.0))),
                    Move::RightTrigger => events.push(axis(5, value.max(0.0))),
                    Move::CrossX => {
                        events.push(button(Key::Left.number(), value < -0.5));
                        events.push(button(Key::Right.number(), value > 0.5));
                    }
                    Move::CrossY => {
                        events.push(button(Key::Down.number(), value < -0.5));
                        events.push(button(Key::Up.number(), value > 0.5));
                    }
                }
            }
            Report::Move(..) => {}
        }
        let Some(held) = self.pads.get_mut(&id) else {
            return;
        };
        for event in events {
            match event {
                Event::Button {
                    input: Input::PadButton(b),
                    down,
                } => {
                    let changed = if down {
                        held.keys.insert(b)
                    } else {
                        held.keys.remove(&b)
                    };
                    if !changed {
                        continue;
                    }
                }
                Event::Axis { axis, .. } => {
                    held.axes.insert(axis);
                }
                _ => {}
            }
            self.shared.say(slot, event, out);
        }
    }

    /// The numbers the system gives the pad in this place, or every pad that has said something.
    pub(crate) fn of_pad(&self, pad: Option<u8>) -> Vec<usize> {
        self.pads
            .iter()
            .filter(|(_, held)| pad.is_none_or(|p| p == held.slot))
            .map(|(id, _)| *id)
            .collect()
    }

    /// The pad `id` is gone: everything it held is let go.
    pub(crate) fn remove(&mut self, id: usize, out: &mut Vec<Event>) {
        let Some(held) = self.pads.remove(&id) else {
            return;
        };
        for b in held.keys {
            self.shared.say(held.slot, button(b, false), out);
        }
        for axis in held.axes {
            self.shared
                .say(held.slot, Event::Axis { axis, value: 0.0 }, out);
        }
    }
}

fn button(number: u8, down: bool) -> Event {
    Event::Button {
        input: Input::PadButton(number),
        down,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(board: &mut Board, id: usize, report: Report) -> Vec<Event> {
        let mut out = Vec::new();
        board.report(id, report, &mut out);
        out
    }

    #[test]
    fn places_get_the_numbers_of_input_maps() {
        let mut board = Board::default();
        assert_eq!(
            said(&mut board, 7, Report::Key(Key::North, true)),
            [button(35, true), button(3, true)]
        );
        // Said again, it changes nothing.
        assert!(said(&mut board, 7, Report::Key(Key::North, true)).is_empty());
        // Up on a stick is negative in input maps.
        assert_eq!(
            said(&mut board, 7, Report::Move(Move::LeftY, 1.0)),
            [
                Event::Axis {
                    axis: 17,
                    value: -1.0
                },
                Event::Axis {
                    axis: 1,
                    value: -1.0
                }
            ]
        );
        assert!(said(&mut board, 7, Report::Move(Move::LeftX, f32::NAN)).is_empty());
        assert_eq!(
            said(&mut board, 7, Report::Move(Move::CrossY, 1.0)),
            [button(43, true), button(11, true)]
        );
    }

    #[test]
    fn a_pad_taken_away_lets_go_and_frees_its_place() {
        let mut board = Board::default();
        said(&mut board, 3, Report::Key(Key::South, true));
        said(&mut board, 3, Report::Move(Move::RightTrigger, 0.5));
        said(&mut board, 1, Report::Key(Key::South, true));
        assert_eq!(board.of_pad(Some(1)), [3]);
        assert_eq!(board.of_pad(Some(2)), [1]);
        assert_eq!(board.of_pad(None), [1, 3]);
        assert!(board.of_pad(Some(3)).is_empty());
        board.remove(1, &mut Vec::new());
        let mut out = Vec::new();
        board.remove(3, &mut out);
        assert_eq!(out.first(), Some(&button(32, false)));
        assert!(out.contains(&button(0, false)));
        assert!(out.contains(&Event::Axis {
            axis: 5,
            value: 0.0
        }));
        assert_eq!(
            said(&mut board, 9, Report::Key(Key::East, true)),
            [button(33, true), button(1, true)]
        );
    }
}
