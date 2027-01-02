// SPDX-License-Identifier: MIT
//! What a game keeps from one run to the next: `save(name, value)` and `load(name)`.
//!
//! Each name is a file of its own in the game's save folder, holding the value as scene files
//! write it. Without a folder the values last as long as the game.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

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

/// Where a game's saved values are kept as text, each under its name: up to 64 letters, digits,
/// `_` or `-`.
pub trait Store {
    /// The text kept under `name`, if there is one.
    fn read(&self, name: &str) -> Result<Option<String>, String>;
    /// Keeps `text` under `name`, whole or not at all.
    fn write(&mut self, name: &str, text: &str) -> Result<(), String>;
    /// Forgets `name`; one that was never kept is fine.
    fn remove(&mut self, name: &str) -> Result<(), String>;
}

/// A file for each name.
struct Folder(PathBuf);

impl Folder {
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(format!("{name}.sav"))
    }

    fn write_aside(folder: &Path, file: &Path, text: &str) -> std::io::Result<()> {
        // Written aside and then moved over, so a crash leaves the old one.
        let aside = file.with_extension("tmp");
        std::fs::create_dir_all(folder)?;
        std::fs::File::create(&aside)?.write_all(text.as_bytes())?;
        std::fs::rename(&aside, file)
    }
}

impl Store for Folder {
    fn read(&self, name: &str) -> Result<Option<String>, String> {
        let file = self.file(name);
        match std::fs::metadata(&file) {
            Ok(m) if m.len() > MAX_BYTES as u64 => return Err("the save is too large".to_string()),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        }
        std::fs::read_to_string(file)
            .map(Some)
            .map_err(|e| e.to_string())
    }

    fn write(&mut self, name: &str, text: &str) -> Result<(), String> {
        Folder::write_aside(&self.0, &self.file(name), text).map_err(|e| e.to_string())
    }

    fn remove(&mut self, name: &str) -> Result<(), String> {
        match std::fs::remove_file(self.file(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

/// The saved values of a running game.
#[derive(Default)]
pub(crate) struct Saves {
    store: Option<Box<dyn Store>>,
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
        self.set_store(Box::new(Folder(folder)));
    }

    pub(crate) fn set_store(&mut self, store: Box<dyn Store>) {
        self.store = Some(store);
        self.known.clear();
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
            return match &mut self.store {
                Some(store) => store.remove(name),
                None => Ok(()),
            };
        }
        if !self.known.contains_key(name) && self.known.len() >= MAX_NAMES {
            return Err("too many saved names".to_string());
        }
        if let Some(store) = &mut self.store {
            store.write(name, &text)?;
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
        let Some(text) = self.store.as_ref().map_or(Ok(None), |s| s.read(name))? else {
            return Ok(None);
        };
        if text.len() > MAX_BYTES {
            return Err("the save is too large".to_string());
        }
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
