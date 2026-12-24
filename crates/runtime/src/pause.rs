// SPDX-License-Identifier: MIT
//! Pausing: which nodes stand still, from the game's `pause(on)` and each node's `process_mode`.

use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneTree};
use std::collections::HashSet;

/// `process_mode`: as the parent does, only while running, only while paused, always or never.
const PAUSABLE: i64 = 1;
const WHEN_PAUSED: i64 = 2;
const ALWAYS: i64 = 3;
const DISABLED: i64 = 4;

/// The nodes that do not move on while the game is `paused` or not. A node that says nothing does
/// as its parent does, and the root stops while paused.
pub(crate) fn stopped(tree: &SceneTree, paused: bool) -> HashSet<Handle<Node>> {
    let mut out = HashSet::new();
    let mut next = vec![(tree.root(), PAUSABLE)];
    while let Some((h, above)) = next.pop() {
        let mode = match tree.property(h, "process_mode") {
            Some(Variant::Int(m @ PAUSABLE..=DISABLED)) => *m,
            _ => above,
        };
        let still = match mode {
            ALWAYS => false,
            DISABLED => true,
            WHEN_PAUSED => !paused,
            _ => paused,
        };
        if still {
            out.insert(h);
        }
        if let Some(node) = tree.node(h) {
            next.extend(node.children().iter().map(|c| (*c, mode)));
        }
    }
    out
}
