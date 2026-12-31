// SPDX-License-Identifier: MIT
//! Everything that can be said of a paint that is not right, for an editor to translate.

/// What a [`crate::PaintError`] can say, with `{}` where its `about` goes.
pub const MESSAGES: [&str; 31] = [
    "\"move\" can only use uv, time, place, world, origin and normal",
    "\"{}\" already means something else",
    "\"{}\" cannot be changed here",
    "\"{}\" is followed by brackets",
    "\"{}\" is given something of another kind",
    "\"{}\" is given too many things or too few",
    "\"{}\" is new: write \"let\" before it",
    "\"{}\" is not a number",
    "\"{}\" is not expected here",
    "a \"{}\" is missing",
    "a colour is written like color(\"{}\")",
    "a paint begins with \"{}\"",
    "a paint has {} pictures at most",
    "a paint has {} settings at most",
    "a picture is named between quotes",
    "a range goes from less to more",
    "a setting begins with a value that is the same everywhere",
    "nothing is called \"{}\"",
    "the line ends too soon",
    "the paint does too much",
    "the paint is too long",
    "there is no \".{}\" in this",
    "there is no function called \"{}\"",
    "these have a different count of numbers: {}",
    "this goes too deep",
    "this needs a yes or a no and not numbers",
    "this needs numbers and not a yes or a no",
    "this paint is for a newer version of Orbe",
    "this takes one number",
    "this takes three numbers",
    "this text is not closed",
];

#[cfg(test)]
mod tests {
    use super::MESSAGES;

    /// Every text of the parser that is made into an error, by its source.
    #[test]
    fn every_message_is_listed() {
        let mut seen = 0;
        for source in [include_str!("parser.rs"), include_str!("lexer.rs")] {
            for (at, _) in source.match_indices('"') {
                let head = source[..at].trim_end();
                if !["fail(", "message =", "line,", "self.line(),"]
                    .iter()
                    .any(|end| head.ends_with(end))
                {
                    continue;
                }
                let rest = &source[at + 1..];
                let mut text = String::new();
                let mut letters = rest.chars();
                while let Some(c) = letters.next().filter(|c| *c != '"') {
                    text.push(if c == '\\' {
                        letters.next().unwrap()
                    } else {
                        c
                    });
                }
                assert!(MESSAGES.contains(&text.as_str()), "{text}");
                seen += 1;
            }
        }
        assert!(seen >= MESSAGES.len(), "{seen}");
    }
}
