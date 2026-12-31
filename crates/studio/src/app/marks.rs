// SPDX-License-Identifier: MIT
//! The lines the game stops at, kept beside the editor's settings: they are there when a scene is
//! opened again, and they follow their node when it gets another name or another parent.

use super::Studio;
use orbe_core::Handle;
use orbe_runtime::Breakpoints;
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The file with the lines of every scene, in the folder with the editor's settings.
const FILE: &str = "breakpoints.txt";
/// Largest file read, in bytes.
const MAX_BYTES: u64 = 512 * 1024;
/// Most lines kept, of all the scenes.
const MAX_LINES: usize = 5000;

type Scenes = BTreeMap<String, Breakpoints>;

/// The kept lines and what they were when last looked at.
#[derive(Default)]
pub(crate) struct Marks {
    /// The lines of every scene, by its file.
    scenes: Scenes,
    /// The file of the scene on screen; empty while it has none.
    scene: String,
    /// The lines of the scene on screen as they were last kept.
    kept: Breakpoints,
    /// The nodes with lines, to know them by another path.
    nodes: Vec<(Handle<Node>, String)>,
}

/// How a scene's file is named in the list.
fn name_of(file: &Path) -> String {
    if file.as_os_str().is_empty() {
        return String::new();
    }
    std::path::absolute(file)
        .unwrap_or_else(|_| file.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

/// The lines in `text`: the scene, the node, the line and what it waits for, between tabs. A line
/// that makes no sense is skipped.
fn parse(text: &str) -> Scenes {
    let mut scenes = Scenes::new();
    for line in text.lines().take(MAX_LINES) {
        let mut parts = line.splitn(4, '\t');
        let (Some(scene), Some(node), Some(at)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let Some(at) = at.parse().ok().filter(|n: &u32| *n > 0) else {
            continue;
        };
        if scene.is_empty() || node.is_empty() {
            continue;
        }
        let when = parts.next().unwrap_or_default().to_string();
        let nodes = scenes.entry(scene.to_string()).or_default();
        nodes.entry(node.to_string()).or_default().insert(at, when);
    }
    scenes
}

fn to_text(scenes: &Scenes) -> String {
    let plain = |s: &str| !s.chars().any(char::is_control);
    let mut out = String::new();
    let mut lines = 0;
    for (scene, nodes) in scenes {
        for (node, marks) in nodes {
            for (at, when) in marks {
                if lines == MAX_LINES || !plain(scene) || !plain(node) {
                    continue;
                }
                let when = when.replace(char::is_control, " ");
                out += &format!("{scene}\t{node}\t{at}\t{when}\n");
                lines += 1;
            }
        }
    }
    out
}

fn read(file: &Path) -> Option<Scenes> {
    let small = std::fs::metadata(file).ok()?.len() <= MAX_BYTES;
    small
        .then(|| std::fs::read_to_string(file).ok())
        .flatten()
        .map(|t| parse(&t))
}

fn write(file: &Path, scenes: &Scenes) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp = file.with_extension("txt.tmp");
    std::fs::write(&temp, to_text(scenes))?;
    std::fs::rename(&temp, file)
}

/// `marks` without what no longer has a line to stop at in `tree`.
fn alive(marks: Breakpoints, tree: &SceneTree) -> Breakpoints {
    let root = tree.root();
    let lines_of = |node: &str| {
        let code = tree.property(tree.find(root, node)?, super::script::SCRIPT_KEY)?;
        match code {
            orbe_core::Variant::Str(code) => u32::try_from(code.lines().count()).ok(),
            _ => None,
        }
    };
    let kept = marks.into_iter().filter_map(|(node, mut lines)| {
        let last = lines_of(&node)?;
        lines.retain(|at, _| *at <= last);
        Some((node, lines))
    });
    kept.filter(|(_, lines)| !lines.is_empty()).collect()
}

impl Studio {
    fn marks_file(&self) -> Option<PathBuf> {
        self.settings_folder().map(|f| f.join(FILE))
    }

    /// Changes the kept lines, over what another window of the editor may have written. A file
    /// that cannot be written never gets in the way of the work.
    fn keep_marks(&mut self, change: impl FnOnce(&mut Scenes)) {
        let file = self.marks_file();
        if let Some(now) = file.as_deref().and_then(read) {
            self.marks.scenes = now;
        }
        change(&mut self.marks.scenes);
        self.marks.scenes.retain(|_, nodes| !nodes.is_empty());
        if let Some(Err(e)) = file.map(|f| write(&f, &self.marks.scenes)) {
            eprintln!("orbe: the breakpoints were not kept: {e}");
        }
    }

    /// Follows the nodes with lines to stop at and keeps the lines when they changed.
    pub(super) fn follow_marks(&mut self) {
        let tree = self.editor.tree();
        let marks = &mut self.script.breakpoints;
        let moved: Vec<_> = self
            .marks
            .nodes
            .iter()
            .filter_map(|(h, was)| Some((was, tree.path_of(*h)?)).filter(|(was, now)| *was != now))
            .filter_map(|(was, now)| Some((now, marks.remove(was)?)))
            .collect();
        marks.extend(moved);
        marks.retain(|_, lines| !lines.is_empty());
        if self.script.breakpoints != self.marks.kept {
            self.marks.kept = self.script.breakpoints.clone();
            let (scene, lines) = (self.marks.scene.clone(), self.marks.kept.clone());
            if !scene.is_empty() {
                self.keep_marks(|all| {
                    all.insert(scene, lines);
                });
            }
        }
        let tree = self.editor.tree();
        let root = tree.root();
        let known = self.script.breakpoints.keys();
        self.marks.nodes = known
            .filter_map(|path| Some((tree.find(root, path)?, path.clone())))
            .collect();
    }

    /// Keeps the lines of the scene on screen before another takes its place.
    pub(super) fn leave_marks(&mut self) {
        self.follow_marks();
        self.marks.nodes.clear();
    }

    /// Brings back the lines of the scene just opened from `file`.
    pub(super) fn bring_marks(&mut self, file: &Path) {
        if let Some(now) = self.marks_file().as_deref().and_then(read) {
            self.marks.scenes = now;
        }
        self.marks.scene = name_of(file);
        // Another scene is looked at whole.
        self.sight = Default::default();
        let kept = self.marks.scenes.get(&self.marks.scene);
        let kept = kept.cloned().unwrap_or_default();
        self.script.breakpoints = alive(kept, self.editor.tree());
        self.marks.kept = self.script.breakpoints.clone();
        self.marks.nodes.clear();
    }

    /// The scene on screen is now the one in `file`, and its lines with it.
    pub(super) fn save_marks(&mut self, file: &Path) {
        let scene = name_of(file);
        if self.marks.scene != scene {
            self.marks.scene = scene;
            self.marks.kept.clear();
            self.follow_marks();
        }
    }

    /// The lines of what was in `from`, a file or a folder, are now those of what is in `to`.
    pub(super) fn move_marks(&mut self, from: &Path, to: &Path) {
        let (from, to) = (PathBuf::from(name_of(from)), PathBuf::from(name_of(to)));
        let inside = |scene: &str| {
            let rest = Path::new(scene).strip_prefix(&from).ok()?;
            Some(if rest.as_os_str().is_empty() {
                to.clone()
            } else {
                to.join(rest)
            })
        };
        if !self.marks.scenes.keys().any(|s| inside(s).is_some()) {
            return;
        }
        self.keep_marks(|all| {
            *all = std::mem::take(all)
                .into_iter()
                .map(|(scene, lines)| match inside(&scene) {
                    Some(now) => (now.to_string_lossy().into_owned(), lines),
                    None => (scene, lines),
                })
                .collect();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_come_back_as_they_were_written_and_odd_ones_are_skipped() {
        let node = |at: u32, when: &str| -> Breakpoints {
            [("A/B".to_string(), [(at, when.to_string())].into())].into()
        };
        let all: Scenes = [
            ("/one.orb".to_string(), node(3, "life < 2")),
            ("/two.orb".to_string(), node(9, "")),
        ]
        .into();
        assert_eq!(parse(&to_text(&all)), all);
        let odd: Scenes = [("/a\nb.orb".to_string(), node(1, ""))].into();
        assert_eq!(to_text(&odd), "");
        let broken = "\n\t\t\n/x\tA\t0\t\n/x\tA\t-4\t\n/x\tA\n/x\tA\t99999999999\t\n\u{0}\u{1}\n";
        assert!(parse(broken).is_empty());
        assert_eq!(parse("/x\tA\t4").len(), 1);
        let many = "/x\tA\t4\n".repeat(MAX_LINES * 2);
        assert_eq!(parse(&many).len(), 1);
    }
}
