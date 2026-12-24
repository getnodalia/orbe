// SPDX-License-Identifier: MIT
//! From a joystick's own numbers to those of input maps.

use orbe_input::{Event, Input};

const BUTTON: u8 = 1;
const AXIS: u8 = 2;
/// Set on the events that only say how things stand when a device is opened.
const FIRST: u8 = 0x80;

/// How a kind of pad numbers its buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// Xbox pads and the many that copy them.
    #[default]
    Xbox,
    /// PlayStation pads.
    PlayStation,
}

impl Layout {
    /// The layout of a device by its maker's USB number.
    pub fn of_maker(vendor: u16) -> Layout {
        if vendor == 0x054c {
            Layout::PlayStation
        } else {
            Layout::Xbox
        }
    }

    fn button(self, number: u8) -> Option<u8> {
        let table: &[Option<u8>] = match self {
            Layout::Xbox => &[
                Some(0),
                Some(1),
                Some(2),
                Some(3),
                Some(9),
                Some(10),
                Some(4),
                Some(6),
                Some(5),
                Some(7),
                Some(8),
            ],
            // Cross, circle, triangle, square; the triggers also report as axes.
            Layout::PlayStation => &[
                Some(0),
                Some(1),
                Some(3),
                Some(2),
                Some(9),
                Some(10),
                None,
                None,
                Some(4),
                Some(6),
                Some(5),
                Some(7),
                Some(8),
            ],
        };
        table.get(usize::from(number)).copied().flatten()
    }
}

fn button(number: u8, down: bool) -> Event {
    Event::Button {
        input: Input::PadButton(number),
        down,
    }
}

/// What one joystick report means: its `kind`, `number` and `value` as the kernel writes them.
pub fn translate(layout: Layout, kind: u8, number: u8, value: i16) -> Vec<Event> {
    let part = (f32::from(value) / 32767.0).clamp(-1.0, 1.0);
    match kind & !FIRST {
        BUTTON if kind & FIRST == 0 => layout
            .button(number)
            .map(|b| button(b, value != 0))
            .into_iter()
            .collect(),
        AXIS => {
            let axis = |axis, value| vec![Event::Axis { axis, value }];
            // Both halves of the cross are said, so that one is let go when the other is held.
            let cross = |low, high| vec![button(low, part < -0.5), button(high, part > 0.5)];
            match number {
                0 => axis(0, part),
                1 => axis(1, part),
                // A trigger rests at the bottom of its range.
                2 => axis(4, (part + 1.0) / 2.0),
                3 => axis(2, part),
                4 => axis(3, part),
                5 => axis(5, (part + 1.0) / 2.0),
                6 => cross(13, 14),
                7 => cross(11, 12),
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(n: u8) -> Vec<Event> {
        vec![button(n, true)]
    }

    #[test]
    fn buttons_get_the_numbers_of_input_maps() {
        assert_eq!(translate(Layout::Xbox, BUTTON, 0, 1), held(0));
        assert_eq!(translate(Layout::Xbox, BUTTON, 7, 1), held(6));
        assert_eq!(translate(Layout::PlayStation, BUTTON, 2, 1), held(3));
        assert_eq!(Layout::of_maker(0x054c), Layout::PlayStation);
        assert_eq!(Layout::of_maker(0x045e), Layout::Xbox);
        // How things stood when opened presses nothing, and unknown numbers say nothing.
        assert!(translate(Layout::Xbox, BUTTON | FIRST, 0, 1).is_empty());
        assert!(translate(Layout::Xbox, BUTTON, 200, 1).is_empty());
        assert!(translate(Layout::Xbox, AXIS, 99, 5).is_empty());
        assert!(translate(Layout::Xbox, 7, 0, 5).is_empty());
    }

    #[test]
    fn sticks_triggers_and_the_cross() {
        let axis = |axis, value| vec![Event::Axis { axis, value }];
        assert_eq!(translate(Layout::Xbox, AXIS, 0, i16::MIN), axis(0, -1.0));
        assert_eq!(
            translate(Layout::Xbox, AXIS | FIRST, 2, -32767),
            axis(4, 0.0)
        );
        assert_eq!(translate(Layout::Xbox, AXIS, 5, 32767), axis(5, 1.0));
        assert_eq!(
            translate(Layout::Xbox, AXIS, 6, -32767),
            vec![button(13, true), button(14, false)]
        );
    }
}
