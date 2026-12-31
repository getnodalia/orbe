// SPDX-License-Identifier: MIT
//! Scenes inside scenes: a node whose [`INSTANCE_KEY`] property names another scene file takes on
//! that scene's properties and children.
//!
//! The node is the root of the scene it holds. What it says itself wins over what the file says,
//! and a child it already has merges with the file's child of the same name, so a level can change
//! one thing in a copy and leave the rest. A node of kind [`PLACEHOLDER_KIND`] also takes the
//! kind of the file's root.

use crate::Node;
use crate::{SceneError, SceneTree};
use orbe_core::{Handle, Variant};

/// The property that names the scene a node holds.
pub const INSTANCE_KEY: &str = "instance";
/// The kind of a node that has none of its own until its scene is read.
pub const PLACEHOLDER_KIND: &str = "SceneInstance";
/// Deepest chain of scenes inside scenes.
pub const MAX_INSTANCE_DEPTH: usize = 16;
/// Most nodes, plus scene reads, that filling in one tree may take.
pub const MAX_INSTANCE_WORK: usize = 100_000;

/// Reads the scene a path names, or says why it cannot.
pub type Loader<'a> = dyn FnMut(&str) -> Result<SceneTree, String> + 'a;

struct Filling<'a, 'b> {
    load: &'a mut Loader<'b>,
    chain: Vec<String>,
    work: usize,
    problems: Vec<String>,
}

/// Fills every node of the subtree at `top` that names a scene. A scene that cannot be read, holds
/// itself or is too large leaves its node as it was and is reported as `node: why`.
pub fn expand(tree: &mut SceneTree, top: Handle<Node>, load: &mut Loader<'_>) -> Vec<String> {
    let mut filling = Filling {
        load,
        chain: Vec::new(),
        work: 0,
        problems: Vec::new(),
    };
    filling.expand(tree, top);
    filling.problems
}

impl Filling<'_, '_> {
    fn expand(&mut self, tree: &mut SceneTree, top: Handle<Node>) {
        for h in tree.subtree(top) {
            let Some(Variant::Str(path)) = tree.property(h, INSTANCE_KEY) else {
                continue;
            };
            let path = path.clone();
            if path.is_empty() {
                continue;
            }
            if let Err(why) = self.fill(tree, h, &path) {
                let node = tree.path_of(h).unwrap_or_default();
                self.problems.push(format!("{node}: {path}: {why}"));
            }
        }
    }

    fn fill(&mut self, tree: &mut SceneTree, h: Handle<Node>, path: &str) -> Result<(), String> {
        if self.chain.iter().any(|p| p == path) {
            return Err("the scene holds itself".to_string());
        }
        if self.chain.len() >= MAX_INSTANCE_DEPTH {
            return Err("scenes are nested too deeply".to_string());
        }
        self.spend()?;
        let mut source = (self.load)(path)?;
        self.chain.push(path.to_string());
        let root = source.root();
        self.expand(&mut source, root);
        self.chain.pop();
        let mut pairs = vec![(root, h)];
        while let Some((from, to)) = pairs.pop() {
            self.merge(&source, from, tree, to, &mut pairs)?;
        }
        Ok(())
    }

    fn spend(&mut self) -> Result<(), String> {
        self.work += 1;
        if self.work > MAX_INSTANCE_WORK {
            return Err("the scenes hold too many nodes".to_string());
        }
        Ok(())
    }

    fn merge(
        &mut self,
        source: &SceneTree,
        from: Handle<Node>,
        tree: &mut SceneTree,
        to: Handle<Node>,
        pairs: &mut Vec<(Handle<Node>, Handle<Node>)>,
    ) -> Result<(), String> {
        let Some(node) = source.node(from) else {
            return Ok(());
        };
        if tree.node(to).map(Node::kind) == Some(PLACEHOLDER_KIND) {
            tree.set_kind(to, node.kind()).map_err(text)?;
        }
        for (key, value) in node.properties() {
            if tree.property(to, key).is_none() {
                tree.set_property(to, key, value.clone()).map_err(text)?;
            }
        }
        let mut added = Vec::new();
        for &child in node.children() {
            let Some(c) = source.node(child) else {
                continue;
            };
            let target = match tree.child_named(to, c.name()) {
                Some(there) => there,
                None => {
                    self.spend()?;
                    tree.add_child(to, c.name(), c.kind()).map_err(text)?
                }
            };
            added.push((child, target));
        }
        // Last first, so that the first child is filled first.
        pairs.extend(added.into_iter().rev());
        Ok(())
    }
}

fn text(e: SceneError) -> String {
    e.to_string()
}

/// Turns the plain file paths of a scene read from `folder` (empty for the project's root) into
/// `res://` paths, so that they still name the same files inside another scene.
pub fn rebase(tree: &mut SceneTree, folder: &str) {
    for h in tree.subtree(tree.root()) {
        let Some(node) = tree.node(h) else { continue };
        let changed: Vec<(String, String)> = node
            .properties()
            .iter()
            .filter(|(key, _)| names_a_file(key))
            .filter_map(|(key, value)| match value {
                Variant::Str(s) => rebase_path(s, folder).map(|full| (key.clone(), full)),
                _ => None,
            })
            .collect();
        for (key, value) in changed {
            let _ = tree.set_property(h, &key, Variant::Str(value));
        }
    }
}

/// The `res://` path of the plain path of a file beside another in `folder`, empty for the
/// project's root. `None` when it is whole already, or names no file.
pub fn rebase_path(path: &str, folder: &str) -> Option<String> {
    if !path.contains('.') || path.contains("://") || path.starts_with('/') {
        return None;
    }
    Some(if folder.is_empty() {
        format!("res://{path}")
    } else {
        format!("res://{folder}/{path}")
    })
}

fn names_a_file(key: &str) -> bool {
    matches!(
        key,
        INSTANCE_KEY
            | "mesh"
            | "stream"
            | "font"
            | "normal_map"
            | "sky_panorama"
            | "light_projector"
            | "theme"
            | "theme_override_fonts/font"
    ) || key.starts_with("texture")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn scene(body: &str) -> SceneTree {
        SceneTree::from_text(&format!("orbe_scene 1\n{body}")).unwrap()
    }

    fn filled(main: &str, files: &[(&str, &str)]) -> (SceneTree, Vec<String>) {
        let files: HashMap<&str, &str> = files.iter().copied().collect();
        let mut tree = scene(main);
        let root = tree.root();
        let problems = expand(&mut tree, root, &mut |path| {
            files
                .get(path)
                .map(|text| scene(text))
                .ok_or_else(|| "no such scene".to_string())
        });
        (tree, problems)
    }

    #[test]
    fn a_node_takes_the_scene_it_names_and_keeps_what_it_says() {
        let enemy = "node \"Enemy\" \"Area2D\"\nspeed = 5\ncolor = 1\n\
                     node \"Body\" \"Sprite2D\" parent \".\"\ntexture = \"a.png\"\n\
                     node \"Eye\" \"Node2D\" parent \"Body\"\n";
        let main = "node \"World\" \"Node2D\"\n\
                    node \"One\" \"SceneInstance\" parent \".\"\ninstance = \"e\"\nspeed = 9\n\
                    node \"Body\" \"Sprite2D\" parent \"One\"\nflip_h = true\n\
                    node \"Two\" \"Node2D\" parent \".\"\ninstance = \"e\"\n";
        let (tree, problems) = filled(main, &[("e", enemy)]);
        assert!(problems.is_empty(), "{problems:?}");
        let root = tree.root();
        let one = tree.find(root, "One").unwrap();
        assert_eq!(tree.node(one).unwrap().kind(), "Area2D");
        assert_eq!(tree.property(one, "speed"), Some(&Variant::Int(9)));
        assert_eq!(tree.property(one, "color"), Some(&Variant::Int(1)));
        let body = tree.find(root, "One/Body").unwrap();
        assert_eq!(tree.property(body, "flip_h"), Some(&Variant::Bool(true)));
        assert!(tree.property(body, "texture").is_some());
        assert!(tree.find(root, "One/Body/Eye").is_some());
        let two = tree.find(root, "Two").unwrap();
        assert_eq!(tree.node(two).unwrap().kind(), "Node2D");
        assert!(tree.find(root, "Two/Body/Eye").is_some());
        assert_eq!(tree.len(), 7);
    }

    #[test]
    fn scenes_inside_scenes_fill_and_loops_and_bombs_stop() {
        let gun = "node \"Gun\" \"Node2D\"\n";
        let ship =
            "node \"Ship\" \"Node2D\"\nnode \"Gun\" \"Node2D\" parent \".\"\ninstance = \"gun\"\n\
                    node \"Barrel\" \"Node2D\" parent \"Gun\"\n";
        let main =
            "node \"W\" \"Node2D\"\nnode \"S\" \"Node2D\" parent \".\"\ninstance = \"ship\"\n\
                    node \"L\" \"Node2D\" parent \".\"\ninstance = \"loop\"\n\
                    node \"M\" \"Node2D\" parent \".\"\ninstance = \"missing\"\n";
        let looped =
            "node \"A\" \"Node2D\"\nnode \"B\" \"Node2D\" parent \".\"\ninstance = \"loop\"\n";
        let (tree, problems) = filled(main, &[("ship", ship), ("gun", gun), ("loop", looped)]);
        assert!(tree.find(tree.root(), "S/Gun/Barrel").is_some());
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems.iter().any(|p| p.contains("holds itself")));
        assert!(problems.iter().any(|p| p.contains("no such scene")));

        // Each level holds the next ten times over.
        let files: Vec<(String, String)> = (0..8)
            .map(|level| {
                let mut text = "node \"N\" \"Node\"\n".to_string();
                for i in 0..10 {
                    text += &format!(
                        "node \"C{i}\" \"Node\" parent \".\"\ninstance = \"l{}\"\n",
                        level + 1
                    );
                }
                (format!("l{level}"), text)
            })
            .collect();
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let (tree, problems) = filled("node \"W\" \"Node\"\ninstance = \"l0\"\n", &files);
        assert!(!problems.is_empty());
        assert!(tree.len() <= MAX_INSTANCE_WORK + 1);
    }

    #[test]
    fn plain_paths_keep_naming_the_same_files() {
        let mut tree = scene(
            "node \"A\" \"Sprite2D\"\ntexture = \"a.png\"\nmesh = \"cube\"\n\
             instance = \"res://b.orbe\"\ntext = \"end.png\"\n",
        );
        rebase(&mut tree, "enemies");
        let root = tree.root();
        let get = |k| tree.property(root, k).cloned();
        assert_eq!(get("texture"), Some(Variant::from("res://enemies/a.png")));
        assert_eq!(get("mesh"), Some(Variant::from("cube")));
        assert_eq!(get("instance"), Some(Variant::from("res://b.orbe")));
        assert_eq!(get("text"), Some(Variant::from("end.png")));
    }
}
