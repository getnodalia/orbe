// SPDX-License-Identifier: MIT
//! Autoloads: scenes a project keeps in the game whatever scene is showing.
//!
//! Each one is a child of the root under its own name, so any script reaches it at `/Name`. When
//! the scene changes, it moves to the new one as it is: its properties, what its scripts hold and
//! where its timers are. Bodies in it are placed again from their positions, and its animations
//! start over.

use crate::spawning::{Scenes, MAX_GAME_NODES};
use orbe_core::Handle;
use orbe_scene::{Node, SceneTree};
use std::collections::HashMap;

/// Most autoloads a game has.
pub const MAX_GLOBALS: usize = 64;

/// Where each node of a moved subtree went.
pub(crate) type Moved = HashMap<Handle<Node>, Handle<Node>>;

/// Makes `name` free under the root of `tree`, renaming whoever has it. `Some` says so.
fn make_room(tree: &mut SceneTree, name: &str) -> Option<String> {
    let taken = tree.child_named(tree.root(), name)?;
    let other = (2..MAX_GAME_NODES)
        .map(|n| format!("{name}{n}"))
        .find(|other| tree.child_named(tree.root(), other).is_none())?;
    tree.rename(taken, &other).ok()?;
    Some(format!(
        "the scene's node `{name}` is now `{other}`: an autoload has that name"
    ))
}

/// Copies the subtree of `from` at `top` under the root of `into`, as `name`, noting in `moved`
/// where each node went. Returns the new top and what had to be said about it.
pub(crate) fn graft(
    from: &SceneTree,
    top: Handle<Node>,
    into: &mut SceneTree,
    name: &str,
    moved: &mut Moved,
) -> (Option<Handle<Node>>, Vec<String>) {
    let mut problems = Vec::new();
    let nodes = from.subtree(top);
    if into.len().saturating_add(nodes.len()) > MAX_GAME_NODES {
        problems.push(format!("autoload {name}: the game has too many nodes"));
        return (None, problems);
    }
    problems.extend(make_room(into, name));
    let mut new_top = None;
    for old in nodes {
        let Some(node) = from.node(old) else {
            continue;
        };
        let (parent, called) = if old == top {
            (into.root(), name)
        } else {
            match node.parent().and_then(|p| moved.get(&p)) {
                Some(parent) => (*parent, node.name()),
                None => continue,
            }
        };
        match into.add_child(parent, called, node.kind()) {
            Ok(new) => {
                for (key, value) in node.properties() {
                    let _ = into.set_property(new, key, value.clone());
                }
                moved.insert(old, new);
                if old == top {
                    new_top = Some(new);
                }
            }
            Err(e) => problems.push(format!("autoload {name}: {e}")),
        }
    }
    (new_top, problems)
}

/// Reads each autoload's scene into `tree`. Returns their top nodes and what could not be done.
pub(crate) fn load(
    tree: &mut SceneTree,
    scenes: &mut Scenes,
    globals: &[(String, String)],
) -> (Vec<Handle<Node>>, Vec<String>) {
    let mut tops = Vec::new();
    let mut problems = Vec::new();
    for (name, path) in globals.iter().take(MAX_GLOBALS) {
        let mut source = match scenes.read(path) {
            Ok(source) => source,
            Err(e) => {
                problems.push(format!("autoload {name}: {path}: {e}"));
                continue;
            }
        };
        let root = source.root();
        problems.extend(scenes.fill(&mut source, root));
        let (top, said) = graft(&source, root, tree, name, &mut Moved::new());
        tops.extend(top);
        problems.extend(said);
    }
    (tops, problems)
}
