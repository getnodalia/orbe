// SPDX-License-Identifier: MIT
//! Text of several lines (`TextEdit` and `CodeEdit`): its lines, the view onto them and where the caret is. Lines
//! break where the text does and, with `wrap_mode` set, at the last space that fits the view;
//! without it, a line too long for the view moves with the caret.

use crate::controls::{count, picks};
use crate::{font_size, num, Scroll, BAR, FIELD_PADDING};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};

/// Gives the width of each letter of a text in a control's font.
pub type Advances<'a> = &'a dyn Fn(&SceneTree, Handle<Node>, &str) -> Vec<f32>;

/// Most rows a text is broken into.
const MAX_ROWS: usize = 200_000;

/// A row on screen: the part of a line of the text it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// Which line of the text.
    pub line: usize,
    /// The first character of the line in the row.
    pub start: usize,
    /// How many characters it holds.
    pub len: usize,
}

/// The room a `CodeEdit` keeps on its left for line numbers; none for any other control, or with
/// `gutters_draw_line_numbers` off. It holds as many digits as the last line needs, and at least
/// `gutters_line_numbers_min_digits`.
pub fn gutter(tree: &SceneTree, h: Handle<Node>) -> f32 {
    let numbered = tree.node(h).is_some_and(|n| n.kind() == "CodeEdit")
        && matches!(
            tree.property(h, "gutters_draw_line_numbers"),
            Some(Variant::Bool(true))
        );
    if !numbered {
        return 0.0;
    }
    gutter_digits(tree, h) as f32 * font_size(tree, h) * 0.75 + FIELD_PADDING
}

/// How many digits wide the line numbers are.
pub fn gutter_digits(tree: &SceneTree, h: Handle<Node>) -> usize {
    let least = match tree.property(h, "gutters_line_numbers_min_digits") {
        Some(Variant::Int(i)) => usize::try_from(*i).unwrap_or(0).min(9),
        _ => 3,
    };
    text_lines(tree, h).len().to_string().len().max(least)
}

/// Whether lines are broken to fit the view.
pub fn area_wraps(tree: &SceneTree, h: Handle<Node>) -> bool {
    matches!(tree.property(h, "wrap_mode"), Some(Variant::Int(1)))
}

/// The rows of a text of `size`: its lines, broken to fit when `wrap_mode` says so. Every
/// character is in one row; the space a line is broken at stays at the end of its row.
pub fn area_rows(tree: &SceneTree, h: Handle<Node>, size: Vec2, advances: Advances) -> Vec<Row> {
    let lines = text_lines(tree, h);
    // The bar's room is kept even while there is none, so that breaking does not depend on it.
    let room = size.x - BAR - FIELD_PADDING * 2.0 - gutter(tree, h);
    let wraps = area_wraps(tree, h) && room > 0.0;
    let mut rows = Vec::with_capacity(lines.len().min(MAX_ROWS));
    for (line, text) in lines.iter().enumerate().take(MAX_ROWS) {
        let total = text.chars().count();
        let mut start = 0;
        if wraps && total > 0 {
            let widths = advances(tree, h, text);
            let letters: Vec<char> = text.chars().collect();
            let mut used = 0.0;
            let mut space = None;
            let mut i = 0;
            while i < total && rows.len() < MAX_ROWS {
                let wide = widths.get(i).copied().unwrap_or(0.0).max(0.0);
                let letter = letters.get(i).copied().unwrap_or(' ');
                if i > start && letter != ' ' && used + wide > room + 0.01 {
                    let end = space.filter(|s| *s > start).unwrap_or(i);
                    rows.push(Row {
                        line,
                        start,
                        len: end - start,
                    });
                    start = end;
                    used = widths.get(start..i).unwrap_or(&[]).iter().sum();
                    space = None;
                }
                used += wide;
                if letter == ' ' {
                    space = Some(i + 1);
                }
                i += 1;
            }
        }
        rows.push(Row {
            line,
            start,
            len: total - start,
        });
    }
    rows
}

/// The row that shows the caret before the character `column` of `line`.
pub fn area_row_of(rows: &[Row], line: usize, column: usize) -> usize {
    rows.partition_point(|r| (r.line, r.start) <= (line, column))
        .saturating_sub(1)
}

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

/// The view of a text of `size` onto its lines.
pub fn area_scroll(tree: &SceneTree, h: Handle<Node>, size: Vec2, advances: Advances) -> Scroll {
    let count = if area_wraps(tree, h) {
        area_rows(tree, h, size, advances).len()
    } else {
        match tree.property(h, "text") {
            Some(Variant::Str(s)) => s.matches('\n').count() + 1,
            _ => 1,
        }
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
    if area_wraps(tree, h) {
        return 0.0;
    }
    let room = (view - FIELD_PADDING * 2.0 - gutter(tree, h)).max(0.0);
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

    /// Every letter 10 wide.
    fn fixed(_: &SceneTree, _: Handle<Node>, text: &str) -> Vec<f32> {
        vec![10.0; text.chars().count()]
    }

    #[test]
    fn a_wrapped_text_breaks_at_spaces_and_inside_long_words() {
        let mut t = SceneTree::new("E", "TextEdit").unwrap();
        let r = t.root();
        t.set_property(r, "text", Variant::from("one two three\nabcdefghij\n"))
            .unwrap();
        // Room for seven letters.
        let size = Vec2::new(70.0 + BAR + FIELD_PADDING * 2.0, 40.0);
        assert_eq!(area_rows(&t, r, size, &fixed).len(), 3);
        t.set_property(r, "wrap_mode", Variant::Int(1)).unwrap();
        let rows = area_rows(&t, r, size, &fixed);
        let shown: Vec<(usize, usize, usize)> =
            rows.iter().map(|r| (r.line, r.start, r.len)).collect();
        assert_eq!(
            shown,
            [(0, 0, 8), (0, 8, 5), (1, 0, 7), (1, 7, 3), (2, 0, 0)]
        );
        assert_eq!(area_row_of(&rows, 0, 7), 0);
        assert_eq!(area_row_of(&rows, 0, 8), 1);
        assert_eq!(area_row_of(&rows, 1, 10), 3);
        assert_eq!(area_row_of(&rows, 2, 0), 4);
        assert_eq!(
            area_scroll(&t, r, size, &fixed).content.y,
            5.0 * 20.0 + 12.0
        );
        assert_eq!(area_shift(&t, r, 500.0, 40.0), 0.0);
    }

    #[test]
    fn line_numbers_take_room_from_a_code_editor_only() {
        let mut t = SceneTree::new("E", "CodeEdit").unwrap();
        let r = t.root();
        assert_eq!(gutter(&t, r), 0.0);
        t.set_property(r, "gutters_draw_line_numbers", Variant::Bool(true))
            .unwrap();
        let three = gutter(&t, r);
        assert!(three > 0.0);
        t.set_property(r, "text", Variant::Str("\n".repeat(1000)))
            .unwrap();
        assert!(gutter(&t, r) > three);
        let plain = SceneTree::new("E", "TextEdit").unwrap();
        assert_eq!(gutter(&plain, plain.root()), 0.0);
    }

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
        let s = area_scroll(&t, r, Vec2::new(100.0, 60.0), &fixed);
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
