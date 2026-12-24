// SPDX-License-Identifier: MIT
//! The marks of a `RichTextLabel`: the BBCode tags `[b]`, `[i]`, `[u]`, `[s]`, `[color]`,
//! `[center]`, `[right]` and `[br]`. A tag that is not one of them stays in the text as written.

use crate::text::MAX_WRAP_CHARS;
use orbe_math::Color;

/// How a run of characters looks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// Drawn heavier.
    pub bold: bool,
    /// Slanted.
    pub italic: bool,
    /// With a line under it.
    pub underline: bool,
    /// With a line through it.
    pub strike: bool,
    /// Its own colour, in linear light, or the label's.
    pub color: Option<Color>,
    /// Where its line goes: 0 left, 1 centre, 2 right, when a tag says so.
    pub align: Option<u8>,
}

/// The text of a label with the look of each of its characters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rich {
    /// The characters shown, tags gone.
    pub text: String,
    /// One look for each character of `text`.
    pub looks: Vec<Look>,
}

impl Rich {
    fn push(&mut self, c: char, look: Look) {
        if self.looks.len() < MAX_WRAP_CHARS {
            self.text.push(c);
            self.looks.push(look);
        }
    }

    /// Text without marks.
    pub fn plain(text: &str) -> Rich {
        let mut out = Rich::default();
        for c in text.chars().take(MAX_WRAP_CHARS) {
            out.push(c, Look::default());
        }
        out
    }

    /// Reads the BBCode of `source`.
    pub fn parse(source: &str) -> Rich {
        let mut out = Rich::default();
        // The tags open, the innermost last, with the look each one gave.
        let mut open: Vec<(String, Look)> = Vec::new();
        let mut rest = source;
        while let Some(c) = rest.chars().next() {
            if out.looks.len() >= MAX_WRAP_CHARS {
                break;
            }
            let look = open.last().map_or_else(Look::default, |(_, l)| *l);
            if c == '[' {
                if let Some((tag, after)) = rest.strip_prefix('[').and_then(|s| s.split_once(']')) {
                    if apply(tag, look, &mut open, &mut out) {
                        rest = after;
                        continue;
                    }
                }
            }
            out.push(c, look);
            rest = rest.get(c.len_utf8()..).unwrap_or("");
        }
        out
    }
}

/// Does what `tag` says, or says it is not a tag.
fn apply(tag: &str, look: Look, open: &mut Vec<(String, Look)>, out: &mut Rich) -> bool {
    if tag.len() > 64 {
        return false;
    }
    if let Some(name) = tag.strip_prefix('/') {
        // Closes the innermost tag of that name and those inside it.
        let Some(at) = open.iter().rposition(|(n, _)| n == name) else {
            return false;
        };
        open.truncate(at);
        return true;
    }
    let (name, value) = tag.split_once('=').map_or((tag, ""), |(n, v)| (n, v));
    let mut next = look;
    match name {
        "br" if value.is_empty() => {
            out.push('\n', look);
            return true;
        }
        "b" => next.bold = true,
        "i" => next.italic = true,
        "u" => next.underline = true,
        "s" => next.strike = true,
        "left" => next.align = Some(0),
        "center" => next.align = Some(1),
        "right" => next.align = Some(2),
        "color" => match named(value) {
            Some(c) => next.color = Some(c.to_linear()),
            None => return false,
        },
        _ => return false,
    }
    // Tags that are never closed are kept to a bound.
    if open.len() < 64 {
        open.push((name.to_string(), next));
    }
    true
}

/// A colour by its name or as `#rrggbb`.
fn named(value: &str) -> Option<Color> {
    let hex = match value.trim().to_ascii_lowercase().as_str() {
        "black" => "000000",
        "white" => "ffffff",
        "red" => "ff0000",
        "green" => "00ff00",
        "blue" => "0000ff",
        "yellow" => "ffff00",
        "cyan" | "aqua" => "00ffff",
        "magenta" | "fuchsia" => "ff00ff",
        "orange" => "ffa500",
        "purple" => "a020f0",
        "pink" => "ffc0cb",
        "gray" | "grey" => "bebebe",
        _ if value.starts_with('#') => return Color::from_hex(value),
        _ => return None,
    };
    Color::from_hex(hex)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn looks(source: &str) -> (String, Vec<bool>) {
        let rich = Rich::parse(source);
        let bold = rich.looks.iter().map(|l| l.bold).collect();
        (rich.text, bold)
    }

    #[test]
    fn tags_style_what_they_enclose_and_leave_the_text() {
        let (text, bold) = looks("a[b]bc[/b]d[br]e");
        assert_eq!(text, "abcd\ne");
        assert_eq!(bold, [false, true, true, false, false, false]);
        let rich = Rich::parse("[color=red]x[u]y[/u][/color][color=#00ff00]z[/color]");
        let red = Color::new(1.0, 0.0, 0.0, 1.0);
        assert_eq!(rich.looks.first().unwrap().color, Some(red));
        assert!(rich.looks.get(1).unwrap().underline);
        assert_eq!(rich.looks.get(2).unwrap().color.unwrap().g, 1.0);
        assert_eq!(Rich::parse("[center]a[/center]").looks[0].align, Some(1));
        let slanted = Rich::parse("a[i]b[/i]");
        assert_eq!(slanted.text, "ab");
        assert!(!slanted.looks.first().unwrap().italic);
        assert!(slanted.looks.get(1).unwrap().italic);
    }

    #[test]
    fn what_is_not_a_tag_stays_as_written() {
        for text in ["[img]", "[/b]", "[color=nope]x", "1 [ 2", "[b", "[]"] {
            assert_eq!(Rich::parse(text).text, text, "{text}");
        }
        let long = "x".repeat(MAX_WRAP_CHARS + 10);
        assert_eq!(Rich::parse(&long).looks.len(), MAX_WRAP_CHARS);
        let nested = "[b]".repeat(1000);
        assert_eq!(Rich::parse(&nested).text, "");
    }
}
