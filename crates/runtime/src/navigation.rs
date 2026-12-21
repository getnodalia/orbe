// SPDX-License-Identifier: MIT
//! `NavigationRegion2D` and `NavigationAgent2D` at run time.
//!
//! A region's walkable area is its `navigation_polygon`, a dictionary with `outlines`: an array of
//! point lists, the first the walkable outline and the rest holes. Points are in the region's own
//! space and move with its `position` and its ancestors' (no rotation or scale yet). Each region
//! builds one mesh, rebuilt only when its outlines or place change.
//!
//! Every frame each agent asks for a path from its parent's place to its `target_position` (scene
//! space) across the enabled region, on a shared `navigation_layers` bit, that holds the start or is
//! nearest to it, and writes:
//!
//! - `next_path_position`: the next corner to head for (points within `path_desired_distance` are
//!   skipped, the last is kept);
//! - `navigation_finished`: the parent is within `target_desired_distance` of the target (or there
//!   is no path);
//! - `distance_to_target`: straight-line distance to the target;
//! - `path_length`: length of the whole path, `-1` when there is none.
//!
//! A script moves its body towards `next_path_position`. Avoidance and several regions joined into
//! one map are not done yet.

use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_navigation::NavMesh;
use orbe_scene::{Node, SceneTree};

const REGION: &str = "NavigationRegion2D";
const AGENT: &str = "NavigationAgent2D";

struct Cached {
    node: Handle<Node>,
    key: u64,
    mesh: Option<NavMesh>,
}

/// Meshes of the scene's regions.
#[derive(Default)]
pub(crate) struct Navigation {
    meshes: Vec<Cached>,
}

fn num(v: Option<&Variant>, default: f32) -> f32 {
    match v {
        Some(Variant::Float(f)) if f.is_finite() => *f as f32,
        Some(Variant::Int(i)) => *i as f32,
        _ => default,
    }
}

fn vec2(v: Option<&Variant>) -> Vec2 {
    match v {
        Some(Variant::Vec2(p)) if p.is_finite() => *p,
        _ => Vec2::ZERO,
    }
}

fn points(v: &Variant) -> Vec<Vec2> {
    match v {
        Variant::Array(a) => a
            .iter()
            .filter_map(|p| match p {
                Variant::Vec2(p) => Some(*p),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Where `h` is in the scene's space: the sum of `position` up the tree.
fn origin(tree: &SceneTree, h: Handle<Node>) -> Vec2 {
    let mut at = Some(h);
    let mut sum = Vec2::ZERO;
    for _ in 0..1024 {
        let Some(n) = at else { break };
        let p = vec2(tree.property(n, "position"));
        sum = Vec2::new(sum.x + p.x, sum.y + p.y);
        at = tree.node(n).and_then(Node::parent);
    }
    sum
}

fn outlines(tree: &SceneTree, h: Handle<Node>) -> Vec<Vec<Vec2>> {
    match tree.property(h, "navigation_polygon") {
        Some(Variant::Dict(d)) => match d.get("outlines") {
            Some(Variant::Array(a)) => a.iter().map(points).collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn fingerprint(outlines: &[Vec<Vec2>], at: Vec2) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |x: u32| {
        h ^= u64::from(x);
        h = h.wrapping_mul(0x100_0000_01b3);
    };
    mix(at.x.to_bits());
    mix(at.y.to_bits());
    for o in outlines {
        mix(o.len() as u32);
        for p in o {
            mix(p.x.to_bits());
            mix(p.y.to_bits());
        }
    }
    h
}

fn is_enabled(tree: &SceneTree, h: Handle<Node>) -> bool {
    !matches!(tree.property(h, "enabled"), Some(Variant::Bool(false)))
}

fn layers(tree: &SceneTree, h: Handle<Node>) -> i64 {
    match tree.property(h, "navigation_layers") {
        Some(Variant::Int(i)) => *i,
        _ => 1,
    }
}

impl Navigation {
    /// Refreshes the meshes and every agent's outputs.
    pub(crate) fn step(&mut self, tree: &mut SceneTree) {
        let all = tree.subtree(tree.root());
        let regions: Vec<Handle<Node>> = all
            .iter()
            .copied()
            .filter(|h| tree.node(*h).is_some_and(|n| n.kind() == REGION))
            .collect();
        let agents: Vec<Handle<Node>> = all
            .into_iter()
            .filter(|h| tree.node(*h).is_some_and(|n| n.kind() == AGENT))
            .collect();
        self.meshes.retain(|c| regions.contains(&c.node));
        if agents.is_empty() {
            return;
        }
        for &r in &regions {
            let at = origin(tree, r);
            let outs = outlines(tree, r);
            let key = fingerprint(&outs, at);
            if self.meshes.iter().any(|c| c.node == r && c.key == key) {
                continue;
            }
            let mesh = outs.split_first().and_then(|(outer, holes)| {
                let shift = |v: &Vec<Vec2>| v.iter().map(|p| *p + at).collect::<Vec<_>>();
                let holes: Vec<Vec<Vec2>> = holes.iter().map(shift).collect();
                NavMesh::build(&shift(outer), &holes)
            });
            self.meshes.retain(|c| c.node != r);
            self.meshes.push(Cached { node: r, key, mesh });
        }
        for a in agents {
            self.agent(tree, a, &regions);
        }
    }

    fn agent(&self, tree: &mut SceneTree, a: Handle<Node>, regions: &[Handle<Node>]) {
        let body = tree.node(a).and_then(Node::parent).unwrap_or(a);
        let from = origin(tree, body);
        let to = vec2(tree.property(a, "target_position"));
        let desired = num(tree.property(a, "path_desired_distance"), 20.0).max(0.0);
        let reach = num(tree.property(a, "target_desired_distance"), 10.0).max(0.0);
        let mask = layers(tree, a);
        let usable: Vec<&NavMesh> = regions
            .iter()
            .filter(|r| is_enabled(tree, **r) && layers(tree, **r) & mask != 0)
            .filter_map(|r| {
                self.meshes
                    .iter()
                    .find(|c| c.node == *r)
                    .and_then(|c| c.mesh.as_ref())
            })
            .collect();
        let mesh = usable
            .iter()
            .find(|m| m.locate(from).is_some())
            .or_else(|| {
                usable.iter().min_by(|x, y| {
                    let d = |m: &&&NavMesh| {
                        m.closest(from)
                            .map_or(f32::MAX, |(q, _)| (q - from).length())
                    };
                    d(x).total_cmp(&d(y))
                })
            });
        let path = mesh.map(|m| m.path(from, to)).unwrap_or_default();
        let dist = (to - from).length();
        let next = path
            .iter()
            .enumerate()
            .skip(1)
            .find(|(i, p)| *i + 1 == path.len() || (**p - from).length() >= desired)
            .map(|(_, p)| *p);
        let finished = path.is_empty() || dist <= reach;
        let _ = tree.set_property(a, "next_path_position", Variant::Vec2(next.unwrap_or(from)));
        let _ = tree.set_property(a, "navigation_finished", Variant::Bool(finished));
        let _ = tree.set_property(a, "distance_to_target", Variant::Float(f64::from(dist)));
        let len = if path.is_empty() {
            -1.0
        } else {
            orbe_navigation::length(&path)
        };
        let _ = tree.set_property(a, "path_length", Variant::Float(f64::from(len)));
    }
}
