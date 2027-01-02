// SPDX-License-Identifier: MIT
//! Renaming or moving a file or folder of the project, keeping the scenes that name it pointing at it.

use crate::i18n::tr;
use std::path::{Path, PathBuf};

/// Most scene files read while looking for references.
const MAX_SCENES: usize = 2000;
/// Largest scene file rewritten, in bytes.
const MAX_SCENE_BYTES: u64 = 16 * 1024 * 1024;
/// Most folders offered to move a file into.
const MAX_FOLDERS: usize = 200;
/// Deepest folder looked into.
const MAX_DEPTH: usize = 16;

/// What a rename or a move did.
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

/// Files that can name other resources relative to their own folder.
fn tracks_references(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    orbe_scene::is_scene_extension(ext)
        || ext == orbe_scene::THEME_EXTENSION
        || ext == orbe_paint::EXTENSION
}

/// The scene and project files of the project, the hidden ones left out.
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
        } else if kind.is_file() && tracks_references(&path) {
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

pub(crate) fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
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
    relocate(root, from, &folder.join(name), &old)
}

/// Moves the file or folder at `from` into the folder `into`, both inside the project at `root`,
/// and rewrites what the project's scenes say about it.
pub(crate) fn move_into(root: &Path, from: &Path, into: &Path) -> Result<Renamed, String> {
    let outside = || tr("That file is not in the project");
    let old = below(root, from)
        .filter(|p| !p.is_empty())
        .ok_or_else(outside)?;
    let name = from.file_name().ok_or_else(outside)?;
    if name == orbe_project::FILE_NAME {
        return Err(tr("The project file stays where it is"));
    }
    below(root, into).ok_or_else(outside)?;
    if !into.is_dir() || into.starts_with(from) {
        return Err(tr("It cannot be moved there"));
    }
    relocate(root, from, &into.join(name), &old)
}

/// Every folder of the project, the root first, the hidden ones left out.
pub(crate) fn folders(root: &Path) -> Vec<PathBuf> {
    let mut found = vec![root.to_path_buf()];
    let mut next = 0;
    while let Some(folder) = found.get(next).cloned() {
        next += 1;
        let Ok(read) = std::fs::read_dir(folder) else {
            continue;
        };
        let mut inside: Vec<PathBuf> = read
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|k| k.is_dir()))
            .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
            .map(|e| e.path())
            .collect();
        inside.sort();
        let room = MAX_FOLDERS.saturating_sub(found.len());
        found.extend(inside.into_iter().take(room));
    }
    found
}

/// Writes the bare names a scene that leaves its folder used for its neighbours as `res://`
/// paths, so that they still reach them.
fn keep_neighbours(root: &Path, scene: &Path, was_in: &Path) -> std::io::Result<bool> {
    if scene.metadata()?.len() > MAX_SCENE_BYTES {
        return Ok(false);
    }
    let text = std::fs::read_to_string(scene)?;
    let mut changed = text.clone();
    for entry in std::fs::read_dir(was_in)?.flatten() {
        let (Ok(name), Some(path)) = (entry.file_name().into_string(), below(root, &entry.path()))
        else {
            continue;
        };
        changed = changed.replace(&format!("\"{name}\""), &format!("\"res://{path}\""));
    }
    if changed == text {
        return Ok(false);
    }
    write_whole(scene, &changed)?;
    Ok(true)
}

/// Puts `from`, which the project calls `old`, at `to` and follows it in the scenes.
fn relocate(root: &Path, from: &Path, to: &Path, old: &str) -> Result<Renamed, String> {
    let outside = || tr("That file is not in the project");
    let folder = from.parent().ok_or_else(outside)?;
    let to = to.to_path_buf();
    if to.symlink_metadata().is_ok() {
        return Err(tr("There is already a file with that name"));
    }
    let new = below(root, &to).ok_or_else(outside)?;
    let is_folder = from.is_dir();
    std::fs::rename(from, &to).map_err(|e| e.to_string())?;

    let old_name = old.rsplit('/').next().unwrap_or(old);
    let name = to.file_name().and_then(|n| n.to_str()).unwrap_or(old_name);
    let moved = to.parent() != Some(folder);
    let mut found = Vec::new();
    scenes(root, 0, &mut found);
    let mut updated = 0;
    let mut failed = Vec::new();
    if moved && !is_folder && tracks_references(&to) {
        match keep_neighbours(root, &to, folder) {
            Ok(true) => updated += 1,
            Ok(false) => {}
            Err(e) => failed.push(format!("{}: {e}", to.display())),
        }
    }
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
            // A bare name cannot reach into another folder.
            let now = if moved {
                format!("res://{new}")
            } else {
                name.to_string()
            };
            changed = changed.replace(&format!("\"{old_name}\""), &format!("\"{now}\""));
            if is_folder {
                changed = changed.replace(&format!("\"{old_name}/"), &format!("\"{now}/"));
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
    fn a_moved_file_is_still_found_and_still_finds_its_neighbours() {
        let root = project("move");
        std::fs::create_dir_all(root.join("levels/deep")).unwrap();
        std::fs::write(root.join("art/near.orbe"), "texture = \"hero.png\"\n").unwrap();
        std::fs::write(root.join("level.orbe"), "t = \"res://art/hero.png\"\n").unwrap();
        let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();

        move_into(&root, &root.join("art/near.orbe"), &root.join("levels")).unwrap();
        assert_eq!(
            read("levels/near.orbe"),
            "texture = \"res://art/hero.png\"\n"
        );

        move_into(&root, &root.join("art/hero.png"), &root.join("levels")).unwrap();
        assert_eq!(read("level.orbe"), "t = \"res://levels/hero.png\"\n");
        assert_eq!(
            read("levels/near.orbe"),
            "texture = \"res://levels/hero.png\"\n"
        );

        let levels = root.join("levels");
        assert!(move_into(&root, &levels, &levels.join("deep")).is_err());
        assert!(move_into(&root, &levels, &root).is_err(), "already there");
        assert!(move_into(&root, &root.join("level.orbe"), &std::env::temp_dir()).is_err());
        let all = folders(&root);
        assert_eq!(all[0], root);
        assert!(all.contains(&levels.join("deep")), "{all:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn moving_a_paint_or_its_image_keeps_the_link() {
        let root = project("move-paint");
        let art = root.join("art");
        let paint = art.join("coat.paint");
        std::fs::write(&paint, "picture = \"hero.png\"\n").unwrap();
        let moved = move_into(&root, &paint, &root).unwrap().to;
        let read = || std::fs::read_to_string(&moved).unwrap();
        assert_eq!(read(), "picture = \"res://art/hero.png\"\n");
        move_into(&root, &art.join("hero.png"), &root).unwrap();
        assert_eq!(read(), "picture = \"res://hero.png\"\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_moved_scene_with_the_current_extension_finds_its_neighbours() {
        let root = project("move-orb");
        std::fs::create_dir_all(root.join("levels")).unwrap();
        std::fs::write(root.join("art/near.orb"), "texture = \"hero.png\"\n").unwrap();

        move_into(&root, &root.join("art/near.orb"), &root.join("levels")).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("levels/near.orb")).unwrap(),
            "texture = \"res://art/hero.png\"\n"
        );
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
