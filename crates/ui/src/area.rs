// SPDX-License-Identifier: MIT
//! Text of several lines (`TextEdit`): its lines, the view onto them and where the caret is. Lines
//! break only where the text does; one too long for the view moves with the caret.

use crate::controls::{count, picks};
use crate::{font_size, num, Scroll, BAR, FIELD_PADDING};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};

/// Room above the first line and below the last.
pub const AREA_TOP: f32 = 6.0;

/// The height of a line.
pub fn line_height(tree: &SceneTree, h: Handle<Node>) -> f32 {
    font_size(tree, h) * 1.25
}

/// The lines of the text; at least one.
pub fn text_lines(tree: &SceneTree, h: Handle<Node>) -> Vec<&str> {
    match tree.property(h, "text") {
        Some(Variant::Str(s)) => s.split('\n').collect(),
        _ => vec![""],
    }
}

/// The line the caret is in and the character of it the caret is before. A stored column past the
/// end of its line stands for the end, so going up and down past a short line keeps the column.
pub fn text_caret(tree: &SceneTree, h: Handle<Node>) -> (usize, usize) {
    let at = |key: &str| match tree.property(h, key) {
        Some(Variant::Int(i)) => usize::try_from(*i).unwrap_or(0),
        _ => 0,
    };
    let lines = text_lines(tree, h);
    let line = at("caret_line").min(lines.len().saturating_sub(1));
    let length = lines.get(line).map_or(0, |l| l.chars().count());
    (line, at("caret_column").min(length))
}

/// The view of a `TextEdit` of `size` onto its lines.
pub fn area_scroll(tree: &SceneTree, h: Handle<Node>, size: Vec2) -> Scroll {
    let count = match tree.property(h, "text") {
        Some(Variant::Str(s)) => s.matches('\n').count() + 1,
        _ => 1,
    };
    let height = count as f32 * line_height(tree, h) + AREA_TOP * 2.0;
    let long = height > size.y;
    let width = (size.x - if long { BAR } else { 0.0 }).max(0.0);
    let mut out = Scroll {
        view: Vec2::new(width, size.y),
        content: Vec2::new(width, height),
        offset: Vec2::ZERO,
        bars: (false, long),
    };
    let at = num(tree.property(h, "scroll_vertical")).unwrap_or(0.0);
    out.offset.y = at.clamp(0.0, out.most().y);
    out
}

/// How far the lines move left in a view `view` wide so that a caret `caret` from their start shows.
pub fn area_shift(tree: &SceneTree, h: Handle<Node>, caret: f32, view: f32) -> f32 {
    let room = (view - FIELD_PADDING * 2.0).max(0.0);
    let kept = num(tree.property(h, "scroll_horizontal")).unwrap_or(0.0);
    kept.max(caret - room).min(caret).max(0.0)
}

/// The ends of the selection, first one first, each a line and a column; the same when nothing is
/// selected.
pub fn area_selection(tree: &SceneTree, h: Handle<Node>) -> [(usize, usize); 2] {
    let caret = text_caret(tree, h);
    if !picks(tree, h) {
        return [caret, caret];
    }
    let lines = text_lines(tree, h);
    let line = count(tree, h, "selection_line").min(lines.len().saturating_sub(1));
    let length = lines.get(line).map_or(0, |l| l.chars().count());
    let other = (line, count(tree, h, "selection_column").min(length));
    [caret.min(other), caret.max(other)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_scrolls_by_its_lines_and_keeps_the_caret_in_them() {
        let mut t = SceneTree::new("E", "TextEdit").unwrap();
        let r = t.root();
        assert_eq!(text_lines(&t, r), [""]);
        t.set_property(r, "text", Variant::from("one\n\nthree\nfour"))
            .unwrap();
        t.set_property(r, "caret_line", Variant::Int(1)).unwrap();
        t.set_property(r, "caret_column", Variant::Int(4)).unwrap();
        assert_eq!(text_caret(&t, r), (1, 0));
        t.set_property(r, "caret_line", Variant::Int(90)).unwrap();
        assert_eq!(text_caret(&t, r), (3, 4));
        t.set_property(r, "scroll_vertical", Variant::Int(500))
            .unwrap();
        // Four lines of 20 and the room round them.
        let s = area_scroll(&t, r, Vec2::new(100.0, 60.0));
        assert_eq!((s.view.x, s.content.y, s.offset.y), (90.0, 92.0, 32.0));
        assert_eq!(
            (
                area_shift(&t, r, 50.0, 100.0),
                area_shift(&t, r, 100.0, 100.0)
            ),
            (0.0, 16.0)
        );
        // What was moved stays until the caret would not show.
        t.set_property(r, "scroll_horizontal", Variant::Int(40))
            .unwrap();
        let shifts = [10.0, 60.0, 200.0].map(|c| area_shift(&t, r, c, 100.0));
        assert_eq!(shifts, [10.0, 40.0, 116.0]);
        assert_eq!(area_selection(&t, r), [(3, 4), (3, 4)]);
        for (k, v) in [("selection_line", 0), ("selection_column", 90)] {
            t.set_property(r, k, Variant::Int(v)).unwrap();
        }
        assert_eq!(area_selection(&t, r), [(0, 3), (3, 4)]);
    }
}
