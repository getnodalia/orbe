// SPDX-License-Identifier: MIT
//! Asking the person for a scene file with the system's own dialog, without freezing the editor.

use egui::Context;
use orbe_export::Target;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

/// What the dialog is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browse {
    /// Pick a scene to open.
    Open,
    /// Pick where to save the scene.
    Save,
    /// Pick where to write the game exported for a system.
    Export(Target),
    /// Pick a 3D model to put in the scene.
    Model,
    /// A scene to put inside the open one.
    Instance,
    /// A picture of heights for a terrain.
    Heights,
}

/// Starts a dialog and returns where its answer will arrive: `Some(path)` when the person
/// chose one, `None` when they closed the dialog.
pub type Launcher = Box<dyn Fn(Browse, Option<PathBuf>, &Context) -> Receiver<Option<PathBuf>>>;

/// The system's file dialog, run on its own thread; the editor is woken when it answers.
pub fn system() -> Launcher {
    Box::new(|kind, near, ctx| {
        let (sender, receiver) = channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("orbe-file-dialog".into())
            .spawn({
                let sender = sender.clone();
                move || {
                    let mut dialog = rfd::FileDialog::new();
                    if kind == Browse::Model {
                        dialog =
                            dialog.add_filter(crate::i18n::tr("3D model"), &["glb", "gltf", "obj"]);
                    } else if kind == Browse::Heights {
                        let known = ["png", "jpg", "jpeg", "webp", "svg", "raw", "r16"];
                        dialog = dialog.add_filter(crate::i18n::tr("Picture"), &known);
                    } else if kind == Browse::Export(Target::Web) {
                        dialog = dialog.add_filter(crate::i18n::tr("Web page"), &["html"]);
                    } else if let Browse::Export(target) = kind {
                        if target.zipped() {
                            dialog = dialog.add_filter("Zip", &["zip"]);
                        }
                    } else {
                        let extensions: &[&str] = if kind == Browse::Save {
                            &[orbe_scene::EXTENSION]
                        } else {
                            &[orbe_scene::EXTENSION, orbe_scene::OLDER_EXTENSION]
                        };
                        dialog = dialog.add_filter(crate::i18n::tr("Orbe scene"), extensions);
                    }
                    if matches!(kind, Browse::Open | Browse::Instance) {
                        dialog = dialog
                            .add_filter(crate::i18n::tr("Scenes to import"), &["tscn", "scn"]);
                    }
                    if let Some(dir) = near.as_deref().and_then(Path::parent) {
                        if dir.is_dir() {
                            dialog = dialog.set_directory(dir);
                        }
                    }
                    let chosen = match kind {
                        Browse::Open | Browse::Model | Browse::Instance | Browse::Heights => {
                            dialog.pick_file()
                        }
                        Browse::Save => dialog.set_file_name("scene.orb").save_file(),
                        Browse::Export(target) => {
                            let root = near.as_deref().and_then(crate::assets::project_root);
                            let name = root.map_or_else(
                                || target.game_file(""),
                                |r| crate::export::suggested_name(&r, target),
                            );
                            dialog.set_file_name(name).save_file()
                        }
                    };
                    let _ = sender.send(chosen);
                    ctx.request_repaint();
                }
            });
        if spawned.is_err() {
            let _ = sender.send(None);
        }
        receiver
    })
}

/// The path with the extension scenes use, unless it has one already.
pub fn with_scene_extension(path: PathBuf) -> PathBuf {
    if path.extension().is_some() {
        path
    } else {
        path.with_extension(orbe_scene::EXTENSION)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_name_gets_the_scene_extension() {
        assert_eq!(
            with_scene_extension(PathBuf::from("/a/level")),
            PathBuf::from("/a/level.orb")
        );
        assert_eq!(
            with_scene_extension(PathBuf::from("/a/level.tscn")),
            PathBuf::from("/a/level.tscn")
        );
    }
}
