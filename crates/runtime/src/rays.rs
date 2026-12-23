// SPDX-License-Identifier: MIT
//! `RayCast2D` and `ShapeCast2D`: looking for the first body in a direction.
//!
//! Every physics step an `enabled` one looks from its place to `target_position` (in its own
//! space, `(0, 50)` by default) for bodies on a layer of `collision_mask`, leaving out the body it
//! is in unless `exclude_parent` is `false`. It writes:
//!
//! | Property | Meaning |
//! |---|---|
//! | `colliding` | Whether it found one |
//! | `collider` | The path of the first, or `nil` |
//! | `collision_point`, `collision_normal` | Where it is met and the way out of it, in the scene's space |
//! | `collision_fraction` | How much of the way there is free, from 0 to 1 |
//!
//! A `ShapeCast2D` moves a shape instead of a point; its shape is in its own properties, as for a
//! collision shape. Areas are not looked for, and a ray does not see what it starts inside of.

use crate::bodies::{bits, Bodies};
use orbe_collision::{flag, vector, world_transform, Pose};
use orbe_core::Variant;
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};

/// Looks along every ray of the scene and writes what it found.
pub(crate) fn step(bodies: &mut Bodies, tree: &mut SceneTree) {
    for h in tree.subtree(tree.root()) {
        let ray = match tree.node(h).map(Node::kind) {
            Some("RayCast2D") => true,
            Some("ShapeCast2D") => false,
            _ => continue,
        };
        let mut hit = None;
        if flag(tree, h, "enabled", true) {
            let world = world_transform(tree, h);
            let target = vector(tree, h, "target_position").unwrap_or(Vec2::new(0.0, 50.0));
            let mask = bits(tree, h, "collision_mask");
            let parent = tree.node(h).and_then(Node::parent);
            let skip: Vec<_> = parent
                .filter(|_| flag(tree, h, "exclude_parent", true))
                .and_then(|p| bodies.body_of(tree, p))
                .into_iter()
                .collect();
            hit = if ray {
                bodies
                    .world
                    .ray(world.origin, world.apply(target), mask, &skip)
            } else {
                Pose::of(world).and_then(|at| {
                    bodies.world.cast(
                        &orbe_collision::pieces(tree, h),
                        at.position,
                        at.angle,
                        world.apply_vector(target),
                        mask,
                        &skip,
                    )
                })
            };
        }
        let node = hit
            .and_then(|h| bodies.owner(h.body))
            .and_then(|n| tree.path_of(n));
        for (key, value) in [
            ("colliding", Variant::Bool(hit.is_some())),
            ("collider", node.map_or(Variant::Nil, Variant::Str)),
            (
                "collision_point",
                Variant::Vec2(hit.map_or(Vec2::ZERO, |h| h.point)),
            ),
            (
                "collision_normal",
                Variant::Vec2(hit.map_or(Vec2::ZERO, |h| h.normal)),
            ),
            (
                "collision_fraction",
                Variant::Float(f64::from(hit.map_or(1.0, |h| h.fraction))),
            ),
        ] {
            let _ = tree.set_property(h, key, value);
        }
    }
}
