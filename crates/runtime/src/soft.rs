// SPDX-License-Identifier: MIT
//! `SoftBody3D`: a mesh that gives way, such as a cloth, a flag or a jelly.
//!
//! Its shape is what the node draws, cut fine enough to bend or as `detail` says. While the game runs, where each of its
//! points is in the world goes to `soft_points`, which is what draws it. `pins` holds some of them
//! where the node is, so a flag follows its pole; one that nothing holds goes its own way. Moving
//! the node of that one, or putting the node somewhere else at once, carries it whole.
//!
//! | Property | What it does | Default |
//! |---|---|---|
//! | `pins` | `none`, `top`, `left`, `right`, `top_corners`, `corners` or `border` | `none` |
//! | `total_mass` | Its mass | 1 |
//! | `linear_stiffness`, `bending_stiffness` | How hard it is to stretch and to fold, 0 to 1 | 0.5, 0.1 |
//! | `shape_stiffness` | How much a closed one goes back to its shape | 0.3 |
//! | `pressure_coefficient` | How full a closed one is; over 1 it swells | 1 |
//! | `shrinking_factor` | The share it is smaller than it is drawn | 0 |
//! | `damping_coefficient`, `drag_coefficient` | What slows it: itself, and the air | 0.01, 0 |
//! | `wind` | How fast the air moves | 0 |
//! | `friction`, `thickness` | How it slides, and how far it stays from things; 0 finds it | 0.5, 0 |
//! | `detail` | How finely it is cut: 0 finds it, 1 is as it comes, up to 6 | 0 |
//! | `simulation_precision` | Small steps in each step | 5 |
//!
//! It leans on the bodies of the layers in its `collision_mask`, and those whose mask has its
//! `collision_layer` feel it. It feels neither itself nor other soft bodies, and rays miss it.

use crate::bodies::{bits, Bodies, STEP};
use crate::solids::Shaper;
use orbe_collision::space::{vector, world_transform};
use orbe_collision::{digest, number};
use orbe_core::{Handle, Variant};
use orbe_math::{Mat4, Vec3};
use orbe_physics3d::{weld, Feel, Soft, World};
use orbe_scene::{Node, SceneTree};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher};

const KIND: &str = "SoftBody3D";
/// Where its points are in the world.
const POINTS: &str = "soft_points";
/// What its shape, and what holds it, come from.
const MADE_OF: [&str; 12] = [
    "mesh",
    "size",
    "radius",
    "height",
    "top_radius",
    "bottom_radius",
    "inner_radius",
    "outer_radius",
    "ridge",
    "scale",
    "detail",
    "pins",
];

/// A node and the body it is.
struct Kept {
    /// `None` when its triangles do not make one.
    soft: Option<Soft>,
    print: u64,
    /// The points that are held, and where they are on the node.
    pins: Vec<(usize, Vec3)>,
    /// How far across it is.
    size: f32,
    /// Where the node was.
    seen: Mat4,
    /// How far it stays from things when it does not say.
    thickness: f32,
}

/// The soft bodies of a scene.
#[derive(Default)]
pub(crate) struct Softs {
    kept: HashMap<Handle<Node>, Kept>,
    problems: Vec<String>,
}

fn value(tree: &SceneTree, h: Handle<Node>, key: &str, default: f32) -> f32 {
    number(tree, h, key).unwrap_or(default)
}

fn print(tree: &SceneTree, h: Handle<Node>) -> u64 {
    let mut hasher = DefaultHasher::new();
    for key in MADE_OF {
        digest(tree.property(h, key), &mut hasher);
    }
    hasher.finish()
}

/// The points `how` holds of a body whose points are at `local` on a node that is at `world`.
fn held(how: &str, local: &[Vec3], faces: &[[u32; 3]], world: Mat4) -> Vec<usize> {
    let all = || local.iter().enumerate();
    if how == "border" {
        // The ends of the edges only one triangle has.
        let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
        for &[a, b, c] in faces {
            for (a, b) in [(a, b), (b, c), (c, a)] {
                *edges.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        let mut ends: Vec<usize> = edges
            .into_iter()
            .filter(|(_, n)| *n == 1)
            .flat_map(|((a, b), _)| [a as usize, b as usize])
            .collect();
        ends.sort_unstable();
        ends.dedup();
        return ends;
    }
    let Some(first) = local.first() else {
        return Vec::new();
    };
    let (low, high) = local.iter().fold((*first, *first), |(l, h), p| {
        let low = Vec3::new(l.x.min(p.x), l.y.min(p.y), l.z.min(p.z));
        (low, Vec3::new(h.x.max(p.x), h.y.max(p.y), h.z.max(p.z)))
    });
    let axes = [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| {
        let long = (high - low).dot(axis);
        (axis, long, world.transform_vector(axis * long).y)
    });
    // From the widest to the narrowest.
    let mut wide = axes;
    wide.sort_by(|a, b| b.1.total_cmp(&a.1));
    let [(first, _, _), (second, _, _), _] = wide;
    let extreme = |ways: [Vec3; 2]| {
        let by = |p: &Vec3| ways.iter().map(|w| p.dot(*w)).sum::<f32>();
        all()
            .max_by(|a, b| by(a.1).total_cmp(&by(b.1)).then(b.0.cmp(&a.0)))
            .map(|(i, _)| i)
    };
    // The way that is up as it stands; for one that lies flat, towards its far edge.
    let [(x, _, rx), (y, _, ry), (z, _, rz)] = axes;
    let size = world.transform_vector(high - low).length();
    let up = [(x, rx), (y, ry), (z, rz)]
        .into_iter()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .filter(|(_, rise)| rise.abs() > size * 0.02)
        .map_or(-Vec3::Z, |(axis, rise)| axis * rise.signum());
    // Along the widest of the other two.
    let along = if first.dot(up).abs() > 0.5 {
        second
    } else {
        first
    };
    let edge = |way: Vec3| -> Vec<usize> {
        let most = all().map(|(_, p)| p.dot(way)).fold(f32::MIN, f32::max);
        let near = (high - low).length() * 0.01;
        all()
            .filter(|(_, p)| p.dot(way) >= most - near)
            .map(|(i, _)| i)
            .collect()
    };
    let mut found = match how {
        "top" => edge(up),
        "left" | "right" => {
            // Right is towards X, or towards the viewer for one that faces sideways.
            let way = world.transform_vector(along);
            let toward = if way.x.abs() > way.length() * 0.02 {
                way.x
            } else {
                way.z
            };
            edge(if (toward > 0.0) == (how == "right") {
                along
            } else {
                -along
            })
        }
        "top_corners" => {
            // The top counts for much more than how far along it is.
            [along, -along]
                .into_iter()
                .filter_map(|w| extreme([up * 1000.0, w]))
                .collect()
        }
        "corners" => [
            [first, second],
            [first, -second],
            [-first, second],
            [-first, -second],
        ]
        .into_iter()
        .filter_map(extreme)
        .collect(),
        _ => Vec::new(),
    };
    found.sort_unstable();
    found.dedup();
    found
}

impl Softs {
    /// Why some of them do not move, as `path: reason`.
    pub(crate) fn problems(&self) -> &[String] {
        &self.problems
    }

    fn make(&mut self, tree: &SceneTree, shaper: &Shaper, h: Handle<Node>, print: u64) {
        let triangles = shaper(tree, h);
        if triangles.is_empty() {
            // Its file may not have been read yet.
            return;
        }
        let world = world_transform(tree, h);
        let (local, which) = weld(triangles.into_iter().flatten());
        let faces = which.as_chunks::<3>().0;
        let points: Vec<Vec3> = local.iter().map(|p| world.transform_point(*p)).collect();
        let long: f32 = faces
            .iter()
            .filter_map(|f| {
                let [a, b, _] = f.map(|i| points.get(i as usize));
                Some((*a? - *b?).length())
            })
            .sum();
        let edge = long / faces.len().max(1) as f32;
        let how = match tree.property(h, "pins") {
            Some(Variant::Str(s)) => s.as_str(),
            _ => "none",
        };
        let pins = held(how, &local, faces, world)
            .into_iter()
            .filter_map(|i| Some((i, *local.get(i)?)))
            .collect();
        let first = points.first().copied().unwrap_or(Vec3::ZERO);
        let far = points.iter().map(|p| (*p - first).length());
        let size = far.fold(0.0, f32::max);
        let soft = Soft::new(points, faces);
        if let Err(why) = &soft {
            let path = tree.path_of(h).unwrap_or_default();
            let said = format!("{path}: {why}");
            if !self.problems.contains(&said) {
                self.problems.push(said);
            }
        }
        let kept = Kept {
            soft: soft.ok(),
            print,
            pins,
            size,
            seen: world,
            thickness: (edge * 0.25).clamp(0.002, 0.03),
        };
        self.kept.insert(h, kept);
    }

    /// Gives a body a push of `impulse`, all of it or around a point of the world.
    pub(crate) fn push(
        &mut self,
        tree: &SceneTree,
        h: Handle<Node>,
        impulse: Vec3,
        at: Option<Vec3>,
    ) -> bool {
        let Some(soft) = self.kept.get_mut(&h).and_then(|k| k.soft.as_mut()) else {
            return false;
        };
        soft.push(impulse / value(tree, h, "total_mass", 1.0).max(1e-3), at);
        true
    }

    /// Moves every soft body on by a step, after the other bodies have taken theirs.
    pub(crate) fn step(
        &mut self,
        bodies: &mut Bodies<World>,
        tree: &mut SceneTree,
        shaper: Option<&Shaper>,
    ) {
        let Some(shaper) = shaper else { return };
        let nodes: Vec<Handle<Node>> = tree
            .subtree(tree.root())
            .into_iter()
            .filter(|h| tree.node(*h).is_some_and(|n| n.kind() == KIND))
            .collect();
        self.kept.retain(|h, _| tree.node(*h).is_some());
        for h in nodes {
            let print = print(tree, h);
            if self.kept.get(&h).is_none_or(|k| k.print != print) {
                self.kept.remove(&h);
                self.make(tree, shaper, h, print);
            }
            let Some(kept) = self.kept.get_mut(&h) else {
                continue;
            };
            let Some(soft) = &mut kept.soft else { continue };
            let world = world_transform(tree, h);
            // What is held is led along, unless its node has jumped.
            let far =
                kept.pins.iter().take(1).map(|(_, p)| {
                    (world.transform_point(*p) - kept.seen.transform_point(*p)).length()
                });
            let jumped = far.fold(0.0, f32::max) > kept.size * 0.25;
            if world != kept.seen && (kept.pins.is_empty() || jumped) {
                if let Some(back) = kept.seen.inverse() {
                    let by = world * back;
                    soft.carry(|p| by.transform_point(p));
                }
            }
            kept.seen = world;
            for (i, at) in &kept.pins {
                soft.hold(*i, world.transform_point(*at));
            }
            let skip = match tree.property(h, "parent_collision_ignore") {
                Some(Variant::Str(path)) if !path.is_empty() => tree.find(h, path),
                _ => None,
            };
            let usual = Feel::default();
            let feel = Feel {
                mass: value(tree, h, "total_mass", usual.mass),
                stiffness: value(tree, h, "linear_stiffness", usual.stiffness),
                bending: value(tree, h, "bending_stiffness", usual.bending),
                shape: value(tree, h, "shape_stiffness", 0.3),
                pressure: value(tree, h, "pressure_coefficient", 1.0),
                shrink: value(tree, h, "shrinking_factor", usual.shrink),
                damping: value(tree, h, "damping_coefficient", usual.damping),
                drag: value(tree, h, "drag_coefficient", usual.drag),
                wind: vector(tree, h, "wind").unwrap_or(Vec3::ZERO),
                friction: value(tree, h, "friction", usual.friction),
                thickness: number(tree, h, "thickness")
                    .filter(|t| *t > 0.0)
                    .unwrap_or(kept.thickness),
                gravity_scale: value(tree, h, "gravity_scale", usual.gravity_scale),
                precision: value(tree, h, "simulation_precision", 5.0).clamp(1.0, 100.0) as u32,
                layer: bits(tree, h, "collision_layer"),
                mask: bits(tree, h, "collision_mask"),
                skip: skip.and_then(|s| bodies.body_of(tree, s)),
            };
            soft.step(&mut bodies.world, &feel, STEP as f32);
            let points = soft.points().iter().map(|p| Variant::Vec3(*p)).collect();
            let _ = tree.set_property(h, POINTS, Variant::Array(points));
        }
    }
}
