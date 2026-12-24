// SPDX-License-Identifier: MIT
//! `NavigationRegion2D` and `3D`, `NavigationLink2D` and `3D`, `NavigationAgent2D` and `3D` and
//! `NavigationObstacle2D` and `3D` at run time.
//!
//! All the enabled regions of a scene make one map in 2D and another in 3D, wherever their nodes
//! stand and however they are turned and scaled. Open edges of different regions that are close
//! enough are walked across, 1 unit in 2D and 0.25 in 3D, unless `use_edge_connections` is off.
//! A map is made again only when something about its regions or links changes.
//!
//! | Node | Property | Meaning |
//! |---|---|---|
//! | Region 2D | `navigation_polygon` | A dictionary with `vertices` and `polygons`, each a list of places in `vertices`; or with `outlines`, the first walkable and the rest holes in it |
//! | Region 3D | `navigation_mesh` | A dictionary with `vertices` and `polygons` |
//! | Link | `start_position`, `end_position` | Where it starts and ends. It is joined to the nearest polygon within 4 units in 2D and 1 in 3D |
//! | Link | `bidirectional` | Whether it can be taken both ways (yes) |
//! | Region, link | `enabled`, `navigation_layers`, `enter_cost`, `travel_cost` | Whether it counts, who may use it and what that costs |
//! | Agent | `target_position` | Where to, in the scene; an agent without one goes nowhere |
//! | Agent | `path_desired_distance`, `target_desired_distance`, `path_max_distance` | How near a point or the target is reached, and how far off its way it looks for another |
//! | Agent | `navigation_layers` | What it may walk on |
//! | Agent | `path_postprocessing` | 0 for the shortest way, 1 through the middles of the edges, 2 for all the points where it crosses one |
//! | Agent 3D | `path_height_offset` | How much lower than the ground the way is for it |
//!
//! Before scripts run every agent looks at where its parent stands and writes:
//!
//! - `next_path_position`: the point to head for;
//! - `final_position`: where its way ends, which is the nearest it can get to its target;
//! - `navigation_finished`, `target_reached`, `target_reachable`;
//! - `distance_to_target`: in a straight line;
//! - `path_length`: of the whole way, `-1` when there is none.
//!
//! Its own script is told with `_path_changed()`, `_waypoint_reached(position)`,
//! `_target_reached()` and `_navigation_finished()`. Something else moves the parent, such as a
//! script of its own.
//!
//! # Keeping clear of others
//!
//! An agent with `avoidance_enabled` also takes its `velocity`, the one its script would like, and
//! every update writes `safe_velocity`, the nearest to it that runs into nothing, and calls
//! `_velocity_computed(safe_velocity)`. It goes by `radius`, `max_speed`, `neighbor_distance`,
//! `max_neighbors`, `time_horizon_agents`, `avoidance_layers`, `avoidance_mask` and
//! `avoidance_priority`, and in 3D by `height`. An obstacle with a `radius` is gone round as it is,
//! or as its `velocity` says it moves. The outline its `vertices` draw stands still: wound one way
//! it keeps agents out of it, and the other way in, from the first axis to the second (`x` to `z`
//! in 3D). `time_horizon_obstacles` says how long ahead an agent minds it.

use crate::animation::Called;
use orbe_collision::{flag, number, space};
use orbe_core::{Handle, Variant};
use orbe_math::{Vec2, Vec3};
use orbe_navigation::{
    length, safe_velocity, triangles, Agent, Area, Event, Goal, Link, Map, Margins, Mover, Shape,
    Wall, Wish, MAX_POLYGONS,
};
use orbe_scene::{Node, SceneTree};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

/// Most corners a region may have.
const MAX_CORNERS: usize = 4 * MAX_POLYGONS;
/// Most agents and obstacles of a scene that keep clear of each other.
const MAX_MOVERS: usize = 4096;
/// Most edges of obstacles in a scene.
const MAX_WALLS: usize = 16_384;
/// How deep the lists of a region may be.
const MAX_DEPTH: usize = 4;

/// What is different between a flat scene and one in space.
struct Kind {
    region: &'static str,
    link: &'static str,
    agent: &'static str,
    obstacle: &'static str,
    /// The usual radius, neighbour distance and greatest speed of an agent.
    body: [f32; 3],
    mesh: &'static str,
    margins: Margins,
    /// The usual distances of an agent: to a point, to the target and off its way.
    distances: [f32; 3],
}

const FLAT: Kind = Kind {
    region: "NavigationRegion2D",
    link: "NavigationLink2D",
    agent: "NavigationAgent2D",
    obstacle: "NavigationObstacle2D",
    body: [10.0, 500.0, 100.0],
    mesh: "navigation_polygon",
    margins: Margins {
        edges: 1.0,
        links: 4.0,
    },
    distances: [20.0, 10.0, 100.0],
};

const DEEP: Kind = Kind {
    region: "NavigationRegion3D",
    link: "NavigationLink3D",
    agent: "NavigationAgent3D",
    obstacle: "NavigationObstacle3D",
    body: [0.5, 50.0, 10.0],
    mesh: "navigation_mesh",
    margins: Margins {
        edges: 0.25,
        links: 1.0,
    },
    distances: [1.0, 1.0, 5.0],
};

/// The maps of a scene and those who walk on them.
#[derive(Default)]
pub(crate) struct Navigation {
    flat: World,
    deep: World,
}

impl Navigation {
    /// Brings the maps up to date and lets every agent look where it is. Returns the functions to
    /// call in the scripts of the agents.
    pub(crate) fn step(&mut self, tree: &mut SceneTree, dt: f32) -> Vec<Called> {
        let all = tree.subtree(tree.root());
        let mut calls = self.flat.step(tree, &all, &FLAT, dt);
        calls.extend(self.deep.step(tree, &all, &DEEP, dt));
        calls
    }
}

#[derive(Default)]
struct World {
    map: Map,
    /// Tells one state of the regions from another.
    version: u64,
    agents: HashMap<Handle<Node>, Agent>,
    /// The velocity each agent that keeps clear of others was last given.
    speeds: HashMap<Handle<Node>, Vec2>,
}

impl World {
    fn step(
        &mut self,
        tree: &mut SceneTree,
        all: &[Handle<Node>],
        kind: &Kind,
        dt: f32,
    ) -> Vec<Called> {
        let of = |name: &str| -> Vec<Handle<Node>> {
            all.iter()
                .copied()
                .filter(|h| tree.node(*h).is_some_and(|n| n.kind() == name))
                .collect()
        };
        let agents = of(kind.agent);
        self.agents.retain(|h, _| agents.contains(h));
        self.speeds.retain(|h, _| agents.contains(h));
        if agents.is_empty() {
            return Vec::new();
        }
        let used = |name: &str| {
            let mut nodes = of(name);
            nodes.retain(|h| flag(tree, *h, "enabled", true));
            nodes
        };
        let (regions, links) = (used(kind.region), used(kind.link));
        let obstacles = used(kind.obstacle);
        let version = fingerprint(tree, &regions, &links, kind);
        if version != self.version {
            let areas: Vec<Area> = regions.iter().map(|h| area(tree, *h, kind)).collect();
            let links: Vec<Link> = links.iter().filter_map(|h| link(tree, *h)).collect();
            self.map = Map::new(&areas, &links, kind.margins);
            self.version = version;
        }
        let mut calls: Vec<Called> = agents
            .iter()
            .flat_map(|h| self.follow(tree, *h, kind))
            .collect();
        calls.extend(self.keep_clear(tree, &agents, &obstacles, kind, dt));
        calls
    }

    /// Gives every agent that wants to keep clear of others the velocity to do it with.
    fn keep_clear(
        &mut self,
        tree: &mut SceneTree,
        agents: &[Handle<Node>],
        obstacles: &[Handle<Node>],
        kind: &Kind,
        dt: f32,
    ) -> Vec<Called> {
        let flat = kind.agent == FLAT.agent;
        let [radius, distance, max_speed] = kind.body;
        let avoiding: Vec<Handle<Node>> = agents
            .iter()
            .copied()
            .filter(|h| flag(tree, *h, "avoidance_enabled", false))
            .take(MAX_MOVERS)
            .collect();
        self.speeds.retain(|h, _| avoiding.contains(h));
        if avoiding.is_empty() || dt <= 0.0 {
            return Vec::new();
        }
        let size = |h: Handle<Node>, key: &str, usual: f32| {
            number(tree, h, key)
                .filter(|n| n.is_finite() && *n >= 0.0)
                .unwrap_or(usual)
        };
        let bits = |h: Handle<Node>, key: &str| match tree.property(h, key) {
            // The 32 layers are the bits of the number.
            Some(Variant::Int(i)) => *i as u32,
            _ => 1,
        };
        // Everything that can be in the way: what it is, and the heights it takes up.
        let mut movers: Vec<(Handle<Node>, Mover, [f32; 2])> = Vec::new();
        for &h in &avoiding {
            let body = tree.node(h).and_then(Node::parent).unwrap_or(h);
            let at = place(tree, body)(Vec3::ZERO);
            let mover = Mover {
                position: Vec2::new(at.x, at.z),
                velocity: self.speeds.get(&h).copied().unwrap_or(Vec2::ZERO),
                radius: size(h, "radius", radius),
                priority: size(h, "avoidance_priority", 1.0),
                layers: bits(h, "avoidance_layers"),
                yields: true,
            };
            movers.push((h, mover, [at.y, at.y + size(h, "height", 1.0)]));
        }
        for &h in obstacles.iter().take(MAX_MOVERS) {
            let round = size(h, "radius", 0.0);
            if round <= 0.0 || !flag(tree, h, "avoidance_enabled", true) {
                continue;
            }
            let at = place(tree, h)(Vec3::ZERO);
            let velocity = point(tree.property(h, "velocity")).unwrap_or(Vec3::ZERO);
            let mover = Mover {
                position: Vec2::new(at.x, at.z),
                velocity: Vec2::new(velocity.x, velocity.z),
                radius: round,
                priority: f32::MAX,
                layers: bits(h, "avoidance_layers"),
                yields: false,
            };
            movers.push((h, mover, [at.y, at.y + size(h, "height", 1.0)]));
        }
        // The edges of the outlines, with the heights each takes up.
        let mut walls: Vec<(Wall, [f32; 2])> = Vec::new();
        for &h in obstacles.iter().take(MAX_MOVERS) {
            if !flag(tree, h, "avoidance_enabled", true) {
                continue;
            }
            let Some(Variant::Array(vertices)) = tree.property(h, "vertices") else {
                continue;
            };
            let at = place(tree, h);
            let corners: Vec<Vec3> = vertices
                .iter()
                .take(MAX_WALLS - walls.len())
                .filter_map(|v| point(Some(v)))
                .map(&at)
                .collect();
            if corners.len() < 2 {
                continue;
            }
            let layers = bits(h, "avoidance_layers");
            let base = at(Vec3::ZERO).y;
            let heights = [base, base + size(h, "height", 1.0)];
            for (a, b) in corners.iter().zip(corners.iter().cycle().skip(1)) {
                let wall = Wall {
                    from: Vec2::new(a.x, a.z),
                    to: Vec2::new(b.x, b.z),
                    layers,
                };
                walls.push((wall, heights));
            }
        }
        let mut chosen = Vec::new();
        for (h, me, heights) in movers.iter().take(avoiding.len()) {
            let wanted = point(tree.property(*h, "velocity")).unwrap_or(Vec3::ZERO);
            let wish = Wish {
                velocity: Vec2::new(wanted.x, wanted.z),
                max_speed: size(*h, "max_speed", max_speed),
                horizon: size(*h, "time_horizon_agents", 1.0),
                wall_horizon: size(*h, "time_horizon_obstacles", 0.0),
                distance: size(*h, "neighbor_distance", distance),
                neighbours: size(*h, "max_neighbors", 10.0) as usize,
                mask: bits(*h, "avoidance_mask"),
            };
            let others: Vec<Mover> = movers
                .iter()
                .filter(|(other, _, theirs)| {
                    let level = flat || (theirs[0] <= heights[1] && heights[0] <= theirs[1]);
                    other != h && level
                })
                .map(|(_, m, _)| *m)
                .collect();
            let around: Vec<Wall> = walls
                .iter()
                .filter(|(_, theirs)| flat || (theirs[0] <= heights[1] && heights[0] <= theirs[1]))
                .map(|(w, _)| *w)
                .collect();
            let safe = safe_velocity(me, &wish, &others, &around, dt);
            chosen.push((*h, safe, wanted.y));
        }
        let mut calls = Vec::new();
        for (h, safe, rising) in chosen {
            self.speeds.insert(h, safe);
            let value = if flat {
                Variant::Vec2(safe)
            } else {
                Variant::Vec3(Vec3::new(safe.x, rising, safe.y))
            };
            // The node is in the tree and the name is good: this cannot fail.
            let _ = tree.set_property(h, "safe_velocity", value.clone());
            calls.push(Called {
                node: h,
                name: "_velocity_computed".to_string(),
                args: vec![value],
            });
        }
        calls
    }

    fn follow(&mut self, tree: &mut SceneTree, h: Handle<Node>, kind: &Kind) -> Vec<Called> {
        let body = tree.node(h).and_then(Node::parent).unwrap_or(h);
        let stands = place(tree, body)(Vec3::ZERO);
        let target = point(tree.property(h, "target_position"));
        let flat = kind.agent == FLAT.agent;
        let give = |p: Vec3| {
            if flat {
                Variant::Vec2(Vec2::new(p.x, p.z))
            } else {
                Variant::Vec3(p)
            }
        };
        let [near_point, near_target, astray] = kind.distances;
        let distance =
            |key: &str, usual: f32| number(tree, h, key).filter(|n| *n >= 0.0).unwrap_or(usual);
        let goal = target.map(|target| Goal {
            target,
            near_point: distance("path_desired_distance", near_point),
            near_target: distance("target_desired_distance", near_target),
            astray: distance("path_max_distance", astray),
            lift: number(tree, h, "path_height_offset")
                .filter(|n| !flat && n.is_finite())
                .unwrap_or(0.0),
            layers: layers(tree, h),
            shape: match number(tree, h, "path_postprocessing") {
                Some(1.0) => Shape::Middles,
                Some(2.0) => Shape::Raw,
                _ => Shape::Corners,
            },
        });
        let agent = self.agents.entry(h).or_default();
        let said = match goal {
            Some(goal) => agent.step(&self.map, self.version, stands, goal),
            None => {
                *agent = Agent::default();
                Vec::new()
            }
        };
        let far = target.map_or(0.0, |t| (t - stands).length());
        let way = agent.way();
        let whole = if way.is_empty() { -1.0 } else { length(way) };
        let values = [
            ("next_path_position", give(agent.next().unwrap_or(stands))),
            (
                "final_position",
                give(way.last().copied().unwrap_or(stands)),
            ),
            ("navigation_finished", Variant::Bool(agent.is_finished())),
            ("target_reached", Variant::Bool(agent.is_there())),
            ("target_reachable", Variant::Bool(agent.can_reach())),
            ("distance_to_target", Variant::Float(f64::from(far))),
            ("path_length", Variant::Float(f64::from(whole))),
        ];
        for (key, value) in values {
            // The node is in the tree and the names are good: this cannot fail.
            let _ = tree.set_property(h, key, value);
        }
        said.into_iter()
            .map(|event| {
                let (name, args) = match event {
                    Event::Changed => ("_path_changed", Vec::new()),
                    Event::Passed(p) => ("_waypoint_reached", vec![give(p)]),
                    Event::Reached => ("_target_reached", Vec::new()),
                    Event::Finished => ("_navigation_finished", Vec::new()),
                };
                Called {
                    node: h,
                    name: name.to_string(),
                    args,
                }
            })
            .collect()
    }
}

/// A point of either kind of scene. A flat one lies on the ground of the map, its y along z.
fn point(value: Option<&Variant>) -> Option<Vec3> {
    let p = match value? {
        Variant::Vec2(p) => Vec3::new(p.x, 0.0, p.y),
        Variant::Vec3(p) => *p,
        _ => return None,
    };
    p.is_finite().then_some(p)
}

/// Takes the points of a node to their place in the map.
fn place(tree: &SceneTree, h: Handle<Node>) -> impl Fn(Vec3) -> Vec3 {
    let flat = tree.node(h).is_none_or(|n| !n.kind().ends_with("3D"));
    let (on_ground, in_space) = (
        orbe_collision::world_transform(tree, h),
        space::world_transform(tree, h),
    );
    move |p| {
        if flat {
            let q = on_ground.apply(Vec2::new(p.x, p.z));
            Vec3::new(q.x, 0.0, q.y)
        } else {
            in_space.transform_point(p)
        }
    }
}

fn layers(tree: &SceneTree, h: Handle<Node>) -> u32 {
    match tree.property(h, "navigation_layers") {
        // The 32 layers are the bits of the number.
        Some(Variant::Int(i)) => *i as u32,
        _ => 1,
    }
}

fn items(value: Option<&Variant>) -> &[Variant] {
    match value {
        Some(Variant::Array(items)) => items,
        _ => &[],
    }
}

fn area(tree: &SceneTree, h: Handle<Node>, kind: &Kind) -> Area {
    let mut area = Area {
        layers: layers(tree, h),
        enter_cost: number(tree, h, "enter_cost").unwrap_or(0.0),
        travel_cost: number(tree, h, "travel_cost").unwrap_or(1.0),
        joins: flag(tree, h, "use_edge_connections", true),
        ..Area::default()
    };
    let Some(Variant::Dict(mesh)) = tree.property(h, kind.mesh) else {
        return area;
    };
    let polygons = items(mesh.get("polygons"));
    if polygons.is_empty() {
        let outlines: Vec<Vec<Vec2>> = items(mesh.get("outlines"))
            .iter()
            .map(|o| {
                let corners = items(Some(o)).iter().filter_map(|p| point(Some(p)));
                corners.map(|p| Vec2::new(p.x, p.z)).collect()
            })
            .collect();
        let cut = outlines
            .split_first()
            .and_then(|(outline, holes)| triangles(outline, holes));
        if let Some((corners, triangles)) = cut {
            area.vertices = corners.iter().map(|p| Vec3::new(p.x, 0.0, p.y)).collect();
            area.polygons = triangles.iter().map(|t| t.to_vec()).collect();
        }
    } else {
        // A corner that is none keeps its place in the list, and its polygons are left out.
        area.vertices = items(mesh.get("vertices"))
            .iter()
            .take(MAX_CORNERS)
            .map(|p| point(Some(p)).unwrap_or(Vec3::new(f32::NAN, 0.0, 0.0)))
            .collect();
        area.polygons = polygons
            .iter()
            .take(MAX_POLYGONS)
            .map(|polygon| {
                let corners = items(Some(polygon)).iter().take(MAX_CORNERS);
                corners
                    .map(|i| match i {
                        Variant::Int(i) => usize::try_from(*i).unwrap_or(usize::MAX),
                        _ => usize::MAX,
                    })
                    .collect()
            })
            .collect();
    }
    let place = place(tree, h);
    for p in &mut area.vertices {
        *p = place(*p);
    }
    area
}

fn link(tree: &SceneTree, h: Handle<Node>) -> Option<Link> {
    let place = place(tree, h);
    let end = |key: &str| match tree.property(h, key) {
        None => Some(Vec3::ZERO),
        given => point(given),
    };
    Some(Link {
        start: place(end("start_position")?),
        end: place(end("end_position")?),
        both_ways: flag(tree, h, "bidirectional", true),
        layers: layers(tree, h),
        enter_cost: number(tree, h, "enter_cost").unwrap_or(0.0),
        travel_cost: number(tree, h, "travel_cost").unwrap_or(1.0),
    })
}

/// A number that is another when anything the map is made of is.
fn fingerprint(
    tree: &SceneTree,
    regions: &[Handle<Node>],
    links: &[Handle<Node>],
    kind: &Kind,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    let mut node = |h: Handle<Node>, keys: &[&str]| {
        h.hash(&mut hasher);
        let place = place(tree, h);
        for p in [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z] {
            digest(Some(&Variant::Vec3(place(p))), &mut hasher, 0);
        }
        for key in ["navigation_layers", "enter_cost", "travel_cost"]
            .iter()
            .chain(keys)
        {
            digest(tree.property(h, key), &mut hasher, 0);
        }
    };
    for h in regions {
        node(*h, &[kind.mesh, "use_edge_connections"]);
    }
    for h in links {
        node(*h, &["start_position", "end_position", "bidirectional"]);
    }
    // Zero is for the map of a scene that has not been looked at.
    hasher.finish().max(1)
}

fn digest(value: Option<&Variant>, hasher: &mut impl Hasher, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    match value {
        Some(Variant::Array(items)) => {
            items.len().hash(hasher);
            for item in items {
                digest(Some(item), hasher, depth + 1);
            }
        }
        Some(Variant::Dict(d)) => {
            for key in ["vertices", "polygons", "outlines"] {
                digest(d.get(key), hasher, depth + 1);
            }
        }
        other => orbe_collision::digest(other, hasher),
    }
}
