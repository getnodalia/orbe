// SPDX-License-Identifier: MIT
//! `RayCast2D`, `ShapeCast2D` and the 3D ones: looking for the first body in a direction.
//!
//! Every physics step an `enabled` one looks from its place to `target_position` (in its own
//! space, `(0, 50)` by default, `(0, -1, 0)` in 3D) for bodies on a layer of `collision_mask`, leaving out the body it
//! is in unless `exclude_parent` is `false`. It writes:
//!
//! | Property | Meaning |
//! |---|---|
//! | `colliding` | Whether it found one |
//! | `collider` | The path of the first, or `nil` |
//! | `collision_point`, `collision_normal` | Where it is met and the way out of it, in the scene's space |
//! | `collision_fraction` | How much of the way there is free, from 0 to 1 |
//!
//! A shape cast moves a shape instead of a point; its shape is in its own properties, as for a
//! collision shape. Areas are not looked for, and a ray does not see what it starts inside of.

use crate::bodies::{bits, Bodies};
use crate::space::{kind_in, Space};
use orbe_collision::flag;
use orbe_core::Variant;
use orbe_scene::{Node, SceneTree};

/// Looks along every ray of the scene and writes what it found.
pub(crate) fn step<S: Space>(bodies: &mut Bodies<S>, tree: &mut SceneTree) {
    for h in tree.subtree(tree.root()) {
        let shape = match kind_in::<S>(tree, h) {
            Some("RayCast") => false,
            Some("ShapeCast") => true,
            _ => continue,
        };
        let mut hit = None;
        if flag(tree, h, "enabled", true) {
            let mask = bits(tree, h, "collision_mask");
            let parent = tree.node(h).and_then(Node::parent);
            let skip: Vec<_> = parent
                .filter(|_| flag(tree, h, "exclude_parent", true))
                .and_then(|p| bodies.body_of(tree, p))
                .into_iter()
                .collect();
            hit = bodies.world.look(tree, h, shape, mask, &skip);
        }
        let node = hit
            .as_ref()
            .and_then(|h| bodies.owner(h.body))
            .and_then(|n| tree.path_of(n));
        let (point, normal) = hit
            .as_ref()
            .map_or((S::ZERO, S::ZERO), |h| (h.point, h.normal));
        let fraction = hit.as_ref().map_or(1.0, |h| h.fraction);
        for (key, value) in [
            ("colliding", Variant::Bool(hit.is_some())),
            ("collider", node.map_or(Variant::Nil, Variant::Str)),
            ("collision_point", point.into()),
            ("collision_normal", normal.into()),
            ("collision_fraction", Variant::Float(f64::from(fraction))),
        ] {
            let _ = tree.set_property(h, key, value);
        }
    }
}
