// SPDX-License-Identifier: MIT
//! Themes kept in files of their own, so that every menu of a game can share one.
//!
//! ```text
//! orbe_theme 1
//! default_font = "res://fonts/title.ttf"
//! default_font_size = 18
//!
//! [Button]
//! colors/font_color = color(1.0, 1.0, 1.0, 1.0)
//! styles/normal = {"bg_color": color(0.2, 0.3, 0.8, 1.0), "corner_radius": 8}
//! ```
//!
//! What is under `[Button]` is about the buttons: `colors`, `constants`, `font_sizes`, `fonts` and
//! `styles`. Lines that start with `#` say nothing. A control takes a file as its `theme`, by its
//! `res://` path, and a project can name one for all its controls.

use crate::rebase_path;
use orbe_core::Variant;
use std::collections::BTreeMap;

/// What a theme says: `<class>/<group>/<name>`, `default_font` or `default_font_size`, and what
/// it is.
pub type Theme = BTreeMap<String, Variant>;

/// The extension of a theme file.
pub const THEME_EXTENSION: &str = "theme";

/// Largest theme file read, in bytes.
pub const MAX_THEME_BYTES: usize = 1 << 20;

/// Most things a theme says.
const MAX_ENTRIES: usize = 8192;

/// The groups of what a theme says about a class.
const GROUPS: [&str; 5] = ["colors", "constants", "font_sizes", "fonts", "styles"];

const FIRST_LINE: &str = "orbe_theme";

/// Why a theme cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeError {
    /// The line it is at, from 1.
    pub line: usize,
    /// What is wrong there.
    pub message: String,
}

impl std::fmt::Display for ThemeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ThemeError {}

fn word(name: &str) -> bool {
    let fine = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    !name.is_empty() && name.len() <= 128 && name.chars().all(fine)
}

/// Whether `key` is something a theme can say.
fn valid_key(key: &str) -> bool {
    if matches!(key, "default_font" | "default_font_size") {
        return true;
    }
    let mut parts = key.split('/');
    let (class, group, name) = (parts.next(), parts.next(), parts.next());
    class.is_some_and(word)
        && group.is_some_and(|g| GROUPS.contains(&g))
        && name.is_some_and(word)
        && parts.next().is_none()
}

/// Reads a theme file kept in `folder` of its project, empty for the project itself. The files it
/// names by a plain path are beside it.
pub fn read_theme(text: &str, folder: &str) -> Result<Theme, ThemeError> {
    let wrong = |line: usize, message: &str| ThemeError {
        line,
        message: message.to_string(),
    };
    if text.len() > MAX_THEME_BYTES {
        return Err(wrong(1, "the file is too large"));
    }
    let mut out = Theme::new();
    let mut class = "";
    let mut begun = false;
    for (i, line) in text.lines().enumerate() {
        let (n, line) = (i + 1, line.trim());
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !begun {
            if line.split_whitespace().next() != Some(FIRST_LINE) {
                return Err(wrong(n, "this is not a theme of Orbe"));
            }
            if line.split_whitespace().nth(1) != Some("1") {
                return Err(wrong(n, "the theme is of a newer Orbe"));
            }
            begun = true;
            continue;
        }
        if let Some(name) = line.strip_prefix('[') {
            class = name
                .strip_suffix(']')
                .map(str::trim)
                .filter(|name| word(name))
                .ok_or_else(|| wrong(n, "that is not the name of a class"))?;
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| wrong(n, "expected a name, `=` and a value"))?;
        let key = if class.is_empty() {
            key.trim().to_string()
        } else {
            format!("{class}/{}", key.trim())
        };
        if !valid_key(&key) {
            return Err(wrong(n, "a theme has nothing with that name"));
        }
        let mut value = Variant::parse(value).map_err(|e| wrong(n, &e.to_string()))?;
        settle(&key, &mut value, folder);
        if out.len() >= MAX_ENTRIES {
            return Err(wrong(n, "the theme says too much"));
        }
        out.insert(key, value);
    }
    if begun {
        Ok(out)
    } else {
        Err(wrong(1, "this is not a theme of Orbe"))
    }
}

/// Makes the plain path of a file whole.
fn settle(key: &str, value: &mut Variant, folder: &str) {
    match value {
        Variant::Str(path) if key == "default_font" || key.contains("/fonts/") => {
            if let Some(full) = rebase_path(path, folder) {
                *path = full;
            }
        }
        Variant::Dict(style) => {
            if let Some(Variant::Str(path)) = style.get_mut("picture") {
                if let Some(full) = rebase_path(path, folder) {
                    *path = full;
                }
            }
        }
        _ => {}
    }
}

/// The text of a theme file that says `theme`. What a theme cannot say is left out.
pub fn write_theme(theme: &Theme) -> String {
    let mut out = format!("{FIRST_LINE} 1\n");
    for (key, value) in theme.iter().filter(|(k, _)| !k.contains('/')) {
        if valid_key(key) {
            out.push_str(&format!("{key} = {}\n", value.to_text()));
        }
    }
    let mut class = "";
    for (key, value) in theme {
        let Some((of, rest)) = key.split_once('/').filter(|_| valid_key(key)) else {
            continue;
        };
        if of != class {
            class = of;
            out.push_str(&format!("\n[{class}]\n"));
        }
        out.push_str(&format!("{rest} = {}\n", value.to_text()));
    }
    out
}

/// The theme files of a project, and the one all its controls take.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Themes {
    files: BTreeMap<String, Theme>,
    common: Option<String>,
}

impl Themes {
    /// The themes of a project by their `res://` paths, and the path of the one its controls take
    /// when nothing nearer says otherwise.
    pub fn new(files: BTreeMap<String, Theme>, common: Option<String>) -> Themes {
        Themes { files, common }
    }

    /// The theme in the file at `path`.
    pub fn get(&self, path: &str) -> Option<&Theme> {
        self.files.get(path)
    }

    /// The theme of the whole project.
    pub fn common(&self) -> Option<&Theme> {
        self.common.as_deref().and_then(|path| self.get(path))
    }

    /// Every theme, by its path.
    pub fn files(&self) -> impl Iterator<Item = (&str, &Theme)> {
        self.files
            .iter()
            .map(|(path, theme)| (path.as_str(), theme))
    }

    /// The pictures of the boxes of every theme.
    pub fn pictures(&self) -> impl Iterator<Item = &str> {
        self.files.values().flat_map(theme_pictures)
    }
}

/// The pictures of the boxes a theme has.
pub fn theme_pictures(theme: &Theme) -> impl Iterator<Item = &str> {
    theme.values().filter_map(style_picture)
}

/// The picture of a box, if it has one.
pub fn style_picture(style: &Variant) -> Option<&str> {
    match style {
        Variant::Dict(d) => match d.get("picture") {
            Some(Variant::Str(path)) if !path.is_empty() => Some(path),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "# Night\norbe_theme 1\ndefault_font = \"title.ttf\"\n\n[Button]\n\
        colors/font_color = color(1.0, 0.0, 0.0, 1.0)\n\
        styles/normal = {\"corner_radius\": 8, \"picture\": \"box.png\"}\n\n[Label]\n\
        font_sizes/font_size = 20\n";

    #[test]
    fn a_theme_is_read_by_classes_and_written_the_same() {
        let theme = read_theme(TEXT, "ui").unwrap();
        assert_eq!(theme.len(), 4);
        assert_eq!(
            theme.get("Label/font_sizes/font_size"),
            Some(&Variant::Int(20))
        );
        // The files beside it are named whole.
        let font = Variant::from("res://ui/title.ttf");
        assert_eq!(theme.get("default_font"), Some(&font));
        let pictures: Vec<&str> = theme_pictures(&theme).collect();
        assert_eq!(pictures, ["res://ui/box.png"]);
        let again = write_theme(&theme);
        assert!(
            again.contains("\n[Button]\ncolors/font_color = "),
            "{again}"
        );
        assert_eq!(read_theme(&again, "elsewhere").unwrap(), theme);
        // Nothing to say is a theme too.
        assert_eq!(
            read_theme(&write_theme(&Theme::new()), ""),
            Ok(Theme::new())
        );
    }

    #[test]
    fn what_is_wrong_is_told_with_its_line() {
        for (text, line) in [
            ("", 1),
            ("orbe_scene 1\n", 1),
            ("orbe_theme 2\n", 1),
            ("orbe_theme 1\n\nwhatever = 3\n", 3),
            ("orbe_theme 1\n[Button\n", 2),
            ("orbe_theme 1\n[Button]\ncolours/ink = 3\n", 3),
            ("orbe_theme 1\n[Button]\ncolors/ink\n", 3),
            ("orbe_theme 1\n[Button]\ncolors/ink = color(\n", 3),
            ("orbe_theme 1\n[Button]\ncolors/a/b = 1\n", 3),
        ] {
            assert_eq!(read_theme(text, "").unwrap_err().line, line, "{text}");
        }
    }

    #[test]
    fn a_project_has_a_theme_for_everything() {
        let theme = read_theme(TEXT, "").unwrap();
        let files = BTreeMap::from([("res://night.theme".to_string(), theme.clone())]);
        let themes = Themes::new(files.clone(), Some("res://night.theme".into()));
        assert_eq!(themes.common(), Some(&theme));
        assert_eq!(themes.pictures().count(), 1);
        assert_eq!(
            Themes::new(files, Some("res://lost.theme".into())).common(),
            None
        );
    }
}
