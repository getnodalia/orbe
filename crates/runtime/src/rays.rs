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
//! collision shape. Areas are looked for too when `collide_with_areas` is `true`, and bodies are
//! left out when `collide_with_bodies` is `false`. A ray does not see what it starts inside of,
//! unless `hit_from_inside` is on: it is met right there, with no way out of it (a normal of zero).

use crate::bodies::{bits, Bodies};
use crate::space::{kind_in, Found, Motion, Space};
use orbe_collision::flag;
use orbe_core::Handle;
use orbe_core::Variant;
use orbe_scene::{Node, SceneTree};
use std::collections::HashMap;

/// The areas of the scene as a world of their own, so that rays can meet them.
struct Zones<S: Space> {
    world: S,
    owners: HashMap<S::Id, Handle<Node>>,
}

impl<S: Space> Zones<S> {
    fn of(tree: &SceneTree) -> Zones<S> {
        let mut world = S::empty();
        let mut owners = HashMap::new();
        for h in tree.subtree(tree.root()) {
            if kind_in::<S>(tree, h) != Some("Area") || owners.len() >= MAX_ZONES {
                continue;
            }
            let still = (S::ZERO, S::Spin::default());
            // An area with no shape yet makes no body.
            if let Ok(id) = world.make(None, tree, h, Motion::Static, S::pose(tree, h), still) {
                owners.insert(id, h);
            }
        }
        Zones { world, owners }
    }
}

/// Most areas rays look at.
const MAX_ZONES: usize = 4096;

/// Looks along every ray of the scene and writes what it found.
pub(crate) fn step<S: Space>(bodies: &mut Bodies<S>, tree: &mut SceneTree) {
    let mut zones: Option<Zones<S>> = None;
    for h in tree.subtree(tree.root()) {
        if kind_in::<S>(tree, h) == Some("SpringArm") {
            arm::<S>(bodies, tree, h);
            continue;
        }
        let shape = match kind_in::<S>(tree, h) {
            Some("RayCast") => false,
            Some("ShapeCast") => true,
            _ => continue,
        };
        // What was met: how, and the node it belongs to.
        let mut met: Option<(Found<S>, Option<Handle<Node>>)> = None;
        if flag(tree, h, "enabled", true) {
            let mask = bits(tree, h, "collision_mask");
            let parent = tree.node(h).and_then(Node::parent);
            let parent = parent.filter(|_| flag(tree, h, "exclude_parent", true));
            if flag(tree, h, "collide_with_bodies", true) {
                let skip: Vec<_> = parent
                    .and_then(|p| bodies.body_of(tree, p))
                    .into_iter()
                    .collect();
                met = bodies.world.look(tree, h, shape, mask, &skip).map(|f| {
                    let owner = bodies.owner(f.body);
                    (f, owner)
                });
            }
            if flag(tree, h, "collide_with_areas", false) {
                let zones = zones.get_or_insert_with(|| Zones::of(tree));
                let skip: Vec<_> = zones
                    .owners
                    .iter()
                    .filter(|(_, n)| Some(**n) == parent)
                    .map(|(id, _)| *id)
                    .collect();
                if let Some(f) = zones.world.look(tree, h, shape, mask, &skip) {
                    if met.as_ref().is_none_or(|(m, _)| f.fraction < m.fraction) {
                        let owner = zones.owners.get(&f.body).copied();
                        met = Some((f, owner));
                    }
                }
            }
        }
        let node = met
            .as_ref()
            .and_then(|(_, n)| *n)
            .and_then(|n| tree.path_of(n));
        let hit = met.map(|(f, _)| f);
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

/// Shortens a `SpringArm3D` to what its ray along +Z meets: the arm's children sit at that
/// distance, `spring_length` when nothing is in the way, less `margin` when something is.
fn arm<S: Space>(bodies: &mut Bodies<S>, tree: &mut SceneTree, h: Handle<Node>) {
    let number = |key, default: f32| match tree.property(h, key) {
        Some(Variant::Float(f)) if f.is_finite() => *f as f32,
        Some(Variant::Int(i)) => *i as f32,
        _ => default,
    };
    let length = number("spring_length", 1.0).clamp(0.0, 1.0e6);
    let margin = number("margin", 0.01).max(0.0);
    let mask = bits(tree, h, "collision_mask");
    let target = Variant::Vec3(orbe_math::Vec3::new(0.0, 0.0, length));
    let _ = tree.set_property(h, "target_position", target);
    let skip: Vec<_> = tree
        .node(h)
        .and_then(Node::parent)
        .and_then(|p| bodies.body_of(tree, p))
        .into_iter()
        .collect();
    let reach = bodies
        .world
        .look(tree, h, false, mask, &skip)
        .map_or(length, |f| (f.fraction * length - margin).max(0.0));
    let children = tree
        .node(h)
        .map_or_else(Vec::new, |n| n.children().to_vec());
    for child in children {
        let at = Variant::Vec3(orbe_math::Vec3::new(0.0, 0.0, reach));
        let _ = tree.set_property(child, "position", at);
    }
}
