// SPDX-License-Identifier: MIT
//! `look_at(path, point)`: turns a node so that it faces a point of the world. A `Node2D` faces
//! along +X and a `Node3D` along -Z, with its top kept up.

use orbe_core::{Handle, Variant};
use orbe_math::{Quat, Vec3};
use orbe_scene::{Node, SceneTree};

fn vec3(tree: &SceneTree, h: Handle<Node>, key: &str, unset: Vec3) -> Vec3 {
    match tree.property(h, key) {
        Some(Variant::Vec3(v)) if v.is_finite() => *v,
        _ => unset,
    }
}

/// Where the node stands in the world, and how what holds it is turned.
fn placed(tree: &SceneTree, h: Handle<Node>) -> Option<(Vec3, Quat)> {
    let mut at = vec3(tree, h, "position", Vec3::ZERO);
    let mut turned = Quat::from_euler(Vec3::ZERO)?;
    let mut next = tree.node(h)?.parent();
    while let Some(up) = next {
        let turn = Quat::from_euler(vec3(tree, up, "rotation", Vec3::ZERO))?;
        let scale = vec3(tree, up, "scale", Vec3::new(1.0, 1.0, 1.0));
        let grown = Vec3::new(at.x * scale.x, at.y * scale.y, at.z * scale.z);
        at = vec3(tree, up, "position", Vec3::ZERO) + turn.rotate(grown);
        turned = turn * turned;
        next = tree.node(up)?.parent();
    }
    Some((at, turned))
}

/// Turns `h` to face `target`.
pub(crate) fn look_at(
    tree: &mut SceneTree,
    h: Handle<Node>,
    target: &Variant,
) -> Result<(), String> {
    let kind = tree.node(h).map(Node::kind).unwrap_or_default();
    let turned = if orbe_classes::is_a(kind, "Node3D") {
        let Variant::Vec3(target) = target else {
            return Err("a 3D node looks at a vec3".into());
        };
        let (at, holder) = placed(tree, h).ok_or("the node is not placed")?;
        let d = holder.conjugate().rotate(*target - at);
        if !d.is_finite() || d == Vec3::ZERO {
            return Ok(());
        }
        let pitch = d.y.atan2(d.x.hypot(d.z));
        let yaw = (-d.x).atan2(-d.z);
        Variant::Vec3(Vec3::new(pitch, yaw, 0.0))
    } else if orbe_classes::is_a(kind, "Node2D") {
        let Variant::Vec2(target) = target else {
            return Err("a 2D node looks at a vec2".into());
        };
        let at = orbe_collision::world_transform(tree, h).origin;
        let holder = tree
            .node(h)
            .and_then(Node::parent)
            .map(|p| orbe_collision::world_transform(tree, p).x)
            .map_or(0.0, |x| x.y.atan2(x.x));
        let (dx, dy) = (target.x - at.x, target.y - at.y);
        if !(dx.is_finite() && dy.is_finite()) || (dx == 0.0 && dy == 0.0) {
            return Ok(());
        }
        Variant::Float(f64::from(dy.atan2(dx) - holder))
    } else {
        return Err("only a Node2D or a Node3D can look at a point".into());
    };
    tree.set_property(h, "rotation", turned)
        .map(|_| ())
        .map_err(|e| e.to_string())
}
