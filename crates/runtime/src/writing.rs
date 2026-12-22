// SPDX-License-Identifier: MIT
//! Writing: a text with a caret and a selection, the keys that move and edit it, and its history.
//! The controls that hold text (`LineEdit`, `SpinBox`, `TextEdit`) all work through it.

use orbe_core::Handle;
use orbe_scene::Node;

/// Most steps that can be undone, and most characters they may keep between them.
const STEPS: usize = 200;
const KEPT: usize = 2_000_000;

/// The keys held together with the one that acts.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Mods {
    /// The selection grows instead of going away.
    pub shift: bool,
    /// Movement and erasing go word by word.
    pub word: bool,
    /// Letters are commands.
    pub command: bool,
    /// Left and right go to the ends of the line.
    pub ends: bool,
}

/// What an edit was, to join a run of the same into one step.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Edit {
    Typed { space: bool },
    Erased,
}

/// A text being written. `caret` and `anchor` count characters; what is between them is selected.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Writing {
    pub text: Vec<char>,
    pub caret: usize,
    pub anchor: usize,
}

/// Letters, signs and blanks, so a word ends where they change.
fn class(c: char) -> u8 {
    if c.is_alphanumeric() || c == '_' {
        2
    } else if c.is_whitespace() {
        0
    } else {
        1
    }
}

impl Writing {
    /// The selected characters.
    pub fn selected(&self) -> std::ops::Range<usize> {
        let end = self.text.len();
        self.caret.min(self.anchor).min(end)..self.caret.max(self.anchor).min(end)
    }

    /// The selected text.
    pub fn picked(&self) -> String {
        self.text
            .get(self.selected())
            .unwrap_or(&[])
            .iter()
            .collect()
    }

    /// Moves the caret to `at`; the selection grows with it when `keep`.
    pub fn go(&mut self, at: usize, keep: bool) {
        self.caret = at.min(self.text.len());
        if !keep {
            self.anchor = self.caret;
        }
    }

    /// Takes away `gone` and leaves the caret there.
    fn cut(&mut self, gone: std::ops::Range<usize>) -> bool {
        let end = gone.end.min(self.text.len());
        let start = gone.start.min(end);
        self.text.drain(start..end);
        self.go(start, false);
        start < end
    }

    fn put(&mut self, c: char) {
        let at = self.caret.min(self.text.len());
        self.text.insert(at, c);
        self.go(at + 1, false);
    }

    /// Where the word before `at` starts.
    fn word_before(&self, at: usize) -> usize {
        let kind = |i: usize| {
            i.checked_sub(1)
                .and_then(|i| self.text.get(i))
                .map(|c| class(*c))
        };
        let mut i = at.min(self.text.len());
        while kind(i) == Some(0) {
            i -= 1;
        }
        let word = kind(i);
        while word.is_some() && kind(i) == word {
            i -= 1;
        }
        i
    }

    /// Where the word after `at` ends, with the blanks behind it.
    fn word_after(&self, at: usize) -> usize {
        let kind = |i: usize| self.text.get(i).map(|c| class(*c));
        let mut i = at;
        let word = kind(i);
        while word.is_some() && kind(i) == word {
            i += 1;
        }
        while kind(i) == Some(0) {
            i += 1;
        }
        i.min(self.text.len())
    }

    /// Selects the run of letters, signs or blanks at `at`, inside its line.
    pub fn pick_word(&mut self, at: usize) {
        let line = self.line(at);
        let kind = |i: usize| {
            let c = self.text.get(i).filter(|_| line.contains(&i));
            c.map(|c| class(*c))
        };
        // After the last letter of a line, the word is the one before.
        let at = if kind(at).is_none() && at > line.start {
            at - 1
        } else {
            at
        };
        let word = kind(at);
        let (mut start, mut end) = (at, at);
        while word.is_some() && start.checked_sub(1).and_then(kind) == word {
            start -= 1;
        }
        while word.is_some() && kind(end) == word {
            end += 1;
        }
        self.anchor = start;
        self.go(end, true);
    }

    /// The characters of the line `at` is in, without the break that ends it.
    pub fn line(&self, at: usize) -> std::ops::Range<usize> {
        let at = at.min(self.text.len());
        let before = self.text.iter().take(at);
        let start = before.rev().position(|c| *c == '\n').map_or(0, |i| at - i);
        let rest = self.text.iter().skip(at);
        let end = rest
            .clone()
            .position(|c| *c == '\n')
            .map_or(self.text.len(), |i| at + i);
        start..end
    }

    /// The line and column of `at`.
    pub fn place(&self, at: usize) -> (usize, usize) {
        let line = self.text.iter().take(at).filter(|c| **c == '\n').count();
        (line, at.min(self.text.len()) - self.line(at).start)
    }

    /// The character at a line and column, or the nearest there is.
    pub fn at(&self, line: usize, column: usize) -> usize {
        let start = if line == 0 {
            0
        } else {
            let mut breaks = self.text.iter().enumerate().filter(|(_, c)| **c == '\n');
            match breaks.nth(line - 1) {
                Some((i, _)) => i + 1,
                None => self.line(self.text.len()).start,
            }
        };
        start.saturating_add(column).min(self.line(start).end)
    }

    /// Applies a key that moves the caret or selects. `false` when it is not one of them.
    pub fn travel(&mut self, key: &str, m: Mods) -> bool {
        let (all, line) = (self.selected(), self.line(self.caret));
        let to = match key {
            "ArrowLeft" if m.ends => line.start,
            "ArrowRight" if m.ends => line.end,
            "ArrowLeft" if m.word => self.word_before(self.caret),
            "ArrowRight" if m.word => self.word_after(self.caret),
            // Without shift a selection closes at the side the arrow points to.
            "ArrowLeft" if !m.shift && !all.is_empty() => all.start,
            "ArrowRight" if !m.shift && !all.is_empty() => all.end,
            "ArrowLeft" => self.caret.saturating_sub(1),
            "ArrowRight" => self.caret + 1,
            "Home" if m.command => 0,
            "End" if m.command => self.text.len(),
            "Home" => line.start,
            "End" => line.end,
            "A" if m.command => {
                self.anchor = 0;
                self.go(self.text.len(), true);
                return true;
            }
            _ => return false,
        };
        self.go(to, m.shift);
        true
    }
}

/// The steps back and forward of the text written last.
#[derive(Debug, Default)]
pub(crate) struct History {
    node: Option<Handle<Node>>,
    /// The text as the last step left it; when it is another, a script changed it.
    now: Vec<char>,
    past: Vec<Writing>,
    future: Vec<Writing>,
    run: Option<Edit>,
}

impl History {
    /// Starts over unless `w` is the text of `node` as it was left.
    pub fn open(&mut self, node: Handle<Node>, w: &Writing) {
        if self.node != Some(node) || self.now != w.text {
            *self = History {
                node: Some(node),
                now: w.text.clone(),
                ..History::default()
            };
        }
    }

    /// Remembers how the text was left.
    pub fn close(&mut self, w: &Writing) {
        if self.now != w.text {
            self.now.clone_from(&w.text);
        }
    }

    /// Ends the run being joined: what comes next is a step of its own.
    pub fn pause(&mut self) {
        self.run = None;
    }

    fn mark(&mut self, w: &Writing, edit: Option<Edit>) {
        let joins = match (self.run, edit) {
            // A word after a blank is a new step.
            (Some(Edit::Typed { space: was }), Some(Edit::Typed { space })) => space || !was,
            (Some(Edit::Erased), Some(Edit::Erased)) => true,
            _ => false,
        };
        self.run = edit;
        self.future.clear();
        if joins {
            return;
        }
        self.past.push(w.clone());
        let mut kept: usize = self.past.iter().map(|p| p.text.len()).sum();
        let mut old = 0;
        while self.past.len() - old > STEPS || (kept > KEPT && self.past.len() - old > 1) {
            kept -= self.past.get(old).map_or(0, |p| p.text.len());
            old += 1;
        }
        self.past.drain(..old);
    }

    /// Types `typed` in place of the selection, up to `most` characters in all.
    pub fn write(&mut self, w: &mut Writing, typed: &[char], most: usize) -> bool {
        let gone = w.selected();
        let left = w.text.len() - gone.len();
        let room = most.saturating_sub(left);
        let Some(first) = typed.first().filter(|_| room > 0) else {
            return false;
        };
        let one = typed.len() == 1 && gone.is_empty() && *first != '\n';
        let edit = Edit::Typed {
            space: first.is_whitespace(),
        };
        self.mark(w, one.then_some(edit));
        w.cut(gone);
        for c in typed.iter().take(room) {
            w.put(*c);
        }
        true
    }

    /// Applies a key that erases, undoes or does again. `true` when the text changed.
    pub fn press(&mut self, w: &mut Writing, key: &str, m: Mods) -> bool {
        match key {
            "Backspace" | "Delete" | "Cut" => {
                let mut gone = w.selected();
                let picked = !gone.is_empty();
                if !picked {
                    gone = match key {
                        "Backspace" if m.word => w.word_before(w.caret)..w.caret,
                        "Backspace" => w.caret.saturating_sub(1)..w.caret,
                        "Delete" if m.word => w.caret..w.word_after(w.caret),
                        "Delete" => w.caret..(w.caret + 1).min(w.text.len()),
                        _ => return false,
                    };
                }
                if gone.is_empty() {
                    return false;
                }
                self.mark(w, (!picked && !m.word).then_some(Edit::Erased));
                w.cut(gone)
            }
            "Z" | "Y" if m.command => {
                let again = key == "Y" || m.shift;
                let (from, to) = if again {
                    (&mut self.future, &mut self.past)
                } else {
                    (&mut self.past, &mut self.future)
                };
                let Some(step) = from.pop() else { return false };
                to.push(std::mem::replace(w, step));
                self.run = None;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn writing(text: &str, anchor: usize, caret: usize) -> Writing {
        Writing {
            text: text.chars().collect(),
            caret,
            anchor,
        }
    }

    const WORD: Mods = Mods {
        shift: false,
        word: true,
        command: true,
        ends: false,
    };

    #[test]
    fn a_word_ends_where_letters_signs_and_blanks_change() {
        let mut w = writing("uno, dós_3  x", 0, 0);
        let mut stops = Vec::new();
        for _ in 0..5 {
            w.travel("ArrowRight", WORD);
            stops.push(w.caret);
        }
        assert_eq!(stops, [3, 5, 12, 13, 13]);
        stops.clear();
        for _ in 0..5 {
            w.travel("ArrowLeft", WORD);
            stops.push(w.caret);
        }
        assert_eq!(stops, [12, 5, 3, 0, 0]);
        w.pick_word(7);
        assert_eq!(w.picked(), "dós_3");
        w.pick_word(13);
        assert_eq!(w.picked(), "x");
        writing("", 0, 0).pick_word(0);
        let mut w = writing("ab\n\ncd", 0, 0);
        w.pick_word(2);
        assert_eq!(w.picked(), "ab");
        w.pick_word(3);
        assert_eq!(w.picked(), "");
    }

    #[test]
    fn lines_and_columns_point_at_characters() {
        let w = writing("ab\n\ncde", 0, 0);
        let places: Vec<_> = (0..=7).map(|i| w.place(i)).collect();
        assert_eq!(places[..5], [(0, 0), (0, 1), (0, 2), (1, 0), (2, 0)]);
        for (i, (line, column)) in places.iter().enumerate() {
            assert_eq!(w.at(*line, *column), i);
        }
        assert_eq!((w.at(0, 9), w.at(1, 9), w.at(9, 9)), (2, 3, 7));
    }

    #[test]
    fn a_run_of_letters_is_one_step_back() {
        let node = orbe_scene::SceneTree::new("R", "LineEdit").unwrap().root();
        let mut w = writing("", 0, 0);
        let mut h = History::default();
        h.open(node, &w);
        for c in "go on".chars() {
            assert!(h.write(&mut w, &[c], 10));
        }
        let text = |w: &Writing| w.text.iter().collect::<String>();
        assert!(h.press(&mut w, "Z", WORD));
        assert_eq!(text(&w), "go ");
        assert!(h.press(&mut w, "Z", WORD));
        assert_eq!(text(&w), "");
        assert!(!h.press(&mut w, "Z", WORD));
        assert!(h.press(&mut w, "Y", WORD) && h.press(&mut w, "Y", WORD));
        assert_eq!((text(&w), w.caret), ("go on".into(), 5));
        // A new edit leaves nothing to do again.
        h.press(&mut w, "Z", WORD);
        h.write(&mut w, &['!'], 10);
        assert!(!h.press(&mut w, "Y", WORD));
        // No more is taken than fits, even over a selection.
        w.travel("A", WORD);
        assert!(h.write(&mut w, &['x'; 30], 10));
        assert_eq!(w.text.len(), 10);
        assert!(!h.write(&mut w, &['x'], 10));
        // The history has an end.
        for _ in 0..STEPS * 3 {
            h.write(&mut w, &['a', 'b'], usize::MAX);
        }
        assert_eq!(h.past.len(), STEPS);
        let big = writing(&"a".repeat(KEPT), 0, 0);
        h.open(node, &big);
        for _ in 0..3 {
            h.mark(&big, None);
        }
        assert_eq!(h.past.len(), 1);
    }
}
