// SPDX-License-Identifier: MIT
//! Still bodies for the CSG solids that ask for one with `use_collision`, and for `GridMap`s,
//! which have one unless `use_collision` is off. Cutting the solids is
//! the renderer's work, so whoever starts the game says how their triangles are had.

use orbe_core::{Handle, Variant};
use orbe_math::Vec3;
use orbe_scene::{Node, SceneTree};

/// Most triangles one solid may collide with.
const MOST: usize = 20_000;

/// The triangles a node draws, in its own space.
pub type Shaper = Box<dyn Fn(&SceneTree, Handle<Node>) -> Vec<[Vec3; 3]>>;

fn csg(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h).is_some_and(|n| n.kind().starts_with("CSG"))
}

/// Puts a concave still body under `h` when it tops a solid that collides.
pub(crate) fn make(tree: &mut SceneTree, shaper: &Shaper, h: Handle<Node>) {
    let grid = tree.node(h).is_some_and(|n| n.kind() == "GridMap")
        && tree.property(h, "use_collision") != Some(&Variant::Bool(false));
    let solid = csg(tree, h)
        && matches!(tree.property(h, "use_collision"), Some(Variant::Bool(true)))
        && !tree
            .node(h)
            .and_then(|n| n.parent())
            .is_some_and(|p| csg(tree, p));
    let wanted = (grid || solid) && tree.find(h, "CSGSolid").is_none();
    if !wanted {
        return;
    }
    let triangles = shaper(tree, h);
    if triangles.is_empty() || triangles.len() > MOST {
        return;
    }
    let faces = triangles.into_iter().flatten().map(Variant::Vec3).collect();
    let layers: Vec<(&str, Variant)> = ["collision_layer", "collision_mask"]
        .into_iter()
        .filter_map(|key| Some((key, tree.property(h, key)?.clone())))
        .collect();
    let Ok(body) = tree.add_child(h, "CSGSolid", "StaticBody3D") else {
        return;
    };
    let shape = [
        ("shape", Variant::Str("concave".into())),
        ("faces", Variant::Array(faces)),
    ];
    for (key, value) in shape.into_iter().chain(layers) {
        let _ = tree.set_property(body, key, value);
    }
}
