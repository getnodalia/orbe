// SPDX-License-Identifier: MIT
use crate::themes::Themes;
use crate::SceneError;
use orbe_core::{Arena, Handle, Variant};
use orbe_math::Vec2;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Most nodes a tree may hold.
pub const MAX_NODES: usize = 1_000_000;
/// Deepest nesting of nodes (the root is depth 0).
pub const MAX_TREE_DEPTH: usize = 256;

const MAX_NAME_BYTES: usize = 256;

/// True when `name` can name a node: non-empty, at most 256 bytes, and free of `/ : . @ % " \` and
/// control characters (so a name can never be mistaken for a path step).
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_BYTES
        && !name
            .chars()
            .any(|c| c.is_control() || "/:.@%\"\\".contains(c))
}

/// True when `kind` can name a node type: 1 to 128 letters, digits or `_`.
pub fn valid_kind(kind: &str) -> bool {
    !kind.is_empty()
        && kind.len() <= 128
        && kind.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// True when `key` can name a property: 1 to 128 letters, digits, `_` or `/` (for grouped names
/// such as `theme/color`).
pub fn valid_property(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 128
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '/')
}

/// One node of a scene.
#[derive(Clone, Debug)]
pub struct Node {
    name: String,
    kind: String,
    props: BTreeMap<String, Variant>,
    parent: Option<Handle<Node>>,
    children: Vec<Handle<Node>>,
}

impl Node {
    /// The node's name, unique among its siblings.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The node's type name (`Node2D`, `Sprite2D`, ...).
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// The node's properties, sorted by name.
    pub fn properties(&self) -> &BTreeMap<String, Variant> {
        &self.props
    }

    /// The parent, or `None` for the root.
    pub fn parent(&self) -> Option<Handle<Node>> {
        self.parent
    }

    /// The children in order.
    pub fn children(&self) -> &[Handle<Node>] {
        &self.children
    }
}

/// How big letters are: for the path of a font (empty when none is named) and a text, how far each
/// character moves the pen and how tall a line is, for letters of size 1. `None` where the font
/// is not known.
type Measuring = dyn Fn(&str, &str) -> Option<(Vec<f32>, f32)> + Send + Sync;

/// What tells how big the letters of the fonts and the pictures are, so that a control is as big
/// as what it shows.
#[derive(Clone)]
pub struct Letters(Arc<Measuring>, Arc<BTreeMap<String, Vec2>>);

impl Letters {
    /// Measures with `how`: given the path of a font, empty when none is named, and a text, how
    /// far each character moves the pen and how tall a line is, for letters of size 1.
    pub fn new(
        how: impl Fn(&str, &str) -> Option<(Vec<f32>, f32)> + Send + Sync + 'static,
    ) -> Letters {
        Letters(Arc::new(how), Arc::default())
    }

    /// The same, which also knows how big each of these pictures is.
    pub fn with_pictures(self, sizes: Arc<BTreeMap<String, Vec2>>) -> Letters {
        Letters(self.0, sizes)
    }

    /// Whether both measure the same way.
    pub fn same(&self, other: &Letters) -> bool {
        Arc::ptr_eq(&self.0, &other.0) && Arc::ptr_eq(&self.1, &other.1)
    }
}

impl std::fmt::Debug for Letters {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Letters")
    }
}

/// A tree of nodes with a root. Handles stay valid until their node is removed.
#[derive(Clone, Debug)]
pub struct SceneTree {
    arena: Arena<Node>,
    root: Handle<Node>,
    /// What each text key says in the language being played; empty while editing.
    words: Arc<BTreeMap<String, String>>,
    /// How big the screen the scene is on is.
    screen: Vec2,
    /// How big its letters are, once somebody who has the fonts says so.
    letters: Option<Letters>,
    /// The themes its controls name by their files.
    themes: Arc<Themes>,
    /// The nodes that were given a name of their own in their scene; some may be gone.
    unique: Vec<Handle<Node>>,
}

/// The property of a node that stays where it is when its parent moves.
pub const TOP_LEVEL_KEY: &str = "top_level";

/// The property of a node that is found as `%Name` from anywhere in its scene.
pub const UNIQUE_KEY: &str = "unique_name_in_owner";

/// The screen of a scene nobody said the screen of.
const SCREEN: Vec2 = Vec2::new(1152.0, 648.0);

impl SceneTree {
    /// A tree holding only a root node.
    pub fn new(root_name: &str, root_kind: &str) -> Result<SceneTree, SceneError> {
        check_name(root_name)?;
        check_kind(root_kind)?;
        let mut arena = Arena::new();
        let root = arena
            .insert(Node {
                name: root_name.to_string(),
                kind: root_kind.to_string(),
                props: BTreeMap::new(),
                parent: None,
                children: Vec::new(),
            })
            .ok_or(SceneError::TooManyNodes)?;
        Ok(SceneTree {
            arena,
            root,
            words: Arc::default(),
            screen: SCREEN,
            letters: None,
            themes: Arc::default(),
            unique: Vec::new(),
        })
    }

    /// How big the screen the scene is on is: the room of the controls that hold on to its edges.
    pub fn screen(&self) -> Vec2 {
        self.screen
    }

    /// Says how big the screen is. One without a size is left alone.
    pub fn set_screen(&mut self, screen: Vec2) {
        if screen.is_finite() && screen.x > 0.0 && screen.y > 0.0 {
            self.screen = screen;
        }
    }

    /// Who measures the letters of the scene, if anybody does.
    pub fn letters(&self) -> Option<&Letters> {
        self.letters.as_ref()
    }

    /// Says who measures the letters of the scene.
    pub fn set_letters(&mut self, letters: Option<Letters>) {
        self.letters = letters;
    }

    /// The themes the controls of the scene name by their files.
    pub fn themes(&self) -> &Arc<Themes> {
        &self.themes
    }

    /// Says what is in the theme files of the project.
    pub fn set_themes(&mut self, themes: Arc<Themes>) {
        self.themes = themes;
    }

    /// How far each character of `text` moves the pen in the font at `path`, empty when none is
    /// named, and how tall a line is, for letters of size 1.
    pub fn measured(&self, path: &str, text: &str) -> Option<(Vec<f32>, f32)> {
        (self.letters.as_ref()?.0)(path, text)
    }

    /// How big the picture at `path` is in pixels, once somebody who has it says so.
    pub fn picture_size(&self, path: &str) -> Option<Vec2> {
        self.letters.as_ref()?.1.get(path).copied()
    }

    /// Sets what the texts of the controls say: each key and its words.
    pub fn set_words(&mut self, words: Arc<BTreeMap<String, String>>) {
        self.words = words;
    }

    /// What `text`, a text of the node `h`, is shown as: its translation, or itself. A node with
    /// `auto_translate_mode` 2, or under one and not saying 1, keeps its own text.
    pub fn said<'a>(&'a self, h: Handle<Node>, text: &'a str) -> &'a str {
        let Some(said) = self.words.get(text) else {
            return text;
        };
        let mut at = self.arena.get(h);
        while let Some(node) = at {
            match node.properties().get("auto_translate_mode") {
                Some(Variant::Int(2)) => return text,
                Some(Variant::Int(1)) => break,
                _ => at = node.parent.and_then(|p| self.arena.get(p)),
            }
        }
        said
    }

    /// The root node.
    pub fn root(&self) -> Handle<Node> {
        self.root
    }

    /// Number of nodes, root included.
    pub fn len(&self) -> usize {
        self.arena.len()
    }

    /// Always false: a tree has a root.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// The node behind `h`.
    pub fn node(&self, h: Handle<Node>) -> Option<&Node> {
        self.arena.get(h)
    }

    /// Depth of `h` (the root is 0).
    pub fn depth(&self, h: Handle<Node>) -> Option<usize> {
        let mut depth = 0;
        let mut cur = self.arena.get(h)?;
        while let Some(p) = cur.parent {
            depth += 1;
            cur = self.arena.get(p)?;
            if depth > MAX_TREE_DEPTH + 1 {
                return None;
            }
        }
        Some(depth)
    }

    /// The node that the place of `h` is measured from: its parent, or for one that is free of it
    /// ([`TOP_LEVEL_KEY`]) the canvas layer or the viewport it is in. `None` is the scene itself.
    pub fn measured_from(&self, h: Handle<Node>) -> Option<Handle<Node>> {
        let mut at = self.node(h)?.parent();
        if !self.is_top_level(h) {
            return at;
        }
        for _ in 0..=MAX_TREE_DEPTH {
            let node = self.node(at?)?;
            if matches!(
                node.kind(),
                "CanvasLayer" | "ParallaxBackground" | "SubViewport"
            ) {
                return at;
            }
            at = node.parent();
        }
        None
    }

    /// Whether `h` stays where it is when its parent moves.
    pub fn is_top_level(&self, h: Handle<Node>) -> bool {
        matches!(self.property(h, TOP_LEVEL_KEY), Some(Variant::Bool(true)))
    }

    /// Adds a child at the end of `parent`'s children.
    pub fn add_child(
        &mut self,
        parent: Handle<Node>,
        name: &str,
        kind: &str,
    ) -> Result<Handle<Node>, SceneError> {
        check_name(name)?;
        check_kind(kind)?;
        if self.arena.len() >= MAX_NODES {
            return Err(SceneError::TooManyNodes);
        }
        let depth = self.depth(parent).ok_or(SceneError::UnknownNode)?;
        if depth + 1 > MAX_TREE_DEPTH {
            return Err(SceneError::TooDeep);
        }
        if self.child_named(parent, name).is_some() {
            return Err(SceneError::DuplicateName);
        }
        let h = self
            .arena
            .insert(Node {
                name: name.to_string(),
                kind: kind.to_string(),
                props: BTreeMap::new(),
                parent: Some(parent),
                children: Vec::new(),
            })
            .ok_or(SceneError::TooManyNodes)?;
        match self.arena.get_mut(parent) {
            Some(p) => p.children.push(h),
            None => {
                self.arena.remove(h);
                return Err(SceneError::UnknownNode);
            }
        }
        Ok(h)
    }

    /// The child of `parent` with this name.
    pub fn child_named(&self, parent: Handle<Node>, name: &str) -> Option<Handle<Node>> {
        let p = self.arena.get(parent)?;
        p.children
            .iter()
            .copied()
            .find(|c| self.arena.get(*c).is_some_and(|n| n.name == name))
    }

    /// Renames a node.
    pub fn rename(&mut self, h: Handle<Node>, name: &str) -> Result<(), SceneError> {
        check_name(name)?;
        let parent = self.arena.get(h).ok_or(SceneError::UnknownNode)?.parent;
        if let Some(p) = parent {
            if self.child_named(p, name).is_some_and(|other| other != h) {
                return Err(SceneError::DuplicateName);
            }
        }
        if let Some(n) = self.arena.get_mut(h) {
            n.name = name.to_string();
        }
        Ok(())
    }

    /// Changes a node's type.
    pub fn set_kind(&mut self, h: Handle<Node>, kind: &str) -> Result<(), SceneError> {
        check_kind(kind)?;
        let n = self.arena.get_mut(h).ok_or(SceneError::UnknownNode)?;
        n.kind = kind.to_string();
        Ok(())
    }

    /// All nodes of the subtree at `h`, `h` first, parents before children.
    pub fn subtree(&self, h: Handle<Node>) -> Vec<Handle<Node>> {
        let mut out = Vec::new();
        let mut stack = vec![h];
        while let Some(cur) = stack.pop() {
            let Some(n) = self.arena.get(cur) else {
                continue;
            };
            out.push(cur);
            stack.extend(n.children.iter().rev().copied());
        }
        out
    }

    /// Removes a node and everything below it.
    pub fn remove(&mut self, h: Handle<Node>) -> Result<(), SceneError> {
        if h == self.root {
            return Err(SceneError::RootIsFixed);
        }
        let parent = self.arena.get(h).ok_or(SceneError::UnknownNode)?.parent;
        for gone in self.subtree(h) {
            self.arena.remove(gone);
        }
        if let Some(p) = parent.and_then(|p| self.arena.get_mut(p)) {
            p.children.retain(|c| *c != h);
        }
        Ok(())
    }

    /// Moves `h` (with its subtree) to the end of `new_parent`'s children.
    pub fn reparent(
        &mut self,
        h: Handle<Node>,
        new_parent: Handle<Node>,
    ) -> Result<(), SceneError> {
        if h == self.root {
            return Err(SceneError::RootIsFixed);
        }
        let node = self.arena.get(h).ok_or(SceneError::UnknownNode)?;
        let old_parent = node.parent;
        let name = node.name.clone();
        self.arena.get(new_parent).ok_or(SceneError::UnknownNode)?;
        let mut cur = Some(new_parent);
        while let Some(c) = cur {
            if c == h {
                return Err(SceneError::WouldCycle);
            }
            cur = self.arena.get(c).and_then(|n| n.parent);
        }
        if old_parent != Some(new_parent) && self.child_named(new_parent, &name).is_some() {
            return Err(SceneError::DuplicateName);
        }
        let base = self.depth(new_parent).ok_or(SceneError::UnknownNode)? + 1;
        let below = self
            .subtree(h)
            .into_iter()
            .filter_map(|d| self.depth(d))
            .max()
            .unwrap_or(0);
        let own = self.depth(h).unwrap_or(0);
        if base + below.saturating_sub(own) > MAX_TREE_DEPTH {
            return Err(SceneError::TooDeep);
        }
        if let Some(p) = old_parent.and_then(|p| self.arena.get_mut(p)) {
            p.children.retain(|c| *c != h);
        }
        if let Some(n) = self.arena.get_mut(h) {
            n.parent = Some(new_parent);
        }
        if let Some(p) = self.arena.get_mut(new_parent) {
            p.children.push(h);
        }
        Ok(())
    }

    /// Puts `h` at `index` among the children of its parent, or last when there are fewer.
    pub fn place(&mut self, h: Handle<Node>, index: usize) -> Result<(), SceneError> {
        let parent = self.arena.get(h).ok_or(SceneError::UnknownNode)?.parent;
        let parent = parent.ok_or(SceneError::RootIsFixed)?;
        let p = self.arena.get_mut(parent).ok_or(SceneError::UnknownNode)?;
        p.children.retain(|c| *c != h);
        let at = index.min(p.children.len());
        p.children.insert(at, h);
        Ok(())
    }

    /// Sets a property.
    pub fn set_property(
        &mut self,
        h: Handle<Node>,
        key: &str,
        value: Variant,
    ) -> Result<(), SceneError> {
        if !valid_property(key) {
            return Err(SceneError::InvalidProperty);
        }
        let n = self.arena.get_mut(h).ok_or(SceneError::UnknownNode)?;
        n.props.insert(key.to_string(), value);
        if key == UNIQUE_KEY && !self.unique.contains(&h) {
            let arena = &self.arena;
            self.unique.retain(|h| arena.get(*h).is_some());
            self.unique.push(h);
        }
        Ok(())
    }

    /// Reads a property.
    pub fn property(&self, h: Handle<Node>, key: &str) -> Option<&Variant> {
        self.arena.get(h)?.props.get(key)
    }

    /// Removes a property, returning its value.
    pub fn remove_property(&mut self, h: Handle<Node>, key: &str) -> Option<Variant> {
        self.arena.get_mut(h)?.props.remove(key)
    }

    /// Finds a node by path relative to `from`: segments separated by `/`, where `.` is the node
    /// itself and `..` its parent. A leading `/` starts at the root. `%Name` at the start is the
    /// node of that name among those with [`UNIQUE_KEY`], wherever it is: in the scene of `from`
    /// first, then in the one that holds it, and then in any.
    pub fn find(&self, from: Handle<Node>, path: &str) -> Option<Handle<Node>> {
        let (mut cur, rest) = match path.strip_prefix('/') {
            Some(r) => (self.root, r),
            None => (from, path),
        };
        self.arena.get(cur)?;
        let rest = match rest.strip_prefix('%') {
            Some(named) => {
                let (name, rest) = named.split_once('/').unwrap_or((named, ""));
                cur = self.unique_named(cur, name)?;
                rest
            }
            None => rest,
        };
        for seg in rest.split('/') {
            match seg {
                "" | "." => {}
                ".." => cur = self.arena.get(cur)?.parent?,
                name => cur = self.child_named(cur, name)?,
            }
        }
        Some(cur)
    }

    /// The node with a name of its own that is called `name`, the nearest to `from` by scenes.
    fn unique_named(&self, from: Handle<Node>, name: &str) -> Option<Handle<Node>> {
        let starts = |h: Handle<Node>| {
            self.arena.get(h).is_some_and(|n| {
                n.parent.is_none() || n.props.contains_key(crate::instance::INSTANCE_KEY)
            })
        };
        let above = |h: Handle<Node>| {
            std::iter::successors(Some(h), |h| self.arena.get(*h)?.parent).take(MAX_TREE_DEPTH + 2)
        };
        // The scenes that hold `from`, the nearest first. A node that brings a scene is in both.
        let scenes: Vec<Handle<Node>> = above(from).filter(|h| starts(*h)).collect();
        let named = self.unique.iter().copied().filter(|h| {
            self.arena.get(*h).is_some_and(|n| {
                n.name == name && n.props.get(UNIQUE_KEY) == Some(&Variant::Bool(true))
            })
        });
        named.min_by_key(|h| {
            let its = above(*h).skip(1).find(|h| starts(*h)).unwrap_or(*h);
            let near = scenes.iter().position(|s| *s == its);
            near.unwrap_or(usize::MAX)
        })
    }

    /// The path of `h` from the root: `.` for the root itself, otherwise `Parent/Child`.
    pub fn path_of(&self, h: Handle<Node>) -> Option<String> {
        let mut names = Vec::new();
        let mut cur = self.arena.get(h)?;
        while let Some(p) = cur.parent {
            names.push(cur.name.as_str());
            cur = self.arena.get(p)?;
            if names.len() > MAX_TREE_DEPTH + 1 {
                return None;
            }
        }
        if names.is_empty() {
            return Some(".".to_string());
        }
        names.reverse();
        Some(names.join("/"))
    }
}

fn check_name(name: &str) -> Result<(), SceneError> {
    if valid_name(name) {
        Ok(())
    } else {
        Err(SceneError::InvalidName)
    }
}

fn check_kind(kind: &str) -> Result<(), SceneError> {
    if valid_kind(kind) {
        Ok(())
    } else {
        Err(SceneError::InvalidKind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unique_name_is_found_from_anywhere_in_its_scene() {
        let (mut t, root, player, sprite) = sample();
        let yes = Variant::Bool(true);
        assert_eq!(t.find(root, "%Sprite"), None);
        t.set_property(sprite, UNIQUE_KEY, yes.clone()).unwrap();
        for from in [root, player, sprite] {
            assert_eq!(t.find(from, "%Sprite"), Some(sprite));
            assert_eq!(t.find(from, "%Sprite/.."), Some(player));
        }
        // Each copy of a scene finds its own.
        let copies = ["One", "Two"].map(|name| {
            let copy = t.add_child(root, name, "Node2D").unwrap();
            t.set_property(
                copy,
                crate::INSTANCE_KEY,
                Variant::Str("res://enemy.orb".into()),
            )
            .unwrap();
            let arm = t.add_child(copy, "Arm", "Node2D").unwrap();
            let bar = t.add_child(arm, "Life", "Node2D").unwrap();
            t.set_property(bar, UNIQUE_KEY, yes.clone()).unwrap();
            (copy, arm, bar)
        });
        for (copy, arm, bar) in copies {
            assert_eq!(t.find(copy, "%Life"), Some(bar));
            assert_eq!(t.find(arm, "%Life"), Some(bar));
            assert_eq!(t.find(arm, "%Sprite"), Some(sprite));
        }
        // It follows a new name, and stops when it is no longer unique or is gone.
        t.rename(sprite, "Body").unwrap();
        assert_eq!(t.find(root, "%Sprite"), None);
        assert_eq!(t.find(root, "%Body"), Some(sprite));
        t.set_property(sprite, UNIQUE_KEY, Variant::Bool(false))
            .unwrap();
        assert_eq!(t.find(root, "%Body"), None);
        t.set_property(sprite, UNIQUE_KEY, yes).unwrap();
        t.remove(sprite).unwrap();
        assert_eq!(t.find(root, "%Body"), None);
    }

    fn sample() -> (SceneTree, Handle<Node>, Handle<Node>, Handle<Node>) {
        let mut t = SceneTree::new("World", "Node2D").unwrap();
        let root = t.root();
        let player = t.add_child(root, "Player", "Node2D").unwrap();
        let sprite = t.add_child(player, "Sprite", "Sprite2D").unwrap();
        (t, root, player, sprite)
    }

    #[test]
    fn a_node_free_of_its_parent_is_measured_from_its_layer_or_the_scene() {
        let (mut t, root, player, sprite) = sample();
        assert_eq!(t.measured_from(sprite), Some(player));
        t.set_property(sprite, TOP_LEVEL_KEY, Variant::Bool(true))
            .unwrap();
        assert_eq!(t.measured_from(sprite), None);
        assert_eq!(t.measured_from(root), None);
        let layer = t.add_child(root, "Hud", "CanvasLayer").unwrap();
        let bar = t.add_child(layer, "Bar", "Control").unwrap();
        let mark = t.add_child(bar, "Mark", "Control").unwrap();
        t.set_property(mark, TOP_LEVEL_KEY, Variant::Bool(true))
            .unwrap();
        assert_eq!(t.measured_from(mark), Some(layer));
    }

    #[test]
    fn builds_and_finds_by_path() {
        let (t, root, player, sprite) = sample();
        assert_eq!(t.len(), 3);
        assert_eq!(t.find(root, "Player/Sprite"), Some(sprite));
        assert_eq!(t.find(sprite, "../.."), Some(root));
        assert_eq!(t.find(sprite, "/Player"), Some(player));
        assert_eq!(t.find(root, "Nope"), None);
        assert_eq!(t.find(root, ".."), None);
        assert_eq!(t.path_of(sprite).as_deref(), Some("Player/Sprite"));
        assert_eq!(t.path_of(root).as_deref(), Some("."));
        assert_eq!(t.depth(sprite), Some(2));
    }

    #[test]
    fn names_must_be_unique_and_valid() {
        let (mut t, root, player, _) = sample();
        assert_eq!(
            t.add_child(root, "Player", "Node"),
            Err(SceneError::DuplicateName)
        );
        for bad in [
            "",
            "a/b",
            "a.b",
            "..",
            "a:b",
            "a@b",
            "a\nb",
            "a\"b",
            &"x".repeat(257),
        ] {
            assert_eq!(
                t.add_child(root, bad, "Node"),
                Err(SceneError::InvalidName),
                "{bad:?}"
            );
        }
        assert_eq!(
            t.add_child(root, "Ok", "bad kind"),
            Err(SceneError::InvalidKind)
        );
        assert_eq!(t.add_child(root, "Ok", ""), Err(SceneError::InvalidKind));
        let other = t.add_child(root, "Other", "Node").unwrap();
        assert_eq!(t.rename(other, "Player"), Err(SceneError::DuplicateName));
        assert_eq!(t.rename(player, "Player"), Ok(()));
        assert_eq!(t.rename(other, "Renamed"), Ok(()));
    }

    #[test]
    fn remove_drops_the_whole_subtree_and_stales_handles() {
        let (mut t, root, player, sprite) = sample();
        assert_eq!(t.remove(player), Ok(()));
        assert_eq!(t.len(), 1);
        assert!(t.node(player).is_none() && t.node(sprite).is_none());
        assert_eq!(t.node(root).map(|n| n.children().len()), Some(0));
        assert_eq!(t.remove(player), Err(SceneError::UnknownNode));
        assert_eq!(t.remove(root), Err(SceneError::RootIsFixed));
        assert_eq!(
            t.add_child(sprite, "X", "Node"),
            Err(SceneError::UnknownNode)
        );
    }

    #[test]
    fn reparent_rejects_cycles_duplicates_and_the_root() {
        let (mut t, root, player, sprite) = sample();
        assert_eq!(t.reparent(player, sprite), Err(SceneError::WouldCycle));
        assert_eq!(t.reparent(player, player), Err(SceneError::WouldCycle));
        assert_eq!(t.reparent(root, player), Err(SceneError::RootIsFixed));
        let other = t.add_child(root, "Other", "Node").unwrap();
        let twin = t.add_child(other, "Sprite", "Sprite2D").unwrap();
        assert_eq!(t.reparent(twin, player), Err(SceneError::DuplicateName));
        assert_eq!(t.reparent(sprite, other), Err(SceneError::DuplicateName));
        let lone = t.add_child(root, "Lone", "Node").unwrap();
        assert_eq!(t.reparent(lone, player), Ok(()));
        assert_eq!(t.path_of(lone).as_deref(), Some("Player/Lone"));
        assert_eq!(
            t.node(root).map(|n| n.children().contains(&lone)),
            Some(false)
        );
    }

    #[test]
    fn depth_and_size_are_bounded() {
        let mut t = SceneTree::new("R", "Node").unwrap();
        let mut cur = t.root();
        for i in 0..MAX_TREE_DEPTH {
            cur = t.add_child(cur, &format!("n{i}"), "Node").unwrap();
        }
        assert_eq!(t.add_child(cur, "deeper", "Node"), Err(SceneError::TooDeep));
        let side = t.add_child(t.root(), "side", "Node").unwrap();
        assert_eq!(t.reparent(side, cur), Err(SceneError::TooDeep));
        let chain_top = t.find(t.root(), "n0").unwrap();
        let s2 = t.add_child(t.root(), "s2", "Node").unwrap();
        assert_eq!(t.reparent(chain_top, s2), Err(SceneError::TooDeep));
    }

    #[test]
    fn properties_validate_keys() {
        let (mut t, _, player, _) = sample();
        assert_eq!(
            t.set_property(player, "position", Variant::from(1_i64)),
            Ok(())
        );
        assert_eq!(t.property(player, "position"), Some(&Variant::Int(1)));
        assert_eq!(t.set_property(player, "theme/color", Variant::Nil), Ok(()));
        assert_eq!(
            t.set_property(player, "bad key", Variant::Nil),
            Err(SceneError::InvalidProperty)
        );
        assert_eq!(
            t.set_property(player, "", Variant::Nil),
            Err(SceneError::InvalidProperty)
        );
        assert_eq!(t.remove_property(player, "position"), Some(Variant::Int(1)));
        assert!(t.property(player, "position").is_none());
    }
}
