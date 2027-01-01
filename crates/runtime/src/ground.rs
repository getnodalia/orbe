// SPDX-License-Identifier: MIT
//! `ground_height`, `ground_layer`, `shape_ground`, `paint_ground`, `open_ground` and
//! `close_ground`: what scripts ask of a `Terrain3D` and do to it. Places are in the scene, and layers go from 1 to 4.

use orbe_collision::space::world_transform;
use orbe_core::{Handle, Variant};
use orbe_land::{Land, Stroke, Tool, LAYERS};
use orbe_math::{Mat4, Vec3};
use orbe_scene::{Node, SceneTree};

/// A terrain a script names, and a place of the scene in its own space.
fn terrain(
    tree: &SceneTree,
    from: Handle<Node>,
    path: &str,
    place: Vec3,
) -> Result<(Handle<Node>, Mat4, Vec3), String> {
    let h = tree
        .find(from, path)
        .filter(|&h| tree.node(h).is_some_and(|n| n.kind() == orbe_land::KIND))
        .ok_or_else(|| format!("no terrain at `{path}`"))?;
    let world = world_transform(tree, h);
    let back = world.inverse().ok_or("the terrain has no size")?;
    let at = back.transform_point(place);
    if !at.is_finite() {
        return Err("the place is not a number".into());
    }
    Ok((h, world, at))
}

/// How high the ground is over or under a place, or `nil` outside the terrain and in its holes.
pub(crate) fn height(
    tree: &SceneTree,
    from: Handle<Node>,
    path: &str,
    place: Vec3,
) -> Result<Variant, String> {
    let (h, world, at) = terrain(tree, from, path, place)?;
    let (land, side) = (orbe_land::of(tree, h), orbe_land::side(tree, h));
    let high = land.height(at, side).filter(|_| !land.is_hole(at, side));
    Ok(high.map_or(Variant::Nil, |y| {
        let on = world.transform_point(Vec3::new(at.x, y, at.z));
        Variant::Float(f64::from(on.y))
    }))
}

/// The layer there is most of at a place, or `nil` outside the terrain and in its holes.
pub(crate) fn layer(
    tree: &SceneTree,
    from: Handle<Node>,
    path: &str,
    place: Vec3,
) -> Result<Variant, String> {
    let (h, _, at) = terrain(tree, from, path, place)?;
    let (land, side) = (orbe_land::of(tree, h), orbe_land::side(tree, h));
    let layer = land.layer(at, side).filter(|_| !land.is_hole(at, side));
    Ok(layer.map_or(Variant::Nil, |n| Variant::Int(n as i64 + 1)))
}

/// Raises the ground around a place, lays a layer there, or opens or closes a hole. The terrain, whose bodies have to be
/// made again, when it changed.
pub(crate) fn work(
    tree: &mut SceneTree,
    from: Handle<Node>,
    path: &str,
    (place, radius): (Vec3, f64),
    tool: Tool,
) -> Result<Option<Handle<Node>>, String> {
    let (h, world, at) = terrain(tree, from, path, place)?;
    if !radius.is_finite() {
        return Err("the radius is not a number".into());
    }
    if matches!(tool, Tool::Paint { layer, .. } if layer >= LAYERS) {
        return Err(format!("there are only layers 1 to {LAYERS}"));
    }
    // A terrain of another size is worked in the metres of the scene all the same.
    let wide = world.transform_vector(Vec3::X).length().max(1e-6);
    let tall = world.transform_vector(Vec3::Y).length().max(1e-6);
    let stroke = Stroke {
        at,
        radius: radius.max(0.0) as f32 / wide,
        tool: match tool {
            Tool::Raise(by) if by.is_finite() => Tool::Raise(by / tall),
            Tool::Raise(_) => return Err("the height is not a number".into()),
            other => other,
        },
    };
    let mut land = Land::clone(&orbe_land::of(tree, h));
    if !land.brush(&stroke, orbe_land::side(tree, h)) {
        return Ok(None);
    }
    tree.set_property(h, orbe_land::LAND, orbe_land::kept(land))
        .map_err(|e| e.to_string())?;
    Ok(Some(h))
}
