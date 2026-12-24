// SPDX-License-Identifier: MIT
//! Renaming a file or folder of the project, keeping the scenes that name it pointing at it.

use crate::i18n::tr;
use std::path::{Path, PathBuf};

/// Most scene files read while looking for references.
const MAX_SCENES: usize = 2000;
/// Largest scene file rewritten, in bytes.
const MAX_SCENE_BYTES: u64 = 16 * 1024 * 1024;
/// Deepest folder looked into.
const MAX_DEPTH: usize = 16;

/// What a rename did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Renamed {
    /// Where the file is now.
    pub(crate) to: PathBuf,
    /// How many scene files were rewritten.
    pub(crate) updated: usize,
}

fn valid(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('.')
        && !name.contains(['/', '\\', '"', '\'', ':'])
        && !name.chars().any(char::is_control)
}

/// `path` below `root` as `res://` writes it.
fn below(root: &Path, path: &Path) -> Option<String> {
    let parts: Option<Vec<&str>> = path
        .strip_prefix(root)
        .ok()?
        .components()
        .map(|c| c.as_os_str().to_str())
        .collect();
    Some(parts?.join("/"))
}

/// The `.orbe` files of the project, the hidden ones left out.
fn scenes(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in read.flatten() {
        if found.len() >= MAX_SCENES {
            return;
        }
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() && depth < MAX_DEPTH {
            scenes(&path, depth + 1, found);
        } else if kind.is_file() && path.extension().is_some_and(|e| e == "orbe") {
            found.push(path);
        }
    }
}

/// `text` with every `old` that is a whole reference replaced by `new`: one that ends at a quote,
/// and for a folder also one that goes on into it. References inside a script, where the quote is
/// written escaped, count too.
fn replace_references(text: &str, old: &str, new: &str, folder: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once(old) {
        out.push_str(before);
        let ends = after.starts_with(['"', '\\', '\'']) || (folder && after.starts_with('/'));
        out.push_str(if ends { new } else { old });
        rest = after;
    }
    out.push_str(rest);
    out
}

fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
    let beside = path.with_extension("orbe.tmp");
    std::fs::write(&beside, text)?;
    std::fs::rename(&beside, path)
}

/// Gives the file or folder at `from`, inside the project at `root`, the name `name` in the folder
/// it is in, and rewrites what the project's scenes say about it.
pub(crate) fn rename(root: &Path, from: &Path, name: &str) -> Result<Renamed, String> {
    let name = name.trim();
    if !valid(name) {
        return Err(tr("That name cannot be used"));
    }
    let outside = || tr("That file is not in the project");
    let old = below(root, from)
        .filter(|p| !p.is_empty())
        .ok_or_else(outside)?;
    if from
        .file_name()
        .is_some_and(|n| n == orbe_project::FILE_NAME)
    {
        return Err(tr("The project file keeps its name"));
    }
    let folder = from.parent().ok_or_else(outside)?;
    let to = folder.join(name);
    if to.symlink_metadata().is_ok() {
        return Err(tr("There is already a file with that name"));
    }
    let new = below(root, &to).ok_or_else(outside)?;
    let is_folder = from.is_dir();
    std::fs::rename(from, &to).map_err(|e| e.to_string())?;

    let old_name = old.rsplit('/').next().unwrap_or(&old);
    let mut found = Vec::new();
    scenes(root, 0, &mut found);
    let mut updated = 0;
    let mut failed = Vec::new();
    for scene in found {
        if scene.metadata().map_or(true, |m| m.len() > MAX_SCENE_BYTES) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&scene) else {
            continue;
        };
        let mut changed = replace_references(
            &text,
            &format!("res://{old}"),
            &format!("res://{new}"),
            is_folder,
        );
        // A scene beside the file may name it without `res://`.
        if scene.parent() == Some(folder) {
            changed = changed.replace(&format!("\"{old_name}\""), &format!("\"{name}\""));
            if is_folder {
                changed = changed.replace(&format!("\"{old_name}/"), &format!("\"{name}/"));
            }
        }
        if changed == text {
            continue;
        }
        match write_whole(&scene, &changed) {
            Ok(()) => updated += 1,
            Err(e) => failed.push(format!("{}: {e}", scene.display())),
        }
    }
    if failed.is_empty() {
        Ok(Renamed { to, updated })
    } else {
        Err(failed.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbe-rename-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("art")).unwrap();
        std::fs::write(dir.join("art/hero.png"), b"x").unwrap();
        std::fs::write(dir.join("art/hero.png.old"), b"y").unwrap();
        dir
    }

    #[test]
    fn the_scenes_follow_the_file() {
        let root = project("file");
        std::fs::write(
            root.join("level.orbe"),
            "texture = \"res://art/hero.png\"\nother = \"res://art/hero.png.old\"\n\
             script = \"load(\\\"res://art/hero.png\\\")\"\n",
        )
        .unwrap();
        std::fs::write(root.join("art/near.orbe"), "texture = \"hero.png\"\n").unwrap();
        let done = rename(&root, &root.join("art/hero.png"), "knight.png").unwrap();
        assert_eq!(done.updated, 2);
        assert!(done.to.is_file() && !root.join("art/hero.png").exists());
        let level = std::fs::read_to_string(root.join("level.orbe")).unwrap();
        assert_eq!(
            level,
            "texture = \"res://art/knight.png\"\nother = \"res://art/hero.png.old\"\n\
             script = \"load(\\\"res://art/knight.png\\\")\"\n"
        );
        let near = std::fs::read_to_string(root.join("art/near.orbe")).unwrap();
        assert_eq!(near, "texture = \"knight.png\"\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_takes_what_is_in_it_and_bad_names_are_refused() {
        let root = project("folder");
        std::fs::write(root.join("level.orbe"), "t = \"res://art/hero.png\"\n").unwrap();
        let art = root.join("art");
        for bad in ["", "..", "a/b", "c\\d", "say\"so", ".hidden"] {
            assert!(rename(&root, &art, bad).is_err(), "{bad}");
        }
        assert!(rename(&root, &art, "level.orbe").is_err());
        assert!(rename(&root, &root, "x").is_err());
        assert_eq!(rename(&root, &art, "pictures").unwrap().updated, 1);
        let level = std::fs::read_to_string(root.join("level.orbe")).unwrap();
        assert_eq!(level, "t = \"res://pictures/hero.png\"\n");
        let _ = std::fs::remove_dir_all(&root);
    }
}
