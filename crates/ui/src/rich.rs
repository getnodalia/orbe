// SPDX-License-Identifier: MIT
//! The marks of a `RichTextLabel`: the BBCode tags `[b]`, `[i]`, `[u]`, `[s]`, `[color]`,
//! `[center]`, `[right]`, `[url]` and `[br]`. A tag that is not one of them stays in the text as written.

use crate::text::{wrap, Wrap, MAX_WRAP_CHARS};
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Vec2};
use orbe_scene::{Node, SceneTree};
use std::collections::HashMap;

/// The most links one text keeps.
const MAX_LINKS: usize = 256;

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
    /// The entry of [`Rich::links`] a click on it gives.
    pub link: Option<u16>,
}

/// The text of a label with the look of each of its characters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rich {
    /// The characters shown, tags gone.
    pub text: String,
    /// One look for each character of `text`.
    pub looks: Vec<Look>,
    /// What each link gives when it is clicked.
    pub links: Vec<String>,
}

/// Where one line of a wrapped text goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// How far right it starts.
    pub x: f32,
    /// Its first character in the text.
    pub start: usize,
    /// How many characters it has.
    pub len: usize,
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
        out.name_links();
        out
    }

    /// A `[url]` without a value gives the words it encloses.
    fn name_links(&mut self) {
        let mut words = vec![String::new(); self.links.len()];
        for (c, look) in self.text.chars().zip(&self.looks) {
            if let Some(word) = look.link.and_then(|l| words.get_mut(usize::from(l))) {
                word.push(c);
            }
        }
        for (link, word) in self.links.iter_mut().zip(words) {
            if link.is_empty() {
                *link = word;
            }
        }
    }

    /// The text of the `RichTextLabel` `h`, translated, with its marks when `bbcode_enabled`.
    pub fn read(tree: &SceneTree, h: Handle<Node>) -> Rich {
        let own = match tree.property(h, "text") {
            Some(Variant::Str(s)) => s.as_str(),
            _ => "",
        };
        let source = tree.said(h, own);
        match tree.property(h, "bbcode_enabled") {
            Some(Variant::Bool(true)) => Rich::parse(source),
            _ => Rich::plain(source),
        }
    }

    /// Where the lines go in a box `width` wide. `align` is that of the lines no tag aligns.
    pub fn place(
        &self,
        width: f32,
        mode: Wrap,
        align: i64,
        advance: &dyn Fn(char) -> f32,
    ) -> Vec<Line> {
        let characters: Vec<char> = self.text.chars().collect();
        let mut lines = Vec::new();
        // Where the next line starts in the text; wrapping drops spaces and newlines.
        let mut at = 0;
        for line in wrap(&self.text, width, mode, advance) {
            let line: Vec<char> = line.chars().collect();
            while at < characters.len()
                && !characters.get(at..).is_some_and(|r| r.starts_with(&line))
            {
                at += 1;
            }
            let wide: f32 = line.iter().map(|c| advance(*c)).sum();
            let side = self
                .looks
                .iter()
                .skip(at)
                .take(line.len())
                .find_map(|l| l.align)
                .map_or(align, i64::from);
            let x = match side {
                1 => (width - wide) / 2.0,
                2 => width - wide,
                _ => 0.0,
            };
            lines.push(Line {
                x,
                start: at,
                len: line.len(),
            });
            at += line.len();
        }
        lines
    }
}

/// How many characters of the `length` of a label show yet, as when it is typed out.
pub fn shown_characters(tree: &SceneTree, h: Handle<Node>, length: usize) -> Option<usize> {
    match tree.property(h, "visible_characters") {
        Some(Variant::Int(n)) => usize::try_from(*n).ok(),
        _ => match tree.property(h, "visible_ratio") {
            Some(Variant::Float(r)) if *r < 1.0 => Some((r.max(0.0) * length as f64) as usize),
            _ => None,
        },
    }
}

/// What the link at `point`, from the corner of the `RichTextLabel` `h` of `size`, gives.
/// `measure` gives the width of each character of a text in the label's font.
pub fn link_at(
    tree: &SceneTree,
    h: Handle<Node>,
    size: Vec2,
    point: Vec2,
    measure: &dyn Fn(&str) -> Vec<f32>,
) -> Option<String> {
    let mut rich = Rich::read(tree, h);
    let fit = matches!(tree.property(h, "fit_content"), Some(Variant::Bool(true)));
    let below = point.y >= size.y && !fit;
    if rich.links.is_empty() || point.x < 0.0 || point.y < 0.0 || below {
        return None;
    }
    let widths: HashMap<char, f32> = rich.text.chars().zip(measure(&rich.text)).collect();
    let advance = |c: char| widths.get(&c).copied().unwrap_or(0.0);
    let mode = match tree.property(h, "autowrap_mode") {
        None => Wrap::WordSmart,
        value => Wrap::from_value(value),
    };
    let align = match tree.property(h, "horizontal_alignment") {
        Some(Variant::Int(n)) => *n,
        _ => 0,
    };
    let lines = rich.place(size.x, mode, align, &advance);
    let shown = shown_characters(tree, h, rich.looks.len()).unwrap_or(rich.looks.len());
    let band = crate::font_size(tree, h) * 1.25;
    let line = lines.get((point.y / band) as usize)?;
    let mut x = line.x;
    for (i, c) in rich
        .text
        .chars()
        .enumerate()
        .skip(line.start)
        .take(line.len)
    {
        let wide = advance(c);
        if point.x >= x && point.x < x + wide {
            let link = rich.looks.get(i).filter(|_| i < shown)?.link?;
            return rich.links.get_mut(usize::from(link)).map(std::mem::take);
        }
        x += wide;
    }
    None
}

/// Does what `tag` says, or says it is not a tag.
fn apply(tag: &str, look: Look, open: &mut Vec<(String, Look)>, out: &mut Rich) -> bool {
    // A web address is longer than any other tag.
    let most = if tag.starts_with("url=") { 2048 } else { 64 };
    if tag.len() > most {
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
        "url" => {
            next.link = u16::try_from(out.links.len())
                .ok()
                .filter(|_| out.links.len() < MAX_LINKS);
            if next.link.is_some() {
                out.links.push(value.trim_matches(['"', '\'']).to_string());
            }
        }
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
    fn a_link_gives_its_value_or_its_words() {
        let long = format!("https://example.org/{}", "a".repeat(100));
        let rich = Rich::parse(&format!(
            "x [url]map[/url] [url={long}]b[/url][url=\"q\"]c[/url]"
        ));
        assert_eq!(rich.text, "x map bc");
        assert_eq!(rich.links, ["map".to_string(), long, "q".to_string()]);
        assert_eq!(rich.looks.get(2).unwrap().link, Some(0));
        assert_eq!(rich.looks.first().unwrap().link, None);
        let many = Rich::parse(&"[url]a[/url]".repeat(MAX_LINKS + 5));
        assert_eq!(many.links.len(), MAX_LINKS);
    }

    #[test]
    fn a_link_is_found_where_it_is_drawn() {
        let mut tree = SceneTree::new("Root", "Node").unwrap();
        let h = tree
            .add_child(tree.root(), "Text", "RichTextLabel")
            .unwrap();
        tree.set_property(h, "bbcode_enabled", Variant::Bool(true))
            .unwrap();
        let text = "ab\n[center][url=go]cd[/url][/center]";
        tree.set_property(h, "text", Variant::from(text)).unwrap();
        tree.set_property(h, "font_size", Variant::Int(16)).unwrap();
        let measure = |text: &str| vec![10.0; text.chars().count()];
        let size = Vec2::new(100.0, 100.0);
        let at = |x, y| link_at(&tree, h, size, Vec2::new(x, y), &measure);
        assert_eq!(at(45.0, 25.0).as_deref(), Some("go"));
        assert_eq!(at(59.0, 25.0).as_deref(), Some("go"));
        assert_eq!(at(39.0, 25.0), None);
        assert_eq!(at(45.0, 5.0), None);
        assert_eq!(at(45.0, 45.0), None);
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
