// SPDX-License-Identifier: MIT
//! `RemoteTransform2D` and `RemoteTransform3D`: moving another node to where this one stands.
//!
//! Each frame the node named by `remote_path` (from this node) is put where this node is in the
//! scene, turned as it is. `update_position` and `update_rotation` (both `true` by default) choose
//! what is copied. Sizes are not copied.

use orbe_core::{Handle, Variant};
use orbe_scene::SceneTree;

/// Puts every target of a remote transform where its node is.
pub(crate) fn step(tree: &mut SceneTree) {
    for h in tree.subtree(tree.root()) {
        let flat = match tree.node(h).map(|n| n.kind()) {
            Some("RemoteTransform2D") => true,
            Some("RemoteTransform3D") => false,
            _ => continue,
        };
        let Some(target) = target(tree, h) else {
            continue;
        };
        let on = |key| !matches!(tree.property(h, key), Some(Variant::Bool(false)));
        let (position, rotation) = (on("update_position"), on("update_rotation"));
        if flat {
            use orbe_collision::{put, world_transform, Pose};
            let from = Pose::of(world_transform(tree, h));
            let old = Pose::of(world_transform(tree, target));
            if let (Some(from), Some(old)) = (from, old) {
                let pose = Pose {
                    position: if position {
                        from.position
                    } else {
                        old.position
                    },
                    angle: if rotation { from.angle } else { old.angle },
                };
                put(tree, target, pose);
            }
        } else {
            use orbe_collision::space::{put, Pose};
            if let (Some(from), Some(old)) = (Pose::of(tree, h), Pose::of(tree, target)) {
                let pose = Pose {
                    position: if position {
                        from.position
                    } else {
                        old.position
                    },
                    rotation: if rotation {
                        from.rotation
                    } else {
                        old.rotation
                    },
                };
                put(tree, target, pose);
            }
        }
    }
}

/// The node `remote_path` names, when it is another one.
fn target(tree: &SceneTree, h: Handle<orbe_scene::Node>) -> Option<Handle<orbe_scene::Node>> {
    let Some(Variant::Str(path)) = tree.property(h, "remote_path") else {
        return None;
    };
    tree.find(h, path).filter(|&t| t != h)
}
