// SPDX-License-Identifier: MIT
//! The menus of a scene in space: its 2D nodes, laid out over its picture as the game shows them.

use super::Studio;
use orbe_core::Handle;
use orbe_scene::{Node, SceneTree};

/// Whether `node` is drawn on the plane of the screen, or holds what is. The top of a scene holds
/// all of it, whatever its kind.
fn is_flat(tree: &SceneTree, node: Handle<Node>) -> bool {
    let below = Some(node).filter(|h| *h != tree.root());
    below.and_then(|h| tree.node(h)).is_some_and(|n| {
        ["CanvasItem", "CanvasLayer", "Popup"]
            .iter()
            .any(|base| orbe_classes::is_a(n.kind(), base))
    })
}

/// Whether the scene has both a space and something drawn over it.
fn has_both(tree: &SceneTree) -> bool {
    crate::view3d::is_space(tree)
        && tree
            .subtree(tree.root())
            .into_iter()
            .any(|h| is_flat(tree, h))
}

impl Studio {
    /// Whether the open scene has menus to lay out over its space. Picking a node turns the view
    /// to where that node is; the button of the view turns it by hand until another is picked.
    pub(super) fn follow_menus(&mut self) -> bool {
        let tree = self.editor.tree();
        if !has_both(tree) {
            (self.menus, self.menus_for) = (false, None);
            return false;
        }
        let picked = self.editor.selection();
        if picked != self.menus_for {
            self.menus_for = picked;
            match picked.and_then(|h| tree.node(h).map(|n| (h, n))) {
                Some((h, _)) if is_flat(tree, h) => self.menus = true,
                Some((_, n)) if n.kind().ends_with("3D") => self.menus = false,
                _ => {}
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(nodes: &[(&str, &str)]) -> SceneTree {
        let mut tree = SceneTree::new("Main", "Node").unwrap();
        let root = tree.root();
        for (kind, name) in nodes {
            tree.add_child(root, name, kind).unwrap();
        }
        tree
    }

    #[test]
    fn a_scene_in_space_with_menus_has_both() {
        assert!(has_both(&tree(&[("Node3D", "World"), ("Label", "Score")])));
        assert!(has_both(&tree(&[
            ("Node3D", "World"),
            ("CanvasLayer", "Hud")
        ])));
        assert!(!has_both(&tree(&[("Node3D", "World"), ("Timer", "Clock")])));
        assert!(!has_both(&tree(&[
            ("Sprite2D", "Hero"),
            ("Label", "Score")
        ])));
    }
}
