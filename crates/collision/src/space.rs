// SPDX-License-Identifier: MIT
//! Where the nodes of a 3D scene stand and the collision shapes they are made of.
//!
//! A body or an area is made of its `CollisionShape3D` and `CollisionPolygon3D` children. One that
//! has none is made of the shape in its own properties, a box of one unit unless they say
//! otherwise. The properties of a shape:
//!
//! | Property | Meaning |
//! |---|---|
//! | `shape` | `"box"` (the default), `"sphere"`, `"capsule"`, `"cylinder"`, `"convex"`, `"concave"`, `"heightmap"` or `"boundary"` |
//! | `size` | Of a box, as a `vec3` |
//! | `radius` | Of a sphere, a capsule or a cylinder (0.5) |
//! | `height` | Of a capsule, with its round ends, or a cylinder (2) |
//! | `points` | Points of a convex solid, which is the smallest around them |
//! | `faces` | The corners of the triangles of a concave surface, three points for each, anticlockwise as seen from outside |
//! | `backface_collision` | Whether a concave surface also stops what comes from behind |
//! | `map_width`, `map_data` | How many points a landscape has for each row along x, and their heights |
//! | `map_step` | How far apart those points are (1) |
//! | `normal`, `distance` | The way out of a boundary, which is solid without end, and how far along it the surface is |
//! | `disabled` | Whether it is left out |
//!
//! A `CollisionPolygon3D` is a `polygon` of flat points, `depth` thick along z. Only bodies that
//! nothing pushes can be concave, a landscape or a boundary.
//!
//! Shapes follow the position, rotation and scale of their node and of what it is in. A rotation
//! is three angles in radians: around z first, then x, then y.

use crate::{digest, flag, number, points as flat_points, MAX_DEPTH};
use orbe_core::{Handle, Variant};
use orbe_math::{Mat4, Quat, Vec2, Vec3};
use orbe_physics3d::{Hull, Mesh, Piece, Shape, MAX_PIECES, MAX_TRIANGLES};
use orbe_scene::{Node, SceneTree};
use std::f32::consts::TAU;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

/// The sides a round shape is drawn with.
const SIDES: usize = 32;
/// Most lines a shape is drawn with.
const MAX_LINES: usize = 20_000;

/// Whether a node of this kind is simulated as a body.
pub fn is_body(kind: &str) -> bool {
    matches!(
        kind,
        "RigidBody3D" | "VehicleBody3D" | "StaticBody3D" | "AnimatableBody3D" | "CharacterBody3D"
    )
}

/// Whether a node of this kind is made of collision shapes: a body or an area.
pub fn has_shapes(kind: &str) -> bool {
    is_body(kind) || kind == "Area3D"
}

/// Whether a node of this kind gives its shape to the body or area it is in.
pub fn is_shape(kind: &str) -> bool {
    matches!(kind, "CollisionShape3D" | "CollisionPolygon3D")
}

/// A vector property, when it is one and its numbers are finite.
pub fn vector(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<Vec3> {
    match tree.property(h, key)? {
        Variant::Vec3(v) if v.is_finite() => Some(*v),
        _ => None,
    }
}

/// A list of points: vectors, or numbers three by three. Empty when something else is in it or
/// there are more than `most`.
fn points(tree: &SceneTree, h: Handle<Node>, key: &str, most: usize) -> Vec<Vec3> {
    let Some(Variant::Array(items)) = tree.property(h, key) else {
        return Vec::new();
    };
    if items.len() > most.saturating_mul(3) {
        return Vec::new();
    }
    let vectors: Option<Vec<Vec3>> = items
        .iter()
        .map(|i| match i {
            Variant::Vec3(v) => Some(*v),
            _ => None,
        })
        .collect();
    let out = vectors.or_else(|| {
        let numbers: Option<Vec<f32>> = items.iter().map(plain).collect();
        let by_three = numbers?;
        Some(
            by_three
                .as_chunks::<3>()
                .0
                .iter()
                .map(|&[x, y, z]| Vec3::new(x, y, z))
                .collect(),
        )
    });
    out.filter(|p| p.len() <= most && p.iter().all(|p| p.is_finite()))
        .unwrap_or_default()
}

fn plain(v: &Variant) -> Option<f32> {
    match v {
        Variant::Float(f) => Some(*f as f32),
        Variant::Int(i) => Some(*i as f32),
        _ => None,
    }
}

/// How the node is turned in its parent.
fn turn(tree: &SceneTree, h: Handle<Node>) -> Quat {
    vector(tree, h, "rotation")
        .and_then(Quat::from_euler)
        .unwrap_or(Quat::IDENTITY)
}

/// The transform from the node's own space to its parent's.
pub fn local_transform(tree: &SceneTree, h: Handle<Node>) -> Mat4 {
    Mat4::from_translation(vector(tree, h, "position").unwrap_or(Vec3::ZERO))
        * Mat4::from_quat(turn(tree, h))
        * Mat4::from_scale(vector(tree, h, "scale").unwrap_or(Vec3::ONE))
}

/// The transform from the space of the node's parent, which its `position` is measured in, to the
/// scene's.
pub fn parent_transform(tree: &SceneTree, h: Handle<Node>) -> Mat4 {
    let mut world = Mat4::IDENTITY;
    let over = |h| {
        let free = tree.is_top_level(h);
        tree.node(h).and_then(Node::parent).filter(|_| !free)
    };
    let mut at = over(h);
    for _ in 0..MAX_DEPTH {
        let Some(n) = at else { break };
        world = local_transform(tree, n) * world;
        at = over(n);
    }
    world
}

/// The transform from the node's own space to the scene's.
pub fn world_transform(tree: &SceneTree, h: Handle<Node>) -> Mat4 {
    parent_transform(tree, h) * local_transform(tree, h)
}

/// Where a node stands in the scene, without its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Its place.
    pub position: Vec3,
    /// How it is turned.
    pub rotation: Quat,
}

impl Pose {
    /// Where the node stands; `None` when that is not a place. Its own scale does not count, so
    /// one that mirrors it does not turn it.
    pub fn of(tree: &SceneTree, h: Handle<Node>) -> Option<Pose> {
        let parent = parent_transform(tree, h);
        let turn = turn(tree, h);
        let position = parent.transform_point(vector(tree, h, "position").unwrap_or(Vec3::ZERO));
        let rotation = Quat::from_axes(
            parent.transform_vector(turn.rotate(Vec3::X)),
            parent.transform_vector(turn.rotate(Vec3::Y)),
        )?;
        position.is_finite().then_some(Pose { position, rotation })
    }

    /// The pose as a transform.
    pub fn transform(self) -> Mat4 {
        Mat4::from_translation(self.position) * Mat4::from_quat(self.rotation)
    }

    /// The transform from the scene's space to the pose's.
    pub fn inverse(self) -> Mat4 {
        let back = self.rotation.conjugate();
        Mat4::from_quat(back) * Mat4::from_translation(-self.position)
    }
}

/// Moves a node to where `pose` is in the scene, by its `position` and `rotation`. Nothing changes
/// when the node's parent is squashed flat.
pub fn put(tree: &mut SceneTree, h: Handle<Node>, pose: Pose) {
    let Some(back) = parent_transform(tree, h).inverse() else {
        return;
    };
    let turn = Quat::from_axes(
        back.transform_vector(pose.rotation.rotate(Vec3::X)),
        back.transform_vector(pose.rotation.rotate(Vec3::Y)),
    );
    let at = back.transform_point(pose.position);
    if let Some(angles) = turn.map(Quat::to_euler).filter(|_| at.is_finite()) {
        let _ = tree.set_property(h, "position", Variant::Vec3(at));
        let _ = tree.set_property(h, "rotation", Variant::Vec3(angles));
    }
}

/// A collision shape as its node describes it, in the node's own space.
#[derive(Clone, Debug, PartialEq)]
pub enum Figure {
    /// A ball around the node's place.
    Sphere {
        /// Its radius.
        radius: f32,
    },
    /// A box centred on the node's place.
    Box {
        /// Half its size.
        half: Vec3,
    },
    /// Everything within `radius` of a line along y.
    Capsule {
        /// How far it reaches.
        radius: f32,
        /// Half the length of the line.
        half: f32,
    },
    /// A cylinder around y.
    Cylinder {
        /// Its radius.
        radius: f32,
        /// Half its height.
        half: f32,
    },
    /// The smallest convex solid around some points.
    Convex(Vec<Vec3>),
    /// A flat outline, convex or not, with some thickness along z.
    Prism {
        /// Its corners.
        outline: Vec<Vec2>,
        /// Half its thickness.
        half: f32,
    },
    /// Triangles, anticlockwise as seen from outside.
    Faces {
        /// Their corners.
        triangles: Vec<[Vec3; 3]>,
        /// Whether they also stop what comes from behind.
        both: bool,
    },
    /// Solid ground without end behind a plane.
    Boundary {
        /// The way out of it.
        normal: Vec3,
        /// How far along `normal` the surface is.
        distance: f32,
    },
}

/// The shape in the properties of `h`: a collision shape node, or a body or area with a shape of
/// its own.
pub fn figure(tree: &SceneTree, h: Handle<Node>) -> Figure {
    if tree.node(h).map(Node::kind) == Some("CollisionPolygon3D") {
        return Figure::Prism {
            outline: flat_points(tree, h, "polygon"),
            half: number(tree, h, "depth").unwrap_or(1.0) * 0.5,
        };
    }
    let name = match tree.property(h, "shape") {
        Some(Variant::Str(s)) => s.as_str(),
        _ => "box",
    };
    let radius = number(tree, h, "radius").unwrap_or(0.5);
    let tall = number(tree, h, "height").unwrap_or(2.0) * 0.5;
    match name {
        "sphere" => Figure::Sphere { radius },
        "capsule" if tall - radius > 1e-4 => Figure::Capsule {
            radius,
            half: tall - radius,
        },
        "capsule" => Figure::Sphere { radius },
        "cylinder" => Figure::Cylinder { radius, half: tall },
        "convex" => Figure::Convex(points(tree, h, "points", orbe_physics3d::MAX_POINTS)),
        "concave" => Figure::Faces {
            triangles: points(tree, h, "faces", MAX_TRIANGLES * 3)
                .as_chunks::<3>()
                .0
                .to_vec()
                .into_iter()
                .collect(),
            both: flag(tree, h, "backface_collision", false),
        },
        "heightmap" => Figure::Faces {
            triangles: landscape(tree, h),
            both: false,
        },
        "boundary" => Figure::Boundary {
            normal: vector(tree, h, "normal")
                .and_then(Vec3::normalized)
                .unwrap_or(Vec3::Y),
            distance: number(tree, h, "distance").unwrap_or(0.0),
        },
        _ => Figure::Box {
            half: vector(tree, h, "size").unwrap_or(Vec3::ONE) * 0.5,
        },
    }
}

fn landscape(tree: &SceneTree, h: Handle<Node>) -> Vec<[Vec3; 3]> {
    let Some(Variant::Array(data)) = tree.property(h, "map_data") else {
        return Vec::new();
    };
    if data.len() > MAX_TRIANGLES {
        return Vec::new();
    }
    let heights: Vec<f32> = data.iter().map(|v| plain(v).unwrap_or(f32::NAN)).collect();
    let across = number(tree, h, "map_width").unwrap_or(2.0).max(0.0) as usize;
    let step = number(tree, h, "map_step").filter(|s| *s > 0.0);
    let step = step.unwrap_or(1.0);
    let wide = |p: Vec3| Vec3::new(p.x * step, p.y, p.z * step);
    Mesh::heights(across, &heights)
        .map(|m| m.triangles().map(|t| t.map(wide)).collect())
        .unwrap_or_default()
}

fn box_corners(half: Vec3) -> [Vec3; 8] {
    [0, 1, 2, 3, 4, 5, 6, 7].map(|i| {
        let side = |bit: u8, v: f32| if i & bit == 0 { -v } else { v };
        Vec3::new(side(1, half.x), side(2, half.y), side(4, half.z))
    })
}

/// The convex parts of a thick outline.
fn prisms(outline: &[Vec2], half: f32) -> Vec<Vec<Vec3>> {
    orbe_physics::hulls(outline)
        .iter()
        .map(|h| {
            let at = |z: f32| h.corners().iter().map(move |p| Vec3::new(p.x, p.y, z));
            at(-half).chain(at(half)).collect()
        })
        .collect()
}

impl Figure {
    /// The lines to draw it with.
    pub fn lines(&self) -> Vec<(Vec3, Vec3)> {
        // Part of a circle around `centre` from the direction `u` towards `v`.
        let arc = |centre: Vec3, u: Vec3, v: Vec3, part: f32| {
            let steps = ((SIDES as f32 * part) as usize).max(1);
            let at = move |i: usize| {
                let (s, c) = (TAU * part * i as f32 / steps as f32).sin_cos();
                centre + u * c + v * s
            };
            (0..steps).map(move |i| (at(i), at(i + 1)))
        };
        let (x, y, z) = (Vec3::X, Vec3::Y, Vec3::Z);
        let hull = |points: &[Vec3]| -> Vec<(Vec3, Vec3)> {
            Hull::new(points)
                .map(|h| h.edges().collect())
                .unwrap_or_default()
        };
        let mut out = Vec::new();
        match self {
            Figure::Sphere { radius: r } => {
                for (u, v) in [(x, y), (y, z), (z, x)] {
                    out.extend(arc(Vec3::ZERO, u * *r, v * *r, 1.0));
                }
            }
            Figure::Box { half } => {
                let corners = box_corners(*half);
                for (i, a) in corners.iter().enumerate() {
                    for bit in [1, 2, 4] {
                        if let Some(b) = corners.get(i | bit).filter(|_| i & bit == 0) {
                            out.push((*a, *b));
                        }
                    }
                }
            }
            Figure::Capsule { radius: r, half } | Figure::Cylinder { radius: r, half } => {
                let round = matches!(self, Figure::Capsule { .. });
                for up in [y, -y] {
                    let end = up * *half;
                    out.extend(arc(end, x * *r, z * *r, 1.0));
                    if round {
                        out.extend(arc(end, x * *r, up * *r, 0.5));
                        out.extend(arc(end, z * *r, up * *r, 0.5));
                    }
                }
                for side in [x, -x, z, -z] {
                    out.push((side * *r + y * *half, side * *r - y * *half));
                }
            }
            Figure::Convex(points) => out = hull(points),
            Figure::Prism { outline, half } => {
                let next = outline.iter().cycle().skip(1);
                for (a, b) in outline.iter().zip(next).filter(|_| outline.len() > 2) {
                    let at = |p: &Vec2, z: f32| Vec3::new(p.x, p.y, z);
                    out.push((at(a, *half), at(b, *half)));
                    out.push((at(a, -half), at(b, -half)));
                    out.push((at(a, -half), at(a, *half)));
                }
            }
            Figure::Faces { triangles, .. } => {
                for [a, b, c] in triangles.iter().take(MAX_LINES / 3) {
                    out.extend([(*a, *b), (*b, *c), (*c, *a)]);
                }
            }
            Figure::Boundary { normal, distance } => {
                let side = if normal.x.abs() < 0.8 { x } else { z };
                let u = normal.cross(side).normalized().unwrap_or(x) * 2.0;
                let v = normal.cross(u);
                let at = *normal * *distance;
                out.extend([
                    (at + u + v, at + u - v),
                    (at + u - v, at - u - v),
                    (at - u - v, at - u + v),
                    (at - u + v, at + u + v),
                    (at, at + *normal),
                ]);
            }
        }
        out
    }

    /// The pieces it is made of, moved by `by`. Those without a usable size are left out.
    fn pieces(&self, by: Mat4) -> Vec<Piece> {
        let [x, y, z, origin] = by.axes();
        let (wide, high, deep) = (x.length(), y.length(), z.length());
        let turn = Quat::from_axes(x, y);
        let set = |shape: Shape| turn.and_then(|t| Piece::at(shape, origin, t));
        let still = |shape: Shape| Piece::new(shape);
        let hull = |points: &[Vec3]| {
            let placed: Vec<Vec3> = points.iter().map(|p| by.transform_point(*p)).collect();
            Hull::new(&placed).and_then(|h| still(Shape::Hull(Arc::new(h))))
        };
        let around = wide.max(deep);
        let one = match self {
            Figure::Sphere { radius } => Piece::at(
                Shape::Sphere {
                    radius: radius * around.max(high),
                },
                origin,
                Quat::IDENTITY,
            ),
            Figure::Box { half } => {
                let near = 1e-3 * around.max(high).powi(2);
                let square = [x.dot(y), y.dot(z), z.dot(x)]
                    .iter()
                    .all(|d| d.abs() <= near);
                if square {
                    set(Shape::Box {
                        half: Vec3::new(half.x * wide, half.y * high, half.z * deep),
                    })
                } else {
                    hull(&box_corners(*half))
                }
            }
            Figure::Capsule { radius, half } => set(Shape::Capsule {
                radius: radius * around,
                half: half * high,
            }),
            Figure::Cylinder { radius, half } => set(Shape::Cylinder {
                radius: radius * around,
                half: half * high,
            }),
            Figure::Convex(points) => hull(points),
            Figure::Prism { outline, half } => {
                return prisms(outline, *half)
                    .iter()
                    .filter_map(|p| hull(p))
                    .collect();
            }
            Figure::Faces { triangles, both } => {
                // A mirror turns them inside out.
                let mirrored = x.cross(y).dot(z) < 0.0;
                let placed: Vec<[Vec3; 3]> = triangles
                    .iter()
                    .map(|t| {
                        let [a, b, c] = t.map(|p| by.transform_point(p));
                        if mirrored {
                            [a, c, b]
                        } else {
                            [a, b, c]
                        }
                    })
                    .collect();
                Mesh::new(&placed, *both).and_then(|m| still(Shape::Mesh(Arc::new(m))))
            }
            Figure::Boundary { normal, distance } => {
                let side = if normal.x.abs() < 0.8 {
                    Vec3::X
                } else {
                    Vec3::Z
                };
                let u = normal.cross(side);
                let v = normal.cross(u);
                let out = by.transform_vector(u).cross(by.transform_vector(v));
                let out = if out.dot(by.transform_vector(*normal)) < 0.0 {
                    -out
                } else {
                    out
                };
                out.normalized().and_then(|n| {
                    let at = by.transform_point(*normal * *distance);
                    still(Shape::Floor {
                        normal: n,
                        offset: at.dot(n),
                    })
                })
            }
        };
        one.into_iter().collect()
    }
}

/// The nodes `h` gets its shapes from: its collision shape children, whether they are in use or
/// not, or itself.
pub fn sources(tree: &SceneTree, h: Handle<Node>) -> Vec<Handle<Node>> {
    let children = tree.node(h).map(Node::children).unwrap_or_default();
    let mut found: Vec<Handle<Node>> = children
        .iter()
        .copied()
        .filter(|c| tree.node(*c).is_some_and(|n| is_shape(n.kind())))
        .collect();
    if found.is_empty() {
        found.push(h);
    }
    found
}

/// What the body or area `h` is made of, from its own [`Pose`]. Empty when all its shapes are
/// disabled or enclose nothing.
pub fn pieces(tree: &SceneTree, h: Handle<Node>) -> Vec<Piece> {
    let Some(pose) = Pose::of(tree, h) else {
        return Vec::new();
    };
    let own = pose.inverse() * world_transform(tree, h);
    let mut all = Vec::new();
    for s in sources(tree, h) {
        if s == h {
            all.extend(figure(tree, s).pieces(own));
        } else if !flag(tree, s, "disabled", false) {
            all.extend(figure(tree, s).pieces(own * local_transform(tree, s)));
        }
    }
    all.truncate(MAX_PIECES);
    all
}

/// A number that changes when what `h` is made of does, and stays while it only moves.
pub fn fingerprint(tree: &SceneTree, h: Handle<Node>) -> u64 {
    const SHAPE: [&str; 18] = [
        "shape",
        "size",
        "radius",
        "height",
        "points",
        "faces",
        "backface_collision",
        "map_width",
        "map_data",
        "map_step",
        "normal",
        "distance",
        "polygon",
        "depth",
        "disabled",
        "position",
        "rotation",
        "scale",
    ];
    let mut hasher = DefaultHasher::new();
    for s in sources(tree, h) {
        s.hash(&mut hasher);
        for key in SHAPE {
            // Moving the body itself does not change what it is made of.
            if s != h || !matches!(key, "position" | "rotation") {
                digest(tree.property(s, key), &mut hasher);
            }
        }
    }
    let mut at = Some(h);
    for _ in 0..MAX_DEPTH {
        let Some(n) = at else { break };
        digest(tree.property(n, "scale"), &mut hasher);
        at = tree.node(n).and_then(Node::parent);
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_free_of_its_parent_is_placed_in_the_scene() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let root = t.root();
        let a = t.add_child(root, "A", "Node3D").unwrap();
        let b = t.add_child(a, "B", "Node3D").unwrap();
        let c = t.add_child(b, "C", "Node3D").unwrap();
        for h in [a, b, c] {
            t.set_property(h, "position", Variant::Vec3(Vec3::X))
                .unwrap();
        }
        assert_eq!(world_transform(&t, c).transform_point(Vec3::ZERO).x, 3.0);
        t.set_property(b, "top_level", Variant::Bool(true)).unwrap();
        assert_eq!(world_transform(&t, b).transform_point(Vec3::ZERO).x, 1.0);
        assert_eq!(world_transform(&t, c).transform_point(Vec3::ZERO).x, 2.0);
        let pose = Pose {
            position: Vec3::new(5.0, 0.0, 0.0),
            rotation: Quat::IDENTITY,
        };
        put(&mut t, b, pose);
        assert_eq!(
            t.property(b, "position"),
            Some(&Variant::Vec3(pose.position))
        );
    }
    use orbe_physics3d::Volume;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn scene() -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let body = t.add_child(t.root(), "Body", "StaticBody3D").unwrap();
        (t, body)
    }

    fn set(t: &mut SceneTree, h: Handle<Node>, values: &[(&str, Variant)]) {
        for (k, value) in values {
            t.set_property(h, k, value.clone()).unwrap();
        }
    }

    fn child(t: &mut SceneTree, of: Handle<Node>, values: &[(&str, Variant)]) -> Handle<Node> {
        let name = format!("S{}", t.len());
        let h = t.add_child(of, &name, "CollisionShape3D").unwrap();
        set(t, h, values);
        h
    }

    fn text(s: &str) -> Variant {
        Variant::Str(s.into())
    }

    /// Whether the body reaches the point.
    fn covers(t: &SceneTree, h: Handle<Node>, at: Vec3) -> bool {
        let pose = Pose::of(t, h).unwrap();
        let dot = Piece::new(Shape::Sphere { radius: 0.01 }).unwrap();
        let dot = Volume::new(vec![dot], at, Quat::IDENTITY).unwrap();
        Volume::new(pieces(t, h), pose.position, pose.rotation).is_some_and(|w| w.overlaps(&dot))
    }

    #[test]
    fn a_body_without_shape_nodes_is_its_own_box() {
        let (mut t, body) = scene();
        assert!(covers(&t, body, v(0.45, -0.45, 0.45)) && !covers(&t, body, v(0.6, 0.0, 0.0)));
        let s = child(
            &mut t,
            body,
            &[
                ("shape", text("sphere")),
                ("position", Variant::Vec3(Vec3::X * 3.0)),
            ],
        );
        assert!(covers(&t, body, v(3.4, 0.0, 0.0)) && !covers(&t, body, Vec3::ZERO));
        set(&mut t, s, &[("disabled", Variant::Bool(true))]);
        assert!(pieces(&t, body).is_empty());
    }

    #[test]
    fn every_kind_of_shape_is_where_its_node_says() {
        let square = [v(0.0, 0.0, 0.0), v(0.0, 0.0, 2.0), v(2.0, 0.0, 0.0)];
        let list = |p: &[Vec3]| Variant::Array(p.iter().map(|p| Variant::Vec3(*p)).collect());
        let numbers = |n: &[f64]| Variant::Array(n.iter().map(|n| Variant::Float(*n)).collect());
        let tip = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z];
        for (values, inside, outside) in [
            (
                vec![("shape", text("capsule"))],
                v(0.0, 0.95, 0.0),
                v(0.45, 0.95, 0.0),
            ),
            (
                vec![("shape", text("cylinder"))],
                v(0.45, 0.95, 0.0),
                v(0.45, 0.0, 0.45),
            ),
            (
                vec![("shape", text("convex")), ("points", list(&tip))],
                v(0.2, 0.2, 0.2),
                v(0.5, 0.5, 0.5),
            ),
            (
                vec![("shape", text("concave")), ("faces", list(&square))],
                v(0.5, 0.005, 0.5),
                v(1.5, 0.0, 1.5),
            ),
            (
                vec![
                    ("shape", text("heightmap")),
                    ("map_width", Variant::Int(3)),
                    (
                        "map_data",
                        numbers(&[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0]),
                    ),
                ],
                v(0.0, 1.005, 0.0),
                v(1.0, 1.0, 1.0),
            ),
            (
                vec![
                    ("shape", text("boundary")),
                    ("distance", Variant::Float(-1.0)),
                ],
                v(900.0, -1.5, 0.0),
                v(0.0, -0.5, 0.0),
            ),
        ] {
            let (mut t, body) = scene();
            let s = child(&mut t, body, &values);
            assert!(covers(&t, body, inside), "{values:?}");
            assert!(!covers(&t, body, outside), "{values:?}");
            assert!(!figure(&t, s).lines().is_empty(), "{values:?}");
        }
        // An outline that is not convex, a unit thick.
        let (mut t, body) = scene();
        let p = t.add_child(body, "P", "CollisionPolygon3D").unwrap();
        let l = numbers(&[0.0, 0.0, 3.0, 0.0, 3.0, 1.0, 1.0, 1.0, 1.0, 3.0, 0.0, 3.0]);
        set(&mut t, p, &[("polygon", l)]);
        assert!(covers(&t, body, v(0.5, 2.5, 0.4)) && covers(&t, body, v(2.5, 0.5, -0.4)));
        assert!(!covers(&t, body, v(2.5, 2.5, 0.0)) && !covers(&t, body, v(0.5, 0.5, 0.7)));
        assert_eq!(figure(&t, p).lines().len(), 18);
    }

    #[test]
    fn shapes_follow_the_scale_and_the_mirror_of_what_they_are_in() {
        let (mut t, body) = scene();
        let root = t.root();
        set(&mut t, root, &[("scale", Variant::Vec3(v(2.0, 1.0, 1.0)))]);
        set(
            &mut t,
            body,
            &[
                ("scale", Variant::Vec3(v(-1.0, 1.0, 1.0))),
                ("position", Variant::Vec3(v(5.0, 0.0, 0.0))),
            ],
        );
        child(
            &mut t,
            body,
            &[("position", Variant::Vec3(v(1.0, 0.0, 0.0)))],
        );
        // The body is at 10, and its shape a mirrored and stretched unit to the left.
        assert!(covers(&t, body, v(7.1, 0.0, 0.0)) && covers(&t, body, v(8.9, 0.0, 0.0)));
        assert!(!covers(&t, body, v(9.1, 0.0, 0.0)) && !covers(&t, body, v(12.0, 0.0, 0.0)));
        // Triangles still stop what comes from outside.
        let up = [Vec3::ZERO, Vec3::Z, Vec3::X].map(Variant::Vec3).to_vec();
        let (mut t, body) = scene();
        let values = [
            ("shape", text("concave")),
            ("faces", Variant::Array(up)),
            ("scale", Variant::Vec3(v(-1.0, 1.0, 1.0))),
        ];
        child(&mut t, body, &values);
        let made = pieces(&t, body);
        let Some(Shape::Mesh(m)) = made.first().map(Piece::shape) else {
            panic!("no surface");
        };
        let [a, b, c] = m.triangles().next().unwrap();
        assert!((b - a).cross(c - a).y > 0.0);
    }

    #[test]
    fn putting_a_node_somewhere_puts_it_there() {
        let (mut t, body) = scene();
        let root = t.root();
        let mid = t.add_child(root, "Mid", "Node3D").unwrap();
        let deep = t.add_child(mid, "Deep", "RigidBody3D").unwrap();
        let turn = |x, y, z| Variant::Vec3(v(x, y, z));
        let to = Pose {
            position: v(3.0, -4.0, 5.0),
            rotation: Quat::from_euler(v(0.7, -2.0, 1.2)).unwrap(),
        };
        for scale in [v(1.0, 1.0, 1.0), v(-2.0, 2.0, 2.0), v(1.0, 3.0, 0.5)] {
            set(&mut t, root, &[("rotation", turn(0.3, 0.2, -0.4))]);
            set(
                &mut t,
                mid,
                &[
                    ("rotation", turn(-0.5, 1.0, 0.1)),
                    ("position", turn(1.0, 2.0, 3.0)),
                    ("scale", Variant::Vec3(scale)),
                ],
            );
            set(&mut t, deep, &[("scale", turn(-1.0, 1.0, 1.0))]);
            put(&mut t, deep, to);
            let got = Pose::of(&t, deep).unwrap();
            assert!((got.position - to.position).length() < 1e-3, "{scale:?}");
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                let off = got.rotation.rotate(axis) - to.rotation.rotate(axis);
                assert!(off.length() < 1e-3, "{scale:?} {off:?}");
            }
        }
        // Flat parents have no way back.
        set(&mut t, mid, &[("scale", turn(1.0, 0.0, 1.0))]);
        let before = t.property(deep, "position").cloned();
        put(&mut t, deep, to);
        assert_eq!(t.property(deep, "position").cloned(), before);
        assert!(Pose::of(&t, body).is_some());
    }

    #[test]
    fn the_fingerprint_follows_the_shape_and_not_the_place() {
        let (mut t, body) = scene();
        let s = child(&mut t, body, &[]);
        let first = fingerprint(&t, body);
        set(&mut t, body, &[("position", Variant::Vec3(Vec3::X))]);
        assert_eq!(fingerprint(&t, body), first);
        set(&mut t, s, &[("size", Variant::Vec3(Vec3::ONE * 2.0))]);
        let second = fingerprint(&t, body);
        assert_ne!(second, first);
        set(&mut t, s, &[("size", Variant::Vec3(Vec3::ONE * 3.0))]);
        assert_ne!(fingerprint(&t, body), second);
    }

    #[test]
    fn hostile_values_make_no_shape() {
        let nan = Variant::Vec3(v(f32::NAN, 0.0, 0.0));
        let list = Variant::Array(vec![nan.clone(), text("x"), Variant::Nil]);
        for name in [
            "convex",
            "concave",
            "heightmap",
            "sphere",
            "capsule",
            "cylinder",
        ] {
            let (mut t, body) = scene();
            child(
                &mut t,
                body,
                &[
                    ("shape", text(name)),
                    ("points", list.clone()),
                    ("faces", list.clone()),
                    ("map_data", list.clone()),
                    ("map_width", Variant::Float(-1e30)),
                    ("radius", Variant::Float(f64::NAN)),
                ],
            );
            assert!(pieces(&t, body).is_empty(), "{name}");
        }
        let (mut t, body) = scene();
        set(&mut t, body, &[("scale", Variant::Vec3(Vec3::ZERO))]);
        assert!(pieces(&t, body).is_empty());
    }
}
