// SPDX-License-Identifier: MIT
//! `Area2D` nodes: noticing what overlaps a region.
//!
//! An area does not collide: it only reports what is inside it. Properties:
//!
//! | Property | Meaning |
//! |---|---|
//! | `shape`, `size`, `radius`, `position` | The region, as for a body (`"box"` or `"circle"`); a box is axis-aligned here |
//! | `monitoring` | Whether it looks at all, `true` by default |
//! | `overlap_count` | How many bodies and other areas overlap it, written by the runtime |
//! | `overlapping` | Their paths (the first 64), written by the runtime |
//!
//! When something starts or stops overlapping, the area's own script (if any) gets `_entered(path)`
//! or `_exited(path)` with the path of the other node, on the next update. Areas look at
//! `RigidBody2D`, `StaticBody2D` and other `Area2D` nodes that have `position`s in the same space.

use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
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

#[derive(Clone, Copy)]
enum Region {
    Box { centre: Vec2, half: Vec2 },
    Circle { centre: Vec2, radius: f32 },
}

struct Collider {
    node: Handle<Node>,
    region: Region,
    is_area: bool,
}

/// The areas of a running game and what each overlapped at the last step.
#[derive(Default)]
pub(crate) struct Areas {
    previous: Vec<(Handle<Node>, Vec<Handle<Node>>)>,
}

fn number(v: Option<&Variant>) -> Option<f32> {
    match v? {
        Variant::Float(f) => Some(*f as f32),
        Variant::Int(i) => Some(*i as f32),
        _ => None,
    }
}

fn region_of(tree: &SceneTree, h: Handle<Node>) -> Option<Region> {
    let centre = match tree.property(h, "position") {
        Some(Variant::Vec2(v)) => *v,
        _ => Vec2::ZERO,
    };
    if !centre.x.is_finite() || !centre.y.is_finite() {
        return None;
    }
    if matches!(tree.property(h, "shape"), Some(Variant::Str(s)) if s == "circle") {
        let radius = number(tree.property(h, "radius")).unwrap_or(16.0);
        return (radius.is_finite() && radius >= 0.0).then_some(Region::Circle { centre, radius });
    }
    let size = match tree.property(h, "size") {
        Some(Variant::Vec2(v)) => *v,
        _ => Vec2::new(32.0, 32.0),
    };
    if !size.x.is_finite() || !size.y.is_finite() {
        return None;
    }
    Some(Region::Box {
        centre,
        half: Vec2::new(size.x.abs() * 0.5, size.y.abs() * 0.5),
    })
}

fn overlap(a: Region, b: Region) -> bool {
    match (a, b) {
        (
            Region::Circle {
                centre: c1,
                radius: r1,
            },
            Region::Circle {
                centre: c2,
                radius: r2,
            },
        ) => {
            let (dx, dy) = (c1.x - c2.x, c1.y - c2.y);
            let r = r1 + r2;
            dx * dx + dy * dy <= r * r
        }
        (
            Region::Box {
                centre: c1,
                half: h1,
            },
            Region::Box {
                centre: c2,
                half: h2,
            },
        ) => (c1.x - c2.x).abs() <= h1.x + h2.x && (c1.y - c2.y).abs() <= h1.y + h2.y,
        (Region::Circle { centre, radius }, Region::Box { centre: bc, half })
        | (Region::Box { centre: bc, half }, Region::Circle { centre, radius }) => {
            let nx = centre.x.clamp(bc.x - half.x, bc.x + half.x);
            let ny = centre.y.clamp(bc.y - half.y, bc.y + half.y);
            let (dx, dy) = (centre.x - nx, centre.y - ny);
            dx * dx + dy * dy <= radius * radius
        }
    }
}

impl Areas {
    /// Looks at the scene, writes `overlap_count` and `overlapping` to every area and returns what
    /// changed since the last call.
    pub(crate) fn step(&mut self, tree: &mut SceneTree) -> Vec<AreaEvent> {
        let mut colliders = Vec::new();
        for h in tree.subtree(tree.root()) {
            let is_area = match tree.node(h).map(Node::kind) {
                Some(KIND) => true,
                Some("RigidBody2D" | "StaticBody2D") => false,
                _ => continue,
            };
            if colliders.len() >= MAX_COLLIDERS {
                break;
            }
            if let Some(region) = region_of(tree, h) {
                colliders.push(Collider {
                    node: h,
                    region,
                    is_area,
                });
            }
        }
        let mut events = Vec::new();
        let mut now: Vec<(Handle<Node>, Vec<Handle<Node>>)> = Vec::new();
        for a in colliders.iter().filter(|c| c.is_area) {
            let watching = !matches!(
                tree.property(a.node, "monitoring"),
                Some(Variant::Bool(false))
            );
            let mut inside = Vec::new();
            if watching {
                for b in &colliders {
                    if b.node != a.node && overlap(a.region, b.region) {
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
