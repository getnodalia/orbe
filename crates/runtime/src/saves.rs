// SPDX-License-Identifier: MIT
//! What a game keeps from one run to the next: `save(name, value)` and `load(name)`.
//!
//! Each name is a file of its own in the game's save folder, holding the value as scene files
//! write it. Without a folder the values last as long as the game.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

use orbe_core::Variant;

/// The most bytes one saved value takes.
const MAX_BYTES: usize = 1 << 20;
/// The most names one game saves.
const MAX_NAMES: usize = 256;

/// The folder a game called `game` saves in, under the folder programs keep their data in.
/// `None` when the system names no such folder.
pub fn save_folder(game: &str) -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join("Library").join("Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share"))
            })
    };
    // The game's name becomes one folder, whatever is written in it.
    let folder: String = game
        .chars()
        .take(64)
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    let folder = if folder.is_empty() { "game" } else { &folder };
    base.filter(|b| b.is_absolute())
        .map(|b| b.join("orbe").join("saves").join(folder))
}

/// The saved values of a running game.
#[derive(Debug, Default)]
pub(crate) struct Saves {
    folder: Option<PathBuf>,
    /// What this run has saved or read.
    known: BTreeMap<String, Variant>,
}

fn check(name: &str) -> Result<(), String> {
    let fine = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    fine.then_some(())
        .ok_or_else(|| "a name is up to 64 letters, digits, `_` or `-`".to_string())
}

impl Saves {
    pub(crate) fn set_folder(&mut self, folder: PathBuf) {
        self.folder = Some(folder);
        self.known.clear();
    }

    fn file(&self, name: &str) -> Option<PathBuf> {
        Some(self.folder.as_ref()?.join(format!("{name}.sav")))
    }

    /// Keeps `value` under `name`; `nil` forgets it.
    pub(crate) fn save(&mut self, name: &str, value: &Variant) -> Result<(), String> {
        check(name)?;
        let text = value.to_text();
        if text.len() > MAX_BYTES {
            return Err("the value is too large to save".to_string());
        }
        // What cannot be read back is refused now, not found out on the next run.
        if Variant::parse(&text).as_ref() != Ok(value) {
            return Err("this value cannot be saved".to_string());
        }
        if *value == Variant::Nil {
            self.known.insert(name.to_string(), Variant::Nil);
            if let Some(file) = self.file(name) {
                match std::fs::remove_file(file) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
                    _ => {}
                }
            }
            return Ok(());
        }
        if !self.known.contains_key(name) && self.known.len() >= MAX_NAMES {
            return Err("too many saved names".to_string());
        }
        if let (Some(folder), Some(file)) = (self.folder.as_ref(), self.file(name)) {
            // Written aside and then moved over, so a crash leaves the old one.
            let aside = file.with_extension("tmp");
            std::fs::create_dir_all(folder)
                .and_then(|()| std::fs::File::create(&aside)?.write_all(text.as_bytes()))
                .and_then(|()| std::fs::rename(&aside, &file))
                .map_err(|e| e.to_string())?;
        }
        self.known.insert(name.to_string(), value.clone());
        Ok(())
    }

    /// The value kept under `name`, or `None` if there is none. A file that cannot be understood
    /// is an error.
    pub(crate) fn load(&mut self, name: &str) -> Result<Option<Variant>, String> {
        check(name)?;
        if let Some(value) = self.known.get(name) {
            return Ok(Some(value.clone()).filter(|v| *v != Variant::Nil));
        }
        let Some(file) = self.file(name) else {
            return Ok(None);
        };
        match std::fs::metadata(&file) {
            Ok(m) if m.len() > MAX_BYTES as u64 => return Err("the save is too large".to_string()),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        }
        let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
        let value = Variant::parse(text.trim()).map_err(|e| e.to_string())?;
        if self.known.len() < MAX_NAMES {
            self.known.insert(name.to_string(), value.clone());
        }
        Ok(Some(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbe-saves-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_value_saved_is_there_on_the_next_run() {
        let dir = folder("next");
        let value = Variant::Array(vec![Variant::Int(3), Variant::Str("castillo".into())]);
        let mut first = Saves::default();
        first.set_folder(dir.clone());
        assert_eq!(first.load("partida").unwrap(), None);
        first.save("partida", &value).unwrap();
        let mut second = Saves::default();
        second.set_folder(dir.clone());
        assert_eq!(second.load("partida").unwrap(), Some(value));
        second.save("partida", &Variant::Nil).unwrap();
        let mut third = Saves::default();
        third.set_folder(dir.clone());
        assert_eq!(third.load("partida").unwrap(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn odd_names_and_broken_files_are_errors() {
        let dir = folder("odd");
        let mut saves = Saves::default();
        saves.set_folder(dir.clone());
        for name in ["", "../x", "a/b", "a.b", &"x".repeat(65)] {
            assert!(saves.save(name, &Variant::Int(1)).is_err(), "{name}");
            assert!(saves.load(name).is_err(), "{name}");
        }
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("roto.sav"), "[1, ").unwrap();
        assert!(saves.load("roto").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_is_one_folder_whatever_the_game_is_called() {
        if let Some(dir) = save_folder("../../My game?") {
            assert_eq!(dir.file_name().unwrap(), "______My_game_");
        }
    }
}
