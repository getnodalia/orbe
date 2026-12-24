// SPDX-License-Identifier: MIT
//! Bringing a 3D model file into a project, so that a scene can name it.

use crate::i18n::{tr, tr_with};
use orbe_core::ResPath;
use std::path::{Path, PathBuf};

/// Largest model that is copied into a project, in bytes.
const MAX_MODEL_BYTES: u64 = 256 * 1024 * 1024;
/// The folder of the project that models from elsewhere are copied to.
const FOLDER: &str = "models";

/// Whether `path` is a model file a mesh can show.
pub fn is_model(path: &Path) -> bool {
    path.to_str().is_some_and(orbe_render3d::is_model_path)
}

fn res_value(root: &Path, file: &Path) -> Option<String> {
    let inside = file.strip_prefix(root).ok()?;
    let mut parts = Vec::new();
    for part in inside.components() {
        parts.push(part.as_os_str().to_str()?);
    }
    let value = format!("res://{}", parts.join("/"));
    ResPath::parse(&value).ok().map(|_| value)
}

/// The `mesh` value that names `file` in the project at `root`. A `.glb` from outside the project
/// is copied into its `models` folder first, without ever replacing a different file; a `.gltf`
/// from outside is refused, because it names other files that would be left behind.
pub fn bring(root: &Path, file: &Path) -> Result<String, String> {
    let fail = |e: std::io::Error| format!("{}: {e}", file.display());
    let file = file.canonicalize().map_err(fail)?;
    let root = root.canonicalize().map_err(fail)?;
    if let Some(value) = res_value(&root, &file) {
        return Ok(value);
    }
    let glb = file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("glb"));
    if !glb {
        return Err(tr(
            "Export the model as a .glb file, or move it into the project",
        ));
    }
    if std::fs::metadata(&file).map_err(fail)?.len() > MAX_MODEL_BYTES {
        return Err(tr_with(
            "{}: the file is too large",
            &file.display().to_string(),
        ));
    }
    let bytes = std::fs::read(&file).map_err(fail)?;
    let folder = root.join(FOLDER);
    std::fs::create_dir_all(&folder).map_err(fail)?;
    let target = free_name(&folder, &file, &bytes)?;
    if !target.exists() {
        std::fs::write(&target, &bytes).map_err(fail)?;
    }
    res_value(&root, &target).ok_or_else(|| tr("The model's name cannot be used in a project"))
}

/// `name.glb` in `folder`, or `name-2.glb` and so on when that name holds something else.
fn free_name(folder: &Path, file: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("model");
    for n in 1..1000 {
        let name = if n == 1 {
            format!("{stem}.glb")
        } else {
            format!("{stem}-{n}.glb")
        };
        let target = folder.join(name);
        match std::fs::read(&target) {
            Ok(there) if there != bytes => {}
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("{}: {e}", target.display()));
            }
            _ => return Ok(target),
        }
    }
    Err(tr("There are too many models with that name"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_from_elsewhere_is_copied_without_replacing_another() {
        let base = std::env::temp_dir().join(format!("orbe-models-{}", std::process::id()));
        let project = base.join("game");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(base.join("out")).unwrap();
        let out = base.join("out/vase.glb");
        std::fs::write(&out, b"one").unwrap();
        assert_eq!(bring(&project, &out).unwrap(), "res://models/vase.glb");
        // The same file again is the same model.
        assert_eq!(bring(&project, &out).unwrap(), "res://models/vase.glb");
        std::fs::write(&out, b"two").unwrap();
        assert_eq!(bring(&project, &out).unwrap(), "res://models/vase-2.glb");
        assert_eq!(
            std::fs::read(project.join("models/vase.glb")).unwrap(),
            b"one"
        );
        // One already in the project stays where it is.
        assert_eq!(
            bring(&project, &project.join("models/vase.glb")).unwrap(),
            "res://models/vase.glb"
        );
        let text = base.join("out/vase.gltf");
        std::fs::write(&text, b"{}").unwrap();
        assert!(bring(&project, &text).is_err());
        assert!(bring(&project, &base.join("out/none.glb")).is_err());
        std::fs::remove_dir_all(base).unwrap();
    }
}
