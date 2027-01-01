// SPDX-License-Identifier: MIT
//! The controls that hold text being written: `LineEdit`, `SpinBox`, `TextEdit` and `CodeEdit`. What is written
//! lives in the node's properties; this reads it, applies the player's keys and pointer, and puts
//! it back so that the caret shows.

use crate::controls::{into_view, set_offset, Signal};
use crate::writing::{History, Mods, Writing};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use orbe_ui::{
    area_row_of, area_rows, area_scroll, line_height, text_caret, Row, AREA_TOP, FIELD_PADDING,
};

/// Most characters a one-line field takes, whatever its `max_length`, and a text of several lines.
const MAX_LINE: usize = 10_000;
const MAX_LINES: usize = 100_000;

/// The width of each letter of a text in a control's font.
pub type Measure<'a> = &'a dyn Fn(&SceneTree, Handle<Node>, &str) -> Vec<f32>;

/// The widths of the built-in letters.
pub(crate) fn built_in(tree: &SceneTree, h: Handle<Node>, text: &str) -> Vec<f32> {
    vec![orbe_ui::font_size(tree, h) * 0.75; text.chars().count()]
}

/// A control with text: whether it has several lines, and the room its text is shown in.
#[derive(Clone, Copy)]
pub(crate) struct Field<'a> {
    pub node: Handle<Node>,
    pub lines: bool,
    pub size: Vec2,
    pub measure: Measure<'a>,
}

fn flag(tree: &SceneTree, h: Handle<Node>, key: &str, unset: bool) -> bool {
    match tree.property(h, key) {
        Some(Variant::Bool(b)) => *b,
        _ => unset,
    }
}

fn count(tree: &SceneTree, h: Handle<Node>, key: &str) -> usize {
    match tree.property(h, key) {
        Some(Variant::Int(i)) => usize::try_from(*i).unwrap_or(0),
        _ => 0,
    }
}

fn set_count(tree: &mut SceneTree, h: Handle<Node>, key: &str, value: Option<usize>) {
    let value = value.map_or(-1, |v| i64::try_from(v).unwrap_or(i64::MAX));
    let _ = tree.set_property(h, key, Variant::Int(value));
}

/// The text of a control as it is being written.
pub(crate) fn read(tree: &SceneTree, h: Handle<Node>, lines: bool) -> Writing {
    let text: Vec<char> = match tree.property(h, "text") {
        Some(Variant::Str(s)) => s.chars().collect(),
        _ => Vec::new(),
    };
    let mut w = Writing {
        text,
        ..Writing::default()
    };
    if lines {
        let (line, column) = text_caret(tree, h);
        w.caret = w.at(line, column);
        let [start, end] = orbe_ui::area_selection(tree, h);
        let other = if (line, column) == start { end } else { start };
        w.anchor = w.at(other.0, other.1);
    } else {
        let (caret, picked) = orbe_ui::field_caret(tree, h, w.text.len());
        w.caret = caret;
        w.anchor = if caret == picked.start {
            picked.end
        } else {
            picked.start
        };
    }
    w
}

/// What the player selected in a control and may take out of it.
pub(crate) fn picked(tree: &SceneTree, h: Handle<Node>, lines: bool) -> Option<String> {
    if flag(tree, h, "secret", false) {
        return None;
    }
    Some(read(tree, h, lines).picked()).filter(|t| !t.is_empty())
}

/// Forgets what is selected in a control.
pub(crate) fn unpick(tree: &mut SceneTree, h: Handle<Node>) {
    if matches!(tree.property(h, "selection_column"), Some(Variant::Int(i)) if *i >= 0) {
        set_count(tree, h, "selection_column", None);
    }
}

/// The letters of a one-line field as they are drawn.
fn drawn(tree: &SceneTree, h: Handle<Node>, w: &Writing) -> String {
    if flag(tree, h, "secret", false) {
        let own = match tree.property(h, "secret_character") {
            Some(Variant::Str(s)) => s.chars().next(),
            _ => None,
        };
        return String::from(own.unwrap_or('•')).repeat(w.text.len());
    }
    w.text.iter().collect()
}

/// What a `CodeEdit` adds to what is written: the Tab key writes an indent, and with
/// `indent_automatic` a new line starts where the one before it did, one indent further in after
/// an opening mark.
fn indent(
    tree: &SceneTree,
    h: Handle<Node>,
    w: &Writing,
    typed: &mut Vec<char>,
    keys: &[&'static str],
    m: Mods,
) {
    let size = match tree.property(h, "indent_size") {
        Some(Variant::Int(i)) => usize::try_from(*i).unwrap_or(4).clamp(1, 16),
        _ => 4,
    };
    if keys.contains(&"Tab") && !m.shift && !m.command {
        typed.extend(std::iter::repeat_n(' ', size));
    }
    if !flag(tree, h, "indent_automatic", false) || !keys.contains(&"Enter") {
        return;
    }
    let at = w.selected().start.min(w.text.len());
    let before = w.text.get(w.line(at).start..at).unwrap_or(&[]);
    let mut lead = before.iter().take_while(|c| **c == ' ').count();
    let last = before.iter().rev().find(|c| !c.is_whitespace());
    if matches!(last, Some(':' | '{' | '[' | '(')) {
        lead += size;
    }
    if let Some(i) = typed.iter().position(|c| *c == '\n') {
        typed.splice(i + 1..i + 1, std::iter::repeat_n(' ', lead));
    }
}

/// How far into `row` the caret can be: a row that goes on in the next one ends before its last
/// character.
fn last_column(rows: &[Row], row: &Row) -> usize {
    let end = Row {
        start: row.start + row.len,
        ..*row
    };
    let goes_on = rows
        .iter()
        .any(|r| r.line == end.line && r.start == end.start && *r != *row);
    row.len.saturating_sub(usize::from(goes_on))
}

/// The place between letters nearest to `x`.
fn nearest(advances: &[f32], x: f32) -> usize {
    let mut at = 0.0;
    for (i, a) in advances.iter().enumerate() {
        if x < at + a / 2.0 {
            return i;
        }
        at += a;
    }
    advances.len()
}

impl Field<'_> {
    /// Puts back what was written. `aim` is the column the caret is kept in, which its line may
    /// not reach.
    fn store(&self, tree: &mut SceneTree, w: &Writing, aim: usize) {
        let h = self.node;
        let mut other = (0, w.anchor);
        if self.lines {
            set_count(tree, h, "caret_line", Some(w.place(w.caret).0));
            other = w.place(w.anchor);
        }
        set_count(tree, h, "caret_column", Some(aim));
        if w.selected().is_empty() || !flag(tree, h, "selecting_enabled", true) {
            unpick(tree, h);
            return;
        }
        if self.lines {
            set_count(tree, h, "selection_line", Some(other.0));
        }
        set_count(tree, h, "selection_column", Some(other.1));
    }

    /// Moves the view of the text so that the caret shows.
    fn reveal(&self, tree: &mut SceneTree, w: &Writing) {
        let (h, size) = (self.node, self.size);
        if !self.lines {
            let widths = (self.measure)(tree, h, &drawn(tree, h, w));
            let kept = orbe_ui::field_first(tree, h);
            let first = orbe_ui::shown(&widths, kept, w.caret, self.room(tree)).start;
            if first != kept {
                set_count(tree, h, "scroll_column", Some(first));
            }
            return;
        }
        let s = area_scroll(tree, h, size, self.measure);
        let height = line_height(tree, h);
        // With the room above and below, so the first and last line show it.
        let around = height + AREA_TOP * 2.0;
        let (at, column) = w.place(w.caret);
        let line = area_row_of(&area_rows(tree, h, size, self.measure), at, column);
        let offset = into_view(s.offset.y, s.view.y, line as f32 * height, around);
        if offset != s.offset.y {
            set_offset(tree, h, true, offset);
        }
        let shift = orbe_ui::area_shift(tree, h, self.before(tree, w, w.caret), s.view.x).ceil();
        if shift as usize != count(tree, h, "scroll_horizontal") {
            set_offset(tree, h, false, shift);
        }
    }

    fn room(&self, tree: &SceneTree) -> f32 {
        let cross = orbe_ui::clear_width(tree, self.node, self.size);
        (self.size.x - FIELD_PADDING * 2.0 - cross).max(0.0)
    }

    /// Whether `p` is on the cross that empties the field.
    pub fn on_cross(&self, tree: &SceneTree, p: Vec2) -> bool {
        let cross = orbe_ui::clear_width(tree, self.node, self.size);
        let end = self.size.x - FIELD_PADDING / 2.0;
        !self.lines && cross > 0.0 && p.x >= end - cross && p.x <= self.size.x
    }

    /// Takes all the text out, which can be undone.
    pub fn clear(&self, tree: &mut SceneTree, history: &mut History, out: &mut Vec<Signal>) {
        let mut w = read(tree, self.node, self.lines);
        history.open(self.node, &w);
        history.pause();
        (w.anchor, w.caret) = (0, w.text.len());
        if history.press(&mut w, "Cut", Mods::default()) {
            history.close(&w);
            self.store(tree, &w, 0);
            self.say(tree, &w, out);
            self.reveal(tree, &w);
        }
    }

    /// Writes the text into the control and tells its script.
    fn say(&self, tree: &mut SceneTree, w: &Writing, out: &mut Vec<Signal>) {
        let text = Variant::Str(w.text.iter().collect());
        let _ = tree.set_property(self.node, "text", text.clone());
        out.push(Signal {
            node: self.node,
            name: "_text_changed",
            arg: Some(text),
        });
    }

    /// How far `at` is from the start of its line.
    fn before(&self, tree: &SceneTree, w: &Writing, at: usize) -> f32 {
        let line = w.line(at).start..at.min(w.text.len());
        let text: String = w.text.get(line).unwrap_or(&[]).iter().collect();
        (self.measure)(tree, self.node, &text).iter().sum()
    }

    /// The place in the text nearest to `p`, which is measured from the control's corner. A pointer
    /// dragged out of the control takes the view with it one letter or line at a time.
    fn under(&self, tree: &SceneTree, w: &Writing, p: Vec2) -> usize {
        let h = self.node;
        if !self.lines {
            let widths = (self.measure)(tree, h, &drawn(tree, h, w));
            let first = orbe_ui::field_first(tree, h);
            let shown = orbe_ui::shown(&widths, first, w.caret, self.room(tree));
            if p.x < 0.0 {
                return shown.start.saturating_sub(1);
            }
            if p.x > self.size.x {
                return shown.end + 1;
            }
            let part = widths.get(shown.clone()).unwrap_or(&[]);
            return shown.start + nearest(part, p.x - FIELD_PADDING);
        }
        let s = area_scroll(tree, h, self.size, self.measure);
        let height = line_height(tree, h);
        let shift = orbe_ui::area_shift(tree, h, self.before(tree, w, w.caret), s.view.x);
        let y = p.y.clamp(-height, s.view.y + height);
        let at = ((y + s.offset.y - AREA_TOP) / height).max(0.0) as usize;
        let rows = area_rows(tree, h, self.size, self.measure);
        let Some(row) = rows.get(at.min(rows.len().saturating_sub(1))) else {
            return 0;
        };
        let start = w.at(row.line, row.start);
        let letters = w.text.get(start..start + row.len).unwrap_or(&[]);
        let widths = (self.measure)(tree, h, &letters.iter().collect::<String>());
        let step = orbe_ui::font_size(tree, h);
        let x = p.x.clamp(-step, s.view.x + step) - orbe_ui::gutter(tree, h);
        start + nearest(&widths, x + shift - FIELD_PADDING).min(last_column(&rows, row))
    }

    /// Answers a press at `p`, the `clicks`th in a row there: one places the caret, two select a
    /// word and three a line. Gives where a selection dragged from here starts.
    pub fn press(&self, tree: &mut SceneTree, p: Vec2, clicks: u32, shift: bool) -> Option<usize> {
        let mut w = read(tree, self.node, self.lines);
        let at = self.under(tree, &w, p);
        match clicks {
            1 => w.go(at, shift),
            2 if !flag(tree, self.node, "secret", false) => w.pick_word(at),
            _ => {
                let line = w.line(at);
                w.anchor = line.start;
                w.go(line.end, true);
            }
        }
        let anchor = w.anchor;
        self.store(tree, &w, self.column(&w));
        self.reveal(tree, &w);
        (clicks == 1).then_some(anchor)
    }

    /// Selects from `anchor` to `p`.
    pub fn drag(&self, tree: &mut SceneTree, p: Vec2, anchor: usize) {
        let mut w = read(tree, self.node, self.lines);
        let at = self.under(tree, &w, p);
        w.anchor = anchor.min(w.text.len());
        w.go(at, true);
        self.store(tree, &w, self.column(&w));
        self.reveal(tree, &w);
    }

    /// Selects the whole text.
    pub fn pick_all(&self, tree: &mut SceneTree) {
        let mut w = read(tree, self.node, self.lines);
        w.anchor = 0;
        w.go(w.text.len(), true);
        self.store(tree, &w, self.column(&w));
        self.reveal(tree, &w);
    }

    fn column(&self, w: &Writing) -> usize {
        if self.lines {
            w.place(w.caret).1
        } else {
            w.caret
        }
    }

    /// Types into the text and applies the keys that edit it, select or move the caret.
    pub fn edit(
        &self,
        tree: &mut SceneTree,
        typed: &str,
        keys: &[&'static str],
        mut m: Mods,
        history: &mut History,
        out: &mut Vec<Signal>,
    ) {
        let h = self.node;
        if typed.is_empty() && keys.is_empty() {
            return;
        }
        let writes = flag(tree, h, "editable", true);
        // Where its words end is not for others to see.
        let secret = flag(tree, h, "secret", false);
        let mut w = read(tree, h, self.lines);
        history.open(h, &w);
        // The column up and down aim for, which a short line may not reach.
        let mut aim = if self.lines {
            count(tree, h, "caret_column")
        } else {
            w.caret
        };
        let most = match count(tree, h, "max_length") {
            _ if self.lines => MAX_LINES,
            0 => MAX_LINE,
            n => n.min(MAX_LINE),
        };
        let mut changed = false;
        let entered = keys.iter().filter(|k| **k == "Enter").map(|_| '\n');
        let mut typed: Vec<char> = typed
            .chars()
            .chain(entered)
            .filter(|c| !c.is_control() || self.lines && *c == '\n')
            .collect();
        if tree.node(h).is_some_and(|n| n.kind() == "CodeEdit") {
            indent(tree, h, &w, &mut typed, keys, m);
        }
        if writes && history.write(&mut w, &typed, most) {
            changed = true;
            aim = self.column(&w);
        }
        for k in keys {
            if self.lines && self.climb(tree, &mut w, &mut aim, k, m) {
                history.pause();
                continue;
            }
            if secret && m.word {
                m.word = false;
                m.ends = true;
            }
            if w.travel(k, m) {
                history.pause();
            } else if writes {
                if secret && m.ends && w.selected().is_empty() {
                    // A whole side goes, as with one word.
                    match *k {
                        "Backspace" => w.anchor = 0,
                        "Delete" => w.anchor = w.text.len(),
                        _ => {}
                    }
                }
                if !history.press(&mut w, k, m) {
                    continue;
                }
                changed = true;
            } else {
                continue;
            }
            aim = self.column(&w);
        }
        history.close(&w);
        self.store(tree, &w, aim);
        if changed {
            self.say(tree, &w, out);
        }
        self.reveal(tree, &w);
        if !self.lines && keys.contains(&"Enter") {
            out.push(Signal {
                node: h,
                name: "_text_submitted",
                arg: Some(Variant::Str(w.text.iter().collect())),
            });
        }
    }

    /// Moves the caret up and down, by a line or by what shows. `false` when `key` does not.
    fn climb(
        &self,
        tree: &SceneTree,
        w: &mut Writing,
        aim: &mut usize,
        key: &str,
        m: Mods,
    ) -> bool {
        let page = (self.size.y / line_height(tree, self.node))
            .floor()
            .max(1.0) as usize;
        let (up, by) = match key {
            "ArrowUp" => (true, 1),
            "ArrowDown" => (false, 1),
            "PageUp" => (true, page),
            "PageDown" => (false, page),
            _ => return false,
        };
        let (line, column) = w.place(w.caret);
        if orbe_ui::area_wraps(tree, self.node) {
            // Up and down go by the rows on screen, keeping how far into one the caret is.
            let rows = area_rows(tree, self.node, self.size, self.measure);
            let from = area_row_of(&rows, line, column);
            let to = if up {
                from.saturating_sub(by)
            } else {
                (from + by).min(rows.len().saturating_sub(1))
            };
            if let (Some(a), Some(b)) = (rows.get(from), rows.get(to)) {
                *aim = if to != from {
                    b.start + (column - a.start).min(last_column(&rows, b))
                } else if up {
                    0
                } else {
                    w.line(w.caret).len()
                };
                w.go(w.at(b.line, *aim), m.shift);
                return true;
            }
        }
        let last = w.place(w.text.len()).0;
        let to = if up {
            line.saturating_sub(by)
        } else {
            (line + by).min(last)
        };
        // At the first and last line they go to the start and the end.
        if to == line {
            *aim = if up { 0 } else { w.line(w.caret).len() };
        }
        w.go(w.at(to, *aim), m.shift);
        true
    }
}
