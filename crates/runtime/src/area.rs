// SPDX-License-Identifier: MIT
//! Editing text of several lines (`TextEdit`).

use crate::controls::{into_view, set_offset, Signal};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use orbe_ui::{area_scroll, line_height, text_caret, text_lines};

/// Most characters a text takes.
const MAX_TEXT: usize = 100_000;

fn put(tree: &mut SceneTree, h: Handle<Node>, key: &str, value: usize) {
    let value = i64::try_from(value).unwrap_or(i64::MAX);
    let _ = tree.set_property(h, key, Variant::Int(value));
}

/// Puts the caret where a click at `p` points, `p` measured from the control's corner.
pub(crate) fn point(tree: &mut SceneTree, h: Handle<Node>, size: Vec2, p: Vec2) {
    let s = area_scroll(tree, h, size);
    let letter = orbe_ui::font_size(tree, h) * 0.75;
    let caret = text_caret(tree, h).1 as f32 * letter;
    let shift = orbe_ui::area_shift(caret, s.view.x);
    let line = ((p.y + s.offset.y - orbe_ui::AREA_TOP) / line_height(tree, h)).max(0.0) as usize;
    let lines = text_lines(tree, h);
    let line = line.min(lines.len().saturating_sub(1));
    let length = lines.get(line).map_or(0, |l| l.chars().count());
    let column = ((p.x + shift - orbe_ui::FIELD_PADDING) / letter).round();
    put(tree, h, "caret_line", line);
    put(
        tree,
        h,
        "caret_column",
        (column.max(0.0) as usize).min(length),
    );
}

/// Types into a text and applies the keys that edit it or move the caret, then shows the caret.
pub(crate) fn edit(
    tree: &mut SceneTree,
    h: Handle<Node>,
    typed: &str,
    keys: &[&'static str],
    size: Vec2,
    out: &mut Vec<Signal>,
) {
    if typed.is_empty() && keys.is_empty() {
        return;
    }
    let writes = tree.property(h, "editable") != Some(&Variant::Bool(false));
    let mut lines: Vec<Vec<char>> = text_lines(tree, h)
        .iter()
        .map(|l| l.chars().collect())
        .collect();
    let (mut line, mut column) = text_caret(tree, h);
    // The column up and down aim for, which a short line may not reach.
    let mut aim = match tree.property(h, "caret_column") {
        Some(Variant::Int(i)) => usize::try_from(*i).unwrap_or(0),
        _ => 0,
    };
    let room = MAX_TEXT.saturating_sub(lines.iter().map(|l| l.len() + 1).sum());
    let mut changed = false;
    let entered = keys.iter().filter(|k| **k == "Enter").map(|_| '\n');
    let typed = typed
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .chain(entered);
    for c in typed.take(if writes { room } else { 0 }) {
        let Some(l) = lines.get_mut(line) else { break };
        if c == '\n' {
            let rest = l.split_off(column.min(l.len()));
            line += 1;
            lines.insert(line, rest);
            column = 0;
        } else {
            l.insert(column.min(l.len()), c);
            column += 1;
        }
        aim = column;
        changed = true;
    }
    for k in keys {
        let length = lines.get(line).map_or(0, Vec::len);
        let last = lines.len().saturating_sub(1);
        match *k {
            "ArrowUp" | "ArrowDown" => {
                let to = if *k == "ArrowUp" {
                    line.saturating_sub(1)
                } else {
                    (line + 1).min(last)
                };
                // At the first and last line they go to the start and the end.
                if to == line {
                    aim = if *k == "ArrowUp" { 0 } else { length };
                }
                line = to;
                column = aim.min(lines.get(line).map_or(0, Vec::len));
                continue;
            }
            "ArrowLeft" if column > 0 => column -= 1,
            "ArrowLeft" if line > 0 => {
                line -= 1;
                column = lines.get(line).map_or(0, Vec::len);
            }
            "ArrowRight" if column < length => column += 1,
            "ArrowRight" if line < last => {
                line += 1;
                column = 0;
            }
            "Home" => column = 0,
            "End" => column = length,
            "Backspace" if writes && column > 0 => {
                column -= 1;
                if let Some(l) = lines.get_mut(line) {
                    l.remove(column);
                }
                changed = true;
            }
            "Backspace" if writes && line > 0 => {
                let rest = lines.remove(line);
                line -= 1;
                if let Some(l) = lines.get_mut(line) {
                    column = l.len();
                    l.extend(rest);
                }
                changed = true;
            }
            "Delete" if writes && column < length => {
                if let Some(l) = lines.get_mut(line) {
                    l.remove(column);
                }
                changed = true;
            }
            "Delete" if writes && line < last => {
                let rest = lines.remove(line + 1);
                if let Some(l) = lines.get_mut(line) {
                    l.extend(rest);
                }
                changed = true;
            }
            _ => continue,
        }
        aim = column;
    }
    put(tree, h, "caret_line", line);
    put(tree, h, "caret_column", aim);
    if changed {
        let lines: Vec<String> = lines.into_iter().map(String::from_iter).collect();
        let text = Variant::Str(lines.join("\n"));
        let _ = tree.set_property(h, "text", text.clone());
        out.push(Signal {
            node: h,
            name: "_text_changed",
            arg: Some(text),
        });
    }
    let s = area_scroll(tree, h, size);
    let height = line_height(tree, h);
    // With the room above and below, so the first and last line show it.
    let around = height + orbe_ui::AREA_TOP * 2.0;
    let offset = into_view(s.offset.y, s.view.y, line as f32 * height, around);
    if offset != s.offset.y {
        set_offset(tree, h, true, offset);
    }
}
