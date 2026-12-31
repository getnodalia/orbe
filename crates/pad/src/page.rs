// SPDX-License-Identifier: MIT
//! The gamepads a browser shows a page. A page sees a pad once one of its buttons is pressed.

use orbe_input::Event;
use std::collections::BTreeMap;
use wasm_bindgen::JsCast;
use web_sys::{Gamepad, GamepadButton, GamepadMappingType};

use crate::other::{Board, Key, Move, Report};

/// The buttons of the browser's standard layout, in its order. The triggers (6 and 7) move.
const KEYS: [Option<Key>; 17] = [
    Some(Key::South),
    Some(Key::East),
    Some(Key::West),
    Some(Key::North),
    Some(Key::LeftShoulder),
    Some(Key::RightShoulder),
    None,
    None,
    Some(Key::Back),
    Some(Key::Start),
    Some(Key::LeftStick),
    Some(Key::RightStick),
    Some(Key::Up),
    Some(Key::Down),
    Some(Key::Left),
    Some(Key::Right),
    Some(Key::Guide),
];
const LEFT_TRIGGER: usize = 6;
const RIGHT_TRIGGER: usize = 7;
/// The axes of the standard layout, and whether up is positive once turned over.
const AXES: [(Move, f32); 4] = [
    (Move::LeftX, 1.0),
    (Move::LeftY, -1.0),
    (Move::RightX, 1.0),
    (Move::RightY, -1.0),
];

/// Where a pad's sticks and triggers were.
type Rest = [f32; 6];

#[derive(Default)]
pub(crate) struct Devices {
    board: Board,
    seen: BTreeMap<usize, Rest>,
}

impl Devices {
    pub(crate) fn events(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        // A page that may not read pads has none.
        let pads: Vec<Gamepad> = web_sys::window()
            .and_then(|w| w.navigator().get_gamepads().ok())
            .map(|list| {
                list.iter()
                    .filter_map(|pad| pad.dyn_into::<Gamepad>().ok())
                    .filter(|p| p.connected() && p.mapping() == GamepadMappingType::Standard)
                    .collect()
            })
            .unwrap_or_default();
        let gone: Vec<usize> = self
            .seen
            .keys()
            .copied()
            .filter(|id| !pads.iter().any(|p| p.index() as usize == *id))
            .collect();
        for id in gone {
            self.seen.remove(&id);
            self.board.remove(id, &mut out);
        }
        for pad in pads {
            self.read(&pad, &mut out);
        }
        out
    }

    fn read(&mut self, pad: &Gamepad, out: &mut Vec<Event>) {
        let id = pad.index() as usize;
        let buttons: Vec<GamepadButton> = pad
            .buttons()
            .iter()
            .filter_map(|b| b.dyn_into().ok())
            .collect();
        for (key, button) in KEYS.iter().zip(&buttons) {
            if let Some(key) = key {
                self.board
                    .report(id, Report::Key(*key, button.pressed()), out);
            }
        }
        let trigger = |n: usize| buttons.get(n).map_or(0.0, |b| b.value() as f32);
        let axes = pad.axes();
        let mut moves = AXES
            .iter()
            .enumerate()
            .map(|(n, (part, turn))| {
                (
                    *part,
                    axes.get(n as u32).as_f64().unwrap_or(0.0) as f32 * turn,
                )
            })
            .collect::<Vec<_>>();
        moves.push((Move::LeftTrigger, trigger(LEFT_TRIGGER)));
        moves.push((Move::RightTrigger, trigger(RIGHT_TRIGGER)));
        let rest = self.seen.entry(id).or_default();
        for ((part, value), was) in moves.into_iter().zip(rest) {
            if value != *was {
                *was = value;
                self.board.report(id, Report::Move(part, value), out);
            }
        }
    }
}
