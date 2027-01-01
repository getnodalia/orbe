// SPDX-License-Identifier: MIT
//! The collision shapes of a scene's nodes, for the game that simulates them and the editor that
//! draws them. This is about flat scenes; [`space`] is the same for those in three dimensions.
//!
//! A body or an area is made of its `CollisionShape2D` and `CollisionPolygon2D` children. One that
//! has none is made of the shape in its own properties, a box of 32 by 32 unless they say
//! otherwise. The properties of a shape:
//!
//! | Property | Meaning |
//! |---|---|
//! | `shape` | `"box"` (the default), `"circle"`, `"capsule"`, `"segment"`, `"polygon"`, `"lines"` or `"boundary"` |
//! | `size` | Width and height of a box, as a `vec2` |
//! | `radius` | Of a circle or a capsule |
//! | `height` | Of a capsule, with its round ends |
//! | `a`, `b` | The ends of a segment |
//! | `polygon` | The corners of a polygon, convex or not |
//! | `segments` | The ends of the lines, two points for each |
//! | `normal`, `distance` | The way out of a boundary, which is solid as far as one can go, and how far from the node's place along it the surface is |
//! | `disabled` | Whether it is left out |
//! | `one_way_collision`, `one_way_collision_direction`, `one_way_collision_margin` | Whether it only stops what moves in one direction, downwards by default |
//!
//! A `CollisionPolygon2D` has a `polygon`, and a `build_mode` of 1 to make it of its edges alone.
//! Shapes follow the position, rotation and scale of their node and of what it is in.

use orbe_core::{Handle, Variant};
use orbe_math::{Transform2D, Vec2};
use orbe_physics::{hulls, OneWay, Piece, Shape, MAX_OUTLINE, MAX_PIECES};
use orbe_scene::{Node, SceneTree};
use std::f32::consts::{PI, TAU};
use std::hash::{DefaultHasher, Hash, Hasher};

pub mod route;
pub mod space;

/// Deepest a node may be for its place to be worked out.
pub(crate) const MAX_DEPTH: usize = 1_024;
/// Half the length of a boundary, and how deep it is solid.
const FAR: f32 = 50_000.0;
/// The sides a circle is drawn with.
const SIDES: usize = 48;

/// Whether a node of this kind is simulated as a body.
pub fn is_body(kind: &str) -> bool {
    matches!(
        kind,
        "RigidBody2D" | "StaticBody2D" | "AnimatableBody2D" | "CharacterBody2D"
    )
}

/// Whether a node of this kind is made of collision shapes: a body or an area.
pub fn has_shapes(kind: &str) -> bool {
    is_body(kind) || kind == "Area2D"
}

/// Whether a node of this kind gives its shape to the body or area it is in.
pub fn is_shape(kind: &str) -> bool {
    matches!(kind, "CollisionShape2D" | "CollisionPolygon2D")
}

/// A number, as the scene's properties hold it.
pub fn number(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<f32> {
    match tree.property(h, key)? {
        Variant::Float(f) => Some(*f as f32),
        Variant::Int(i) => Some(*i as f32),
        _ => None,
    }
}

/// A vector property.
pub fn vector(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<Vec2> {
    match tree.property(h, key)? {
        Variant::Vec2(v) => Some(*v),
        _ => None,
    }
}

/// A flag, `default` when it is not set.
pub fn flag(tree: &SceneTree, h: Handle<Node>, key: &str, default: bool) -> bool {
    match tree.property(h, key) {
        Some(Variant::Bool(b)) => *b,
        _ => default,
    }
}

/// A list of points: vectors, or numbers two by two.
pub fn points(tree: &SceneTree, h: Handle<Node>, key: &str) -> Vec<Vec2> {
    let Some(Variant::Array(items)) = tree.property(h, key) else {
        return Vec::new();
    };
    if items.len() > MAX_OUTLINE * 2 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut half: Option<f32> = None;
    for item in items {
        let n = match item {
            Variant::Vec2(v) => {
                out.push(*v);
                continue;
            }
            Variant::Float(f) => *f as f32,
            Variant::Int(i) => *i as f32,
            _ => return Vec::new(),
        };
        match half.take() {
            Some(x) => out.push(Vec2::new(x, n)),
            None => half = Some(n),
        }
    }
    if out.len() <= MAX_OUTLINE && out.iter().all(|p| p.is_finite()) {
        out
    } else {
        Vec::new()
    }
}

/// The transform from the node's own space to its parent's.
pub fn local_transform(tree: &SceneTree, h: Handle<Node>) -> Transform2D {
    Transform2D::from_rotation_scale_skew_origin(
        number(tree, h, "rotation").unwrap_or(0.0),
        vector(tree, h, "scale").unwrap_or(Vec2::ONE),
        number(tree, h, "skew").unwrap_or(0.0),
        vector(tree, h, "position").unwrap_or(Vec2::ZERO),
    )
}

/// The transform from the node's own space to the scene's.
pub fn world_transform(tree: &SceneTree, h: Handle<Node>) -> Transform2D {
    let mut world = local_transform(tree, h);
    let mut at = tree.node(h).and_then(Node::parent);
    for _ in 0..MAX_DEPTH {
        let Some(n) = at else { break };
        world = local_transform(tree, n).then(world);
        at = tree.node(n).and_then(Node::parent);
    }
    world
}

/// Where a node stands in the scene, without its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Its place.
    pub position: Vec2,
    /// How far it is turned, in radians.
    pub angle: f32,
}

impl Pose {
    /// Where something with this transform stands; `None` when that is not a place.
    pub fn of(world: Transform2D) -> Option<Pose> {
        let pose = Pose {
            position: world.origin,
            angle: world.x.y.atan2(world.x.x),
        };
        (pose.position.is_finite() && pose.angle.is_finite()).then_some(pose)
    }

    /// The pose as a transform.
    pub fn transform(self) -> Transform2D {
        Transform2D::from_rotation_scale_origin(self.angle, Vec2::ONE, self.position)
    }
}

/// The angle that points the same way as `angle` and is the nearest to `near`.
pub fn nearest_turn(angle: f32, near: f32) -> f32 {
    let turns = ((near - angle) / TAU).round();
    if turns.is_finite() {
        angle + turns * TAU
    } else {
        angle
    }
}

/// Moves a node to where `pose` is in the scene, by its `position` and `rotation`. Nothing changes
/// when the node's parent is squashed flat.
pub fn put(tree: &mut SceneTree, h: Handle<Node>, pose: Pose) {
    let parent = tree
        .node(h)
        .and_then(Node::parent)
        .map_or(Transform2D::IDENTITY, |p| world_transform(tree, p));
    let Some(back) = parent.inverse() else { return };
    let (s, c) = pose.angle.sin_cos();
    let way = back.apply_vector(Vec2::new(c, s));
    let mirrored = vector(tree, h, "scale").is_some_and(|s| s.x < 0.0);
    let turn = way.y.atan2(way.x) + if mirrored { PI } else { 0.0 };
    let turn = nearest_turn(turn, pose.angle - parent.x.y.atan2(parent.x.x));
    let at = back.apply(pose.position);
    if at.is_finite() && turn.is_finite() {
        let _ = tree.set_property(h, "position", Variant::Vec2(at));
        let _ = tree.set_property(h, "rotation", Variant::Float(f64::from(turn)));
    }
}

/// A collision shape as its node describes it, in the node's own space.
#[derive(Clone, Debug, PartialEq)]
pub enum Figure {
    /// A circle around the node's place.
    Circle {
        /// Its radius.
        radius: f32,
    },
    /// A box centred on the node's place.
    Box {
        /// Half its width and half its height.
        half: Vec2,
    },
    /// Everything within `radius` of the line from `a` to `b`.
    Capsule {
        /// One end of the line.
        a: Vec2,
        /// The other end.
        b: Vec2,
        /// How far it reaches.
        radius: f32,
    },
    /// A solid polygon, convex or not.
    Polygon(Vec<Vec2>),
    /// Bare lines.
    Lines(Vec<(Vec2, Vec2)>),
    /// Solid ground without end below a straight surface.
    Boundary {
        /// The way out of it.
        normal: Vec2,
        /// How far along `normal` the surface is.
        distance: f32,
    },
}

/// The shape in the properties of `h`: a collision shape node, or a body or area with a shape of
/// its own.
pub fn figure(tree: &SceneTree, h: Handle<Node>) -> Figure {
    let edges = |p: Vec<Vec2>| {
        let next: Vec<Vec2> = p.iter().copied().cycle().skip(1).take(p.len()).collect();
        Figure::Lines(p.into_iter().zip(next).collect())
    };
    if tree.node(h).map(Node::kind) == Some("CollisionPolygon2D") {
        let polygon = points(tree, h, "polygon");
        return if number(tree, h, "build_mode") == Some(1.0) {
            edges(polygon)
        } else {
            Figure::Polygon(polygon)
        };
    }
    let name = match tree.property(h, "shape") {
        Some(Variant::Str(s)) => s.as_str(),
        _ => "box",
    };
    match name {
        "circle" => Figure::Circle {
            radius: number(tree, h, "radius").unwrap_or(16.0),
        },
        "capsule" => {
            let radius = number(tree, h, "radius").unwrap_or(16.0);
            let reach = (number(tree, h, "height").unwrap_or(64.0) * 0.5 - radius).max(0.0);
            if reach > 1e-3 {
                Figure::Capsule {
                    a: Vec2::new(0.0, -reach),
                    b: Vec2::new(0.0, reach),
                    radius,
                }
            } else {
                Figure::Circle { radius }
            }
        }
        "segment" => Figure::Lines(vec![(
            vector(tree, h, "a").unwrap_or(Vec2::ZERO),
            vector(tree, h, "b").unwrap_or(Vec2::new(0.0, 32.0)),
        )]),
        "polygon" => Figure::Polygon(points(tree, h, "polygon")),
        "lines" => Figure::Lines(
            points(tree, h, "segments")
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&[a, b]| (a, b))
                .collect(),
        ),
        "boundary" => Figure::Boundary {
            normal: vector(tree, h, "normal")
                .and_then(Vec2::normalized)
                .unwrap_or(Vec2::new(0.0, -1.0)),
            distance: number(tree, h, "distance").unwrap_or(0.0),
        },
        _ => Figure::Box {
            half: vector(tree, h, "size").unwrap_or(Vec2::new(32.0, 32.0)) * 0.5,
        },
    }
}

impl Figure {
    /// Its outline for drawing: lists of points and whether each closes on itself.
    pub fn outline(&self) -> Vec<(Vec<Vec2>, bool)> {
        let arc = |centre: Vec2, radius: f32, from: f32, by: f32, steps: usize| {
            (0..=steps).map(move |i| {
                centre + Vec2::new(radius, 0.0).rotated(from + by * i as f32 / steps.max(1) as f32)
            })
        };
        match self {
            Figure::Circle { radius } => {
                let mut p: Vec<Vec2> = arc(Vec2::ZERO, *radius, 0.0, TAU, SIDES).collect();
                p.pop();
                vec![(p, true)]
            }
            Figure::Box { half } => vec![(corners(*half).to_vec(), true)],
            Figure::Capsule { a, b, radius } => {
                let along = *b - *a;
                let turn = along.y.atan2(along.x) + PI * 0.5;
                let first = arc(*a, *radius, turn, PI, SIDES / 2);
                let second = arc(*b, *radius, turn + PI, PI, SIDES / 2);
                vec![(first.chain(second).collect(), true)]
            }
            Figure::Polygon(p) if p.len() >= 3 => vec![(p.clone(), true)],
            Figure::Polygon(_) => Vec::new(),
            Figure::Lines(lines) => lines.iter().map(|(a, b)| (vec![*a, *b], false)).collect(),
            Figure::Boundary { normal, distance } => {
                let at = *normal * *distance;
                let along = Vec2::new(-normal.y, normal.x) * 64.0;
                vec![
                    (vec![at - along, at + along], false),
                    (vec![at, at + *normal * 16.0], false),
                ]
            }
        }
    }

    /// The pieces it is made of, moved by `by`.
    fn pieces(&self, by: Transform2D, one_way: Option<OneWay>) -> Vec<Piece> {
        let (wide, high) = (by.x.length(), by.y.length());
        let turn = by.x.y.atan2(by.x.x);
        // The direction is in the shape's own space, and so is a piece's.
        let still = |shape: Shape| Piece {
            shape,
            offset: Vec2::ZERO,
            angle: 0.0,
            one_way: one_way.map(|w| OneWay {
                direction: by.apply_vector(w.direction),
                ..w
            }),
        };
        let line = |a: Vec2, b: Vec2, radius: f32| {
            still(Shape::Capsule {
                a: by.apply(a),
                b: by.apply(b),
                radius: radius * wide.max(high),
            })
        };
        let cut = |outline: &[Vec2]| -> Vec<Piece> {
            let placed: Vec<Vec2> = outline.iter().map(|p| by.apply(*p)).collect();
            let hulls = hulls(&placed);
            hulls.into_iter().map(Shape::Polygon).map(still).collect()
        };
        match self {
            Figure::Circle { radius } => {
                let mut p = still(Shape::Circle {
                    radius: radius * wide.max(high),
                });
                p.offset = by.origin;
                vec![p]
            }
            Figure::Box { half } => {
                let square = by.x.dot(by.y).abs() <= 1e-3 * wide * high;
                if !square {
                    return cut(&corners(*half));
                }
                let mut p = still(Shape::Box {
                    half: Vec2::new(half.x * wide, half.y * high),
                });
                p.offset = by.origin;
                p.angle = turn;
                p.one_way = p.one_way.map(|w| OneWay {
                    direction: w.direction.rotated(-turn),
                    ..w
                });
                vec![p]
            }
            Figure::Capsule { a, b, radius } => vec![line(*a, *b, *radius)],
            Figure::Polygon(p) => cut(p),
            Figure::Lines(lines) => lines
                .iter()
                .take(MAX_PIECES)
                .map(|(a, b)| line(*a, *b, 0.0))
                .collect(),
            Figure::Boundary { normal, distance } => {
                let at = by.apply(*normal * *distance);
                let along = by.apply_vector(Vec2::new(-normal.y, normal.x));
                let Some(along) = along.normalized() else {
                    return Vec::new();
                };
                let mut out = Vec2::new(along.y, -along.x);
                if out.dot(by.apply_vector(*normal)) < 0.0 {
                    out = -out;
                }
                let mut p = still(Shape::Box {
                    half: Vec2::new(FAR, FAR * 0.1),
                });
                p.offset = at - out * (FAR * 0.1);
                p.angle = along.y.atan2(along.x);
                p.one_way = None;
                vec![p]
            }
        }
    }
}

fn corners(half: Vec2) -> [Vec2; 4] {
    [
        Vec2::new(-half.x, -half.y),
        Vec2::new(half.x, -half.y),
        Vec2::new(half.x, half.y),
        Vec2::new(-half.x, half.y),
    ]
}

/// The nodes `h` gets its shapes from: its collision shape children, whether they are in use or
/// not, or itself.
pub fn sources(tree: &SceneTree, h: Handle<Node>) -> Vec<Handle<Node>> {
    let mut found: Vec<Handle<Node>> = tree
        .node(h)
        .map(Node::children)
        .unwrap_or_default()
        .iter()
        .copied()
        .filter(|c| tree.node(*c).is_some_and(|n| is_shape(n.kind())))
        .collect();
    if found.is_empty() {
        found.push(h);
    }
    found
}

fn one_way(tree: &SceneTree, h: Handle<Node>) -> Option<OneWay> {
    flag(tree, h, "one_way_collision", false).then(|| OneWay {
        direction: vector(tree, h, "one_way_collision_direction").unwrap_or(Vec2::new(0.0, 1.0)),
        margin: number(tree, h, "one_way_collision_margin").unwrap_or(1.0),
    })
}

/// What the body or area `h` is made of, from its own [`Pose`]. Empty when all its shapes are
/// disabled or enclose nothing.
pub fn pieces(tree: &SceneTree, h: Handle<Node>) -> Vec<Piece> {
    let world = world_transform(tree, h);
    let Some(back) = Pose::of(world).and_then(|p| p.transform().inverse()) else {
        return Vec::new();
    };
    let own = back.then(world);
    let mut all = Vec::new();
    for s in sources(tree, h) {
        if s == h {
            all.extend(figure(tree, s).pieces(own, None));
        } else if !flag(tree, s, "disabled", false) {
            let by = own.then(local_transform(tree, s));
            all.extend(figure(tree, s).pieces(by, one_way(tree, s)));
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
        "a",
        "b",
        "polygon",
        "segments",
        "normal",
        "distance",
        "build_mode",
        "disabled",
        "one_way_collision",
        "one_way_collision_direction",
        "one_way_collision_margin",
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

/// Adds a property's value to a fingerprint.
pub fn digest(value: Option<&Variant>, hasher: &mut impl Hasher) {
    let mut put = |tag: u8, bits: &[u32]| {
        tag.hash(hasher);
        bits.hash(hasher);
    };
    match value {
        None | Some(Variant::Nil) => put(0, &[]),
        Some(Variant::Bool(b)) => put(1, &[u32::from(*b)]),
        Some(Variant::Int(i)) => i.hash(hasher),
        Some(Variant::Float(f)) => f.to_bits().hash(hasher),
        Some(Variant::Vec2(v)) => put(2, &[v.x.to_bits(), v.y.to_bits()]),
        Some(Variant::Vec3(v)) => put(4, &[v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]),
        Some(Variant::Str(s)) => s.hash(hasher),
        Some(Variant::Array(items)) => {
            items.len().hash(hasher);
            // A few thousand of them, all along the list, tell long lists apart.
            for i in items.iter().step_by(items.len() / (MAX_OUTLINE * 4) + 1) {
                // Lists of lists do not describe shapes.
                if !matches!(i, Variant::Array(_)) {
                    digest(Some(i), hasher);
                }
            }
        }
        Some(_) => put(3, &[]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_physics::{gap, Placed};

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    fn scene() -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let body = t.add_child(t.root(), "Body", "StaticBody2D").unwrap();
        (t, body)
    }

    fn child(t: &mut SceneTree, of: Handle<Node>, set: &[(&str, Variant)]) -> Handle<Node> {
        let name = format!("S{}", t.len());
        let h = t.add_child(of, &name, "CollisionShape2D").unwrap();
        for (k, value) in set {
            t.set_property(h, k, value.clone()).unwrap();
        }
        h
    }

    /// Whether the body reaches the point.
    fn covers(t: &SceneTree, h: Handle<Node>, at: Vec2) -> bool {
        let pose = Pose::of(world_transform(t, h)).unwrap();
        let dot = Placed::new(&Piece::from(Shape::Circle { radius: 0.01 }), at, 0.0);
        pieces(t, h).iter().any(|p| {
            gap(&Placed::new(p, pose.position, pose.angle), &dot).is_some_and(|g| g.distance <= 0.0)
        })
    }

    #[test]
    fn a_body_without_shape_nodes_is_its_own_box() {
        let (mut t, body) = scene();
        assert!(covers(&t, body, v(15.0, -15.0)) && !covers(&t, body, v(17.0, 0.0)));
        // Children take its place, and disabling them all leaves nothing.
        let s = child(&mut t, body, &[("size", Variant::Vec2(v(4.0, 4.0)))]);
        assert!(covers(&t, body, v(1.0, 0.0)) && !covers(&t, body, v(15.0, 0.0)));
        t.set_property(s, "disabled", Variant::Bool(true)).unwrap();
        assert!(pieces(&t, body).is_empty());
    }

    #[test]
    fn shapes_follow_every_transform_above_them() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let group = t.add_child(t.root(), "Group", "Node2D").unwrap();
        t.set_property(group, "position", Variant::Vec2(v(100.0, 0.0)))
            .unwrap();
        t.set_property(group, "scale", Variant::Vec2(v(2.0, 1.0)))
            .unwrap();
        let body = t.add_child(group, "Body", "StaticBody2D").unwrap();
        t.set_property(body, "position", Variant::Vec2(v(10.0, 0.0)))
            .unwrap();
        child(
            &mut t,
            body,
            &[
                ("size", Variant::Vec2(v(10.0, 2.0))),
                ("position", Variant::Vec2(v(0.0, 20.0))),
                ("rotation", Variant::Float(f64::from(PI) * 0.5)),
            ],
        );
        // Turned a quarter: 2 wide and 10 high, then twice as wide.
        assert!(covers(&t, body, v(121.5, 24.5)));
        assert!(!covers(&t, body, v(122.5, 20.0)));
        assert!(!covers(&t, body, v(120.0, 26.0)));
        // Leaning, it is no longer a box, and still covers what is drawn.
        t.set_property(body, "rotation", Variant::Float(0.5))
            .unwrap();
        let world = world_transform(&t, body);
        assert!(covers(&t, body, world.apply(v(0.9, 24.5))));
        assert!(!covers(&t, body, world.apply(v(1.4, 20.0))));
    }

    #[test]
    fn every_kind_of_shape_covers_what_it_should() {
        let (mut t, body) = scene();
        let s = child(&mut t, body, &[("shape", Variant::Str("circle".into()))]);
        assert!(covers(&t, body, v(0.0, 15.9)) && !covers(&t, body, v(12.0, 12.0)));
        t.set_property(s, "shape", Variant::Str("capsule".into()))
            .unwrap();
        t.set_property(s, "radius", Variant::Float(10.0)).unwrap();
        assert!(covers(&t, body, v(0.0, 31.9)) && !covers(&t, body, v(9.0, 31.0)));
        t.set_property(s, "shape", Variant::Str("boundary".into()))
            .unwrap();
        assert!(covers(&t, body, v(900.0, 40.0)) && !covers(&t, body, v(0.0, -0.5)));
        t.set_property(s, "shape", Variant::Str("segment".into()))
            .unwrap();
        assert!(covers(&t, body, v(0.0, 20.0)) && !covers(&t, body, v(1.0, 20.0)));
        // An L, whose notch stays empty; points as numbers, the other way round.
        t.set_property(s, "shape", Variant::Str("polygon".into()))
            .unwrap();
        let l = [0, 0, 0, 40, 10, 40, 10, 10, 40, 10, 40, 0];
        t.set_property(
            s,
            "polygon",
            Variant::Array(l.iter().map(|n| Variant::Int(*n)).collect()),
        )
        .unwrap();
        assert!(covers(&t, body, v(5.0, 35.0)) && covers(&t, body, v(35.0, 5.0)));
        assert!(!covers(&t, body, v(20.0, 20.0)));
        // Mirrored.
        t.set_property(s, "scale", Variant::Vec2(v(-1.0, 1.0)))
            .unwrap();
        assert!(covers(&t, body, v(-35.0, 5.0)) && !covers(&t, body, v(35.0, 5.0)));
    }

    #[test]
    fn a_polygon_node_can_be_solid_or_only_its_edges() {
        let (mut t, body) = scene();
        let s = t.add_child(body, "P", "CollisionPolygon2D").unwrap();
        let square = [v(0.0, 0.0), v(20.0, 0.0), v(20.0, 20.0), v(0.0, 20.0)];
        t.set_property(
            s,
            "polygon",
            Variant::Array(square.map(Variant::Vec2).to_vec()),
        )
        .unwrap();
        assert!(covers(&t, body, v(10.0, 10.0)));
        t.set_property(s, "build_mode", Variant::Int(1)).unwrap();
        assert!(!covers(&t, body, v(10.0, 10.0)) && covers(&t, body, v(0.0, 10.0)));
        assert_eq!(pieces(&t, body).len(), 4);
    }

    #[test]
    fn the_fingerprint_follows_the_shape_and_not_the_place() {
        let (mut t, body) = scene();
        let s = child(&mut t, body, &[]);
        let first = fingerprint(&t, body);
        t.set_property(body, "position", Variant::Vec2(v(5.0, 5.0)))
            .unwrap();
        t.set_property(body, "rotation", Variant::Float(1.0))
            .unwrap();
        assert_eq!(fingerprint(&t, body), first);
        for (h, key, value) in [
            (s, "position", Variant::Vec2(v(1.0, 0.0))),
            (s, "disabled", Variant::Bool(true)),
            (body, "scale", Variant::Vec2(v(2.0, 2.0))),
        ] {
            let before = fingerprint(&t, body);
            t.set_property(h, key, value).unwrap();
            assert_ne!(fingerprint(&t, body), before, "{key}");
        }
    }

    #[test]
    fn a_node_goes_where_it_is_put_inside_turned_and_scaled_parents() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        t.set_property(t.root(), "rotation", Variant::Float(0.7))
            .unwrap();
        t.set_property(t.root(), "scale", Variant::Vec2(v(-2.0, 2.0)))
            .unwrap();
        t.set_property(t.root(), "position", Variant::Vec2(v(30.0, -4.0)))
            .unwrap();
        let h = t.add_child(t.root(), "Kid", "Node2D").unwrap();
        for scale in [v(1.0, 1.0), v(-1.0, 1.0)] {
            t.set_property(h, "scale", Variant::Vec2(scale)).unwrap();
            let goal = Pose {
                position: v(12.0, 34.0),
                angle: -1.2,
            };
            put(&mut t, h, goal);
            let got = Pose::of(world_transform(&t, h)).unwrap();
            assert!((got.position - goal.position).length() < 1e-3, "{got:?}");
            assert!((got.angle - goal.angle).abs() < 1e-4, "{got:?}");
        }
        // A parent without a size cannot be undone.
        t.set_property(t.root(), "scale", Variant::Vec2(Vec2::ZERO))
            .unwrap();
        let before = local_transform(&t, h);
        put(
            &mut t,
            h,
            Pose {
                position: v(1.0, 1.0),
                angle: 0.0,
            },
        );
        assert_eq!(local_transform(&t, h), before);
    }

    #[test]
    fn hostile_shapes_give_nothing_and_never_panic() {
        let (mut t, body) = scene();
        let s = child(&mut t, body, &[]);
        let list = |n: usize| Variant::Array(vec![Variant::Float(f64::NAN); n]);
        for kind in [
            "circle", "capsule", "segment", "polygon", "lines", "boundary", "?",
        ] {
            t.set_property(s, "shape", Variant::Str(kind.into()))
                .unwrap();
            for key in [
                "size", "radius", "height", "a", "b", "polygon", "segments", "normal",
            ] {
                for value in [
                    Variant::Float(f64::NAN),
                    Variant::Vec2(v(f32::INFINITY, f32::NAN)),
                    list(3),
                    list(9_000),
                    Variant::Str("x".into()),
                ] {
                    t.set_property(s, key, value).unwrap();
                    let _ = (pieces(&t, body), fingerprint(&t, body));
                    let _ = figure(&t, s).outline();
                }
                t.remove_property(s, key);
            }
        }
        t.set_property(body, "position", Variant::Vec2(v(f32::NAN, 0.0)))
            .unwrap();
        assert!(pieces(&t, body).is_empty());
    }

    #[test]
    fn outlines_run_along_the_edge() {
        for (figure, points) in [
            (Figure::Circle { radius: 10.0 }, SIDES),
            (Figure::Box { half: v(3.0, 4.0) }, 4),
            (
                Figure::Capsule {
                    a: v(0.0, -10.0),
                    b: v(0.0, 10.0),
                    radius: 5.0,
                },
                SIDES + 2,
            ),
        ] {
            let outline = figure.outline();
            let [(p, true)] = outline.as_slice() else {
                panic!("{outline:?}")
            };
            assert_eq!(p.len(), points);
            let (mut lo, mut hi) = (v(0.0, 0.0), v(0.0, 0.0));
            for q in p {
                lo = v(lo.x.min(q.x), lo.y.min(q.y));
                hi = v(hi.x.max(q.x), hi.y.max(q.y));
            }
            let want = match figure {
                Figure::Circle { .. } => v(10.0, 10.0),
                Figure::Box { half } => half,
                _ => v(5.0, 15.0),
            };
            assert!((hi - want).length() < 0.01 && (lo + want).length() < 0.01);
        }
    }
}
