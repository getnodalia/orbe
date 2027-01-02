// SPDX-License-Identifier: MIT
//! `path_length`, `path_point` and `path_nearest`: what scripts ask of a `Path2D` or a `Path3D`.
//! Distances are the ones a follower's `progress` counts, in the units of the path; places are in
//! the scene.

use orbe_collision::{route, space};
use orbe_core::{Handle, Variant};
use orbe_math::{along3, length3, nearest3, Vec2, Vec3};
use orbe_scene::{Node, SceneTree};

type Told = Result<Variant, String>;

fn path(tree: &SceneTree, from: Handle<Node>, path: &str) -> Result<Handle<Node>, String> {
    tree.find(from, path)
        .filter(|h| {
            let kind = tree.node(*h).map(Node::kind);
            matches!(kind, Some("Path2D" | "Path3D" | "Line2D"))
        })
        .ok_or_else(|| format!("no path at `{path}`"))
}

/// How long the path is.
pub(crate) fn length(tree: &SceneTree, from: Handle<Node>, at: &str) -> Told {
    let h = path(tree, from, at)?;
    Ok(Variant::Float(length3(&route::whole(tree, h))))
}

/// The place in the scene that far along the path, `nil` when it has none.
pub(crate) fn point(tree: &SceneTree, from: Handle<Node>, at: &str, along: f64) -> Told {
    let h = path(tree, from, at)?;
    if !along.is_finite() {
        return Err("the distance is not a number".into());
    }
    let run = route::whole(tree, h);
    let Some((place, _)) = along3(&run, along.max(0.0)) else {
        return Ok(run.first().map_or(Variant::Nil, |p| placed(tree, h, *p)));
    };
    Ok(placed(tree, h, place))
}

fn placed(tree: &SceneTree, h: Handle<Node>, at: Vec3) -> Variant {
    if route::is_deep(tree, h) {
        Variant::Vec3(space::world_transform(tree, h).transform_point(at))
    } else {
        let world = orbe_collision::world_transform(tree, h);
        Variant::Vec2(world.apply(Vec2::new(at.x, at.y)))
    }
}

/// How far along the path the place nearest to `to`, which is in the scene, is.
pub(crate) fn nearest(tree: &SceneTree, from: Handle<Node>, at: &str, to: &Variant) -> Told {
    let h = path(tree, from, at)?;
    let own = match (to, route::is_deep(tree, h)) {
        (Variant::Vec3(to), true) => space::world_transform(tree, h)
            .inverse()
            .map(|back| back.transform_point(*to)),
        (Variant::Vec2(to), false) => orbe_collision::world_transform(tree, h)
            .inverse()
            .map(|back| back.apply(*to))
            .map(|p| Vec3::new(p.x, p.y, 0.0)),
        (_, true) => return Err("a path in space takes a vec3".into()),
        (_, false) => return Err("a path in 2D takes a vec2".into()),
    };
    let found = own.and_then(|to| nearest3(&route::whole(tree, h), to));
    Ok(found.map_or(Variant::Nil, Variant::Float))
}
