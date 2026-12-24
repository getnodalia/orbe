// SPDX-License-Identifier: MIT
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]
//! Orbe's editor model: everything the editor does to a scene, without a user interface.
//!
//! An [`Editor`] holds a [`SceneTree`], the selected node, and an undo history. Every edit is
//! validated by the scene tree and either applies completely or leaves everything as it was.
//! History keeps snapshots of the tree (bounded by [`MAX_HISTORY`]), so undo and redo cannot get
//! out of step with an edit. Setting the same property of the same node several times in a row
//! (dragging a value) is one undo step. The user interface only calls this crate, which is what
//! makes the editor testable without a window.

use orbe_core::{Handle, Variant};
use orbe_scene::{Connection, FormatError, Node, SceneError, SceneTree};
use std::fmt;
use std::path::Path;

/// Most undo steps kept; the oldest is dropped past this.
pub const MAX_HISTORY: usize = 200;

/// Most nodes all undo snapshots together may hold; older steps are dropped past this, so a huge
/// scene keeps fewer steps instead of using all the memory.
pub const HISTORY_NODE_BUDGET: usize = 2_000_000;

/// Node kinds the editor offers when adding a node.
pub const NODE_KINDS: &[&str] = &[
    "Node",
    "Node2D",
    "Sprite2D",
    "Polygon2D",
    "Line2D",
    "AnimatedSprite2D",
    "Path2D",
    "PathFollow2D",
    "ColorRect",
    "Label",
    "Camera2D",
    "CanvasLayer",
    "RigidBody2D",
    "StaticBody2D",
    "CharacterBody2D",
    "AnimatableBody2D",
    "Area2D",
    "CollisionShape2D",
    "CollisionPolygon2D",
    "RayCast2D",
    "ShapeCast2D",
    "PinJoint2D",
    "DampedSpringJoint2D",
    "GrooveJoint2D",
    "Node3D",
    "MeshInstance3D",
    "Camera3D",
    "DirectionalLight3D",
    "OmniLight3D",
    "SpotLight3D",
    "RigidBody3D",
    "StaticBody3D",
    "CharacterBody3D",
    "AnimatableBody3D",
    "Area3D",
    "CollisionShape3D",
    "CollisionPolygon3D",
    "RayCast3D",
    "ShapeCast3D",
    "PinJoint3D",
    "HingeJoint3D",
    "SliderJoint3D",
    "ConeTwistJoint3D",
    "Generic6DOFJoint3D",
    "AudioStreamPlayer",
    "Timer",
];

/// Why an editor action failed.
#[derive(Debug)]
pub enum EditError {
    /// The scene tree refused the edit.
    Scene(SceneError),
    /// The text is not a value.
    Value(String),
    /// A scene file could not be read.
    Format(FormatError),
    /// The file could not be read or written.
    Io(String),
    /// Nothing is selected, or the node no longer exists.
    NoSelection,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::Scene(e) => write!(f, "{e}"),
            EditError::Value(m) => write!(f, "not a value: {m}"),
            EditError::Format(e) => write!(f, "{e}"),
            EditError::Io(m) => write!(f, "{m}"),
            EditError::NoSelection => f.write_str("no node is selected"),
        }
    }
}

impl std::error::Error for EditError {}

impl From<SceneError> for EditError {
    fn from(e: SceneError) -> EditError {
        EditError::Scene(e)
    }
}

/// The name of the root of a copied node's text, which tells it from a scene.
const CLIPBOARD: &str = "OrbeClipboard";

/// What the last history step was, to merge repeated edits of one value.
#[derive(Clone, PartialEq)]
enum Last {
    Other,
    Property(Handle<Node>, String),
}

/// A scene being edited.
pub struct Editor {
    tree: SceneTree,
    selection: Option<Handle<Node>>,
    undo: Vec<SceneTree>,
    redo: Vec<SceneTree>,
    last: Last,
    /// Increases on every change; compared with `saved` to know if there is unsaved work.
    revision: u64,
    saved: u64,
}

impl Editor {
    /// A new scene with a `Node2D` root called `Root`.
    pub fn new() -> Result<Editor, EditError> {
        Ok(Editor::from_tree(SceneTree::new("Root", "Node2D")?))
    }

    /// Edits an existing scene.
    pub fn from_tree(tree: SceneTree) -> Editor {
        let selection = Some(tree.root());
        Editor {
            tree,
            selection,
            undo: Vec::new(),
            redo: Vec::new(),
            last: Last::Other,
            revision: 0,
            saved: 0,
        }
    }

    /// The scene.
    pub fn tree(&self) -> &SceneTree {
        &self.tree
    }

    /// The selected node, if it still exists.
    pub fn selection(&self) -> Option<Handle<Node>> {
        self.selection.filter(|h| self.tree.node(*h).is_some())
    }

    /// Selects a node; selecting a node that does not exist clears the selection.
    pub fn select(&mut self, node: Option<Handle<Node>>) {
        self.selection = node.filter(|h| self.tree.node(*h).is_some());
    }

    /// A number that changes whenever the scene does, for a view to know when to redraw.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether there are edits since the scene was created, opened or saved.
    pub fn is_modified(&self) -> bool {
        self.revision != self.saved
    }

    /// Whether [`Editor::undo`] would do something.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether [`Editor::redo`] would do something.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Runs an edit; when it fails the tree and history are as they were.
    fn edit<T>(
        &mut self,
        last: Last,
        f: impl FnOnce(&mut SceneTree) -> Result<T, SceneError>,
    ) -> Result<T, EditError> {
        let before = self.tree.clone();
        match f(&mut self.tree) {
            Ok(v) => {
                let merged = last != Last::Other && last == self.last && !self.undo.is_empty();
                if !merged {
                    if self.undo.len() >= MAX_HISTORY {
                        self.undo.remove(0);
                    }
                    self.undo.push(before);
                    while self.undo.len() > 1
                        && self.undo.iter().map(SceneTree::len).sum::<usize>() > HISTORY_NODE_BUDGET
                    {
                        self.undo.remove(0);
                    }
                }
                self.redo.clear();
                self.last = last;
                self.revision += 1;
                Ok(v)
            }
            Err(e) => {
                self.tree = before;
                Err(e.into())
            }
        }
    }

    /// Ends a gesture: the next edit starts a step of its own even if it sets the same property
    /// of the same node as the last one (a drag that ended, then another).
    pub fn end_gesture(&mut self) {
        self.last = Last::Other;
    }

    /// Steps back one edit. Returns whether anything changed.
    pub fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.tree, previous);
        self.redo.push(current);
        self.last = Last::Other;
        self.revision += 1;
        self.fix_selection();
        true
    }

    /// Steps forward one undone edit. Returns whether anything changed.
    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.tree, next);
        self.undo.push(current);
        self.last = Last::Other;
        self.revision += 1;
        self.fix_selection();
        true
    }

    fn fix_selection(&mut self) {
        if self.selection().is_none() {
            self.selection = Some(self.tree.root());
        }
    }

    /// The first name based on `base` that no child of `parent` has: `Base`, `Base2`, `Base3`...
    pub fn unique_name(&self, parent: Handle<Node>, base: &str) -> String {
        let base: String = base
            .chars()
            .filter(|c| !c.is_control() && !"/:.@%\"\\".contains(*c))
            .collect();
        let base = if base.is_empty() {
            "Node".to_string()
        } else {
            base
        };
        if self.tree.child_named(parent, &base).is_none() {
            return base;
        }
        (2..)
            .map(|n| format!("{base}{n}"))
            .find(|name| self.tree.child_named(parent, name).is_none())
            .unwrap_or(base)
    }

    /// Adds a node of `kind` under `parent`, named after its kind, and selects it.
    pub fn add_node(
        &mut self,
        parent: Handle<Node>,
        kind: &str,
    ) -> Result<Handle<Node>, EditError> {
        let base = kind
            .strip_suffix("2D")
            .or_else(|| kind.strip_suffix("3D"))
            .unwrap_or(kind);
        self.add_named(parent, kind, base)
    }

    /// [`Editor::add_node`] with a name made from `base` instead of from the kind.
    pub fn add_named(
        &mut self,
        parent: Handle<Node>,
        kind: &str,
        base: &str,
    ) -> Result<Handle<Node>, EditError> {
        let name = self.unique_name(parent, base);
        let h = self.edit(Last::Other, |t| t.add_child(parent, &name, kind))?;
        self.selection = Some(h);
        Ok(h)
    }

    /// Gives the nodes named by `path` (name and type, outermost first) a place under `parent`,
    /// as one step, and selects the last: how a node of a placed scene is changed in this one.
    /// Nodes already there are kept.
    pub fn add_chain(
        &mut self,
        parent: Handle<Node>,
        path: &[(String, String)],
    ) -> Result<Handle<Node>, EditError> {
        let h = self.edit(Last::Other, |t| {
            let mut at = parent;
            for (name, kind) in path {
                at = match t.child_named(at, name) {
                    Some(there) => there,
                    None => t.add_child(at, name, kind)?,
                };
            }
            Ok(at)
        })?;
        self.selection = Some(h);
        Ok(h)
    }

    /// Removes a node with everything below it. The root cannot be removed.
    pub fn remove_node(&mut self, node: Handle<Node>) -> Result<(), EditError> {
        let parent = self.tree.node(node).and_then(Node::parent);
        self.edit(Last::Other, |t| t.remove(node))?;
        self.selection = parent.or(Some(self.tree.root()));
        Ok(())
    }

    /// Renames a node.
    pub fn rename(&mut self, node: Handle<Node>, name: &str) -> Result<(), EditError> {
        self.edit(Last::Other, |t| {
            orbe_scene::keeping_connections(t, |t| t.rename(node, name))
        })
    }

    /// Moves a node, with its subtree, under a new parent.
    pub fn reparent(&mut self, node: Handle<Node>, parent: Handle<Node>) -> Result<(), EditError> {
        self.edit(Last::Other, |t| {
            orbe_scene::keeping_connections(t, |t| t.reparent(node, parent))
        })
    }

    /// Puts a node, with its subtree, at `index` among the children of `parent` (its own or a
    /// new one) and sets `values` on it, as one step.
    pub fn move_node(
        &mut self,
        node: Handle<Node>,
        parent: Handle<Node>,
        index: usize,
        values: Vec<(String, Variant)>,
    ) -> Result<(), EditError> {
        self.edit(Last::Other, |t| {
            orbe_scene::keeping_connections(t, |t| {
                if t.node(node).and_then(Node::parent) != Some(parent) {
                    t.reparent(node, parent)?;
                }
                t.place(node, index)?;
                for (key, value) in values {
                    t.set_property(node, &key, value)?;
                }
                Ok(())
            })
        })?;
        self.selection = Some(node);
        Ok(())
    }

    /// Connects a signal of `node`, and writes the given script (the listening node's, with the
    /// function it lacked) in the same step.
    pub fn connect(
        &mut self,
        node: Handle<Node>,
        connection: Connection,
        script: Option<(Handle<Node>, String)>,
    ) -> Result<(), EditError> {
        self.edit(Last::Other, |t| {
            let mut list = orbe_scene::connections(t, node);
            if !list.contains(&connection) {
                if list.len() >= orbe_scene::MAX_CONNECTIONS {
                    return Err(SceneError::TooManyConnections);
                }
                list.push(connection);
                orbe_scene::set_connections(t, node, &list)?;
            }
            if let Some((listener, code)) = script {
                t.set_property(listener, "script", Variant::Str(code))?;
            }
            Ok(())
        })
    }

    /// Takes away the connection at `index` of those `node` has.
    pub fn disconnect(&mut self, node: Handle<Node>, index: usize) -> Result<(), EditError> {
        self.edit(Last::Other, |t| {
            let mut list = orbe_scene::connections(t, node);
            if index < list.len() {
                list.remove(index);
                orbe_scene::set_connections(t, node, &list)?;
            }
            Ok(())
        })
    }

    /// Sets a property. Consecutive sets of one property of one node share an undo step.
    pub fn set_property(
        &mut self,
        node: Handle<Node>,
        key: &str,
        value: Variant,
    ) -> Result<(), EditError> {
        self.edit(Last::Property(node, key.to_string()), |t| {
            t.set_property(node, key, value)
        })
    }

    /// Sets several properties of a node as one step.
    pub fn set_properties(
        &mut self,
        node: Handle<Node>,
        values: Vec<(&str, Variant)>,
    ) -> Result<(), EditError> {
        if values.is_empty() {
            return Ok(());
        }
        let keys: Vec<&str> = values.iter().map(|(k, _)| *k).collect();
        self.edit(Last::Property(node, keys.join("\n")), |t| {
            for (key, value) in values {
                t.set_property(node, key, value)?;
            }
            Ok(())
        })
    }

    /// Sets a property of the node just added, as part of adding it.
    pub fn begin_with(
        &mut self,
        node: Handle<Node>,
        key: &str,
        value: Variant,
    ) -> Result<(), EditError> {
        self.tree.set_property(node, key, value)?;
        self.revision += 1;
        Ok(())
    }

    /// Sets a property from text in the scene file's value syntax, such as `vec2(1, 2)`.
    pub fn set_property_text(
        &mut self,
        node: Handle<Node>,
        key: &str,
        text: &str,
    ) -> Result<(), EditError> {
        let value = Variant::parse(text.trim()).map_err(|e| EditError::Value(e.to_string()))?;
        self.set_property(node, key, value)
    }

    /// Removes a property; returns whether it was there.
    pub fn remove_property(&mut self, node: Handle<Node>, key: &str) -> Result<bool, EditError> {
        if self.tree.property(node, key).is_none() {
            return Ok(false);
        }
        self.edit(Last::Other, |t| {
            t.remove_property(node, key);
            Ok(())
        })?;
        Ok(true)
    }

    /// Copies a node and everything below it next to the original and selects the copy.
    pub fn duplicate(&mut self, node: Handle<Node>) -> Result<Handle<Node>, EditError> {
        let parent = self
            .tree
            .node(node)
            .ok_or(SceneError::UnknownNode)?
            .parent()
            .ok_or(SceneError::RootIsFixed)?;
        let base = self
            .tree
            .node(node)
            .map(|n| n.name().to_string())
            .unwrap_or_default();
        let name = self.unique_name(parent, &base);
        let source = self.tree.clone();
        let copy = self.edit(Last::Other, |t| {
            copy_subtree(&source, node, t, parent, &name)
        })?;
        self.selection = Some(copy);
        Ok(copy)
    }

    /// The scene as `.orbe` text.
    pub fn to_text(&self) -> String {
        self.tree.to_text()
    }

    /// `node`, with everything below it, as text to be pasted here or in another scene.
    pub fn copy_text(&self, node: Handle<Node>) -> Result<String, EditError> {
        let name = self.tree.node(node).ok_or(SceneError::UnknownNode)?.name();
        let mut clip = SceneTree::new(CLIPBOARD, "Node")?;
        let root = clip.root();
        copy_subtree(&self.tree, node, &mut clip, root, name)?;
        Ok(clip.to_text())
    }

    /// Puts what [`Editor::copy_text`] made inside `parent`, as one step, and selects it. Other
    /// text is left alone, and `false` says so.
    pub fn paste_text(&mut self, parent: Handle<Node>, text: &str) -> Result<bool, EditError> {
        let Ok(clip) = SceneTree::from_text(text) else {
            return Ok(false);
        };
        let Some(root) = clip.node(clip.root()).filter(|n| n.name() == CLIPBOARD) else {
            return Ok(false);
        };
        let Some(&first) = root.children().first() else {
            return Ok(false);
        };
        let base = clip.node(first).map(|n| n.name().to_string());
        let name = self.unique_name(parent, &base.unwrap_or_default());
        let copy = self.edit(Last::Other, |t| {
            copy_subtree(&clip, first, t, parent, &name)
        })?;
        self.selection = Some(copy);
        Ok(true)
    }

    /// Replaces the scene with one read from `.orbe` text. History starts over.
    pub fn open_text(&mut self, text: &str) -> Result<(), EditError> {
        let tree = SceneTree::from_text(text).map_err(EditError::Format)?;
        *self = Editor::from_tree(tree);
        Ok(())
    }

    /// Opens a scene file.
    pub fn open(&mut self, path: &Path) -> Result<(), EditError> {
        let len = std::fs::metadata(path)
            .map_err(|e| EditError::Io(format!("{}: {e}", path.display())))?
            .len();
        if len > orbe_scene::MAX_FILE_BYTES as u64 {
            return Err(EditError::Io(format!(
                "{}: file is too large",
                path.display()
            )));
        }
        let text = std::fs::read_to_string(path)
            .map_err(|e| EditError::Io(format!("{}: {e}", path.display())))?;
        self.open_text(&text)
    }

    /// Saves the scene to `path`: written beside it first, then renamed, so a failure never
    /// leaves half a file.
    pub fn save(&mut self, path: &Path) -> Result<(), EditError> {
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = std::path::PathBuf::from(tmp);
        let io = |e: std::io::Error| EditError::Io(format!("{}: {e}", path.display()));
        std::fs::write(&tmp, self.to_text()).map_err(io)?;
        if let Err(e) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(io(e));
        }
        self.saved = self.revision;
        Ok(())
    }
}

/// Copies `node` of `from`, with everything below it, into `into` as a child of `parent`.
fn copy_subtree(
    from: &SceneTree,
    node: Handle<Node>,
    into: &mut SceneTree,
    parent: Handle<Node>,
    name: &str,
) -> Result<Handle<Node>, SceneError> {
    let source = from.node(node).ok_or(SceneError::UnknownNode)?;
    let copy = into.add_child(parent, name, source.kind())?;
    for (k, v) in source.properties() {
        into.set_property(copy, k, v.clone())?;
    }
    for child in source.children() {
        let child_name = from
            .node(*child)
            .map(Node::name)
            .ok_or(SceneError::UnknownNode)?;
        copy_subtree(from, *child, into, copy, child_name)?;
    }
    Ok(copy)
}

#[cfg(test)]
mod tests;
