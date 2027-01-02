// SPDX-License-Identifier: MIT
//! What the drawing and the running game must agree on for controls that hold a value: where a
//! slider's grabber is for a value (and which value is under the pointer), and which part of a
//! text field's text shows.

use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};

/// Side of a slider's grabber.
pub const GRABBER: f32 = 16.0;
/// Room between a text field's edge and its text.
pub const FIELD_PADDING: f32 = 8.0;
/// Width of the column of a `SpinBox` that holds its two arrows.
pub const ARROWS: f32 = 20.0;
/// Room between a check box or switch and its text.
pub const CHECK_GAP: f32 = 8.0;

/// The numbers of a `Range` control (`ProgressBar`, `HSlider`, `VSlider`, `SpinBox`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    /// Smallest value.
    pub min: f64,
    /// Largest value, never below `min`.
    pub max: f64,
    /// Distance between the values it can take; 0 for any value.
    pub step: f64,
    /// Its value, between `min` and `max` unless it may go past them.
    pub value: f64,
    /// Whether a typed or written value may go under `min` and past `max`.
    pub past: [bool; 2],
    /// Whether each part of the way multiplies the value instead of adding to it, as loudness and
    /// zoom feel even; only with a `min` over zero.
    pub exponential: bool,
    /// Whether it only takes whole numbers.
    pub whole: bool,
}

fn float(tree: &SceneTree, h: Handle<Node>, key: &str, default: f64) -> f64 {
    let f = match tree.property(h, key) {
        Some(Variant::Float(f)) => *f,
        Some(Variant::Int(i)) => *i as f64,
        _ => return default,
    };
    if f.is_finite() {
        f.clamp(-1.0e12, 1.0e12)
    } else {
        default
    }
}

impl Range {
    /// Reads `min_value`, `max_value`, `step` and `value` (0, 100, 1 and 0 when unset).
    pub fn read(tree: &SceneTree, h: Handle<Node>) -> Range {
        let min = float(tree, h, "min_value", 0.0);
        let max = float(tree, h, "max_value", 100.0).max(min);
        let on = |key: &str| tree.property(h, key) == Some(&Variant::Bool(true));
        let mut out = Range {
            min,
            max,
            step: float(tree, h, "step", 1.0).max(0.0),
            value: float(tree, h, "value", 0.0),
            past: [on("allow_lesser"), on("allow_greater")],
            exponential: on("exp_edit") && min > 0.0,
            whole: on("rounded"),
        };
        out.value = out.hold(out.value);
        out
    }

    /// `value` kept inside, on the sides it may not go past.
    fn hold(&self, value: f64) -> f64 {
        let [under, over] = self.past;
        let value = if under { value } else { value.max(self.min) };
        if over {
            value
        } else {
            value.min(self.max)
        }
    }

    /// The value written with as many decimals as its step has, up to six.
    pub fn text(&self) -> String {
        if self.whole {
            return format!("{:.0}", self.value);
        }
        let mut decimals = 0;
        let mut scaled = self.step;
        while decimals < 6 && (self.step == 0.0 || (scaled - scaled.round()).abs() > 1.0e-6) {
            decimals += 1;
            scaled *= 10.0;
        }
        let text = format!("{:.decimals$}", self.value);
        if self.step == 0.0 {
            text.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            text
        }
    }

    /// How far the value is from the smallest (0) to the largest (1).
    pub fn fraction(&self) -> f32 {
        let span = self.max - self.min;
        if span > 0.0 {
            let value = self.value.clamp(self.min, self.max);
            if self.exponential {
                return ((value / self.min).ln() / (self.max / self.min).ln()) as f32;
            }
            ((value - self.min) / span) as f32
        } else {
            0.0
        }
    }

    /// The nearest value it can take to `value`.
    pub fn snap(&self, value: f64) -> f64 {
        let value = if value.is_finite() { value } else { self.min };
        let stepped = if self.step > 0.0 {
            self.min + ((value - self.min) / self.step).round() * self.step
        } else {
            value
        };
        self.hold(if self.whole { stepped.round() } else { stepped })
    }

    /// The value at `fraction` of the way from the smallest to the largest.
    pub fn at(&self, fraction: f32) -> f64 {
        let f = f64::from(fraction);
        let f = if f.is_finite() {
            f.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let value = if self.exponential {
            self.min * (self.max / self.min).powf(f)
        } else {
            self.min + (self.max - self.min) * f
        };
        self.snap(value).clamp(self.min, self.max)
    }
}

/// Top-left corner of the grabber of a slider of `size` at `fraction`; an upright slider has its
/// smallest value at the bottom.
pub fn grabber(size: Vec2, vertical: bool, fraction: f32) -> Vec2 {
    if vertical {
        let room = (size.y - GRABBER).max(0.0);
        Vec2::new((size.x - GRABBER) / 2.0, room * (1.0 - fraction))
    } else {
        let room = (size.x - GRABBER).max(0.0);
        Vec2::new(room * fraction, (size.y - GRABBER) / 2.0)
    }
}

/// Height of a dialog's title bar.
pub const DIALOG_TITLE: f32 = 28.0;

/// Whether `kind` is a dialog: a box with a title, a message and buttons that answer it.
pub fn is_dialog(kind: &str) -> bool {
    matches!(kind, "AcceptDialog" | "ConfirmationDialog")
}

/// Whether the kind is a popup: it shows over the game and goes when pressed outside.
pub fn is_popup(kind: &str) -> bool {
    matches!(kind, "Popup" | "PopupPanel")
}

/// The buttons of a dialog of `size`, each `[x, y, width, height]`: OK at the right and, on a
/// `ConfirmationDialog`, Cancel beside it.
pub fn dialog_buttons(kind: &str, size: Vec2) -> ([f32; 4], Option<[f32; 4]>) {
    let (wide, tall, gap) = (96.0, 28.0, 8.0);
    let y = (size.y - tall - gap).max(0.0);
    let ok = [(size.x - wide - gap).max(0.0), y, wide, tall];
    let cancel = [(ok[0] - wide - gap).max(0.0), y, wide, tall];
    (ok, (kind == "ConfirmationDialog").then_some(cancel))
}

/// Shortest thumb a scroll bar draws.
const MIN_THUMB: f32 = 8.0;

/// Where the thumb of an `HScrollBar` or `VScrollBar` of `length` is, as its start and length:
/// as long as its `page` is of the whole range, and as far along as its value is of what is
/// left.
pub fn bar_thumb(tree: &SceneTree, h: Handle<Node>, length: f32) -> (f32, f32) {
    let r = Range::read(tree, h);
    let (span, page) = (r.max - r.min, float(tree, h, "page", 0.0));
    if !(span > 0.0 && length > 0.0) {
        return (0.0, length.max(0.0));
    }
    let page = page.clamp(0.0, span);
    let long = ((page / span) as f32 * length).max(MIN_THUMB).min(length);
    let travel = span - page;
    let along = if travel > 0.0 {
        ((r.value - r.min) / travel).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    ((length - long) * along, long)
}

/// The value of a scroll bar of `length` whose thumb starts at `start`, not snapped to its step.
pub fn bar_value(tree: &SceneTree, h: Handle<Node>, length: f32, start: f32) -> f64 {
    let r = Range::read(tree, h);
    let (_, long) = bar_thumb(tree, h, length);
    let room = length - long;
    let travel = r.max - r.min - float(tree, h, "page", 0.0).clamp(0.0, (r.max - r.min).max(0.0));
    if room > 0.0 && travel > 0.0 && start.is_finite() {
        r.min + f64::from((start / room).clamp(0.0, 1.0)) * travel
    } else {
        r.min
    }
}

/// The fraction whose grabber is centred at `point`, in the slider's own space.
pub fn grabbed_fraction(size: Vec2, vertical: bool, point: Vec2) -> f32 {
    let (length, at) = if vertical {
        (size.y, size.y - point.y)
    } else {
        (size.x, point.x)
    };
    let room = length - GRABBER;
    if room > 0.0 && at.is_finite() {
        ((at - GRABBER / 2.0) / room).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Which characters of a text field show, as `start..end`, given the width of each. The first one
/// is `first`, or the nearest with which the caret (before character `caret`) is inside `width` and
/// no room is left after the last character.
pub fn shown(advances: &[f32], first: usize, caret: usize, width: f32) -> std::ops::Range<usize> {
    let caret = caret.min(advances.len());
    let mut start = first.min(caret);
    let mut used: f32 = advances.get(start..caret).unwrap_or(&[]).iter().sum();
    while used > width && start < caret {
        used -= advances.get(start).copied().unwrap_or(0.0);
        start += 1;
    }
    let mut end = caret;
    while let Some(a) = advances.get(end) {
        if used + a > width {
            return start..end;
        }
        used += a;
        end += 1;
    }
    while let Some(a) = start.checked_sub(1).and_then(|i| advances.get(i)) {
        if used + a > width {
            break;
        }
        used += a;
        start -= 1;
    }
    start..end
}

/// A count kept in a property; 0 when it is missing or below.
pub(crate) fn count(tree: &SceneTree, h: Handle<Node>, key: &str) -> usize {
    match tree.property(h, key) {
        Some(Variant::Int(i)) => usize::try_from(*i).unwrap_or(0),
        _ => 0,
    }
}

/// Whether a control with text has a place its selection started at.
pub(crate) fn picks(tree: &SceneTree, h: Handle<Node>) -> bool {
    matches!(tree.property(h, "selection_column"), Some(Variant::Int(i)) if *i >= 0)
}

/// The caret of a one-line field of `length` characters, and the characters that are selected.
pub fn field_caret(
    tree: &SceneTree,
    h: Handle<Node>,
    length: usize,
) -> (usize, std::ops::Range<usize>) {
    let caret = count(tree, h, "caret_column").min(length);
    let other = if picks(tree, h) {
        count(tree, h, "selection_column").min(length)
    } else {
        caret
    };
    (caret, caret.min(other)..caret.max(other))
}

/// How wide the cross that empties a one-line field of `size` is at its right, or 0 when it has
/// none: `clear_button_enabled` shows it while there is something to empty.
pub fn clear_width(tree: &SceneTree, h: Handle<Node>, size: orbe_math::Vec2) -> f32 {
    let on = |key, unset| match tree.property(h, key) {
        Some(Variant::Bool(b)) => *b,
        _ => unset,
    };
    let written = matches!(tree.property(h, "text"), Some(Variant::Str(s)) if !s.is_empty());
    if !(written && on("clear_button_enabled", false) && on("editable", true)) {
        return 0.0;
    }
    // Never more than half the field.
    (crate::font_size(tree, h) * 1.25)
        .min(size.x / 2.0)
        .max(0.0)
}

/// The first character a one-line field shows, before it is moved to show the caret.
pub fn field_first(tree: &SceneTree, h: Handle<Node>) -> usize {
    count(tree, h, "scroll_column")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_shows_the_decimals_of_its_step() {
        let text = |step: f64, value: f64| {
            Range {
                min: -100.0,
                max: 100.0,
                step,
                value,
                past: [true; 2],
                exponential: false,
                whole: false,
            }
            .text()
        };
        assert_eq!(text(1.0, 20.0), "20");
        assert_eq!(text(0.25, 1.5), "1.50");
        assert_eq!(text(0.1, -0.30000000000000004), "-0.3");
        assert_eq!(text(0.0, 1.5), "1.5");
        assert_eq!(text(0.0, 20.0), "20");
    }

    #[test]
    fn a_range_snaps_and_survives_hostile_numbers() {
        let mut t = SceneTree::new("Bar", "HSlider").unwrap();
        let h = t.root();
        assert_eq!(Range::read(&t, h).at(0.504), 50.0);
        t.set_property(h, "min_value", Variant::Float(10.0))
            .unwrap();
        t.set_property(h, "max_value", Variant::Float(-5.0))
            .unwrap();
        t.set_property(h, "value", Variant::Float(1.0e300)).unwrap();
        let r = Range::read(&t, h);
        assert_eq!((r.min, r.max, r.value), (10.0, 10.0, 10.0));
        assert_eq!((r.fraction(), r.at(f32::NAN)), (0.0, 10.0));
    }

    #[test]
    fn a_range_may_go_past_its_ends_double_and_be_whole() {
        let mut t = SceneTree::new("Bar", "HSlider").unwrap();
        let h = t.root();
        for (key, value) in [("min_value", 1.0), ("max_value", 100.0), ("value", 250.0)] {
            t.set_property(h, key, Variant::Float(value)).unwrap();
        }
        assert_eq!(Range::read(&t, h).value, 100.0);
        t.set_property(h, "allow_greater", Variant::Bool(true))
            .unwrap();
        let r = Range::read(&t, h);
        assert_eq!((r.value, r.fraction(), r.at(1.0)), (250.0, 1.0, 100.0));
        assert_eq!((r.snap(-5.0), r.snap(300.0)), (1.0, 300.0));
        // Half the way of a slider that multiplies is ten times its start.
        t.set_property(h, "exp_edit", Variant::Bool(true)).unwrap();
        t.set_property(h, "value", Variant::Float(10.0)).unwrap();
        let r = Range::read(&t, h);
        assert_eq!((r.at(0.5), r.fraction()), (10.0, 0.5));
        t.set_property(h, "step", Variant::Float(0.5)).unwrap();
        t.set_property(h, "rounded", Variant::Bool(true)).unwrap();
        let r = Range::read(&t, h);
        assert_eq!((r.snap(3.4), r.text().as_str()), (4.0, "10"));
    }

    #[test]
    fn the_grabber_and_the_pointer_agree() {
        for vertical in [false, true] {
            let size = if vertical {
                Vec2::new(16.0, 116.0)
            } else {
                Vec2::new(116.0, 16.0)
            };
            let corner = grabber(size, vertical, 0.25);
            let centre = Vec2::new(corner.x + GRABBER / 2.0, corner.y + GRABBER / 2.0);
            assert!((grabbed_fraction(size, vertical, centre) - 0.25).abs() < 1e-5);
        }
        assert_eq!(grabbed_fraction(Vec2::ZERO, false, Vec2::ZERO), 0.0);
    }

    #[test]
    fn a_long_text_shows_the_part_round_the_caret() {
        let ten = [10.0; 10];
        assert_eq!(shown(&ten, 0, 0, 35.0), 0..3);
        assert_eq!(shown(&ten, 0, 10, 35.0), 7..10);
        assert_eq!(shown(&ten, 0, 2, 35.0), 0..3);
        assert_eq!(shown(&ten, 0, 99, 1000.0), 0..10);
        assert_eq!(shown(&[], 4, 3, 10.0), 0..0);
        // It stays where it was while the caret shows, and leaves no room at the end.
        assert_eq!(shown(&ten, 4, 5, 35.0), 4..7);
        assert_eq!(shown(&ten, 4, 1, 35.0), 1..4);
        assert_eq!(shown(&ten, 9, 9, 35.0), 7..10);
    }
}
