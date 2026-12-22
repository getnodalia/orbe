// SPDX-License-Identifier: MIT
//! An open drop-down (`OptionButton`, `MenuButton`): it takes the mouse and the keyboard until a
//! row is picked or it is closed.

use crate::controls::{bar_at, into_view, Frame, Signal, CLICK};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use orbe_ui::{choice_enabled, choices, row_count, row_height, Scroll};

/// An open drop-down.
pub(crate) struct Open {
    /// The control it belongs to.
    pub node: Handle<Node>,
    /// Where the pointer was, so a resting pointer does not undo what the arrows do.
    pointer: Vec2,
    /// How far into the bar's thumb the pointer took it.
    bar: Option<f32>,
}

fn int(row: usize) -> Variant {
    Variant::Int(i64::try_from(row).unwrap_or(0))
}

fn get(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<usize> {
    match tree.property(h, key) {
        Some(Variant::Int(i)) => usize::try_from(*i).ok(),
        _ => None,
    }
}

fn view(tree: &SceneTree, h: Handle<Node>, size: Vec2) -> Option<(Vec2, Scroll)> {
    choices(tree, h, size)
}

/// Marks a row and brings it into view.
fn mark(tree: &mut SceneTree, h: Handle<Node>, row: usize, size: Vec2) {
    let _ = tree.set_property(h, "popup_row", int(row));
    if let Some((_, s)) = view(tree, h, size) {
        let height = row_height(tree, h);
        let offset = into_view(s.offset.y, s.view.y, row as f32 * height, height);
        let _ = tree.set_property(h, "popup_scroll", Variant::Int(offset.round() as i64));
    }
}

pub(crate) fn close(tree: &mut SceneTree, h: Handle<Node>) {
    let _ = tree.set_property(h, "popup_open", Variant::Bool(false));
}

/// Picks a row, reports it and closes. A row that is off stays, and so does the drop-down.
fn pick(tree: &mut SceneTree, h: Handle<Node>, row: usize, out: &mut Vec<Signal>) -> bool {
    if !choice_enabled(tree, h, row) {
        return false;
    }
    close(tree, h);
    if tree.node(h).map(Node::kind) == Some("MenuButton") {
        let id = match tree.property(h, &format!("popup/item_{row}/id")) {
            Some(Variant::Int(i)) => Variant::Int(*i),
            _ => int(row),
        };
        out.push(Signal {
            node: h,
            name: "_id_pressed",
            arg: Some(id),
        });
    } else if get(tree, h, "selected") != Some(row) {
        let _ = tree.set_property(h, "selected", int(row));
        out.push(Signal {
            node: h,
            name: "_item_selected",
            arg: Some(int(row)),
        });
    }
    true
}

impl Open {
    /// Opens the drop-down of `h`, or nothing when it has no rows.
    pub(crate) fn new(
        tree: &mut SceneTree,
        h: Handle<Node>,
        size: Vec2,
        pointer: Vec2,
    ) -> Option<Self> {
        let rows = row_count(tree, h);
        if rows == 0 {
            return None;
        }
        let _ = tree.set_property(h, "popup_open", Variant::Bool(true));
        let row = get(tree, h, "selected").filter(|r| *r < rows);
        let first = (0..rows).find(|r| choice_enabled(tree, h, *r));
        mark(tree, h, row.or(first).unwrap_or(0), size);
        Some(Self {
            node: h,
            pointer,
            bar: None,
        })
    }

    /// The mouse over the rows; `corner` is the control's place in the scene. Whether it stays open.
    pub(crate) fn mouse(
        &mut self,
        tree: &mut SceneTree,
        frame: &Frame,
        corner: Vec2,
        size: Vec2,
        out: &mut Vec<Signal>,
    ) -> bool {
        let h = self.node;
        let Some((at, s)) = view(tree, h, size) else {
            return false;
        };
        let p = Vec2::new(
            frame.pointer.x - corner.x - at.x,
            frame.pointer.y - corner.y - at.y,
        );
        let inside = p.x >= 0.0 && p.y >= 0.0 && p.x < s.view.x && p.y < s.view.y;
        let row = inside.then(|| ((p.y + s.offset.y) / row_height(tree, h)) as usize);
        if self.pointer != frame.pointer {
            self.pointer = frame.pointer;
            if let Some(row) = row.filter(|r| choice_enabled(tree, h, *r)) {
                let _ = tree.set_property(h, "popup_row", int(row));
            }
        }
        if frame.input.went_down(CLICK) {
            if let Some(row) = row {
                return !pick(tree, h, row, out);
            }
            if bar_at(&s, p).is_none() || p.x < 0.0 || p.y < 0.0 || p.x >= s.view.x + orbe_ui::BAR {
                close(tree, h);
                return false;
            }
            let (start, length) = s.thumb(true);
            self.bar = Some(if p.y >= start && p.y < start + length {
                p.y - start
            } else {
                length / 2.0
            });
        } else if !frame.input.held(CLICK) {
            self.bar = None;
        }
        let to = match self.bar {
            Some(into) => s.offset_for(true, p.y - into),
            None => (s.offset.y + frame.wheel.y).clamp(0.0, s.most().y),
        };
        if to != s.offset.y {
            let _ = tree.set_property(h, "popup_scroll", Variant::Int(to.round() as i64));
        }
        true
    }

    /// The keys while it is open. Whether it stays open.
    pub(crate) fn keys(
        &mut self,
        tree: &mut SceneTree,
        keys: &[&'static str],
        size: Vec2,
        out: &mut Vec<Signal>,
    ) -> bool {
        let h = self.node;
        for k in keys {
            let rows = row_count(tree, h);
            let at = get(tree, h, "popup_row").unwrap_or(0).min(rows);
            let on = |r: &usize| choice_enabled(tree, h, *r);
            let to = match *k {
                "ArrowDown" => (at.saturating_add(1)..rows).find(on),
                "ArrowUp" => (0..at).rev().find(on),
                "Home" => (0..rows).find(on),
                "End" => (0..rows).rev().find(on),
                "Enter" | "Space" => {
                    if pick(tree, h, at, out) {
                        return false;
                    }
                    None
                }
                "Escape" | "Tab" => {
                    close(tree, h);
                    return false;
                }
                _ => None,
            };
            if let Some(row) = to {
                mark(tree, h, row, size);
            }
        }
        true
    }
}
