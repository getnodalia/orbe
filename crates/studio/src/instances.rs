// SPDX-License-Identifier: MIT
//! Scenes inside scenes, in the editor: reading the scenes a project holds, the filled-in copy the
//! view draws, and the path a node keeps for a scene file.

use crate::assets::{locate_as, project_root};
use orbe_runtime::SceneLoader;
use orbe_scene::{Node, SceneTree, INSTANCE_KEY};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

const SCENE_EXTENSIONS: &[&str] = &[orbe_scene::EXTENSION, orbe_scene::OLDER_EXTENSION];

/// Largest scene file read for another scene.
const MAX_SCENE_BYTES: u64 = 16 * 1024 * 1024;
/// How often the scenes on show are looked at for changes.
const WATCH_EVERY: Duration = Duration::from_secs(1);

/// The folders of `file` below `root`, as a `res://` path writes them.
fn below(root: &Path, file: &Path) -> Option<String> {
    let parts: Option<Vec<&str>> = file
        .strip_prefix(root)
        .ok()?
        .components()
        .map(|c| c.as_os_str().to_str())
        .collect();
    Some(parts?.join("/"))
}

/// Reads the scene a `value` of the scene saved at `scene` names, and the file it came from.
fn read(scene: &Path, value: &str) -> Result<(PathBuf, SceneTree), String> {
    let root = project_root(scene).ok_or("the path must be inside the project")?;
    let folder = scene
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let file = locate_as(&root, folder, value, SCENE_EXTENSIONS, "Orbe scenes")?;
    let meta = std::fs::metadata(&file).map_err(|e| e.to_string())?;
    if meta.len() > MAX_SCENE_BYTES {
        return Err("the file is too large".into());
    }
    let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let mut tree = SceneTree::from_text(&text).map_err(|e| e.to_string())?;
    let beside = file.parent().and_then(|p| below(&root, p));
    orbe_scene::rebase(&mut tree, &beside.unwrap_or_default());
    Ok((file, tree))
}

/// The file of the scene a `value` of the scene saved at `scene` names, if it is there.
pub fn file_of(scene: &Path, value: &str) -> Option<PathBuf> {
    let root = project_root(scene)?;
    let folder = scene
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    locate_as(&root, folder, value, SCENE_EXTENSIONS, "Orbe scenes")
        .ok()
        .filter(|f| f.is_file())
}

/// What a game run from the scene saved at `scene` reads other scenes with.
pub fn loader(scene: Option<&Path>) -> SceneLoader {
    let scene = scene.map(Path::to_path_buf);
    Box::new(move |value| match &scene {
        Some(scene) => read(scene, value).map(|(_, tree)| tree),
        None => Err("save the scene first".into()),
    })
}

/// The value a node keeps for the scene at `file`, the scene it holds: `file` as a `res://` path,
/// and the name and type of its root.
pub fn describe(scene: &Path, file: &Path) -> Result<(String, String, String), String> {
    let root = project_root(scene).ok_or("the path must be inside the project")?;
    let same = |a: &Path, b: &Path| {
        std::fs::canonicalize(a)
            .ok()
            .zip(std::fs::canonicalize(b).ok())
            .is_some_and(|(a, b)| a == b)
    };
    if same(scene, file) {
        return Err(crate::i18n::tr("A scene cannot hold itself"));
    }
    let full = std::fs::canonicalize(file).map_err(|e| e.to_string())?;
    let real = std::fs::canonicalize(&root).map_err(|e| e.to_string())?;
    let value = below(&real, &full)
        .map(|path| format!("res://{path}"))
        .ok_or("the path must be inside the project")?;
    let (_, tree) = read(scene, &value)?;
    let top = tree.node(tree.root()).ok_or("the scene is empty")?;
    Ok((value, top.name().to_string(), top.kind().to_string()))
}

/// Writes a scene that takes after `base` beside it and returns its path: what `base` holds shows
/// in it and follows its changes, and what the new one says itself wins.
pub fn derive(base: &Path) -> Result<PathBuf, String> {
    let root = project_root(base).ok_or("the path must be inside the project")?;
    let full = std::fs::canonicalize(base).map_err(|e| e.to_string())?;
    let real = std::fs::canonicalize(&root).map_err(|e| e.to_string())?;
    let value = below(&real, &full)
        .map(|path| format!("res://{path}"))
        .ok_or("the path must be inside the project")?;
    let (_, tree) = read(base, &value)?;
    let top = tree.node(tree.root()).ok_or("the scene is empty")?;
    let mut derived =
        SceneTree::new(top.name(), orbe_scene::PLACEHOLDER_KIND).map_err(|e| e.to_string())?;
    let at = derived.root();
    derived
        .set_property(at, INSTANCE_KEY, orbe_core::Variant::Str(value))
        .map_err(|e| e.to_string())?;
    let stem = full.file_stem().and_then(|s| s.to_str()).unwrap_or("scene");
    for n in 2..1000 {
        let file = full.with_file_name(format!("{stem}_{n}.{}", orbe_scene::EXTENSION));
        let made = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file);
        match made {
            Ok(mut out) => {
                std::io::Write::write_all(&mut out, derived.to_text().as_bytes())
                    .map_err(|e| e.to_string())?;
                return Ok(file);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("there are too many copies of this scene".to_string())
}

type Stamp = Option<(SystemTime, u64)>;

fn stamp(file: &Path) -> Stamp {
    let meta = std::fs::metadata(file).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// The open scene with the scenes its nodes hold filled in, rebuilt when the scene or one of
/// those files changes.
#[derive(Default)]
pub struct Preview {
    of: Option<(u64, Option<PathBuf>)>,
    tree: Option<Rc<SceneTree>>,
    files: Vec<(PathBuf, Stamp)>,
    looked: Option<Instant>,
    /// Changes whenever the filled-in copy does.
    generation: u64,
}

impl Preview {
    /// A number that changes whenever the copy does.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The copy built last, if any node held a scene then.
    pub fn tree(&self) -> Option<Rc<SceneTree>> {
        self.tree.clone()
    }

    /// The filled-in copy of `tree`, or `None` when no node holds a scene, and what went wrong
    /// while it was built.
    pub fn refresh(
        &mut self,
        tree: &SceneTree,
        revision: u64,
        scene: Option<&Path>,
    ) -> (Option<Rc<SceneTree>>, Vec<String>) {
        let of = Some((revision, scene.map(Path::to_path_buf)));
        let due = self.looked.is_none_or(|at| at.elapsed() >= WATCH_EVERY);
        let changed = due && self.files.iter().any(|(f, s)| stamp(f) != *s);
        if due {
            self.looked = Some(Instant::now());
        }
        if self.of == of && !changed {
            return (self.tree.clone(), Vec::new());
        }
        self.of = of;
        self.generation += 1;
        self.files.clear();
        self.tree = None;
        let holds = tree.subtree(tree.root()).into_iter().any(|h| {
            tree.node(h)
                .and_then(|n| n.properties().get(INSTANCE_KEY))
                .is_some()
        });
        let Some(scene) = scene.filter(|_| holds) else {
            return (None, Vec::new());
        };
        let mut full = tree.clone();
        let top = full.root();
        let files = &mut self.files;
        let problems = orbe_scene::expand(&mut full, top, &mut |value| {
            let (file, sub) = read(scene, value)?;
            let at = stamp(&file);
            files.push((file, at));
            Ok(sub)
        });
        self.tree = Some(Rc::new(full));
        (self.tree.clone(), problems)
    }
}

/// The name and type of each node on a way down the tree, outermost first.
type Steps = Vec<(String, String)>;

/// The nodes that lead from a node `tree` has down to `inner`, a node of its filled-in copy:
/// that node, and the name and type of each step below it.
pub fn chain(
    tree: &SceneTree,
    copy: &SceneTree,
    inner: orbe_core::Handle<Node>,
) -> Option<(orbe_core::Handle<Node>, Steps)> {
    let mut at = inner;
    let mut steps = Vec::new();
    while tree.node(at).is_none() {
        let node = copy.node(at)?;
        steps.push((node.name().to_string(), node.kind().to_string()));
        at = node.parent()?;
    }
    steps.reverse();
    Some((at, steps))
}

/// The node of `tree` that `picked`, a node of its filled-in copy, is or sits in.
pub fn owner(
    tree: &SceneTree,
    copy: &SceneTree,
    picked: orbe_core::Handle<Node>,
) -> Option<orbe_core::Handle<Node>> {
    let mut at = Some(picked);
    while let Some(h) = at {
        if tree.node(h).is_some() {
            return Some(h);
        }
        at = copy.node(h).and_then(Node::parent);
    }
    None
}
