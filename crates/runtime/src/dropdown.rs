// SPDX-License-Identifier: MIT
//! An open drop-down (`OptionButton`, `MenuButton`, `MenuBar`) and its submenus: it takes the mouse and the
//! keyboard until a row is picked or it is closed.
//!
//! A row that names a `submenu` opens it when the pointer rests on it, when it is clicked and with
//! `ArrowRight` or `Enter`; `ArrowLeft` and `Escape` go back. A submenu stays while the pointer
//! crosses other rows on its way to it.
//!
//! A `MenuBar` shows one of its `PopupMenu`s under its title; `ArrowLeft`, `ArrowRight` and the
//! pointer moving over another title change which.

use crate::controls::{bar_at, into_view, room, Frame, Signal, CLICK};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use orbe_ui::{bar_titles, choice_enabled, menus, row_count, row_height, submenu, unfolded, Menu};

/// Seconds the pointer rests on a row before its submenu opens, unless `submenu_popup_delay` says.
const REST: f64 = 0.2;

/// An open drop-down.
pub(crate) struct Open {
    /// The control it belongs to.
    pub node: Handle<Node>,
    /// The menu the arrows move in: the drop-down's own rows or a submenu.
    active: Handle<Node>,
    /// Where the pointer was, so a resting pointer does not undo what the arrows do.
    pointer: Vec2,
    /// The menu whose bar is dragged, and how far into the thumb the pointer took it.
    bar: Option<(Handle<Node>, f32)>,
    /// The row the pointer came to, its menu, and for how long.
    rest: Option<(Handle<Node>, usize, f64)>,
    /// What shows of the scene, from the control's corner.
    room: Option<(Vec2, Vec2)>,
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

/// Closes a drop-down and its submenus.
pub(crate) fn close(tree: &mut SceneTree, h: Handle<Node>) {
    fold(tree, h);
    for title in bar_titles(tree, h) {
        fold(tree, title.menu);
        let _ = tree.set_property(title.menu, "popup_open", Variant::Bool(false));
    }
    let _ = tree.set_property(h, "popup_open", Variant::Bool(false));
}

/// Closes the submenus of `menu`.
fn fold(tree: &mut SceneTree, menu: Handle<Node>) {
    let mut open = vec![menu];
    while let Some(menu) = open.pop() {
        // Each round leaves one fewer open.
        while let Some((_, sub)) = unfolded(tree, menu) {
            let _ = tree.set_property(sub, "popup_open", Variant::Bool(false));
            open.push(sub);
        }
    }
}

fn delay(tree: &SceneTree, menu: Handle<Node>) -> f64 {
    match tree.property(menu, "submenu_popup_delay") {
        Some(Variant::Float(f)) if f.is_finite() => f.max(0.0),
        Some(Variant::Int(i)) => (*i).max(0) as f64,
        _ => REST,
    }
}

impl Open {
    /// Opens the drop-down of `h`, or nothing when it has no rows.
    pub(crate) fn new(
        tree: &mut SceneTree,
        h: Handle<Node>,
        size: Vec2,
        pointer: Vec2,
        room: Option<(Vec2, Vec2)>,
    ) -> Option<Self> {
        let rows = row_count(tree, h);
        if rows == 0 {
            return None;
        }
        close(tree, h);
        let _ = tree.set_property(h, "popup_open", Variant::Bool(true));
        let open = Self {
            node: h,
            active: h,
            pointer,
            bar: None,
            rest: None,
            room,
        };
        open.place(tree, h, size);
        let row = get(tree, h, "selected").filter(|r| *r < rows);
        let first = (0..rows).find(|r| choice_enabled(tree, h, *r));
        open.mark(tree, h, row.or(first).unwrap_or(0), size);
        Some(open)
    }

    /// Opens a `MenuBar` at the title under `pointer`, a point from its corner, or else at its
    /// first. `None` when no menu of it has rows.
    pub(crate) fn bar(
        tree: &mut SceneTree,
        h: Handle<Node>,
        size: Vec2,
        local: Vec2,
        pointer: Vec2,
        room: Option<(Vec2, Vec2)>,
    ) -> Option<Self> {
        let titles = bar_titles(tree, h);
        let menu = titles
            .iter()
            .find(|t| local.x >= t.x && local.x < t.x + t.width)
            .or_else(|| titles.iter().find(|t| row_count(tree, t.menu) > 0))
            .map(|t| t.menu)
            .filter(|m| row_count(tree, *m) > 0)?;
        let mut open = Self {
            node: h,
            active: menu,
            pointer,
            bar: None,
            rest: None,
            room,
        };
        open.switch(tree, menu, size);
        Some(open)
    }

    /// Shows the menu of another title of the bar.
    fn switch(&mut self, tree: &mut SceneTree, menu: Handle<Node>, size: Vec2) {
        let h = self.node;
        close(tree, h);
        let _ = tree.set_property(h, "popup_open", Variant::Bool(true));
        let _ = tree.set_property(menu, "popup_open", Variant::Bool(true));
        let _ = tree.set_property(menu, "popup_row", Variant::Int(-1));
        let _ = tree.set_property(menu, "popup_scroll", Variant::Int(0));
        self.active = menu;
        self.rest = None;
        self.bar = None;
        self.place(tree, menu, size);
    }

    /// The menu of the title `step` places from the open one, going round.
    fn neighbour(&self, tree: &SceneTree, menu: Handle<Node>, step: usize) -> Option<Handle<Node>> {
        let titles: Vec<_> = bar_titles(tree, self.node)
            .into_iter()
            .filter(|t| row_count(tree, t.menu) > 0)
            .collect();
        let at = titles.iter().position(|t| t.menu == menu)?;
        let to = at.saturating_add(step) % titles.len();
        titles.get(to).map(|t| t.menu).filter(|m| *m != menu)
    }

    /// Moves a menu that just opened from its usual place to one that shows: a drop-down over its
    /// button, a submenu to the other side, and as far up as it needs.
    fn place(&self, tree: &mut SceneTree, menu: Handle<Node>, size: Vec2) {
        let _ = tree.remove_property(menu, "popup_offset");
        let Some((least, most)) = self.room else {
            return;
        };
        let shown = menus(tree, self.node, size);
        let Some((i, m)) = shown.iter().enumerate().find(|(_, m)| m.node == menu) else {
            return;
        };
        let (width, height) = (m.width(), m.scroll.view.y);
        // Never past the least corner: the first rows are the ones to see.
        let fit = |at: f32, long: f32, least: f32, most: f32| at.min(most - long).max(least);
        let mut to = m.at;
        match i.checked_sub(1).and_then(|i| shown.get(i)) {
            None => {
                let over = -height;
                if m.at.y + height > most.y && over >= least.y {
                    to.y = over;
                }
            }
            Some(before) => {
                let other = before.at.x - width - 1.0;
                if m.at.x + width > most.x && other >= least.x {
                    to.x = other;
                }
                to.y = m.at.y.min(fit(m.at.y, height, least.y, most.y));
            }
        }
        to.x = to.x.min(fit(to.x, width, least.x, most.x));
        let by = Vec2::new(to.x - m.at.x, to.y - m.at.y);
        if by != Vec2::ZERO {
            let _ = tree.set_property(menu, "popup_offset", Variant::Vec2(by));
        }
    }

    /// Opens the submenu of a row, if it has one, and closes any other of that menu.
    fn unfold(
        &self,
        tree: &mut SceneTree,
        menu: Handle<Node>,
        row: usize,
        size: Vec2,
    ) -> Option<Handle<Node>> {
        let sub = submenu(tree, menu, row).filter(|_| choice_enabled(tree, menu, row));
        if sub.is_none() || unfolded(tree, menu).map(|(_, open)| open) != sub {
            fold(tree, menu);
            if let Some(sub) = sub {
                let _ = tree.set_property(sub, "popup_open", Variant::Bool(true));
                let _ = tree.set_property(sub, "popup_row", Variant::Int(-1));
                let _ = tree.set_property(sub, "popup_scroll", Variant::Int(0));
                self.place(tree, sub, size);
            }
        }
        sub
    }

    /// Marks a row of a menu and brings it into view.
    fn mark(&self, tree: &mut SceneTree, menu: Handle<Node>, row: usize, size: Vec2) {
        let _ = tree.set_property(menu, "popup_row", int(row));
        let shown = menus(tree, self.node, size);
        if let Some(m) = shown.iter().find(|m| m.node == menu) {
            let height = row_height(tree, self.node);
            let s = m.scroll;
            let offset = into_view(s.offset.y, s.view.y, row as f32 * height, height);
            let _ = tree.set_property(menu, "popup_scroll", Variant::Int(offset.round() as i64));
        }
    }

    /// Picks a row, reports it and closes everything. A row that is off stays, and so do the menus.
    fn pick(
        &self,
        tree: &mut SceneTree,
        menu: Handle<Node>,
        row: usize,
        out: &mut Vec<Signal>,
    ) -> bool {
        if !choice_enabled(tree, menu, row) {
            return false;
        }
        let h = self.node;
        close(tree, h);
        if matches!(tree.node(h).map(Node::kind), Some("MenuButton" | "MenuBar")) {
            // A submenu with a script of its own hears it; else the button does.
            let own =
                matches!(tree.property(menu, "script"), Some(Variant::Str(s)) if !s.is_empty());
            out.push(Signal {
                node: if own { menu } else { h },
                name: "_id_pressed",
                arg: Some(Variant::Int(orbe_ui::choice_id(tree, menu, row))),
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

    /// The pointer came to a row: it is marked, and so are those that lead to its menu.
    fn come(&mut self, tree: &mut SceneTree, shown: &[Menu], menu: Handle<Node>, row: usize) {
        let _ = tree.set_property(menu, "popup_row", int(row));
        for m in shown.iter().take_while(|m| m.node != menu) {
            if let Some((row, _)) = unfolded(tree, m.node) {
                let _ = tree.set_property(m.node, "popup_row", int(row));
            }
        }
        self.active = menu;
        if self.rest.is_none_or(|(m, r, _)| (m, r) != (menu, row)) {
            self.rest = Some((menu, row, 0.0));
        }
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
        self.room =
            room(frame, corner).filter(|_| orbe_ui::canvas_layer(tree, self.node).is_none());
        let pointer = frame.at(tree, self.node);
        let shown = menus(tree, self.node, size);
        if shown.is_empty() {
            return false;
        }
        let height = row_height(tree, self.node);
        let from =
            |m: &Menu| Vec2::new(pointer.x - corner.x - m.at.x, pointer.y - corner.y - m.at.y);
        // The last one is over the others.
        // A title of a bar under the pointer.
        let local = Vec2::new(pointer.x - corner.x, pointer.y - corner.y);
        let title = bar_titles(tree, self.node)
            .into_iter()
            .find(|t| {
                local.y >= 0.0 && local.y < size.y && local.x >= t.x && local.x < t.x + t.width
            })
            .map(|t| t.menu);
        let shown_now = shown.first().map(|m| m.node);
        if let Some(menu) = title.filter(|m| row_count(tree, *m) > 0) {
            let moved = self.pointer != pointer;
            let hover =
                moved && tree.property(self.node, "switch_on_hover") != Some(&Variant::Bool(false));
            self.pointer = pointer;
            if Some(menu) != shown_now && (hover || frame.input.went_down(CLICK)) {
                self.switch(tree, menu, size);
            } else if Some(menu) == shown_now && frame.input.went_down(CLICK) {
                close(tree, self.node);
                return false;
            }
            return true;
        }
        let under = shown.iter().rev().find(|m| {
            let p = from(m);
            p.x >= 0.0 && p.y >= 0.0 && p.x < m.width() && p.y < m.scroll.view.y
        });
        let row = under.and_then(|m| {
            let p = from(m);
            let inside = p.x < m.scroll.view.x;
            inside.then_some((m.node, ((p.y + m.scroll.offset.y) / height) as usize))
        });
        if self.pointer != pointer {
            self.pointer = pointer;
            match row.filter(|(menu, row)| choice_enabled(tree, *menu, *row)) {
                Some((menu, row)) => self.come(tree, &shown, menu, row),
                None => self.rest = None,
            }
        }
        if let Some((menu, row, age)) = self.rest {
            let age = age + frame.dt;
            self.rest = Some((menu, row, age));
            if age >= delay(tree, menu) {
                self.unfold(tree, menu, row, size);
                self.rest = None;
            }
        }
        if frame.input.went_down(CLICK) {
            if let Some((menu, row)) = row {
                if self.unfold(tree, menu, row, size).is_some() {
                    self.rest = None;
                    return true;
                }
                return !self.pick(tree, menu, row, out);
            }
            let Some((m, p)) = under
                .map(|m| (m, from(m)))
                .filter(|(m, p)| bar_at(&m.scroll, *p).is_some())
            else {
                close(tree, self.node);
                return false;
            };
            let (start, length) = m.scroll.thumb(true);
            let on_thumb = p.y >= start && p.y < start + length;
            let into = if on_thumb { p.y - start } else { length / 2.0 };
            self.bar = Some((m.node, into));
        } else if !frame.input.held(CLICK) {
            self.bar = None;
        }
        let dragged = self
            .bar
            .and_then(|(node, into)| Some((shown.iter().find(|m| m.node == node)?, into)));
        let moved = match (dragged, under) {
            (Some((m, into)), _) => Some((m, m.scroll.offset_for(true, from(m).y - into))),
            (None, Some(m)) => {
                let to = m.scroll.offset.y + frame.wheel.y;
                Some((m, to.clamp(0.0, m.scroll.most().y)))
            }
            (None, None) => None,
        };
        if let Some((m, to)) = moved.filter(|(m, to)| *to != m.scroll.offset.y) {
            // Its submenu would lose its row.
            fold(tree, m.node);
            let _ = tree.set_property(m.node, "popup_scroll", Variant::Int(to.round() as i64));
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
        for k in keys {
            self.rest = None;
            // The game or the mouse may have closed it.
            let shown = menus(tree, self.node, size);
            let place = shown.iter().position(|m| m.node == self.active);
            let place = place.unwrap_or_else(|| {
                self.active = shown.first().map_or(self.node, |m| m.node);
                0
            });
            let menu = self.active;
            let before = place.checked_sub(1).and_then(|i| shown.get(i));
            let rows = row_count(tree, menu);
            let at = get(tree, menu, "popup_row");
            let on = |r: &usize| choice_enabled(tree, menu, *r);
            // At the top of a bar the arrows go from title to title.
            let deeper = at.and_then(|at| submenu(tree, menu, at)).is_some();
            let step = match *k {
                "ArrowLeft" if place == 0 => Some(bar_titles(tree, self.node).len().max(1) - 1),
                "ArrowRight" if place == 0 && !deeper => Some(1),
                _ => None,
            };
            if let Some(next) = step.and_then(|s| self.neighbour(tree, menu, s)) {
                self.switch(tree, next, size);
                let count = row_count(tree, next);
                if let Some(row) = (0..count).find(|r| choice_enabled(tree, next, *r)) {
                    self.mark(tree, next, row, size);
                }
                continue;
            }
            let to = match *k {
                "ArrowDown" => (at.map_or(0, |r| r.saturating_add(1))..rows).find(on),
                "ArrowUp" => (0..at.unwrap_or(rows).min(rows)).rev().find(on),
                "Home" => (0..rows).find(on),
                "End" => (0..rows).rev().find(on),
                "ArrowRight" | "Enter" | "Space" => {
                    let Some(at) = at else { continue };
                    if let Some(sub) = self.unfold(tree, menu, at, size) {
                        self.active = sub;
                        let count = row_count(tree, sub);
                        if let Some(row) = (0..count).find(|r| choice_enabled(tree, sub, *r)) {
                            self.mark(tree, sub, row, size);
                        }
                    } else if *k != "ArrowRight" && self.pick(tree, menu, at, out) {
                        return false;
                    }
                    None
                }
                "ArrowLeft" | "Escape" if before.is_some() => {
                    self.active = before.map_or(self.node, |m| m.node);
                    fold(tree, self.active);
                    None
                }
                "Escape" | "Tab" => {
                    close(tree, self.node);
                    return false;
                }
                _ => None,
            };
            if let Some(row) = to {
                fold(tree, menu);
                self.mark(tree, menu, row, size);
            }
        }
        true
    }
}
