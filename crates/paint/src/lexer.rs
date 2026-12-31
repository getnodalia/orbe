// SPDX-License-Identifier: MIT
//! Cuts a paint into words.

use crate::PaintError;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Tok {
    Name(String),
    Number(f32),
    Text(String),
    /// An operator or a bracket.
    Sign(&'static str),
    /// The end of a line, or `;`.
    End,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Token {
    pub(crate) tok: Tok,
    pub(crate) line: u32,
}

/// Longer ones first.
const SIGNS: [&str; 23] = [
    "<=", ">=", "==", "!=", "+=", "-=", "*=", "/=", "&&", "||", "(", ")", ",", ".", "+", "-", "*",
    "/", "%", "<", ">", "=", "!",
];

pub(crate) fn lex(source: &str) -> Result<Vec<Token>, PaintError> {
    let mut out = Vec::new();
    let mut line = 1u32;
    // Inside brackets a line may go on in the next.
    let mut open = 0u32;
    let mut rest = source;
    while let Some(c) = rest.chars().next() {
        let after = rest.get(c.len_utf8()..).unwrap_or("");
        let mut push = |tok| out.push(Token { tok, line });
        match c {
            '\n' => {
                if open == 0 {
                    push(Tok::End);
                }
                line = line.saturating_add(1);
                rest = after;
            }
            ';' => {
                push(Tok::End);
                rest = after;
            }
            c if c.is_whitespace() => rest = after,
            '#' => rest = rest.find('\n').and_then(|i| rest.get(i..)).unwrap_or(""),
            '"' => {
                let end = after.find(['"', '\n']);
                let end = end.filter(|i| after.get(*i..).is_some_and(|r| r.starts_with('"')));
                let Some(end) = end else {
                    return Err(PaintError::new(line, "this text is not closed", ""));
                };
                push(Tok::Text(after.get(..end).unwrap_or("").to_string()));
                rest = after.get(end + 1..).unwrap_or("");
            }
            c if c.is_ascii_digit() || (c == '.' && starts_digit(after)) => {
                let end = number_end(rest);
                let text = rest.get(..end).unwrap_or("");
                let value = text.parse::<f32>().ok().filter(|v| v.is_finite());
                let Some(value) = value else {
                    return Err(PaintError::new(line, "\"{}\" is not a number", text));
                };
                push(Tok::Number(value));
                rest = rest.get(end..).unwrap_or("");
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let end = rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(rest.len());
                push(Tok::Name(rest.get(..end).unwrap_or("").to_string()));
                rest = rest.get(end..).unwrap_or("");
            }
            _ => {
                let Some(sign) = SIGNS.into_iter().find(|s| rest.starts_with(s)) else {
                    return Err(PaintError::new(line, "\"{}\" is not expected here", c));
                };
                match sign {
                    "(" => open = open.saturating_add(1),
                    ")" => open = open.saturating_sub(1),
                    _ => {}
                }
                push(Tok::Sign(sign));
                rest = rest.get(sign.len()..).unwrap_or("");
            }
        }
    }
    out.push(Token {
        tok: Tok::End,
        line,
    });
    Ok(out)
}

fn starts_digit(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_digit())
}

/// Where the number `s` starts with ends.
fn number_end(s: &str) -> usize {
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let from = |i: usize| s.get(i..).unwrap_or("");
    let mut end = digits(s);
    if from(end).starts_with('.') {
        end += 1 + digits(from(end + 1));
    }
    if from(end).starts_with(['e', 'E']) {
        let signed = usize::from(from(end + 1).starts_with(['+', '-']));
        let power = digits(from(end + 1 + signed));
        if power > 0 {
            end += 1 + signed + power;
        }
    }
    end
}
