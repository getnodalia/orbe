// SPDX-License-Identifier: MIT
//! Opening scenes made for other engines: the importer reads them, the editor opens the result as
//! a new Orbe scene that is saved beside the original, never over it.

use std::path::{Path, PathBuf};

use orbe_import::{
    externals_to_paths, import_binary_scene, import_scene, is_binary, resources_to_properties,
};
use orbe_scene::{SceneTree, MAX_FILE_BYTES};

/// A scene read from a file that is not Orbe's own.
pub struct Imported {
    /// The nodes, with their images as plain paths.
    pub tree: SceneTree,
    /// How many things the importer had to skip or keep as markers.
    pub notes: usize,
}

/// Whether `path` is a scene to import rather than one of Orbe's own.
pub fn is_foreign(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("tscn") || e.eq_ignore_ascii_case("scn"))
}

/// Reads and converts the scene in `path`. The error says what is wrong in a sentence.
pub fn read(path: &Path) -> Result<Imported, String> {
    let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let len = std::fs::metadata(path).map_err(|e| fail(&e))?.len();
    if len > MAX_FILE_BYTES as u64 {
        return Err(fail(&"file is too large"));
    }
    let bytes = std::fs::read(path).map_err(|e| fail(&e))?;
    let scene = if is_binary(&bytes) {
        import_binary_scene(&bytes)
    } else {
        let text = std::str::from_utf8(&bytes).map_err(|e| fail(&e))?;
        import_scene(text)
    }
    .map_err(|e| fail(&e))?;
    let mut tree = scene.tree;
    externals_to_paths(&mut tree);
    let left_out = resources_to_properties(&mut tree, &scene.sub_resources);
    Ok(Imported {
        tree,
        notes: scene.warnings.len() + left_out.len(),
    })
}

/// Where the converted scene would be saved: beside the original, with Orbe's extension. `None`
/// when a file is already there, so saving asks instead of overwriting it.
pub fn native_path(path: &Path) -> Option<PathBuf> {
    let beside = path.with_extension(orbe_scene::EXTENSION);
    let older = path.with_extension(orbe_scene::OLDER_EXTENSION);
    (!beside.exists() && !older.exists()).then_some(beside)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("orbe-foreign-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const TEXT: &str = "[gd_scene format=3]\n\n[node name=\"Root\" type=\"Node2D\"]\nposition = Vector2(10, 20)\n\n[node name=\"Kid\" type=\"Node2D\" parent=\".\"]\n";

    #[test]
    fn recognises_scenes_to_import() {
        assert!(is_foreign(Path::new("a/level.tscn")));
        assert!(is_foreign(Path::new("a/LEVEL.SCN")));
        assert!(!is_foreign(Path::new("a/level.orbe")));
        assert!(!is_foreign(Path::new("a/level")));
    }

    #[test]
    fn reads_a_text_scene() {
        let d = dir("text");
        let file = d.join("level.tscn");
        std::fs::write(&file, TEXT).unwrap();
        let imported = read(&file).unwrap();
        assert_eq!(imported.tree.subtree(imported.tree.root()).len(), 2);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn says_what_is_wrong_with_a_bad_file() {
        let d = dir("bad");
        let file = d.join("level.tscn");
        std::fs::write(&file, "not a scene").unwrap();
        let e = read(&file).err().unwrap();
        assert!(e.contains("level.tscn"), "{e}");
        std::fs::write(&file, [0xff, 0xfe, 0x00]).unwrap();
        assert!(read(&file).is_err());
        assert!(read(&d.join("missing.tscn")).is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn never_overwrites_a_scene_that_exists() {
        let d = dir("native");
        let file = d.join("level.tscn");
        assert_eq!(native_path(&file), Some(d.join("level.orb")));
        std::fs::write(d.join("level.orbe"), "x").unwrap();
        assert_eq!(native_path(&file), None);
        let _ = std::fs::remove_dir_all(d);
    }
}
