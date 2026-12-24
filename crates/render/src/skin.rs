// SPDX-License-Identifier: MIT
//! Skinned polygons: the points of a `Polygon2D` follow the bones of a `Skeleton2D`.
//!
//! `skeleton` names the `Skeleton2D` and `bones` lists, in pairs, the path of a `Bone2D` from that
//! skeleton and one weight for each point of the polygon. A bone moves a point by how far it has
//! gone from its `rest`; several bones share it by their weights.

use orbe_collision::local_transform;
use orbe_core::{Handle, Variant};
use orbe_math::{Transform2D, Vec2};
use orbe_scene::{Node, SceneTree};

/// Most bones one polygon answers to.
const MAX_BONES: usize = 256;

/// Most bones in one chain, root to tip.
const MAX_CHAIN: usize = 64;

/// The rest of a `Bone2D` as a transform, from `{"$transform2d": [xx, xy, yx, yy, ox, oy]}`.
fn rest_of(tree: &SceneTree, bone: Handle<Node>) -> Option<Transform2D> {
    let Some(Variant::Array(n)) = tree.property(bone, "rest")?.get("$transform2d") else {
        return None;
    };
    let mut v = [0.0f32; 6];
    if n.len() != v.len() {
        return None;
    }
    for (to, from) in v.iter_mut().zip(n) {
        *to = from
            .as_float()
            .map(|f| f as f32)
            .filter(|f| f.is_finite())?;
    }
    let [xx, xy, yx, yy, ox, oy] = v;
    Some(Transform2D {
        x: Vec2::new(xx, xy),
        y: Vec2::new(yx, yy),
        origin: Vec2::new(ox, oy),
    })
}

/// How a bone has moved since its rest, in the space of its skeleton. A bone with no `rest` in the
/// chain is taken to be where it is.
fn moved(tree: &SceneTree, skeleton: Handle<Node>, bone: Handle<Node>) -> Option<Transform2D> {
    let (mut pose, mut rest) = (Transform2D::IDENTITY, Transform2D::IDENTITY);
    let mut at = bone;
    for _ in 0..MAX_CHAIN {
        if at == skeleton {
            return Some(pose.then(rest.inverse()?));
        }
        let local = local_transform(tree, at);
        pose = local.then(pose);
        rest = rest_of(tree, at).unwrap_or(local).then(rest);
        at = tree.node(at)?.parent()?;
    }
    None
}

/// The points of the polygon `h` where its bones have taken them; as they are with no skeleton.
pub(crate) fn deform(tree: &SceneTree, h: Handle<Node>, points: Vec<Vec2>) -> Vec<Vec2> {
    skinned(tree, h, &points).unwrap_or(points)
}

fn skinned(tree: &SceneTree, h: Handle<Node>, points: &[Vec2]) -> Option<Vec<Vec2>> {
    let Some(Variant::Str(path)) = tree.property(h, "skeleton") else {
        return None;
    };
    let skeleton = tree.find(h, path)?;
    if tree.node(skeleton)?.kind() != "Skeleton2D" {
        return None;
    }
    let Some(Variant::Array(bones)) = tree.property(h, "bones") else {
        return None;
    };
    let into = orbe_collision::world_transform(tree, skeleton)
        .inverse()?
        .then(orbe_collision::world_transform(tree, h));
    let back = into.inverse()?;
    let mut sum = vec![Vec2::ZERO; points.len()];
    let mut total = vec![0.0f32; points.len()];
    for pair in bones.as_chunks::<2>().0.iter().take(MAX_BONES) {
        let [Variant::Str(name), Variant::Array(weights)] = pair else {
            continue;
        };
        let Some(by) = tree
            .find(skeleton, name)
            .and_then(|bone| moved(tree, skeleton, bone))
        else {
            continue;
        };
        for ((point, weight), (sum, total)) in points
            .iter()
            .zip(weights)
            .zip(sum.iter_mut().zip(total.iter_mut()))
        {
            let w = weight.as_float().map_or(0.0, |w| w as f32);
            if w > 0.0 && w.is_finite() {
                *sum = *sum + by.apply(into.apply(*point)) * w;
                *total += w;
            }
        }
    }
    Some(
        points
            .iter()
            .zip(sum.iter().zip(&total))
            .map(|(point, (sum, total))| {
                let to = back.apply(*sum * (1.0 / total));
                if *total > 0.0 && to.is_finite() {
                    to
                } else {
                    *point
                }
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_polygon_follows_its_bones_from_their_rest() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let skeleton = t.add_child(root, "Skeleton", "Skeleton2D").unwrap();
        let arm = t.add_child(skeleton, "Arm", "Bone2D").unwrap();
        let skin = t.add_child(root, "Skin", "Polygon2D").unwrap();
        let rest = [1.0, 0.0, 0.0, 1.0, 10.0, 0.0].map(Variant::Float);
        let mut as_saved = std::collections::BTreeMap::new();
        as_saved.insert("$transform2d".to_string(), Variant::Array(rest.to_vec()));
        t.set_property(arm, "rest", Variant::Dict(as_saved))
            .unwrap();
        // The arm has gone 6 down from its rest.
        t.set_property(arm, "position", Variant::Vec2(Vec2::new(10.0, 6.0)))
            .unwrap();
        t.set_property(skin, "skeleton", Variant::from("../Skeleton"))
            .unwrap();
        let weights = [1.0, 0.5, 0.0].map(Variant::Float).to_vec();
        let bones = vec![Variant::from("Arm"), Variant::Array(weights)];
        t.set_property(skin, "bones", Variant::Array(bones))
            .unwrap();
        let points = vec![Vec2::ZERO, Vec2::new(8.0, 0.0), Vec2::new(0.0, 8.0)];
        let moved = deform(&t, skin, points.clone());
        // A weight of one alone or with others counts in full; none leaves the point.
        assert_eq!(moved[0], Vec2::new(0.0, 6.0));
        assert_eq!(moved[1], Vec2::new(8.0, 6.0));
        assert_eq!(moved[2], points[2]);
    }
}
