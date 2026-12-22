// SPDX-License-Identifier: MIT
//! Drop-downs: an `OptionButton` (picks one of its rows) and a `MenuButton` (runs one). Their rows
//! are `item_count` and `popup/item_<number>/text`; `popup_open` says whether they show.

use crate::{font_size, num, row_count, row_height, vec_max, Scroll, BAR, FIELD_PADDING, LIMIT};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};

/// Most rows a drop-down shows at once; it scrolls past that.
pub const POPUP_ROWS: usize = 8;

/// Whether the control opens a list of rows.
pub fn is_dropdown(tree: &SceneTree, h: Handle<Node>) -> bool {
    matches!(
        tree.node(h).map(Node::kind),
        Some("OptionButton" | "MenuButton")
    )
}

/// The text of a row.
pub fn choice_text(tree: &SceneTree, h: Handle<Node>, row: usize) -> &str {
    match tree.property(h, &format!("popup/item_{row}/text")) {
        Some(Variant::Str(s)) => s,
        _ => "",
    }
}

/// Whether a row can be picked.
pub fn choice_enabled(tree: &SceneTree, h: Handle<Node>, row: usize) -> bool {
    row < row_count(tree, h)
        && !["disabled", "separator"].iter().any(|key| {
            tree.property(h, &format!("popup/item_{row}/{key}")) == Some(&Variant::Bool(true))
        })
}

/// The room the longest row's text takes.
fn longest(tree: &SceneTree, h: Handle<Node>) -> f32 {
    let letters = (0..row_count(tree, h))
        .map(|row| choice_text(tree, h, row).chars().count())
        .max()
        .unwrap_or(0);
    (letters as f32 * font_size(tree, h) * 0.75).min(LIMIT)
}

/// The room a drop-down's button needs, given what its own `text` takes.
pub(crate) fn button_min(tree: &SceneTree, h: Handle<Node>, own: Vec2) -> Vec2 {
    if tree.node(h).map(Node::kind) != Some("OptionButton") {
        return own;
    }
    let fs = font_size(tree, h);
    let fits = tree.property(h, "fit_to_longest_item") != Some(&Variant::Bool(false));
    let text = if fits { longest(tree, h) } else { 0.0 };
    // Its text, then an arrow.
    let row = Vec2::new(text + fs + FIELD_PADDING * 3.0, fs * 1.25 + 16.0);
    vec_max(Vec2::new(own.x + fs, own.y), row)
}

/// Where the rows of a drop-down of `size` show, from its own corner, and the view onto them.
/// `None` while it is closed or empty.
pub fn choices(tree: &SceneTree, h: Handle<Node>, size: Vec2) -> Option<(Vec2, Scroll)> {
    if !is_dropdown(tree, h) || tree.property(h, "popup_open") != Some(&Variant::Bool(true)) {
        return None;
    }
    let rows = row_count(tree, h);
    if rows == 0 {
        return None;
    }
    let long = rows > POPUP_ROWS;
    let bar = if long { BAR } else { 0.0 };
    let width = size.x.max(longest(tree, h) + FIELD_PADDING * 2.0 + bar);
    let height = row_height(tree, h);
    let view = Vec2::new(width - bar, rows.min(POPUP_ROWS) as f32 * height);
    let mut out = Scroll {
        view,
        content: Vec2::new(view.x, rows as f32 * height),
        offset: Vec2::ZERO,
        bars: (false, long),
    };
    let at = num(tree.property(h, "popup_scroll")).unwrap_or(0.0);
    out.offset.y = at.clamp(0.0, out.most().y);
    Some((Vec2::new(0.0, size.y), out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_down_is_as_wide_as_its_longest_row_and_shows_eight() {
        let mut t = SceneTree::new("O", "OptionButton").unwrap();
        let r = t.root();
        t.set_property(r, "item_count", Variant::Int(3)).unwrap();
        t.set_property(r, "popup/item_1/text", Variant::from("Hard mode"))
            .unwrap();
        t.set_property(r, "popup/item_2/disabled", Variant::Bool(true))
            .unwrap();
        // Nine letters of 12, the arrow and three gaps.
        assert_eq!(crate::min_size(&t, r, 0), Vec2::new(148.0, 36.0));
        assert!(choice_enabled(&t, r, 1) && !choice_enabled(&t, r, 2));
        assert!(!choice_enabled(&t, r, 3));
        let size = Vec2::new(50.0, 30.0);
        assert!(choices(&t, r, size).is_none());
        t.set_property(r, "popup_open", Variant::Bool(true))
            .unwrap();
        let (at, s) = choices(&t, r, size).unwrap();
        assert_eq!((at, s.view), (Vec2::new(0.0, 30.0), Vec2::new(124.0, 78.0)));
        t.set_property(r, "item_count", Variant::Int(20)).unwrap();
        t.set_property(r, "popup_scroll", Variant::Int(9000))
            .unwrap();
        let (_, s) = choices(&t, r, size).unwrap();
        assert_eq!((s.view.y, s.offset.y, s.bars.1), (208.0, 312.0, true));
    }
}
