// SPDX-License-Identifier: MIT
//! Local history for Creator Home. Only successful opens and saves enter the list.

use std::path::{Path, PathBuf};

use nodalia_theme::creator::home::{Recent, RecentPick};

const LIMIT: usize = 12;

#[derive(Default)]
pub(crate) struct History {
    paths: Vec<PathBuf>,
    list: bool,
    file: Option<PathBuf>,
}

impl History {
    pub fn load(folder: Option<&Path>) -> Self {
        let file = folder.map(|dir| dir.join("recent.json"));
        let mut history = Self {
            file,
            ..Self::default()
        };
        let Some(file) = &history.file else {
            return history;
        };
        if std::fs::metadata(file).map_or(true, |m| m.len() > 128 * 1024) {
            return history;
        }
        if let Ok(bytes) = std::fs::read(file) {
            history.restore(&bytes);
        }
        history
    }

    fn restore(&mut self, bytes: &[u8]) {
        if let Ok((list, paths)) = serde_json::from_slice::<(bool, Vec<PathBuf>)>(bytes) {
            self.list = list;
            self.paths.clear();
            for path in paths.into_iter().filter(|p| p.is_absolute()) {
                if !self.paths.contains(&path) {
                    self.paths.push(path);
                    if self.paths.len() == LIMIT {
                        break;
                    }
                }
            }
        }
    }

    fn save(&self) -> std::io::Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let bytes = serde_json::to_vec(&(self.list, &self.paths))?;
        let temp = file.with_extension("json.tmp");
        std::fs::write(&temp, bytes)?;
        std::fs::rename(temp, file)
    }

    pub fn remember(&mut self, path: &Path) {
        if let Ok(full) = std::path::absolute(path) {
            self.paths.retain(|p| p != &full);
            self.paths.insert(0, full);
            self.paths.truncate(LIMIT);
            let _ = self.save();
        }
    }

    pub fn show(
        &mut self,
        draw: impl FnOnce(&[Recent<'_>], &mut bool) -> Option<RecentPick>,
    ) -> Option<RecentPick> {
        let mut grid = !self.list;
        let files: Vec<_> = self
            .paths
            .iter()
            .map(|path| Recent {
                name: path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default(),
                folder: path
                    .parent()
                    .and_then(Path::file_name)
                    .and_then(|s| s.to_str())
                    .unwrap_or_default(),
                path: path.to_str().unwrap_or_default(),
                thumb: None,
            })
            .collect();
        let picked = draw(&files, &mut grid);
        let mut changed = self.list == grid;
        self.list = !grid;
        match picked {
            Some(RecentPick::Remove(i)) if i < self.paths.len() => {
                self.paths.remove(i);
                changed = true;
            }
            Some(RecentPick::Clear) => {
                self.paths.clear();
                changed = true;
            }
            _ => {}
        }
        if changed {
            let _ = self.save();
        }
        picked
    }

    pub fn path(&self, index: usize) -> Option<PathBuf> {
        self.paths.get(index).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_paths_do_not_crowd_out_recent_files() -> std::io::Result<()> {
        let root = std::env::current_dir()?;
        let mut paths = vec![root.join("first"); LIMIT];
        paths.push(PathBuf::from("relative"));
        paths.push(root.join("second"));
        let mut history = History::default();
        history.restore(&serde_json::to_vec(&(true, paths))?);
        assert!(history.list);
        assert_eq!(history.paths, [root.join("first"), root.join("second")]);
        Ok(())
    }

    #[test]
    fn history_is_bounded_and_removal_only_forgets_the_entry() {
        let mut history = History::default();
        history.restore(b"broken");
        for i in 0..=LIMIT {
            history.remember(Path::new(&format!("scene-{i}")));
        }
        history.remember(Path::new("scene-1"));
        assert_eq!(history.paths.len(), LIMIT);
        assert!(history
            .paths
            .first()
            .is_some_and(|p| p.ends_with("scene-1")));
        history.show(|_, _| Some(RecentPick::Remove(0)));
        assert_eq!(history.paths.len(), LIMIT - 1);
        history.show(|_, _| Some(RecentPick::Clear));
        assert!(history.paths.is_empty());
    }
}
