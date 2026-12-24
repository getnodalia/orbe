// SPDX-License-Identifier: MIT
//! `Bone2D`: where each bone was before the game moved it, which skinned polygons start from.

use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;

/// Keeps the pose of a `Bone2D` with no `rest` of its own as its rest, as the scene left it.
pub(crate) fn remember(tree: &mut SceneTree, h: Handle<Node>) {
    let bone = tree.node(h).is_some_and(|n| n.kind() == "Bone2D");
    if !bone || tree.property(h, "rest").is_some() {
        return;
    }
    let t = orbe_collision::local_transform(tree, h);
    let six = [t.x.x, t.x.y, t.y.x, t.y.y, t.origin.x, t.origin.y];
    let six = six.map(|v| Variant::Float(f64::from(v))).to_vec();
    let rest = BTreeMap::from([("$transform2d".to_string(), Variant::Array(six))]);
    let _ = tree.set_property(h, "rest", Variant::Dict(rest));
}
