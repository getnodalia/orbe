// SPDX-License-Identifier: MIT
//! `Area2D` and `Area3D` nodes: noticing what overlaps a region.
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
//! An area can change how rigid bodies inside it fall: `gravity_space_override` adds its gravity to
//! the world's (`1` and `2`) or takes its place (`3` and `4`), and its gravity is `gravity_direction`
//! times `gravity`. With `gravity_point` it pulls towards `gravity_point_center` (in the area's own
//! space) instead; `gravity_point_unit_distance` makes it weaken with the square of the distance,
//! being `gravity` at that distance. `linear_damp_space_override` slows the bodies inside with
//! `linear_damp` in the same two ways.
//!
//! When something starts or stops overlapping, the area's own script (if any) gets `_entered(path)`
//! or `_exited(path)` with the path of the other node, on the next update. Areas look at
//! bodies of every kind, at other areas and at solid tile layers.

use crate::bodies::{bits, motion_of, Bodies, STEP};
use crate::space::{kind_in, Space};
use orbe_collision::flag;
use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneTree};
use std::marker::PhantomData;

/// Most nodes (areas and bodies together) looked at in one update; later ones are ignored.
pub const MAX_COLLIDERS: usize = 2_048;
/// Most overlaps one area tracks.
pub const MAX_OVERLAPS: usize = 256;
/// Most paths written to an area's `overlapping` property.
pub const MAX_LISTED: usize = 64;
/// Most enter and exit events kept between two updates.
pub const MAX_EVENTS: usize = 256;

/// The damping a body gives itself.
fn own_damping(tree: &SceneTree, body: Handle<Node>) -> f32 {
    match tree.property(body, "linear_damp") {
        Some(Variant::Float(d)) if d.is_finite() => *d as f32,
        Some(Variant::Int(d)) => *d as f32,
        _ => 0.0,
    }
}

/// Lets the areas that override gravity or damping act on the rigid bodies they held at the last
/// look.
pub(crate) fn pull<S: Space>(bodies: &mut Bodies<S>, tree: &mut SceneTree) {
    let world = S::vector(tree, tree.root(), "gravity").unwrap_or(S::GRAVITY);
    let undone = world * -1.0;
    let mut pulls: Vec<(Handle<Node>, S::Vector, f32)> = Vec::new();
    for h in tree.subtree(tree.root()) {
        if kind_in::<S>(tree, h) != Some("Area") {
            continue;
        }
        let way = |key| match tree.property(h, key) {
            Some(Variant::Int(m @ 1..=4)) => Some(*m),
            _ => None,
        };
        let mode = way("gravity_space_override");
        let damping = way("linear_damp_space_override");
        if mode.is_none() && damping.is_none() {
            continue;
        }
        let Some(Variant::Array(inside)) = tree.property(h, "overlapping") else {
            continue;
        };
        let Some(node) = tree.node(h) else {
            continue;
        };
        let class = |key| orbe_classes::find_prop(node.kind(), key)?.default_value();
        let number = |key: &'static str| match tree.property(h, key).cloned().or_else(|| class(key))
        {
            Some(Variant::Float(g)) if g.is_finite() => Some(g as f32),
            Some(Variant::Int(g)) => Some(g as f32),
            _ => None,
        };
        let strength = number("gravity").unwrap_or(0.0);
        let damp = number("linear_damp").unwrap_or(0.0);
        let down = S::GRAVITY * (1.0 / S::strength(S::GRAVITY));
        let centre =
            matches!(tree.property(h, "gravity_point"), Some(Variant::Bool(true))).then(|| {
                let local = S::vector(tree, h, "gravity_point_center").unwrap_or(down);
                S::point(tree, h, local)
            });
        let unit = number("gravity_point_unit_distance").unwrap_or(0.0);
        let straight = S::vector(tree, h, "gravity_direction").unwrap_or(down) * strength;
        for path in inside {
            let Variant::Str(path) = path else { continue };
            let Some(body) = tree.find(tree.root(), path) else {
                continue;
            };
            let mut change = match centre {
                Some(centre) => {
                    let to = centre + S::point(tree, body, S::ZERO) * -1.0;
                    let far = S::strength(to);
                    let weaker = if unit > 0.0 {
                        (unit / far) * (unit / far)
                    } else {
                        1.0
                    };
                    let pull = strength * weaker / far;
                    if far > 1e-3 && pull.is_finite() {
                        to * pull
                    } else {
                        S::ZERO
                    }
                }
                None => straight,
            };
            match mode {
                Some(mode) if mode >= 3 => change = change + undone,
                Some(_) => {}
                None => change = S::ZERO,
            }
            // The body's own damping is already in the world: replacing it takes it back out.
            let drag = damping.map_or(0.0, |way| {
                if way >= 3 {
                    damp - own_damping(tree, body)
                } else {
                    damp
                }
            });
            pulls.push((body, change, drag));
        }
    }
    for (body, change, drag) in pulls {
        let scale = match tree.property(body, "gravity_scale") {
            Some(Variant::Float(s)) if s.is_finite() => *s as f32,
            Some(Variant::Int(s)) => *s as f32,
            _ => 1.0,
        };
        let keep = (1.0 - drag * STEP as f32).max(0.0);
        bodies.hasten(tree, body, change * (scale * STEP as f32), keep);
    }
}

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

struct Collider<S: Space> {
    node: Handle<Node>,
    region: S::Region,
    is_area: bool,
    layer: u32,
}

/// The areas of a running game and what each overlapped at the last step.
pub(crate) struct Areas<S> {
    previous: Vec<(Handle<Node>, Vec<Handle<Node>>)>,
    space: PhantomData<S>,
}

impl<S> Default for Areas<S> {
    fn default() -> Areas<S> {
        Areas {
            previous: Vec::new(),
            space: PhantomData,
        }
    }
}

impl<S: Space> Areas<S> {
    /// Looks at the scene, writes `overlap_count` and `overlapping` to every area and returns what
    /// changed since the last call.
    pub(crate) fn step(&mut self, tree: &mut SceneTree) -> Vec<AreaEvent> {
        let areas = |h: &Handle<Node>| kind_in::<S>(tree, *h) == Some("Area");
        let nodes = tree.subtree(tree.root());
        if self.previous.is_empty() && !nodes.iter().any(areas) {
            return Vec::new();
        }
        let mut colliders: Vec<Collider<S>> = Vec::new();
        for h in nodes {
            let is_area = areas(&h);
            let region = if is_area || motion_of::<S>(tree, h).is_some() {
                S::region(tree, h)
            } else {
                S::solid_region(tree, h)
            };
            if colliders.len() >= MAX_COLLIDERS {
                break;
            }
            colliders.extend(region.map(|region| Collider {
                node: h,
                region,
                is_area,
                layer: bits(tree, h, "collision_layer"),
            }));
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
                    if b.node != a.node && seen && S::overlap(&a.region, &b.region) {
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
