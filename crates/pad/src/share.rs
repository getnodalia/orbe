// SPDX-License-Identifier: MIT
//! What several pads say at once: each one under its own numbers, and all of them together under
//! the plain ones, so that a game for one player works with any pad.

use orbe_input::{Event, Input, PAD_AXES, PAD_BUTTONS, PAD_PLAYERS};
use std::collections::{BTreeMap, BTreeSet};

/// What each pad holds and where its axes are.
#[derive(Default)]
pub(crate) struct Shared {
    holders: BTreeMap<u8, BTreeSet<u8>>,
    values: BTreeMap<u8, BTreeMap<u8, f32>>,
}

impl Shared {
    /// Adds to `out` what an event of the pad in place `slot` (from 1) means.
    pub(crate) fn say(&mut self, slot: u8, event: Event, out: &mut Vec<Event>) {
        let own = (1..=PAD_PLAYERS).contains(&slot);
        match event {
            Event::Button {
                input: Input::PadButton(b),
                down,
            } if b < PAD_BUTTONS => {
                if own {
                    out.push(Event::Button {
                        input: Input::PadButton(b + PAD_BUTTONS * slot),
                        down,
                    });
                }
                let holders = self.holders.entry(b).or_default();
                let changed = if down {
                    holders.insert(slot) && holders.len() == 1
                } else {
                    holders.remove(&slot) && holders.is_empty()
                };
                if changed {
                    out.push(event);
                }
            }
            Event::Axis { axis, value } if axis < PAD_AXES => {
                if own {
                    out.push(Event::Axis {
                        axis: axis + PAD_AXES * slot,
                        value,
                    });
                }
                let values = self.values.entry(axis).or_default();
                values.insert(slot, value);
                // The pad pushed furthest has the say.
                let furthest =
                    values
                        .values()
                        .copied()
                        .fold(0.0_f32, |a, b| if b.abs() > a.abs() { b } else { a });
                out.push(Event::Axis {
                    axis,
                    value: furthest,
                });
            }
            other => out.push(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(b: u8, down: bool) -> Event {
        Event::Button {
            input: Input::PadButton(b),
            down,
        }
    }

    fn said(shared: &mut Shared, slot: u8, event: Event) -> Vec<Event> {
        let mut out = Vec::new();
        shared.say(slot, event, &mut out);
        out
    }

    #[test]
    fn a_button_stays_down_while_any_pad_holds_it() {
        let mut s = Shared::default();
        assert_eq!(
            said(&mut s, 1, button(0, true)),
            [button(32, true), button(0, true)]
        );
        assert_eq!(said(&mut s, 2, button(0, true)), [button(64, true)]);
        assert_eq!(said(&mut s, 1, button(0, false)), [button(32, false)]);
        assert_eq!(
            said(&mut s, 2, button(0, false)),
            [button(64, false), button(0, false)]
        );
    }

    #[test]
    fn the_axis_pushed_furthest_wins() {
        let mut s = Shared::default();
        let axis = |axis, value| Event::Axis { axis, value };
        said(&mut s, 1, axis(0, -0.8));
        assert_eq!(
            said(&mut s, 2, axis(0, 0.3)),
            [axis(32, 0.3), axis(0, -0.8)]
        );
        assert_eq!(said(&mut s, 1, axis(0, 0.0)), [axis(16, 0.0), axis(0, 0.3)]);
        // A fifth pad only counts for all of them.
        assert_eq!(said(&mut s, 5, axis(1, 1.0)), [axis(1, 1.0)]);
    }
}
