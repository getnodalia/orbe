// SPDX-License-Identifier: MIT
//! The images, fonts and models a scene names, loaded from the project's folder off the window
//! thread. A model file that changes on disk (saved again from Relieve, say) is read again.

use egui::Context;
use orbe_core::{ResPath, Scheme};
use orbe_render::{Font, Texture, Textures};
use orbe_render3d::{model_paths, Model3d, Models};
use orbe_scene::SceneTree;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant, SystemTime};

/// Largest image file that is read, in bytes.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Most distinct images one scene may ask for.
const MAX_IMAGES: usize = 1024;
/// Most distinct model files one scene may ask for.
const MAX_MODELS: usize = 256;
/// How often the model files are looked at for changes.
const WATCH_EVERY: Duration = Duration::from_secs(1);

struct Job {
    epoch: u64,
    key: String,
    file: PathBuf,
    kind: Kind,
}

/// What a file is read as.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Image,
    Font,
    /// A model, with the project's folder its side files may not leave.
    Model(PathBuf),
}

/// A file that was read and decoded.
enum Loaded {
    Image(Texture),
    Font(Font),
    Model(Model3d),
}

/// What tells whether a file was written again: its time and size, or nothing while it is missing.
type Stamp = Option<(SystemTime, u64)>;

fn stamp_of(file: &Path) -> Stamp {
    let meta = std::fs::metadata(file).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

struct Watched {
    file: PathBuf,
    stamp: Stamp,
}

struct Done {
    epoch: u64,
    key: String,
    result: Result<Loaded, String>,
}

/// The files of the open scene.
pub struct Assets {
    textures: Textures,
    models: Models,
    /// The model files asked for, by the value the scene gives.
    watched: BTreeMap<String, Watched>,
    looked: Instant,
    /// Wakes the window so a changed model is noticed while nothing else happens.
    ctx: Context,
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
/// a project file, or else the scene's own folder.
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
        .find(|dir| orbe_project::file_in(dir).is_file());
    Some(found.unwrap_or(folder).to_path_buf())
}

/// The file a `texture` value names under `root`. `res://` paths start at the project root and
/// plain ones at the scene's folder; neither may leave the root.
pub fn locate(root: &Path, scene_folder: &Path, value: &str) -> Result<PathBuf, String> {
    locate_as(
        root,
        scene_folder,
        value,
        &["png", "jpg", "jpeg", "webp", "svg"],
        "PNG and JPEG images",
    )
}

/// Like [`locate`] for a file with one of `extensions`; `what` names such files in errors.
pub fn locate_as(
    root: &Path,
    scene_folder: &Path,
    value: &str,
    extensions: &[&str],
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
    let extension = path.extension().map(|e| e.to_ascii_lowercase());
    if !extension.is_some_and(|e| extensions.contains(&e.as_str())) {
        return Err(format!("only {what} are loaded"));
    }
    let mut file = base.to_path_buf();
    file.extend(path.segments());
    Ok(file)
}

fn read_bytes(file: &Path) -> Result<Vec<u8>, String> {
    let len = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
    if len > MAX_FILE_BYTES {
        return Err("the file is too large".into());
    }
    std::fs::read(file).map_err(|e| e.to_string())
}

fn load(file: &Path, kind: &Kind) -> Result<Loaded, String> {
    let bytes = read_bytes(file)?;
    match kind {
        Kind::Font => Font::from_bytes(bytes)
            .map(Loaded::Font)
            .map_err(|e| e.to_string()),
        Kind::Image => Texture::from_image(&bytes)
            .map(Loaded::Image)
            .map_err(|e| e.to_string()),
        Kind::Model(root) => {
            Model3d::read(&bytes, &mut |name| read_bytes(&beside(root, file, name)?))
                .map(Loaded::Model)
        }
    }
}

/// The file a `.gltf` names beside itself: relative to the model's folder and inside the project.
fn beside(root: &Path, model: &Path, name: &str) -> Result<PathBuf, String> {
    let outside = || "the path must be inside the project".to_string();
    let folder = model
        .parent()
        .and_then(|p| p.strip_prefix(root).ok())
        .ok_or_else(outside)?;
    // Moving a paint or its picture can turn a local name into a project path.
    if model.extension().and_then(|e| e.to_str()) == Some(orbe_paint::EXTENSION)
        && name.starts_with("res://")
    {
        return locate(root, root, name);
    }
    if name.contains("://") || name.starts_with('/') {
        return Err(outside());
    }
    let mut parts = Vec::new();
    for part in folder.components() {
        parts.push(part.as_os_str().to_str().ok_or_else(outside)?);
    }
    parts.push(name);
    let path = ResPath::parse(&format!("res://{}", parts.join("/"))).map_err(|_| outside())?;
    let mut file = root.to_path_buf();
    file.extend(path.segments());
    Ok(file)
}

/// The file a `mesh` value names: a `.glb`, `.gltf` or `.obj` inside the project.
pub fn locate_model(root: &Path, scene_folder: &Path, value: &str) -> Result<PathBuf, String> {
    let lower = value.to_ascii_lowercase();
    let kinds = ["gltf", "obj", "png", "jpg", "jpeg", "webp", "svg"];
    let extension = kinds
        .into_iter()
        .chain([orbe_paint::EXTENSION, orbe_scene::THEME_EXTENSION])
        .find(|e| lower.ends_with(&format!(".{e}")))
        .unwrap_or("glb");
    locate_as(root, scene_folder, value, &[extension], "3D models")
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
        &[extension],
        "TrueType and OpenType fonts",
    )
}

impl Assets {
    /// A store with nothing in it; images are decoded on a thread that wakes `ctx` when one is
    /// ready.
    pub fn new(ctx: &Context) -> Assets {
        let (jobs, job_rx) = channel::<Job>();
        let (done_tx, done) = channel::<Done>();
        let waker = ctx.clone();
        let ctx = ctx.clone();
        // The thread ends when the store is dropped and the job channel closes.
        let _ = std::thread::Builder::new()
            .name("orbe-assets".into())
            .spawn(move || {
                while let Ok(job) = job_rx.recv() {
                    let result = load(&job.file, &job.kind);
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
        let textures = orbe_screen::textures();
        let mut models = Models::default();
        models.set_fonts(textures.fonts());
        Assets {
            textures,
            models,
            watched: BTreeMap::new(),
            looked: Instant::now(),
            ctx: waker,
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
            self.textures = orbe_screen::textures();
            self.models = Models::default();
            self.models.set_fonts(self.textures.fonts());
            self.watched.clear();
            self.seen.clear();
            self.pending = 0;
            self.generation += 1;
        }
    }

    /// The folder of the scene file, where plain paths start.
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    /// The file a `value` of the scene names, with the extension `extension` (`what` names such
    /// files in errors); `Err` while the scene has no file or when the path is not allowed.
    pub fn resolve(&self, value: &str, extension: &str, what: &str) -> Result<PathBuf, String> {
        match (&self.root, &self.folder) {
            (Some(root), Some(folder)) => locate_as(root, folder, value, &[extension], what),
            _ => Err("save the scene to load its files".into()),
        }
    }

    /// The images loaded so far.
    pub fn textures(&self) -> &Textures {
        &self.textures
    }

    /// Where `res://` starts, once the scene has a file.
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// The models loaded so far.
    pub fn models(&self) -> &Models {
        &self.models
    }

    /// Whether a file asked for has not arrived yet.
    pub fn loading(&self) -> bool {
        self.pending > 0
    }

    /// A number that changes whenever an image or a model arrives.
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
        let mut arrived = false;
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
                        self.models.set_fonts(self.textures.fonts());
                        self.generation += 1;
                    }
                }
                Ok(Loaded::Model(model)) => {
                    problems.extend(model.warnings.iter().map(|w| format!("{}: {w}", done.key)));
                    model.lend_flat(&done.key, &mut self.textures);
                    self.models.insert(&done.key, model);
                    arrived = true;
                    self.generation += 1;
                }
                Err(e) => problems.push(format!("{}: {e}", done.key)),
            }
        }
        self.watch(&mut problems);
        if (arrived || self.scanned != Some(stamp)) && self.models.lend([tree]) {
            self.generation += 1;
        }
        if self.scanned == Some(stamp) {
            return problems;
        }
        self.scanned = Some(stamp);
        let mut wanted: BTreeSet<(&str, bool)> = BTreeSet::new();
        for h in tree.subtree(tree.root()) {
            let pictures = orbe_render::picture_paths(tree, h);
            wanted.extend(pictures.into_iter().map(|s| (s, false)));
            wanted.extend(orbe_render::font(tree, h).map(|s| (s, true)));
        }
        // The boxes of a theme may have pictures.
        wanted.extend(tree.themes().pictures().map(|s| (s, false)));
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
                        kind: if font { Kind::Font } else { Kind::Image },
                    };
                    if self.jobs.send(job).is_err() {
                        self.pending -= 1;
                        problems.push(format!("{value}: the file loader stopped"));
                    }
                }
                Err(e) => problems.push(format!("{value}: {e}")),
            }
        }
        self.ask_models(tree, &mut problems);
        problems
    }

    /// Asks for the model files `tree` names that were not asked for yet.
    fn ask_models(&mut self, tree: &SceneTree, problems: &mut Vec<String>) {
        for value in model_paths(tree) {
            if self.watched.contains_key(value) {
                continue;
            }
            let (Some(root), Some(folder)) = (&self.root, &self.folder) else {
                if !self.told_unsaved {
                    self.told_unsaved = true;
                    problems.push("save the scene to load its models".into());
                }
                return;
            };
            if self.watched.len() >= MAX_MODELS {
                problems.push("the scene names too many models".into());
                return;
            }
            let root = root.clone();
            match locate_model(&root, folder, value) {
                Ok(file) => {
                    let stamp = stamp_of(&file);
                    self.send_model(value.to_string(), file.clone(), root, problems);
                    self.watched
                        .insert(value.to_string(), Watched { file, stamp });
                }
                Err(e) => problems.push(format!("{value}: {e}")),
            }
        }
    }

    fn send_model(
        &mut self,
        key: String,
        file: PathBuf,
        root: PathBuf,
        problems: &mut Vec<String>,
    ) {
        self.pending += 1;
        let job = Job {
            epoch: self.epoch,
            key,
            file,
            kind: Kind::Model(root),
        };
        if self.jobs.send(job).is_err() {
            self.pending -= 1;
            problems.push("the file loader stopped".into());
        }
    }

    /// Reads again, at most once a second, the model files that were written since they were read.
    fn watch(&mut self, problems: &mut Vec<String>) {
        if self.watched.is_empty() {
            return;
        }
        self.ctx.request_repaint_after(WATCH_EVERY);
        if self.looked.elapsed() < WATCH_EVERY {
            return;
        }
        self.look_again(problems);
    }

    /// Reads what was written since without waiting for the next look.
    pub fn hurry(&mut self) {
        let mut problems = Vec::new();
        self.look_again(&mut problems);
    }

    fn look_again(&mut self, problems: &mut Vec<String>) {
        self.looked = Instant::now();
        let changed: Vec<(String, PathBuf)> = self
            .watched
            .iter_mut()
            .filter_map(|(key, w)| {
                let stamp = stamp_of(&w.file);
                // A file that is gone for a moment, while it is being written, is left as it was.
                (stamp.is_some() && stamp != w.stamp).then(|| {
                    w.stamp = stamp;
                    (key.clone(), w.file.clone())
                })
            })
            .collect();
        let Some(root) = self.root.clone() else {
            return;
        };
        for (key, file) in changed {
            self.send_model(key, file, root.clone(), problems);
        }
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
    fn paints_resolve_project_images_but_models_only_use_local_names() {
        let root = Path::new("/p");
        let coat = root.join("art/coat.paint");
        let image = "res://images/hero.png";
        let picture = |name| beside(root, &coat, name).unwrap();
        assert_eq!(picture(image), root.join("images/hero.png"));
        assert_eq!(picture("a.png"), root.join("art/a.png"));
        assert!(beside(root, &coat, "res://../hero.png").is_err());
        assert!(beside(root, &coat, "res://a.orb").is_err());
        assert!(beside(root, &root.join("a.gltf"), image).is_err());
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
            "res://a.bmp",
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
