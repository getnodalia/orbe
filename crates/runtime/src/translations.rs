// SPDX-License-Identifier: MIT
//! The words of a game in several languages, read from a CSV file: the first row names the
//! columns (`key`, then a language code each), and every other row a key and what it says.
//!
//! ```text
//! key,en,es,pt_BR
//! START,Start,Empezar,Começar
//! HELLO,"Hello, {0}!","¡Hola, {0}!",
//! ```
//!
//! An empty or missing cell says what the first language says.

use std::collections::BTreeMap;

/// Largest file read, in bytes.
pub const MAX_BYTES: usize = 4 * 1024 * 1024;
/// Most keys and most languages a file may have.
const MAX_KEYS: usize = 20_000;
const MAX_LOCALES: usize = 64;

/// The texts of a game by key and language.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Translations {
    locales: Vec<String>,
    rows: BTreeMap<String, Vec<String>>,
}

/// `pt-BR`, `pt_br` and `pt_BR.UTF-8` are the same language.
fn normal(code: &str) -> String {
    code.split(['.', '@'])
        .next()
        .unwrap_or_default()
        .trim()
        .replace('-', "_")
        .to_ascii_lowercase()
}

/// The rows of a CSV text: fields may be quoted, with `""` for a quote and line breaks inside.
fn rows(text: &str) -> Result<Vec<Vec<String>>, String> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted => {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            }
            '"' if field.is_empty() => quoted = true,
            ',' if !quoted => row.push(std::mem::take(&mut field)),
            '\n' if !quoted => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                if rows.len() > MAX_KEYS + 1 {
                    return Err(format!("there are more than {MAX_KEYS} keys"));
                }
            }
            '\r' if !quoted => {}
            _ => field.push(c),
        }
    }
    if quoted {
        return Err("a quote is not closed".into());
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

impl Translations {
    /// Reads the text of a translations file, or says what is wrong with it.
    pub fn parse(text: &str) -> Result<Translations, String> {
        if text.len() > MAX_BYTES {
            return Err("the translations file is too large".into());
        }
        let mut rows = rows(text.strip_prefix('\u{feff}').unwrap_or(text))?.into_iter();
        let Some(header) = rows.next() else {
            return Err("the translations file is empty".into());
        };
        let locales: Vec<String> = header.iter().skip(1).map(|c| normal(c)).collect();
        if locales.is_empty() || locales.iter().any(String::is_empty) {
            return Err("the first row names a key column and then a language in each".into());
        }
        if locales.len() > MAX_LOCALES {
            return Err(format!("there are more than {MAX_LOCALES} languages"));
        }
        let mut read = BTreeMap::new();
        for mut row in rows {
            let key = row.first().cloned().unwrap_or_default();
            if key.is_empty() {
                continue;
            }
            row.remove(0);
            row.truncate(locales.len());
            read.insert(key, row);
        }
        Ok(Translations {
            locales,
            rows: read,
        })
    }

    /// The column that speaks `locale`: the same code, else the same language, else the first.
    fn column(&self, locale: &str) -> usize {
        let wanted = normal(locale);
        let language = |code: &str| code.split('_').next().unwrap_or_default().to_string();
        self.locales
            .iter()
            .position(|l| *l == wanted)
            .or_else(|| {
                let wanted = language(&wanted);
                self.locales.iter().position(|l| language(l) == wanted)
            })
            .unwrap_or(0)
    }

    /// Every key with what it says in `locale`.
    pub fn all(&self, locale: &str) -> BTreeMap<String, String> {
        self.rows
            .keys()
            .map(|k| (k.clone(), self.text(k, locale).to_string()))
            .collect()
    }

    /// What `key` says in `locale`, or the key itself when nothing says it.
    pub fn text<'a>(&'a self, key: &'a str, locale: &str) -> &'a str {
        let Some(row) = self.rows.get(key) else {
            return key;
        };
        [self.column(locale), 0]
            .into_iter()
            .filter_map(|c| row.get(c))
            .map(String::as_str)
            .find(|t| !t.is_empty())
            .unwrap_or(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str =
        "\u{feff}key,en,es,pt_BR\r\nSTART,Start,Empezar,Começar\nHELLO,\"Hello, \"\"you\"\"\",\"¡Hola,\nmundo!\",\n";

    #[test]
    fn a_text_is_found_in_the_language_asked_for_or_the_nearest() {
        let t = Translations::parse(FILE).unwrap();
        assert_eq!(t.text("START", "es"), "Empezar");
        assert_eq!(t.text("START", "es_ES.UTF-8"), "Empezar");
        assert_eq!(t.text("START", "pt-BR"), "Começar");
        assert_eq!(t.text("START", "pt_PT"), "Começar");
        assert_eq!(t.text("START", "ja"), "Start");
        assert_eq!(t.text("HELLO", "en"), "Hello, \"you\"");
        assert_eq!(t.text("HELLO", "es"), "¡Hola,\nmundo!");
        assert_eq!(t.text("HELLO", "pt_BR"), "Hello, \"you\"");
        assert_eq!(t.text("GONE", "es"), "GONE");
    }

    #[test]
    fn a_broken_file_is_refused_not_guessed() {
        assert!(Translations::parse("").is_err());
        assert!(Translations::parse("key\nA\n").is_err());
        assert!(Translations::parse("key,en\nA,\"open\n").is_err());
        for n in 0..FILE.len() {
            if let Some(cut) = FILE.get(..n) {
                let _ = Translations::parse(cut);
            }
        }
    }
}
