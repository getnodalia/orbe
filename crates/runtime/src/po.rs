// SPDX-License-Identifier: MIT
//! Gettext `.po` files: one language a file. The `msgid` is the key, so what no file
//! translates is said as written.
//!
//! Entries marked `fuzzy` are left out, as gettext does, and so are those with a `msgctxt`.

/// One translated entry.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Entry {
    pub id: String,
    /// The text for more than one, when the entry depends on a number.
    pub plural: Option<String>,
    /// `msgstr`, or `msgstr[0]`, `msgstr[1]`… in order.
    pub said: Vec<String>,
}

/// Most forms a language has.
const MAX_FORMS: usize = 6;

/// What a `.po` file holds: the language its header names, if it does, and its entries.
#[derive(Debug, Default)]
pub(crate) struct Po {
    pub language: Option<String>,
    pub entries: Vec<Entry>,
}

#[derive(Clone, Copy)]
enum Field {
    Context,
    Id,
    Plural,
    Said(usize),
}

#[derive(Default)]
struct Pending {
    entry: Entry,
    field: Option<Field>,
    has_id: bool,
    skip: bool,
}

/// The text between the quotes of a line, with its escapes read.
fn quoted(line: &str) -> Option<String> {
    let inner = line.trim().strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                other => out.push(other),
            },
            '"' => return None,
            c => out.push(c),
        }
    }
    Some(out)
}

impl Po {
    fn take(&mut self, pending: &mut Pending) {
        let done = std::mem::take(pending);
        if !done.has_id || done.skip {
            return;
        }
        if done.entry.id.is_empty() {
            // The header: lines of `Name: value`.
            self.language = done.entry.said.first().and_then(|header| {
                header
                    .lines()
                    .find_map(|l| l.strip_prefix("Language:"))
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_string)
            });
        } else if done.entry.said.iter().any(|s| !s.is_empty()) {
            self.entries.push(done.entry);
        }
    }

    /// Reads a file, or says which line is wrong.
    pub fn parse(text: &str, max_entries: usize) -> Result<Po, String> {
        let mut po = Po::default();
        let mut pending = Pending::default();
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        for (number, line) in text.lines().enumerate() {
            let line = line.trim();
            let wrong = || format!("line {} cannot be read", number + 1);
            // A blank line, a comment or a new `msgid` after its texts ends an entry.
            let ends = line.is_empty()
                || ((line.starts_with('#')
                    || line.starts_with("msgctxt")
                    || line.starts_with("msgid "))
                    && matches!(pending.field, Some(Field::Said(_))));
            if ends {
                po.take(&mut pending);
                if po.entries.len() > max_entries {
                    return Err(format!("there are more than {max_entries} keys"));
                }
            }
            if line.is_empty() {
                continue;
            }
            if let Some(comment) = line.strip_prefix('#') {
                if comment.starts_with(',') && comment.contains("fuzzy") {
                    pending.skip = true;
                }
                continue;
            }
            let (field, rest) = if let Some(rest) = line.strip_prefix("msgctxt ") {
                pending.skip = true;
                (Field::Context, rest)
            } else if let Some(rest) = line.strip_prefix("msgid_plural ") {
                pending.entry.plural = Some(String::new());
                (Field::Plural, rest)
            } else if let Some(rest) = line.strip_prefix("msgid ") {
                // The header is fuzzy in a fresh file and still says its language.
                if quoted(rest).is_some_and(|id| id.is_empty()) {
                    pending.skip = false;
                }
                pending.has_id = true;
                (Field::Id, rest)
            } else if let Some(rest) = line.strip_prefix("msgstr[") {
                let (index, rest) = rest.split_once(']').ok_or_else(wrong)?;
                let index: usize = index.parse().map_err(|_| wrong())?;
                if index >= MAX_FORMS {
                    return Err(wrong());
                }
                (Field::Said(index), rest)
            } else if let Some(rest) = line.strip_prefix("msgstr ") {
                (Field::Said(0), rest)
            } else {
                (pending.field.ok_or_else(wrong)?, line)
            };
            let piece = quoted(rest).ok_or_else(wrong)?;
            pending.field = Some(field);
            let into = match field {
                Field::Context => continue,
                Field::Id => &mut pending.entry.id,
                Field::Plural => pending.entry.plural.get_or_insert_with(String::new),
                Field::Said(index) => {
                    if pending.entry.said.len() <= index {
                        pending.entry.said.resize(index + 1, String::new());
                    }
                    pending.entry.said.get_mut(index).ok_or_else(wrong)?
                }
            };
            into.push_str(&piece);
        }
        po.take(&mut pending);
        Ok(po)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_header_and_escapes_are_read() {
        let po = Po::parse(
            "#, fuzzy\nmsgid \"\"\nmsgstr \"\"\n\"Language: es\\n\"\n\nmsgid \"Say \\\"hi\\\"\"\nmsgstr \"\"\n\"Di \"\n\"hola\\n\"\n#, fuzzy\nmsgid \"A\"\nmsgstr \"a\"\nmsgctxt \"menu\"\nmsgid \"B\"\nmsgstr \"b\"\nmsgid \"apple\"\nmsgid_plural \"apples\"\nmsgstr[0] \"manzana\"\nmsgstr[1] \"manzanas\"\n#~ msgid \"old\"\n",
            10,
        )
        .unwrap();
        assert_eq!(po.language.as_deref(), Some("es"));
        assert_eq!(po.entries.len(), 2);
        assert_eq!(po.entries[0].id, "Say \"hi\"");
        assert_eq!(po.entries[0].said, ["Di hola\n"]);
        assert_eq!(po.entries[1].plural.as_deref(), Some("apples"));
        assert_eq!(po.entries[1].said, ["manzana", "manzanas"]);
    }

    #[test]
    fn a_broken_file_is_refused() {
        assert!(Po::parse("msgid \"A\nmsgstr \"a\"\n", 10).is_err());
        assert!(Po::parse("hello\n", 10).is_err());
        assert!(Po::parse("msgid \"A\"\nmsgstr[9] \"a\"\n", 10).is_err());
        assert!(Po::parse(
            "msgid \"A\"\nmsgstr \"a\"\n\nmsgid \"B\"\nmsgstr \"b\"\n",
            0
        )
        .is_err());
    }
}
