// SPDX-License-Identifier: MIT
//! The theme files of the open project, read again when they change, so that the scene is seen as
//! the game will be.

use crate::i18n::tr_with;
use orbe_scene::{Theme, Themes, MAX_THEME_BYTES, THEME_EXTENSION};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// How often the folders are looked at for changes made elsewhere.
const LOOK_EVERY: Duration = Duration::from_millis(1500);

/// Most theme files read.
const MAX_THEMES: usize = 512;

/// A file as it was when it was last read.
struct Known {
    stamp: Option<SystemTime>,
    /// What it says, if it could be read.
    theme: Option<Theme>,
}

/// The themes of the project.
#[derive(Default)]
pub(crate) struct Store {
    root: Option<PathBuf>,
    common: Option<String>,
    files: BTreeMap<String, Known>,
    themes: Arc<Themes>,
    looked: Option<Instant>,
}

/// The `res://` path of `file`, inside the project at `root`.
pub(crate) fn path_of(root: &Path, file: &Path) -> Option<String> {
    let below = file.strip_prefix(root).ok()?;
    let parts: Option<Vec<&str>> = below.iter().map(|part| part.to_str()).collect();
    Some(format!("res://{}", parts?.join("/")))
}

/// Reads the theme in `file`, whose path in the project is `path`.
pub(crate) fn read(file: &Path, path: &str) -> Result<Theme, String> {
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if size > MAX_THEME_BYTES as u64 {
        return Err("the file is too large".into());
    }
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let below = path.strip_prefix("res://").unwrap_or(path);
    let folder = below.rsplit_once('/').map_or("", |(folder, _)| folder);
    orbe_scene::read_theme(&text, folder).map_err(|e| {
        let line = tr_with("Line {}", &e.line.to_string());
        format!("{line}: {}", crate::i18n::tr(&e.message))
    })
}

fn stamp_of(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).ok()?.modified().ok()
}

/// The theme files of the project at `root`, each by its path.
fn found(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for folder in crate::rename::folders(root) {
        let Ok(read) = std::fs::read_dir(folder) else {
            continue;
        };
        for entry in read.flatten() {
            let file = entry.path();
            let theme = file.extension().and_then(|e| e.to_str()) == Some(THEME_EXTENSION);
            if theme && out.len() < MAX_THEMES {
                out.extend(path_of(root, &file).map(|path| (path, file)));
            }
        }
    }
    out
}

impl Store {
    /// The themes, for a scene to take. It is another one only when something changed.
    pub(crate) fn themes(&self) -> &Arc<Themes> {
        &self.themes
    }

    /// The paths of the theme files there are.
    pub(crate) fn paths(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    /// Looks at the files again as soon as possible.
    pub(crate) fn hurry(&mut self) {
        self.looked = None;
    }

    /// Follows the project at `root`, whose controls all take the theme `common`. Gives what is
    /// wrong with a file that has just been read.
    pub(crate) fn follow(&mut self, root: Option<&Path>, common: Option<&str>) -> Option<String> {
        if self.root.as_deref() != root {
            *self = Store {
                root: root.map(Path::to_path_buf),
                ..Store::default()
            };
        }
        let mut changed = self.common.as_deref() != common;
        if changed {
            self.common = common.map(str::to_owned);
        }
        let mut problem = None;
        if self.looked.is_none_or(|at| at.elapsed() >= LOOK_EVERY) {
            self.looked = Some(Instant::now());
            let files = root.map(found).unwrap_or_default();
            let gone = self.files.len();
            self.files
                .retain(|path, _| files.iter().any(|(p, _)| p == path));
            changed |= self.files.len() != gone;
            for (path, file) in files {
                let stamp = stamp_of(&file);
                let known = self.files.get(&path);
                if known.is_some_and(|k| k.stamp == stamp) {
                    continue;
                }
                let theme = match read(&file, &path) {
                    Ok(theme) => Some(theme),
                    Err(e) => {
                        problem = Some(format!("{path}: {e}"));
                        None
                    }
                };
                changed |= known.is_none_or(|k| k.theme != theme);
                self.files.insert(path, Known { stamp, theme });
            }
        }
        if changed {
            self.gather();
        }
        problem
    }

    /// Shows `theme` as what the file at `path` says, before it is written there.
    pub(crate) fn put(&mut self, path: &str, theme: &Theme) {
        let known = self.files.entry(path.to_owned()).or_insert(Known {
            stamp: None,
            theme: None,
        });
        if known.theme.as_ref() != Some(theme) {
            known.theme = Some(theme.clone());
            self.gather();
        }
    }

    fn gather(&mut self) {
        let files = self
            .files
            .iter()
            .filter_map(|(path, known)| Some((path.clone(), known.theme.clone()?)))
            .collect();
        self.themes = Arc::new(Themes::new(files, self.common.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_core::Variant;

    #[test]
    fn the_themes_of_a_project_are_read_followed_and_shown_before_they_are_kept() {
        let root = std::env::temp_dir().join(format!("orbe-themes-{}", std::process::id()));
        std::fs::create_dir_all(root.join("ui")).unwrap();
        let file = root.join("ui/night.theme");
        std::fs::write(&file, "orbe_theme 1\n[Button]\nfont_sizes/font_size = 20\n").unwrap();
        let path = "res://ui/night.theme";
        let key = "Button/font_sizes/font_size";
        let mut store = Store::default();
        assert_eq!(store.follow(Some(&root), Some(path)), None);
        assert_eq!(store.paths().collect::<Vec<_>>(), [path]);
        let size = |s: &Store| s.themes().common().and_then(|t| t.get(key).cloned());
        assert_eq!(size(&store), Some(Variant::Int(20)));
        // Nothing new is the same themes.
        let before = Arc::clone(store.themes());
        store.hurry();
        store.follow(Some(&root), Some(path));
        assert!(Arc::ptr_eq(&before, store.themes()));
        store.put(path, &Theme::from([(key.to_string(), Variant::Int(31))]));
        assert_eq!(size(&store), Some(Variant::Int(31)));
        // One that cannot be read is told once and left out.
        std::fs::write(root.join("bad.theme"), "what?").unwrap();
        store.hurry();
        let told = store.follow(Some(&root), Some(path)).unwrap();
        assert!(told.starts_with("res://bad.theme: "), "{told}");
        store.hurry();
        assert_eq!(store.follow(Some(&root), Some(path)), None);
        assert_eq!(store.themes().files().count(), 1);
        std::fs::remove_file(&file).unwrap();
        store.hurry();
        store.follow(Some(&root), Some(path));
        assert_eq!(size(&store), None);
        assert_eq!(store.follow(None, None), None);
        assert_eq!(store.paths().count(), 0);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
