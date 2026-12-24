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
//!
//! A text that depends on a number has a row for each form its language has, named after the
//! key: `APPLES.one`, `APPLES.few`, `APPLES.many`, `APPLES.other`, and `.zero` and `.two` for
//! Arabic and Hebrew. The forms follow the CLDR plural rules for whole numbers.
//!
//! Gettext `.po` files are read too, one for each language.

use std::collections::BTreeMap;

use crate::po::Po;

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

    /// Reads the files a project names, each with its path: one CSV table, or gettext `.po`
    /// files, one for each language.
    pub fn read(files: &[(&str, &str)]) -> Result<Translations, String> {
        match files {
            [(path, text)] if path.to_ascii_lowercase().ends_with(".csv") => {
                Translations::parse(text)
            }
            _ => Translations::parse_po(files),
        }
    }

    /// The words of the `.po` files. The first column is what the keys themselves say, so a
    /// language nothing translates hears the keys.
    fn parse_po(files: &[(&str, &str)]) -> Result<Translations, String> {
        if files.len() >= MAX_LOCALES {
            return Err(format!("there are more than {MAX_LOCALES} languages"));
        }
        if files.iter().map(|(_, text)| text.len()).sum::<usize>() > MAX_BYTES {
            return Err("the translations files are too large".into());
        }
        let mut locales = vec!["en".to_string()];
        let mut rows: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut put = |key: String, column: usize, said: &str| {
            let row = rows.entry(key).or_default();
            if row.len() <= column {
                row.resize(column + 1, String::new());
            }
            if let Some(cell) = row.get_mut(column) {
                said.clone_into(cell);
            }
        };
        for (path, text) in files {
            let po = Po::parse(text, MAX_KEYS).map_err(|e| format!("{path}: {e}"))?;
            // Without a header, the file is named after its language.
            let stem = path.rsplit('/').next().unwrap_or_default();
            let stem = stem.split('.').next().unwrap_or_default();
            let locale = normal(po.language.as_deref().unwrap_or(stem));
            let column = match locales.iter().position(|l| *l == locale) {
                Some(column) => column,
                None => {
                    locales.push(locale.clone());
                    locales.len() - 1
                }
            };
            for entry in po.entries {
                let first = entry.said.first().map_or("", String::as_str);
                put(entry.id.clone(), column, first);
                let Some(plural) = &entry.plural else {
                    continue;
                };
                put(format!("{}.one", entry.id), 0, &entry.id);
                put(format!("{}.other", entry.id), 0, plural);
                for (form, said) in forms_of(&locale, &entry.said) {
                    put(format!("{}.{form}", entry.id), column, said);
                }
            }
        }
        if rows.len() > MAX_KEYS * 7 {
            return Err(format!("there are more than {MAX_KEYS} keys"));
        }
        Ok(Translations { locales, rows })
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

    /// What `key` says for `count` things in `locale`: the row of the language's form, else
    /// `key.other`, else what `key` says.
    pub fn plural<'a>(&'a self, key: &'a str, count: i64, locale: &str) -> &'a str {
        let spoken = self
            .locales
            .get(self.column(locale))
            .map_or("", String::as_str);
        [form(spoken, count), "other"]
            .into_iter()
            .find_map(|form| {
                let row = format!("{key}.{form}");
                let (row, _) = self.rows.get_key_value(&row)?;
                Some(self.text(row, locale))
            })
            .unwrap_or_else(|| self.text(key, locale))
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

/// The form each `msgstr[n]` of a plural entry is for: gettext numbers the forms a language
/// has from the fewest up, and the last one also serves for `other`.
fn forms_of<'a>(locale: &str, said: &'a [String]) -> Vec<(&'static str, &'a str)> {
    let mut forms: Vec<&'static str> = ["zero", "one", "two", "few", "many", "other"]
        .into_iter()
        .filter(|f| (0..=200).any(|n| form(locale, n) == *f))
        .collect();
    if forms.len() != said.len() && said.len() == 2 {
        forms = vec!["one", "other"];
    }
    let mut out: Vec<_> = forms
        .into_iter()
        .zip(said.iter().map(String::as_str))
        .collect();
    if let Some(last) = said.last() {
        if !out.iter().any(|(f, _)| *f == "other") {
            out.push(("other", last));
        }
    }
    out
}

/// Which form `locale` uses for a whole number of things.
fn form(locale: &str, count: i64) -> &'static str {
    let n = count.unsigned_abs();
    let (ten, hundred) = (n % 10, n % 100);
    let few_ending = (2..=4).contains(&ten) && !(12..=14).contains(&hundred);
    match locale.split('_').next().unwrap_or_default() {
        "ja" | "zh" | "ko" | "vi" | "th" | "id" | "ms" | "ka" => "other",
        "fr" | "pt" if n <= 1 => "one",
        "ar" => match (n, hundred) {
            (0, _) => "zero",
            (1, _) => "one",
            (2, _) => "two",
            (_, 3..=10) => "few",
            (_, 11..=99) => "many",
            _ => "other",
        },
        "he" => match n {
            1 => "one",
            2 => "two",
            _ => "other",
        },
        "pl" if n == 1 => "one",
        "pl" if few_ending => "few",
        "pl" => "many",
        "ru" | "uk" if ten == 1 && hundred != 11 => "one",
        "ru" | "uk" if few_ending => "few",
        "ru" | "uk" => "many",
        "sr" | "bs" | "hr" if ten == 1 && hundred != 11 => "one",
        "sr" | "bs" | "hr" if few_ending => "few",
        "cs" | "sk" if (2..=4).contains(&n) => "few",
        "ro" if n == 0 || (n != 1 && (1..=19).contains(&hundred)) => "few",
        "cs" | "sk" | "ro" | "sr" | "bs" | "hr" if n != 1 => "other",
        _ if n == 1 => "one",
        _ => "other",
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
    fn a_number_picks_the_form_of_its_language() {
        let t = Translations::parse(
            "key,en,pl,ja\nA.one,apple,jabłko,りんご\nA.few,,jabłka,\nA.many,,jabłek,\nA.other,apples,,りんご\nB,boxes,pudła,箱\n",
        )
        .unwrap();
        let said = |n, l| t.plural("A", n, l);
        assert_eq!((said(1, "en"), said(0, "en")), ("apple", "apples"));
        assert_eq!(
            (said(1, "pl"), said(22, "pl"), said(12, "pl"), said(5, "pl")),
            ("jabłko", "jabłka", "jabłek", "jabłek")
        );
        assert_eq!(said(1, "ja"), "りんご");
        assert_eq!(t.plural("B", 3, "pl"), "pudła");
        assert_eq!(t.plural("GONE", 3, "pl"), "GONE");
        assert_eq!(
            [
                form("fr", 0),
                form("ru", 21),
                form("ar", 103),
                form("ro", 101)
            ],
            ["one", "one", "few", "few"]
        );
        assert_eq!(form("de", i64::MIN), "other");
    }

    #[test]
    fn po_files_speak_a_language_each() {
        let es = "msgid \"Play\"\nmsgstr \"Jugar\"\n\nmsgid \"apple\"\nmsgid_plural \"apples\"\nmsgstr[0] \"manzana\"\nmsgstr[1] \"manzanas\"\n";
        let ru = "msgid \"\"\nmsgstr \"Language: ru\\n\"\n\nmsgid \"apple\"\nmsgid_plural \"apples\"\nmsgstr[0] \"яблоко\"\nmsgstr[1] \"яблока\"\nmsgstr[2] \"яблок\"\n";
        let t = Translations::read(&[("res://es.po", es), ("res://words.po", ru)]).unwrap();
        assert_eq!(t.text("Play", "es_ES"), "Jugar");
        assert_eq!(t.text("Play", "fr"), "Play");
        assert_eq!(t.text("Play", "ru"), "Play");
        assert_eq!(t.plural("apple", 2, "es"), "manzanas");
        assert_eq!(t.plural("apple", 1, "en"), "apple");
        assert_eq!(t.plural("apple", 3, "de"), "apples");
        assert_eq!(
            [1, 3, 5].map(|n| t.plural("apple", n, "ru")),
            ["яблоко", "яблока", "яблок"]
        );
        let csv = Translations::read(&[("res://words.CSV", "key,en\nA,a\n")]).unwrap();
        assert_eq!(csv.text("A", "en"), "a");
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
