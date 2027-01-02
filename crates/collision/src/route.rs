// SPDX-License-Identifier: MIT
//! The way a `Path2D`, a `Path3D` or a `Line2D` goes: its `points`, the `handles` that bend it
//! beside them (two for each point, where the curve comes in and where it leaves, as far as they
//! are from it), `smooth`, which makes the handles that are not there, and `closed`.

use crate::flag;
use orbe_core::{Handle, Variant};
use orbe_math::{curve2, curve3, Vec2, Vec3};
use orbe_scene::{Node, SceneTree};

/// Most points a path is read with.
const MOST: usize = 10_000;

/// The places listed in the property `key` of a node in space; what is not a place is left out.
pub fn places(tree: &SceneTree, h: Handle<Node>, key: &str) -> Vec<Vec3> {
    let Some(Variant::Array(items)) = tree.property(h, key) else {
        return Vec::new();
    };
    let place = |v: &Variant| match v {
        Variant::Vec3(p) if p.is_finite() => Some(*p),
        _ => None,
    };
    items.iter().take(MOST).filter_map(place).collect()
}

/// Whether the node is a path in space and not on a plane.
pub fn is_deep(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h).is_some_and(|n| n.kind() == "Path3D")
}

/// The run of straight pieces a path or a line in 2D is drawn and gone along with; the first
/// place is not repeated at the end of a closed one.
pub fn flat(tree: &SceneTree, h: Handle<Node>) -> Vec<Vec2> {
    let points = crate::points(tree, h, "points");
    bent(tree, h, &points)
}

/// The same for `points` that were read some other way.
pub fn bent(tree: &SceneTree, h: Handle<Node>, points: &[Vec2]) -> Vec<Vec2> {
    let handles = crate::points(tree, h, "handles");
    let (smooth, closed) = (
        flag(tree, h, "smooth", false),
        flag(tree, h, "closed", false),
    );
    curve2(points, &handles, smooth, closed)
}

/// The run of straight pieces of a path in space.
pub fn deep(tree: &SceneTree, h: Handle<Node>) -> Vec<Vec3> {
    let (smooth, closed) = (
        flag(tree, h, "smooth", false),
        flag(tree, h, "closed", false),
    );
    let handles = places(tree, h, "handles");
    curve3(&places(tree, h, "points"), &handles, smooth, closed)
}

/// The run of a path of either kind from end to end: a closed one comes back to its first place.
pub fn whole(tree: &SceneTree, h: Handle<Node>) -> Vec<Vec3> {
    let mut run = if is_deep(tree, h) {
        deep(tree, h)
    } else {
        let flat = flat(tree, h);
        flat.iter().map(|p| Vec3::new(p.x, p.y, 0.0)).collect()
    };
    if flag(tree, h, "closed", false) {
        run.extend(run.first().copied());
    }
    run
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_path_comes_back_and_its_handles_bend_it() {
        let text = "orbe_scene 1\nnode \"W\" \"Node\"\n\
                    node \"A\" \"Path2D\" parent \".\"\npoints = [vec2(0, 0), vec2(10, 0)]\n\
                    handles = [vec2(0, 0), vec2(0, -8), vec2(0, -8), vec2(0, 0)]\nclosed = true\n\
                    node \"B\" \"Path3D\" parent \".\"\npoints = [vec3(0, 0, 0), 5, vec3(1, 2, 3)]\n";
        let tree = SceneTree::from_text(text).unwrap();
        let get = |name| tree.find(tree.root(), name).unwrap();
        let run = whole(&tree, get("A"));
        assert_eq!(run.len(), 16 + 1 + 1);
        assert_eq!(run.first(), run.last());
        assert!(run.iter().any(|p| p.y < -5.0));
        assert_eq!(whole(&tree, get("B")).len(), 2);
    }
}
