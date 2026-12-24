// SPDX-License-Identifier: MIT
//! Stable names for keys and inputs, so a project file can say which input triggers an action.

use crate::{Input, PAD_AXES, PAD_BUTTONS, PAD_PLAYERS};

/// The keys Orbe knows by name. A key's code is its position here, so the list only ever grows at
/// the end.
const KEYS: &[&str] = &[
    "A",
    "B",
    "C",
    "D",
    "E",
    "F",
    "G",
    "H",
    "I",
    "J",
    "K",
    "L",
    "M",
    "N",
    "O",
    "P",
    "Q",
    "R",
    "S",
    "T",
    "U",
    "V",
    "W",
    "X",
    "Y",
    "Z",
    "Num0",
    "Num1",
    "Num2",
    "Num3",
    "Num4",
    "Num5",
    "Num6",
    "Num7",
    "Num8",
    "Num9",
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "F11",
    "F12",
    "ArrowLeft",
    "ArrowRight",
    "ArrowUp",
    "ArrowDown",
    "Space",
    "Enter",
    "Escape",
    "Tab",
    "Backspace",
    "Delete",
    "Insert",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "Minus",
    "Equals",
    "Comma",
    "Period",
    "Slash",
    "Backslash",
    "Semicolon",
    "Quote",
    "OpenBracket",
    "CloseBracket",
    "Backtick",
    "Shift",
    "Control",
    "Alt",
    "Super",
];

/// The code of the key called `name` (`"A"`, `"ArrowLeft"`, `"Space"`…), if there is one.
pub fn key_code(name: &str) -> Option<u32> {
    KEYS.iter().position(|k| *k == name).map(|i| i as u32)
}

/// The name of the key with `code`.
pub fn key_name(code: u32) -> Option<&'static str> {
    KEYS.get(code as usize).copied()
}

impl Input {
    /// The input as text: `Key:ArrowLeft`, `Mouse:0`, `Pad:3`, `PadAxis:1-` or `PadAxis:1+`.
    /// `Pad2:3` and `Pad2Axis:1-` are those of the second pad alone.
    /// `None` for a key that has no name.
    pub fn to_text(&self) -> Option<String> {
        Some(match self {
            Input::Key(code) => format!("Key:{}", key_name(*code)?),
            Input::MouseButton(b) => format!("Mouse:{b}"),
            Input::PadButton(b) => {
                let (pad, b) = (b / PAD_BUTTONS, b % PAD_BUTTONS);
                format!("Pad{}:{b}", which(pad))
            }
            Input::PadAxis { axis, negative } => {
                let (pad, axis) = (axis / PAD_AXES, axis % PAD_AXES);
                let sign = if *negative { '-' } else { '+' };
                format!("Pad{}Axis:{axis}{sign}", which(pad))
            }
        })
    }

    /// Reads an input written as [`Input::to_text`] does.
    pub fn parse(text: &str) -> Option<Input> {
        let (kind, rest) = text.split_once(':')?;
        if let Some(pad) = kind.strip_prefix("Pad") {
            let (pad, axes) = match pad.strip_suffix("Axis") {
                Some(pad) => (pad, true),
                None => (pad, false),
            };
            let pad = match pad {
                "" => 0,
                n => n.parse().ok().filter(|n| (1..=PAD_PLAYERS).contains(n))?,
            };
            if !axes {
                let b: u8 = rest.parse().ok()?;
                return (pad == 0 || b < PAD_BUTTONS)
                    .then(|| Input::PadButton(b.saturating_add(pad * PAD_BUTTONS)));
            }
            let (number, sign) = rest.split_at(rest.len().checked_sub(1)?);
            let negative = match sign {
                "-" => true,
                "+" => false,
                _ => return None,
            };
            let axis: u8 = number.parse().ok()?;
            return (pad == 0 || axis < PAD_AXES).then(|| Input::PadAxis {
                axis: axis.saturating_add(pad * PAD_AXES),
                negative,
            });
        }
        match kind {
            "Key" => key_code(rest).map(Input::Key),
            "Mouse" => rest.parse().ok().map(Input::MouseButton),
            _ => None,
        }
    }
}

/// The pad a name is for: nothing for any of them.
fn which(pad: u8) -> String {
    if pad == 0 {
        String::new()
    } else {
        pad.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_codes_never_move() {
        // A saved project names keys, but a game's own recordings may hold codes: pin a few.
        assert_eq!(key_code("A"), Some(0));
        assert_eq!(key_code("Space"), Some(52));
        assert_eq!(key_name(48), Some("ArrowLeft"));
        assert_eq!(key_code("Nope"), None);
        assert_eq!(key_name(u32::MAX), None);
        for (i, name) in KEYS.iter().enumerate() {
            assert_eq!(key_code(name), Some(i as u32), "{name} appears twice");
        }
    }

    #[test]
    fn inputs_round_trip_as_text() {
        for input in [
            Input::Key(52),
            Input::MouseButton(2),
            Input::PadButton(7),
            Input::PadAxis {
                axis: 3,
                negative: true,
            },
            Input::PadAxis {
                axis: 0,
                negative: false,
            },
        ] {
            let text = input.to_text().unwrap();
            assert_eq!(Input::parse(&text), Some(input), "{text}");
        }
    }

    #[test]
    fn odd_text_is_refused_not_a_crash() {
        for bad in [
            "",
            ":",
            "Key:",
            "Key:a",
            "Mouse:300",
            "Mouse:-1",
            "Pad:x",
            "PadAxis:",
            "PadAxis:1",
            "PadAxis:+",
            "Joy:1",
            "Key:A:B",
            "PadAxis:99999+",
        ] {
            assert_eq!(Input::parse(bad), None, "{bad:?}");
        }
        assert_eq!(Input::Key(u32::MAX).to_text(), None);
    }

    #[test]
    fn a_pad_can_be_named_on_its_own() {
        let jump = Input::PadButton(2 * PAD_BUTTONS);
        assert_eq!(Input::parse("Pad2:0"), Some(jump));
        assert_eq!(jump.to_text().as_deref(), Some("Pad2:0"));
        let left = Input::PadAxis {
            axis: PAD_AXES,
            negative: true,
        };
        assert_eq!(Input::parse("Pad1Axis:0-"), Some(left));
        assert_eq!(left.to_text().as_deref(), Some("Pad1Axis:0-"));
        for wrong in ["Pad0:1", "Pad5:1", "Pad1:32", "Pad1Axis:16+", "PadX:1"] {
            assert_eq!(Input::parse(wrong), None, "{wrong}");
        }
    }
}
