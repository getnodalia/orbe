// SPDX-License-Identifier: MIT
//! The panel a `ColorPickerButton` opens: a square of saturation and value, a strip of hues and,
//! unless `edit_alpha` is off, one of how opaque the colour is. A `ColorPicker` is that panel
//! laid in place.

use orbe_core::{Handle, Variant};
use orbe_math::{Color, Vec2};
use orbe_scene::{Node, SceneTree};

/// Side of the square of saturation and value.
const SQUARE: f32 = 160.0;
/// Width of a strip.
const STRIP: f32 = 18.0;
/// Space around and between them.
const PAD: f32 = 8.0;

/// Where the parts of an open panel are, from the button's corner, as `[x, y, width, height]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picker {
    /// The panel.
    pub panel: [f32; 4],
    /// Saturation from left to right, value from bottom to top.
    pub square: [f32; 4],
    /// The hues, red at both ends.
    pub hue: [f32; 4],
    /// Opaque at the top, clear at the bottom.
    pub alpha: Option<[f32; 4]>,
}

/// The size of the panel a `ColorPicker` shows.
pub(crate) fn picker_size(tree: &SceneTree, h: Handle<Node>) -> Vec2 {
    let strips = if tree.property(h, "edit_alpha") == Some(&Variant::Bool(false)) {
        1.0
    } else {
        2.0
    };
    Vec2::new(
        SQUARE + strips * (STRIP + PAD) + PAD * 2.0,
        SQUARE + PAD * 2.0,
    )
}

/// The panel of a `ColorPickerButton` of `size` while `popup_open` says it shows, or that of a
/// `ColorPicker`, from the control's corner.
pub fn picker(tree: &SceneTree, h: Handle<Node>, size: Vec2) -> Option<Picker> {
    let placed = tree.node(h).map(Node::kind) == Some("ColorPicker");
    if !placed
        && (tree.node(h).map(Node::kind) != Some("ColorPickerButton")
            || tree.property(h, "popup_open") != Some(&Variant::Bool(true)))
    {
        return None;
    }
    let alpha = tree.property(h, "edit_alpha") != Some(&Variant::Bool(false));
    let by = match tree.property(h, "popup_offset") {
        Some(Variant::Vec2(v)) if v.is_finite() => *v,
        _ => Vec2::ZERO,
    };
    let (x, y) = if placed {
        (0.0, 0.0)
    } else {
        (by.x, size.y + by.y)
    };
    let Vec2 {
        x: width,
        y: height,
    } = picker_size(tree, h);
    let strip = |n: f32| {
        [
            x + PAD * 2.0 + SQUARE + n * (STRIP + PAD),
            y + PAD,
            STRIP,
            SQUARE,
        ]
    };
    Some(Picker {
        panel: [x, y, width, height],
        square: [x + PAD, y + PAD, SQUARE, SQUARE],
        hue: strip(0.0),
        alpha: alpha.then(|| strip(1.0)),
    })
}

/// The colour a `ColorPickerButton` holds, black when it has none.
pub fn picker_color(tree: &SceneTree, h: Handle<Node>) -> Color {
    match tree.property(h, "color") {
        Some(Variant::Color(c)) => *c,
        _ => Color::new(0.0, 0.0, 0.0, 1.0),
    }
}

/// Hue, saturation and value, each from 0 to 1. A grey has no hue and black no saturation, so
/// those last chosen (`picker_hue`, `picker_saturation`) stand in.
pub fn picker_hsv(tree: &SceneTree, h: Handle<Node>) -> (f32, f32, f32) {
    let c = picker_color(tree, h);
    let (hue, saturation, value) = to_hsv(c);
    let kept = |key: &str| match tree.property(h, key) {
        Some(Variant::Float(f)) if f.is_finite() => Some((*f as f32).clamp(0.0, 1.0)),
        _ => None,
    };
    let grey = saturation <= 0.0;
    let hue = if grey {
        kept("picker_hue").unwrap_or(hue)
    } else {
        hue
    };
    let saturation = if value <= 0.0 {
        kept("picker_saturation").unwrap_or(saturation)
    } else {
        saturation
    };
    (hue, saturation, value)
}

/// Hue, saturation and value of a colour.
pub fn to_hsv(c: Color) -> (f32, f32, f32) {
    let unit = |v: f32| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let (r, g, b) = (unit(c.r), unit(c.g), unit(c.b));
    let value = r.max(g).max(b);
    let span = value - r.min(g).min(b);
    if span <= 0.0 {
        return (0.0, 0.0, value);
    }
    let sixth = if value == r {
        ((g - b) / span).rem_euclid(6.0)
    } else if value == g {
        (b - r) / span + 2.0
    } else {
        (r - g) / span + 4.0
    };
    (sixth / 6.0, span / value, value)
}

/// The colour of a hue, saturation and value, with `alpha`.
pub fn from_hsv(hue: f32, saturation: f32, value: f32, alpha: f32) -> Color {
    let channel = |n: f32| {
        let k = (n + hue * 6.0).rem_euclid(6.0);
        value - value * saturation * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    Color::new(channel(5.0), channel(3.0), channel(1.0), alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_goes_to_hue_saturation_and_value_and_back() {
        for c in [
            Color::new(1.0, 0.0, 0.0, 1.0),
            Color::new(0.2, 0.6, 0.4, 0.5),
            Color::new(0.5, 0.5, 0.5, 1.0),
            Color::new(0.0, 0.0, 0.0, 1.0),
            Color::new(0.9, 0.1, 0.8, 1.0),
        ] {
            let (h, s, v) = to_hsv(c);
            let back = from_hsv(h, s, v, c.a);
            for (a, b) in [(c.r, back.r), (c.g, back.g), (c.b, back.b)] {
                assert!((a - b).abs() < 1e-5, "{c:?} {back:?}");
            }
        }
        assert_eq!(
            to_hsv(Color::new(0.0, 1.0, 0.0, 1.0)),
            (1.0 / 3.0, 1.0, 1.0)
        );
    }
}
