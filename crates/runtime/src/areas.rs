// SPDX-License-Identifier: MIT
//! `Area2D` nodes: noticing what overlaps a region.
//!
//! An area does not collide: it only reports what is inside it. Properties:
//!
//! | Property | Meaning |
//! |---|---|
//! | `shape`, `size`, `radius`… | The region, as for a body: its collision shape children, or its own (see `orbe-collision`) |
//! | `monitoring` | Whether it looks at all, `true` by default |
//! | `monitorable` | Whether other areas see it, `true` by default |
//! | `collision_layer`, `collision_mask` | It sees what is on a layer of its mask |
//! | `overlap_count` | How many bodies and other areas overlap it, written by the runtime |
//! | `overlapping` | Their paths (the first 64), written by the runtime |
//!
//! When something starts or stops overlapping, the area's own script (if any) gets `_entered(path)`
//! or `_exited(path)` with the path of the other node, on the next update. Areas look at
//! bodies of every kind and at other areas, not at tile layers.

use crate::bodies::{bits, pose};
use orbe_collision::{flag, is_body, pieces};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_physics::{gap, Placed};
use orbe_scene::{Node, SceneTree};

/// The node kind that watches a region.
pub const KIND: &str = "Area2D";

/// Most nodes (areas and bodies together) looked at in one update; later ones are ignored.
pub const MAX_COLLIDERS: usize = 2_048;
/// Most overlaps one area tracks.
pub const MAX_OVERLAPS: usize = 256;
/// Most paths written to an area's `overlapping` property.
pub const MAX_LISTED: usize = 64;
/// Most enter and exit events kept between two updates.
pub const MAX_EVENTS: usize = 256;

/// One thing starting or stopping to overlap an area.
#[derive(Clone, Debug, PartialEq)]
pub struct AreaEvent {
    /// The area that noticed.
    pub area: Handle<Node>,
    /// Path of the other node.
    pub other: String,
    /// `true` when it started overlapping, `false` when it stopped.
    pub entered: bool,
}

struct Collider {
    node: Handle<Node>,
    shapes: Vec<Placed>,
    /// What all of them are within.
    least: Vec2,
    most: Vec2,
    is_area: bool,
    layer: u32,
}

/// The areas of a running game and what each overlapped at the last step.
#[derive(Default)]
pub(crate) struct Areas {
    previous: Vec<(Handle<Node>, Vec<Handle<Node>>)>,
}

fn collider(tree: &SceneTree, h: Handle<Node>, is_area: bool) -> Option<Collider> {
    let at = pose(tree, h)?;
    let shapes: Vec<Placed> = pieces(tree, h)
        .iter()
        .filter(|p| p.valid())
        .map(|p| Placed::new(p, at.position, at.angle))
        .collect();
    let mut bounds = shapes.iter().map(Placed::bounds);
    let (mut least, mut most) = bounds.next()?;
    for (lo, hi) in bounds {
        least = Vec2::new(least.x.min(lo.x), least.y.min(lo.y));
        most = Vec2::new(most.x.max(hi.x), most.y.max(hi.y));
    }
    (least.is_finite() && most.is_finite()).then_some(Collider {
        node: h,
        shapes,
        least,
        most,
        is_area,
        layer: bits(tree, h, "collision_layer"),
    })
}

fn overlap(a: &Collider, b: &Collider) -> bool {
    let near = a.least.x <= b.most.x
        && b.least.x <= a.most.x
        && a.least.y <= b.most.y
        && b.least.y <= a.most.y;
    near && a.shapes.iter().any(|p| {
        b.shapes
            .iter()
            .any(|q| gap(p, q).is_some_and(|g| g.distance <= 0.0))
    })
}

impl Areas {
    /// Looks at the scene, writes `overlap_count` and `overlapping` to every area and returns what
    /// changed since the last call.
    pub(crate) fn step(&mut self, tree: &mut SceneTree) -> Vec<AreaEvent> {
        let mut colliders = Vec::new();
        for h in tree.subtree(tree.root()) {
            let is_area = match tree.node(h).map(Node::kind) {
                Some(KIND) => true,
                Some(kind) if is_body(kind) => false,
                _ => continue,
            };
            if colliders.len() >= MAX_COLLIDERS {
                break;
            }
            colliders.extend(collider(tree, h, is_area));
        }
        let mut events = Vec::new();
        let mut now: Vec<(Handle<Node>, Vec<Handle<Node>>)> = Vec::new();
        for a in colliders.iter().filter(|c| c.is_area) {
            let watching = flag(tree, a.node, "monitoring", true);
            let mask = bits(tree, a.node, "collision_mask");
            let mut inside = Vec::new();
            if watching {
                for b in &colliders {
                    let seen = b.layer & mask != 0
                        && (!b.is_area || flag(tree, b.node, "monitorable", true));
                    if b.node != a.node && seen && overlap(a, b) {
                        inside.push(b.node);
                        if inside.len() >= MAX_OVERLAPS {
                            break;
                        }
                    }
                }
            }
            let before = self
                .previous
                .iter()
                .find(|(h, _)| *h == a.node)
                .map(|(_, v)| v.as_slice())
                .unwrap_or(&[]);
            for &o in &inside {
                if !before.contains(&o) && events.len() < MAX_EVENTS {
                    events.push(AreaEvent {
                        area: a.node,
                        other: tree.path_of(o).unwrap_or_default(),
                        entered: true,
                    });
                }
            }
            for &o in before {
                if !inside.contains(&o) && events.len() < MAX_EVENTS {
                    // A node that is gone has no path left to name.
                    if let Some(other) = tree.path_of(o).filter(|_| tree.node(o).is_some()) {
                        events.push(AreaEvent {
                            area: a.node,
                            other,
                            entered: false,
                        });
                    }
                }
            }
            let listed: Vec<Variant> = inside
                .iter()
                .take(MAX_LISTED)
                .filter_map(|o| tree.path_of(*o))
                .map(Variant::Str)
                .collect();
            let _ = tree.set_property(a.node, "overlap_count", Variant::Int(inside.len() as i64));
            let _ = tree.set_property(a.node, "overlapping", Variant::Array(listed));
            now.push((a.node, inside));
        }
        self.previous = now;
        events
    }
}
