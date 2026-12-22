// SPDX-License-Identifier: MIT
//! The images a scene names, loaded from the project's folder off the window thread.

use egui::Context;
use orbe_core::Variant;
use orbe_core::{ResPath, Scheme};
use orbe_render::{Font, Texture, Textures};
use orbe_scene::SceneTree;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

/// Largest image file that is read, in bytes.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Most distinct images one scene may ask for.
const MAX_IMAGES: usize = 1024;

struct Job {
    epoch: u64,
    key: String,
    file: PathBuf,
    font: bool,
}

/// A file that was read and decoded.
enum Loaded {
    Image(Texture),
    Font(Font),
}

struct Done {
    epoch: u64,
    key: String,
    result: Result<Loaded, String>,
}

/// The textures of the open scene.
pub struct Assets {
    textures: Textures,
    /// Where `res://` starts, and where a plain relative path starts; none until the scene has a
    /// file.
    root: Option<PathBuf>,
    /// The folder the scene file is in.
    folder: Option<PathBuf>,
    /// Whether the person was told that images need a saved scene.
    told_unsaved: bool,
    /// Bumped whenever the root changes, so a late answer for an old root is dropped.
    epoch: u64,
    /// Bumped whenever a texture arrives, so the picture is drawn again.
    generation: u64,
    /// The values already asked for.
    seen: BTreeSet<String>,
    /// How many were asked for and have not arrived.
    pending: usize,
    /// The stamp of the tree last scanned.
    scanned: Option<u64>,
    jobs: Sender<Job>,
    done: Receiver<Done>,
}

/// The folder `res://` means for a scene saved at `scene`: the nearest folder above it that holds
/// a `project.orbe`, or else the scene's own folder.
pub fn project_root(scene: &Path) -> Option<PathBuf> {
    let folder = scene.parent()?;
    let folder = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    let found = folder
        .ancestors()
        .take(32)
        .find(|dir| dir.join(orbe_project::FILE_NAME).is_file());
    Some(found.unwrap_or(folder).to_path_buf())
}

/// The file a `texture` value names under `root`. `res://` paths start at the project root and
/// plain ones at the scene's folder; neither may leave the root.
pub fn locate(root: &Path, scene_folder: &Path, value: &str) -> Result<PathBuf, String> {
    locate_as(root, scene_folder, value, "png", "PNG images")
}

/// Like [`locate`] for a file with the extension `extension`; `what` names such files in errors.
pub fn locate_as(
    root: &Path,
    scene_folder: &Path,
    value: &str,
    extension: &str,
    what: &str,
) -> Result<PathBuf, String> {
    let (base, tail) = if value.starts_with("res://") {
        (root, value.to_string())
    } else if value.starts_with("user://") {
        return Err("files in user:// are not loaded in the editor".into());
    } else if value.contains("://") || value.starts_with('/') {
        return Err("the path must be inside the project".into());
    } else {
        (scene_folder, format!("res://{value}"))
    };
    let path = ResPath::parse(&tail).map_err(|e| e.to_string())?;
    if path.scheme() != Scheme::Res {
        return Err("the path must be inside the project".into());
    }
    if path.extension().as_deref() != Some(extension) {
        return Err(format!("only {what} are loaded"));
    }
    let mut file = base.to_path_buf();
    file.extend(path.segments());
    Ok(file)
}

fn load(file: &Path, font: bool) -> Result<Loaded, String> {
    let len = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
    if len > MAX_FILE_BYTES {
        return Err("the file is too large".into());
    }
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    if font {
        Font::from_bytes(bytes)
            .map(Loaded::Font)
            .map_err(|e| e.to_string())
    } else {
        Texture::from_png(&bytes)
            .map(Loaded::Image)
            .map_err(|e| e.to_string())
    }
}

/// The file a `font` value names: a `.ttf` or `.otf` inside the project.
fn locate_font(root: &Path, scene_folder: &Path, value: &str) -> Result<PathBuf, String> {
    let extension = if value.to_ascii_lowercase().ends_with(".otf") {
        "otf"
    } else {
        "ttf"
    };
    locate_as(
        root,
        scene_folder,
        value,
        extension,
        "TrueType and OpenType fonts",
    )
}

impl Assets {
    /// A store with nothing in it; images are decoded on a thread that wakes `ctx` when one is
    /// ready.
    pub fn new(ctx: &Context) -> Assets {
        let (jobs, job_rx) = channel::<Job>();
        let (done_tx, done) = channel::<Done>();
        let ctx = ctx.clone();
        // The thread ends when the store is dropped and the job channel closes.
        let _ = std::thread::Builder::new()
            .name("orbe-assets".into())
            .spawn(move || {
                while let Ok(job) = job_rx.recv() {
                    let result = load(&job.file, job.font);
                    let sent = done_tx.send(Done {
                        epoch: job.epoch,
                        key: job.key,
                        result,
                    });
                    if sent.is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
        Assets {
            textures: Textures::new(),
            root: None,
            folder: None,
            told_unsaved: false,
            epoch: 0,
            generation: 0,
            seen: BTreeSet::new(),
            pending: 0,
            scanned: None,
            jobs,
            done,
        }
    }

    /// Tells the store which file the scene is saved in (`None` for a new scene). The images are
    /// asked for again when the folder they are read from changes.
    pub fn set_scene(&mut self, scene: Option<&Path>) {
        self.scanned = None;
        self.told_unsaved = false;
        let folder = scene.and_then(Path::parent).map(|p| {
            if p.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                p.to_path_buf()
            }
        });
        let root = scene.and_then(project_root);
        if root != self.root || folder != self.folder {
            self.folder = folder;
            self.root = root;
            self.epoch += 1;
            self.textures = Textures::new();
            self.seen.clear();
            self.pending = 0;
            self.generation += 1;
        }
    }

    /// The file a `value` of the scene names, with the extension `extension` (`what` names such
    /// files in errors); `Err` while the scene has no file or when the path is not allowed.
    pub fn resolve(&self, value: &str, extension: &str, what: &str) -> Result<PathBuf, String> {
        match (&self.root, &self.folder) {
            (Some(root), Some(folder)) => locate_as(root, folder, value, extension, what),
            _ => Err("save the scene to load its files".into()),
        }
    }

    /// The images loaded so far.
    pub fn textures(&self) -> &Textures {
        &self.textures
    }

    /// A number that changes whenever an image arrives.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// How many images were asked for and have not arrived.
    #[cfg(test)]
    pub fn pending(&self) -> usize {
        self.pending
    }

    /// Takes in the images that have arrived, asks for those `tree` names that were not asked for
    /// yet, and returns one message per image that could not be loaded. The tree is only scanned
    /// when `stamp` differs from the last call's.
    pub fn refresh(&mut self, tree: &SceneTree, stamp: u64) -> Vec<String> {
        let mut problems = Vec::new();
        while let Ok(done) = self.done.try_recv() {
            if done.epoch != self.epoch {
                continue;
            }
            self.pending = self.pending.saturating_sub(1);
            match done.result {
                Ok(Loaded::Image(texture)) => {
                    if self.textures.insert(&done.key, texture) {
                        self.generation += 1;
                    }
                }
                Ok(Loaded::Font(font)) => {
                    if self.textures.insert_font(&done.key, font) {
                        self.generation += 1;
                    }
                }
                Err(e) => problems.push(format!("{}: {e}", done.key)),
            }
        }
        if self.scanned == Some(stamp) {
            return problems;
        }
        self.scanned = Some(stamp);
        let mut wanted: BTreeSet<(&str, bool)> = BTreeSet::new();
        for h in tree.subtree(tree.root()) {
            let keys = orbe_render::PICTURE_KEYS.map(|k| (k, false));
            for (key, font) in keys {
                if let Some(Variant::Str(s)) = tree.property(h, key) {
                    if !s.is_empty() {
                        wanted.insert((s.as_str(), font));
                    }
                }
            }
            wanted.extend(orbe_render::font(tree, h).map(|s| (s, true)));
        }
        for (value, font) in wanted {
            // A font and an image never share an entry, whatever their paths.
            let seen_key = if font {
                format!("font:{value}")
            } else {
                value.to_string()
            };
            if self.seen.contains(&seen_key) {
                continue;
            }
            if self.seen.len() >= MAX_IMAGES {
                problems.push("the scene names too many images".into());
                break;
            }
            self.seen.insert(seen_key.clone());
            let (Some(root), Some(folder)) = (self.root.clone(), self.folder.clone()) else {
                if !self.told_unsaved {
                    self.told_unsaved = true;
                    problems.push("save the scene to load its images".into());
                }
                // Asked again once the scene has a file.
                self.seen.remove(&seen_key);
                continue;
            };
            let located = if font {
                locate_font(&root, &folder, value)
            } else {
                locate(&root, &folder, value)
            };
            match located {
                Ok(file) => {
                    self.pending += 1;
                    let job = Job {
                        epoch: self.epoch,
                        key: value.to_string(),
                        file,
                        font,
                    };
                    if self.jobs.send(job).is_err() {
                        self.pending -= 1;
                        problems.push(format!("{value}: the file loader stopped"));
                    }
                }
                Err(e) => problems.push(format!("{value}: {e}")),
            }
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn res_paths_start_at_the_root_and_plain_ones_at_the_scene() {
        let root = Path::new("/p");
        let scene = Path::new("/p/levels");
        assert_eq!(
            locate(root, scene, "res://art/a.png"),
            Ok(PathBuf::from("/p/art/a.png"))
        );
        assert_eq!(
            locate(root, scene, "art/a.PNG"),
            Ok(PathBuf::from("/p/levels/art/a.PNG"))
        );
        // A plain path stays inside the scene's folder; `res://` reaches the rest.
        assert!(locate(root, scene, "../a.png").is_err());
    }

    #[test]
    fn paths_cannot_leave_the_project() {
        let root = Path::new("/p");
        for bad in [
            "res://../a.png",
            "../../a.png",
            "/etc/a.png",
            "file:///etc/a.png",
            "res://a\\b.png",
            "user://a.png",
            "res://a.jpg",
            "res://noext",
        ] {
            assert!(locate(root, root, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_project_folder_is_the_nearest_one_with_a_project_file() {
        let dir = std::env::temp_dir().join(format!("orbe-assets-root-{}", std::process::id()));
        let deep = dir.join("a/b");
        std::fs::create_dir_all(&deep).unwrap();
        assert_eq!(project_root(&deep.join("s.orbe")), Some(deep.clone()));
        std::fs::write(dir.join(orbe_project::FILE_NAME), "").unwrap();
        assert_eq!(project_root(&deep.join("s.orbe")), Some(dir.clone()));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(project_root(Path::new("s.orbe")), Some(PathBuf::from(".")));
    }
}
