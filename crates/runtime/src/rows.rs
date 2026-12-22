// SPDX-License-Identifier: MIT
//! Picking and folding the rows of a list (`ItemList`) or a tree (`Tree`).

use crate::controls::{into_view, set_offset, Signal};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use orbe_ui::{row_folds, row_is_folded, row_level, rows_shown};

fn say(h: Handle<Node>, name: &'static str, row: usize) -> Signal {
    Signal {
        node: h,
        name,
        arg: Some(Variant::Int(i64::try_from(row).unwrap_or(0))),
    }
}

/// The picked row.
fn selected(tree: &SceneTree, h: Handle<Node>) -> Option<usize> {
    match tree.property(h, "selected") {
        Some(Variant::Int(i)) => usize::try_from(*i)
            .ok()
            .filter(|i| *i < orbe_ui::row_count(tree, h)),
        _ => None,
    }
}

/// Picks a row, brings it into view and reports it when it is another one.
fn select(tree: &mut SceneTree, h: Handle<Node>, row: usize, size: Vec2, out: &mut Vec<Signal>) {
    let height = orbe_ui::row_height(tree, h);
    let s = orbe_ui::list_scroll(tree, h, size);
    let place = rows_shown(tree, h).iter().position(|r| *r == row);
    let top = place.unwrap_or(0) as f32 * height;
    let offset = into_view(s.offset.y, s.view.y, top, height);
    if offset != s.offset.y {
        set_offset(tree, h, true, offset);
    }
    if selected(tree, h) == Some(row) {
        return;
    }
    let said = say(h, "_item_selected", row);
    if let Some(row) = said.arg.clone() {
        let _ = tree.set_property(h, "selected", row);
    }
    out.push(said);
}

/// Folds or unfolds a row of a tree. A picked row that goes out of sight passes to the folded one.
fn fold(tree: &mut SceneTree, h: Handle<Node>, row: usize, size: Vec2, out: &mut Vec<Signal>) {
    let folded = !row_is_folded(tree, h, row);
    let _ = tree.set_property(h, &format!("item_{row}/collapsed"), Variant::Bool(folded));
    out.push(say(h, "_item_collapsed", row));
    if selected(tree, h).is_some_and(|r| !rows_shown(tree, h).contains(&r)) {
        select(tree, h, row, size, out);
    }
}

/// A click at `p`, measured from the control's corner.
pub(crate) fn point(
    tree: &mut SceneTree,
    h: Handle<Node>,
    size: Vec2,
    p: Vec2,
    out: &mut Vec<Signal>,
) {
    let s = orbe_ui::list_scroll(tree, h, size);
    let place = ((p.y + s.offset.y) / orbe_ui::row_height(tree, h)).max(0.0) as usize;
    let Some(row) = rows_shown(tree, h).get(place).copied() else {
        return;
    };
    let mark = orbe_ui::row_indent(tree, h, row) - orbe_ui::INDENT;
    if row_folds(tree, h, row) && p.x >= mark && p.x < mark + orbe_ui::INDENT {
        fold(tree, h, row, size, out);
    } else {
        select(tree, h, row, size, out);
    }
}

/// Moves through the rows, folds them, or reports the picked one on `Enter`.
pub(crate) fn key(tree: &mut SceneTree, h: Handle<Node>, k: &str, out: &mut Vec<Signal>) {
    let shown = rows_shown(tree, h);
    let (Some(first), Some(last)) = (shown.first(), shown.last()) else {
        return;
    };
    let at = selected(tree, h);
    let size = orbe_ui::layout(tree).get(h).map(|p| p.size);
    let size = size.unwrap_or(Vec2::ZERO);
    let place = at.and_then(|row| shown.iter().position(|r| *r == row));
    let row = match (k, at, place) {
        ("Enter", at, _) => {
            out.extend(at.map(|row| say(h, "_item_activated", row)));
            return;
        }
        ("Home", ..) | (_, _, None) | (_, None, _) => *first,
        ("End", ..) => *last,
        ("ArrowLeft", Some(row), Some(i)) => {
            if row_folds(tree, h, row) && !row_is_folded(tree, h, row) {
                return fold(tree, h, row, size, out);
            }
            // To the row it is inside of.
            let level = row_level(tree, h, row);
            let above = shown.get(..i).unwrap_or(&[]).iter().rev();
            let mut outer = above.filter(|r| row_level(tree, h, **r) < level);
            outer.next().copied().unwrap_or(row)
        }
        ("ArrowRight", Some(row), Some(i)) => {
            if row_is_folded(tree, h, row) {
                return fold(tree, h, row, size, out);
            }
            match shown.get(i + 1) {
                Some(inner) if row_folds(tree, h, row) => *inner,
                _ => row,
            }
        }
        ("ArrowUp", _, Some(i)) => shown.get(i.saturating_sub(1)).copied().unwrap_or(*first),
        (_, _, Some(i)) => shown.get(i + 1).copied().unwrap_or(*last),
    };
    select(tree, h, row, size, out);
}
