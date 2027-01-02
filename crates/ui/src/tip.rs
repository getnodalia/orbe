// SPDX-License-Identifier: MIT
//! The hint of a control: its `tooltip_text`, on a small panel near the pointer.
//!
//! A theme gives the panel its box under `TooltipPanel` (`panel`), and its letters their colour and
//! height under `TooltipLabel` (`font_color`, `font_size`).

use crate::{theme, wrap, Wrap};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};

/// The property that says where the hint of a control shows, in the scene or on the screen for the
/// controls of a canvas layer; the runtime writes it.
pub const TIP_AT: &str = "tooltip_at";
/// How wide a hint gets before its text goes on in another line.
const WIDEST: f32 = 320.0;
/// The room around the text, to each side and over and under it.
const PADDING: Vec2 = Vec2::new(10.0, 6.0);

/// A hint as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Tip {
    /// Its corner, in the scene.
    pub at: Vec2,
    /// Its size.
    pub size: Vec2,
    /// The room before its text.
    pub padding: Vec2,
    /// Its text.
    pub lines: Vec<String>,
    /// How tall each line is.
    pub line: f32,
    /// How tall its letters are.
    pub letters: f32,
}

fn made(tree: &SceneTree, h: Handle<Node>, at: Vec2) -> Option<Tip> {
    let Some(Variant::Str(text)) = tree.property(h, "tooltip_text") else {
        return None;
    };
    let text = tree.said(h, text);
    if text.is_empty() {
        return None;
    }
    let letters = theme::part_font_size(tree, h, "TooltipLabel").unwrap_or(16.0);
    let mut line = 1.25;
    // Each letter as wide as its font makes it, or as the built-in ones are.
    let widths: Vec<(char, f32)> =
        match tree.measured(theme::font(tree, h).unwrap_or_default(), text) {
            Some((widths, tall)) => {
                line = tall;
                text.chars().zip(widths).collect()
            }
            None => Vec::new(),
        };
    let mut known = std::collections::BTreeMap::new();
    known.extend(widths);
    let advance = |c: char| known.get(&c).copied().unwrap_or(0.75) * letters;
    let lines = wrap(text, WIDEST, Wrap::WordSmart, &advance);
    let wide = lines
        .iter()
        .map(|l| l.chars().map(advance).sum::<f32>())
        .fold(0.0, f32::max);
    let line = line * letters;
    Some(Tip {
        at,
        size: Vec2::new(
            wide.ceil() + PADDING.x * 2.0,
            lines.len() as f32 * line + PADDING.y * 2.0,
        ),
        padding: PADDING,
        lines,
        line,
        letters,
    })
}

/// The hint that shows for `h`, if it does.
pub fn tip(tree: &SceneTree, h: Handle<Node>) -> Option<Tip> {
    let Some(Variant::Vec2(at)) = tree.property(h, TIP_AT) else {
        return None;
    };
    made(tree, h, *at).filter(|_| at.is_finite())
}

/// How large the hint of `h` is.
pub fn tip_size(tree: &SceneTree, h: Handle<Node>) -> Vec2 {
    made(tree, h, Vec2::ZERO).map_or(Vec2::ZERO, |t| t.size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hint_shows_where_it_is_told_and_wraps() {
        let mut t = SceneTree::new("Root", "Control").unwrap();
        let root = t.root();
        assert_eq!(tip(&t, root), None);
        t.set_property(root, "tooltip_text", Variant::from("Save"))
            .unwrap();
        // It waits for the runtime to say where.
        assert_eq!(tip(&t, root), None);
        t.set_property(root, TIP_AT, Variant::Vec2(Vec2::new(5.0, 6.0)))
            .unwrap();
        let one = tip(&t, root).unwrap();
        assert_eq!((one.at, one.lines.len()), (Vec2::new(5.0, 6.0), 1));
        assert_eq!(one.size, tip_size(&t, root));
        t.set_property(root, "tooltip_text", Variant::Str("word ".repeat(30)))
            .unwrap();
        let many = tip(&t, root).unwrap();
        assert!(many.lines.len() > 1);
        assert!(many.size.x <= WIDEST + PADDING.x * 2.0 + 1.0);
        assert!(many.size.y > one.size.y);

        let url = format!("https://example.org/{}", "a".repeat(90));
        t.set_property(root, "tooltip_text", Variant::Str(url.clone()))
            .unwrap();
        let link = tip(&t, root).unwrap();
        assert_eq!(link.lines.concat(), url);
        assert!(link.size.x <= WIDEST + PADDING.x * 2.0 + 1.0);
    }
}
