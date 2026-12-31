// SPDX-License-Identifier: MIT
//! The examples told in pixels: a surface in space is measured in metres and up is up, while a
//! scene in 2D is measured in pixels and goes down.

/// What is written before a paint's first line that works something out.
const HEAD: &str = "# In 2D: a hundred pixels for each metre, and up is less.\n";

/// The places a paint can ask for, each with the name of its form in metres.
const PLACES: [(&str, &str); 3] = [
    ("place", "own_place"),
    ("world", "world_place"),
    ("origin", "origin_place"),
];

/// Whether `c` can be part of a name.
fn in_a_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `line` with the word `from` written as `to`.
fn renamed(line: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut word = String::new();
    for c in line.chars().map(Some).chain([None]) {
        if let Some(c) = c.filter(|c| in_a_name(*c)) {
            word.push(c);
            continue;
        }
        out.push_str(if word == from { to } else { &word });
        word.clear();
        out.extend(c);
    }
    out
}

/// `source`, a paint written for a surface in space, for something drawn in 2D.
pub fn in_pixels(source: &str) -> String {
    let mut head = String::new();
    let mut lines: Vec<String> = Vec::new();
    let mut first = None;
    for line in source.lines() {
        let says = line.trim_start();
        let works = !(says.is_empty()
            || says.starts_with('#')
            || ["orbe_paint", "param ", "picture "]
                .iter()
                .any(|w| says.starts_with(w)));
        if !works {
            lines.push(line.to_owned());
            continue;
        }
        // With the comment that is over it.
        first.get_or_insert_with(|| {
            let after = lines.iter().rposition(|l| !l.starts_with('#'));
            after.map_or(0, |i| i + 1)
        });
        let mut line = line.to_owned();
        for (place, metres) in PLACES {
            let said = renamed(&line, place, metres);
            if said != line {
                let tell = format!("let {metres} = vec3({place}.x, -{place}.y, {place}.y) / 100\n");
                if !head.contains(&tell) {
                    head.push_str(&tell);
                }
                line = said;
            }
        }
        if let Some(far) = line.strip_prefix("move = ") {
            line = format!("move = ({far}) * vec3(100, -100, 0)");
            if head.is_empty() {
                head.push('\n');
            }
        }
        lines.push(line);
    }
    let head = head.trim_start();
    if let Some(first) = first.filter(|_| !head.is_empty()) {
        lines.insert(first, format!("{HEAD}{head}"));
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Paint, EXAMPLES};

    #[test]
    fn every_example_can_be_told_in_pixels() {
        for (name, source) in EXAMPLES {
            let flat = in_pixels(source);
            if let Err(e) = Paint::parse(&flat) {
                panic!("{name}: {e:?}\n{flat}");
            }
            let names = |s: &str| {
                let paint = Paint::parse(s).unwrap();
                let all = paint.params().iter().map(|p| p.name.clone());
                all.collect::<Vec<_>>()
            };
            assert_eq!(names(source), names(&flat), "{name}");
            // Only what asks for a place changes.
            let asks = ["place", "world", "origin"];
            let asked = source
                .lines()
                .filter(|l| !l.starts_with('#'))
                .any(|l| asks.iter().any(|w| renamed(l, w, "") != l) || l.starts_with("move"));
            assert_eq!(flat != *source, asked, "{name}");
        }
    }

    #[test]
    fn places_are_told_once_and_moves_go_up() {
        let source = "orbe_paint 1\nparam world_size = 1\n\n# Goes up.\nlet a = world.y + \
                      world.x * world_size\nmove = vec3(0, a, 0)\n";
        assert_eq!(
            in_pixels(source),
            "orbe_paint 1\nparam world_size = 1\n\n\
             # In 2D: a hundred pixels for each metre, and up is less.\n\
             let world_place = vec3(world.x, -world.y, world.y) / 100\n\n\
             # Goes up.\nlet a = world_place.y + world_place.x * world_size\n\
             move = (vec3(0, a, 0)) * vec3(100, -100, 0)\n"
        );
    }
}
