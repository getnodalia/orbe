// SPDX-License-Identifier: MIT
//! The gamepad support of Windows and macOS, read without waiting.

use std::collections::BTreeMap;

use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Repeat, Replay, Ticks};
use gilrs::{Axis, Button, EventType, Gilrs};
use orbe_input::{Event, Vibration};

use crate::other::{Board, Key, Move, Report};

/// The most reports read in one call, so a broken pad cannot hold up the game.
const MOST: usize = 1024;

#[derive(Default)]
pub(crate) struct Devices {
    /// Opened at the first look; stays empty when the system refuses.
    system: Option<Option<Gilrs>>,
    board: Board,
    /// What each pad is doing with its motors; letting go of it stops them.
    shaking: BTreeMap<usize, Effect>,
}

/// The shortest shake the library tells from none, in thousandths of a second.
const SHORTEST: u32 = 50;

impl Devices {
    pub(crate) fn vibrate(&mut self, asked: Vibration) {
        let Some(Some(system)) = &mut self.system else {
            return;
        };
        for id in self.board.of_pad(asked.pad) {
            self.shaking.remove(&id);
            if asked.is_still() {
                continue;
            }
            let found = system
                .gamepads()
                .find(|(g, pad)| usize::from(*g) == id && pad.is_ff_supported())
                .map(|(g, _)| g);
            let Some(pad) = found else { continue };
            let lasts = Ticks::from_ms(u32::from(asked.millis()).max(SHORTEST));
            let (strong, weak) = asked.magnitudes();
            let part = |kind| BaseEffect {
                kind,
                scheduling: Replay {
                    play_for: lasts,
                    ..Default::default()
                },
                envelope: Default::default(),
            };
            let effect = EffectBuilder::new()
                .add_effect(part(BaseEffectType::Strong { magnitude: strong }))
                .add_effect(part(BaseEffectType::Weak { magnitude: weak }))
                .repeat(Repeat::For(lasts))
                .gamepads(&[pad])
                .finish(system);
            // A pad that refuses stays still.
            if let Ok(effect) = effect {
                if effect.play().is_ok() {
                    self.shaking.insert(id, effect);
                }
            }
        }
    }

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
                    self.shaking.remove(&id);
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
