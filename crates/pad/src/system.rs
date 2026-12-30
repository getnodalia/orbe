// SPDX-License-Identifier: MIT
//! The gamepad support of Windows and macOS, read without waiting.

use gilrs::{Axis, Button, EventType, Gilrs};
use orbe_input::Event;

use crate::other::{Board, Key, Move, Report};

/// The most reports read in one call, so a broken pad cannot hold up the game.
const MOST: usize = 1024;

#[derive(Default)]
pub(crate) struct Devices {
    /// Opened at the first look; stays empty when the system refuses.
    system: Option<Option<Gilrs>>,
    board: Board,
}

impl Devices {
    pub(crate) fn events(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        let Some(system) = self.system.get_or_insert_with(|| Gilrs::new().ok()) else {
            return out;
        };
        for _ in 0..MOST {
            let Some(event) = system.next_event() else {
                break;
            };
            let id = usize::from(event.id);
            let report = match event.event {
                EventType::ButtonPressed(b, _) => key(b).map(|k| Report::Key(k, true)),
                EventType::ButtonReleased(b, _) => key(b).map(|k| Report::Key(k, false)),
                EventType::ButtonChanged(Button::LeftTrigger2, v, _) => {
                    Some(Report::Move(Move::LeftTrigger, v))
                }
                EventType::ButtonChanged(Button::RightTrigger2, v, _) => {
                    Some(Report::Move(Move::RightTrigger, v))
                }
                EventType::AxisChanged(a, v, _) => axis(a).map(|m| Report::Move(m, v)),
                EventType::Disconnected => {
                    self.board.remove(id, &mut out);
                    None
                }
                _ => None,
            };
            if let Some(report) = report {
                self.board.report(id, report, &mut out);
            }
        }
        out
    }
}

fn key(button: Button) -> Option<Key> {
    Some(match button {
        Button::South => Key::South,
        Button::East => Key::East,
        Button::West => Key::West,
        Button::North => Key::North,
        Button::Select => Key::Back,
        Button::Mode => Key::Guide,
        Button::Start => Key::Start,
        Button::LeftThumb => Key::LeftStick,
        Button::RightThumb => Key::RightStick,
        Button::LeftTrigger => Key::LeftShoulder,
        Button::RightTrigger => Key::RightShoulder,
        Button::DPadUp => Key::Up,
        Button::DPadDown => Key::Down,
        Button::DPadLeft => Key::Left,
        Button::DPadRight => Key::Right,
        _ => return None,
    })
}

fn axis(axis: Axis) -> Option<Move> {
    Some(match axis {
        Axis::LeftStickX => Move::LeftX,
        Axis::LeftStickY => Move::LeftY,
        Axis::RightStickX => Move::RightX,
        Axis::RightStickY => Move::RightY,
        Axis::DPadX => Move::CrossX,
        Axis::DPadY => Move::CrossY,
        _ => return None,
    })
}
