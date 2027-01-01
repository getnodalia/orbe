// SPDX-License-Identifier: MIT
//! What a script does to the shape of the game: `spawn`, `destroy`, `change_scene`, `send`,
//! `children` and `group`.
//!
//! A spawned node is in the tree at once, so the script can go on to set it up; its own script
//! starts at the next update. What is destroyed, and a change of scene, happen when the update
//! ends, and what is sent arrives at the next one.

use crate::animation::Called;
use orbe_core::{Handle, Variant};
use orbe_scene::{
    connections, relative_path, set_connections, Connection, Node, SceneTree, INSTANCE_KEY,
    MAX_CONNECTIONS, PLACEHOLDER_KIND,
};
use std::collections::{HashMap, HashSet};

/// Reads the scene a path names, or says why it cannot.
pub type SceneLoader = Box<dyn FnMut(&str) -> Result<SceneTree, String>>;

/// Most nodes a game may hold after spawning.
pub const MAX_GAME_NODES: usize = 20_000;
/// Most messages waiting to be delivered.
pub const MAX_MESSAGES: usize = 10_000;
/// Most different scenes kept read.
const MAX_KEPT: usize = 256;

/// The scenes a game can read, by path.
pub(crate) struct Scenes {
    load: SceneLoader,
    read: HashMap<String, SceneTree>,
}

impl Scenes {
    pub(crate) fn new(load: SceneLoader) -> Scenes {
        Scenes {
            load,
            read: HashMap::new(),
        }
    }

    pub(crate) fn read(&mut self, path: &str) -> Result<SceneTree, String> {
        if let Some(tree) = self.read.get(path) {
            return Ok(tree.clone());
        }
        let tree = (self.load)(path)?;
        if self.read.len() < MAX_KEPT {
            self.read.insert(path.to_string(), tree.clone());
        }
        Ok(tree)
    }

    /// Fills the scenes held by the subtree at `top`, returning what could not be.
    pub(crate) fn fill(&mut self, tree: &mut SceneTree, top: Handle<Node>) -> Vec<String> {
        orbe_scene::expand(tree, top, &mut |path| self.read(path))
    }
}

/// What the scripts of one update asked for.
#[derive(Default)]
pub(crate) struct Orders {
    /// Spawned nodes whose scripts have yet to start.
    pub(crate) born: Vec<Handle<Node>>,
    pub(crate) gone: Vec<Handle<Node>>,
    pub(crate) next: Option<SceneTree>,
    pub(crate) mail: Vec<Called>,
    /// The grids whose cells have changed.
    pub(crate) grids: HashSet<Handle<Node>>,
    /// The terrains whose ground has changed.
    pub(crate) grounds: HashSet<Handle<Node>>,
    /// Makes spawned names different.
    count: u64,
}

fn path_text(tree: &SceneTree, h: Handle<Node>) -> Variant {
    let path = tree.path_of(h).unwrap_or_default();
    Variant::Str(if path == "." {
        "/".to_string()
    } else {
        format!("/{path}")
    })
}

fn find(tree: &SceneTree, from: Handle<Node>, path: &str) -> Result<Handle<Node>, String> {
    tree.find(from, path)
        .ok_or_else(|| format!("no node at `{path}`"))
}

/// Queues a call for every node connected to `signal` of `node`, up to [`MAX_MESSAGES`].
pub(crate) fn listeners(
    tree: &mut SceneTree,
    node: Handle<Node>,
    signal: &str,
    args: &[Variant],
    calls: &mut Vec<Called>,
) {
    let list = connections(tree, node);
    let mut spent = Vec::new();
    for c in &list {
        if c.signal != signal || calls.len() >= MAX_MESSAGES {
            continue;
        }
        if let Some(target) = tree.find(node, &c.target) {
            calls.push(Called {
                node: target,
                name: c.function.clone(),
                args: args.iter().chain(&c.binds).cloned().collect(),
            });
            if c.once {
                spent.push(c.clone());
            }
        }
    }
    if !spent.is_empty() {
        let left: Vec<Connection> = list.into_iter().filter(|c| !spent.contains(c)).collect();
        // Writing a shorter list back cannot fail for a node that was just read.
        let _ = set_connections(tree, node, &left);
    }
}

/// Answers the calls of this module; `None` for any other name.
pub(crate) fn call(
    name: &str,
    args: &[Variant],
    tree: &mut SceneTree,
    node: Handle<Node>,
    scenes: &mut Scenes,
    orders: &mut Orders,
) -> Option<Result<Variant, String>> {
    let text = |i: usize| match args.get(i) {
        Some(Variant::Str(s)) => Ok(s.as_str()),
        _ => Err(format!("{name}: wrong arguments")),
    };
    Some(match (name, args.len()) {
        ("spawn", 1..=3) => spawn(args, tree, node, scenes, orders),
        ("destroy", 1) => text(0).and_then(|path| {
            let h = find(tree, node, path).map_err(|e| format!("destroy: {e}"))?;
            if h == tree.root() {
                return Err("destroy: the root cannot be destroyed".to_string());
            }
            if !orders.gone.contains(&h) {
                orders.gone.push(h);
            }
            Ok(Variant::Nil)
        }),
        ("change_scene", 1) => text(0).and_then(|path| {
            let mut next = scenes
                .read(path)
                .map_err(|e| format!("change_scene: {path}: {e}"))?;
            let root = next.root();
            if let Some(problem) = scenes.fill(&mut next, root).into_iter().next() {
                return Err(format!("change_scene: {problem}"));
            }
            orders.next = Some(next);
            Ok(Variant::Nil)
        }),
        ("send", 2 | 3) => (|| {
            let (path, function) = (text(0)?, text(1)?);
            let h = find(tree, node, path).map_err(|e| format!("send: {e}"))?;
            if orders.mail.len() >= MAX_MESSAGES {
                return Err("send: too many messages are waiting".to_string());
            }
            orders.mail.push(Called {
                node: h,
                name: function.to_string(),
                args: args.get(2).cloned().into_iter().collect(),
            });
            Ok(Variant::Nil)
        })(),
        ("emit", 1..=5) => text(0).map(|signal| {
            let values = args.get(1..).unwrap_or(&[]);
            listeners(tree, node, signal, values, &mut orders.mail);
            Variant::Nil
        }),
        ("connect" | "disconnect", 3) | ("connect", 4 | 5) => (|| {
            let (path, signal, function) = (text(0)?, text(1)?, text(2)?);
            // After the function: whether it is heard only once, the values it is also handed, or
            // both in that order.
            let (once, binds) = match args.get(3..).unwrap_or(&[]) {
                [] => (false, Vec::new()),
                [Variant::Bool(once)] => (*once, Vec::new()),
                [Variant::Array(binds)] => (false, binds.clone()),
                [Variant::Bool(once), Variant::Array(binds)] => (*once, binds.clone()),
                _ => return Err(format!("{name}: wrong arguments")),
            };
            let source = find(tree, node, path).map_err(|e| format!("{name}: {e}"))?;
            let target = relative_path(tree, source, node)
                .ok_or_else(|| format!("{name}: this node is gone"))?;
            let new = Connection {
                signal: signal.to_string(),
                target,
                function: function.to_string(),
                once,
                binds,
            };
            let mut list = connections(tree, source);
            let held = list.contains(&new);
            if name == "disconnect" {
                list.retain(|c| {
                    (&c.signal, &c.target, &c.function) != (&new.signal, &new.target, &new.function)
                });
            } else if !held {
                if list.len() >= MAX_CONNECTIONS {
                    return Err("connect: the node has too many connections".to_string());
                }
                list.push(new);
            }
            set_connections(tree, source, &list).map_err(|e| format!("{name}: {e}"))?;
            Ok(Variant::Nil)
        })(),
        ("children", 1) => text(0).and_then(|path| {
            let h = find(tree, node, path).map_err(|e| format!("children: {e}"))?;
            let kept = tree
                .node(h)
                .map(|n| n.children().to_vec())
                .unwrap_or_default();
            Ok(Variant::Array(
                kept.into_iter().map(|c| path_text(tree, c)).collect(),
            ))
        }),
        ("group", 1) => text(0).map(|group| {
            let inside = |h: &Handle<Node>| {
                ["groups", "meta/groups"].iter().any(|key| {
                    matches!(tree.property(*h, key), Some(Variant::Array(a))
                        if a.iter().any(|v| matches!(v, Variant::Str(s) if s == group)))
                })
            };
            Variant::Array(
                tree.subtree(tree.root())
                    .into_iter()
                    .filter(inside)
                    .map(|h| path_text(tree, h))
                    .collect(),
            )
        }),
        _ => return None,
    })
}

/// `spawn(scene)`, `spawn(scene, parent)` or `spawn(scene, parent, position)`: a copy of the scene
/// under `parent` (the root by default), and its path.
fn spawn(
    args: &[Variant],
    tree: &mut SceneTree,
    node: Handle<Node>,
    scenes: &mut Scenes,
    orders: &mut Orders,
) -> Result<Variant, String> {
    let Some(Variant::Str(scene)) = args.first() else {
        return Err("spawn: wrong arguments".to_string());
    };
    let parent = match args.get(1) {
        None => tree.root(),
        Some(Variant::Str(path)) => find(tree, node, path).map_err(|e| format!("spawn: {e}"))?,
        Some(_) => return Err("spawn: wrong arguments".to_string()),
    };
    let position = match args.get(2) {
        None => None,
        Some(v @ (Variant::Vec2(_) | Variant::Vec3(_))) => Some(v.clone()),
        Some(_) => return Err("spawn: the position is a vector".to_string()),
    };
    let source = scenes
        .read(scene)
        .map_err(|e| format!("spawn: {scene}: {e}"))?;
    let root_name = source
        .node(source.root())
        .map_or_else(String::new, |n| n.name().to_string());
    let mut name = root_name.clone();
    while tree.child_named(parent, &name).is_some() {
        orders.count += 1;
        name = format!("{root_name}{}", orders.count);
    }
    if tree.len().saturating_add(source.len()) > MAX_GAME_NODES {
        return Err("spawn: the game has too many nodes".to_string());
    }
    let h = tree
        .add_child(parent, &name, PLACEHOLDER_KIND)
        .map_err(|e| format!("spawn: {e}"))?;
    let _ = tree.set_property(h, INSTANCE_KEY, Variant::Str(scene.clone()));
    if let Some(position) = position {
        let _ = tree.set_property(h, "position", position);
    }
    let problems = scenes.fill(tree, h);
    if let Some(problem) = problems.into_iter().next() {
        let _ = tree.remove(h);
        return Err(format!("spawn: {problem}"));
    }
    orders.born.push(h);
    Ok(path_text(tree, h))
}
