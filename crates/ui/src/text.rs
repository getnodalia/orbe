// SPDX-License-Identifier: MIT
//! Breaking a label's text into lines that fit a width.

use orbe_core::Variant;

/// Most characters of a label that are laid out.
pub const MAX_WRAP_CHARS: usize = 2048;

/// How a `Label` breaks lines, from its `autowrap_mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrap {
    /// Only at the newlines in the text.
    Off,
    /// Between any two characters.
    Arbitrary,
    /// Between words; a word wider than the box stays whole.
    Word,
    /// Between words, and inside a word that does not fit on a line by itself.
    WordSmart,
}

impl Wrap {
    /// The mode a stored `autowrap_mode` names.
    pub fn from_value(value: Option<&Variant>) -> Wrap {
        match value {
            Some(Variant::Int(1)) => Wrap::Arbitrary,
            Some(Variant::Int(2)) => Wrap::Word,
            Some(Variant::Int(3)) => Wrap::WordSmart,
            _ => Wrap::Off,
        }
    }
}

/// The lines of `text` when no line may be wider than `width`, `advance` giving each character's
/// width. Every line holds at least one character, and a width that is not positive wraps nothing.
pub fn wrap(text: &str, width: f32, mode: Wrap, advance: &dyn Fn(char) -> f32) -> Vec<String> {
    let text: String = text.chars().take(MAX_WRAP_CHARS).collect();
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        if mode == Wrap::Off || !(width > 0.0 && width.is_finite()) {
            lines.push(paragraph.to_string());
        } else {
            wrap_paragraph(paragraph, width, mode, advance, &mut lines);
        }
    }
    lines
}

fn wrap_paragraph(
    paragraph: &str,
    width: f32,
    mode: Wrap,
    advance: &dyn Fn(char) -> f32,
    lines: &mut Vec<String>,
) {
    // A hair of slack, so text measured to fit exactly is not broken by rounding.
    let room = width + 0.01;
    let measure = |s: &str| s.chars().map(advance).sum::<f32>();
    let mut line = String::new();
    let mut used = 0.0f32;
    if mode == Wrap::Arbitrary {
        for c in paragraph.chars() {
            let w = advance(c);
            if !line.is_empty() && used + w > room {
                lines.push(std::mem::take(&mut line));
                used = 0.0;
            }
            line.push(c);
            used += w;
        }
        lines.push(line);
        return;
    }
    for word in paragraph.split(' ') {
        let w = measure(word);
        let space = if line.is_empty() { 0.0 } else { advance(' ') };
        if !line.is_empty() && used + space + w > room {
            lines.push(std::mem::take(&mut line));
            used = 0.0;
        } else if !line.is_empty() {
            line.push(' ');
            used += space;
        }
        if mode == Wrap::WordSmart && w > room {
            for c in word.chars() {
                let a = advance(c);
                if !line.is_empty() && used + a > room {
                    lines.push(std::mem::take(&mut line));
                    used = 0.0;
                }
                line.push(c);
                used += a;
            }
        } else {
            line.push_str(word);
            used += w;
        }
    }
    lines.push(line);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str, width: f32, mode: Wrap) -> Vec<String> {
        wrap(text, width, mode, &|_| 1.0)
    }

    #[test]
    fn words_move_to_the_next_line_whole() {
        assert_eq!(
            lines("one two three", 7.0, Wrap::Word),
            ["one two", "three"]
        );
        assert_eq!(lines("a\nbb cc", 2.0, Wrap::Word), ["a", "bb", "cc"]);
    }

    #[test]
    fn a_long_word_is_broken_only_by_the_smart_mode() {
        assert_eq!(lines("hi abcdefg", 3.0, Wrap::Word), ["hi", "abcdefg"]);
        assert_eq!(
            lines("hi abcdefg", 3.0, Wrap::WordSmart),
            ["hi", "abc", "def", "g"]
        );
        assert_eq!(lines("abcde", 2.0, Wrap::Arbitrary), ["ab", "cd", "e"]);
    }

    #[test]
    fn hostile_widths_and_text_are_bounded() {
        assert_eq!(lines("abc", 0.0, Wrap::Arbitrary), ["abc"]);
        assert_eq!(lines("abc", f32::NAN, Wrap::Word), ["abc"]);
        assert_eq!(lines("abc", 0.5, Wrap::Arbitrary), ["a", "b", "c"]);
        let long = "x".repeat(MAX_WRAP_CHARS * 3);
        assert_eq!(lines(&long, 1.0, Wrap::Arbitrary).len(), MAX_WRAP_CHARS);
    }
}
