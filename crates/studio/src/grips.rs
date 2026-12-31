// SPDX-License-Identifier: MIT
//! The grips on the selected node's own geometry in the game view: the corners of a collision box,
//! the points of a polygon or a line, how far a ray looks.
//!
//! Dragging one changes the shape itself, never the node's scale. As in [`crate::gizmo`], a drag
//! keeps the node as it was when it began and works out the new values from where the pointer is.

use crate::bends::{Bends, Mate, Pole};
use orbe_collision::{figure, flag, has_shapes, is_shape, local_transform, sources, Figure};
use orbe_core::{Handle, Variant};
use orbe_math::{Transform2D, Vec2, Vec3};
use orbe_scene::{Node, SceneTree};

/// Most points of one node that get a grip.
const MAX_POINTS: usize = 512;
/// The least a box, a radius or a length is dragged down to.
const LEAST: f32 = 1.0;
/// How far from its surface the grip that turns endless ground is.
const WAY: f32 = 48.0;

/// Something to hold on to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// A corner of a box: the one across from it stays.
    Corner,
    /// The side of a circle or a capsule.
    Radius,
    /// The end of a capsule.
    Height,
    /// The end of a joint that has a length.
    Length,
    /// A place kept in the property of this name.
    Place(&'static str),
    /// How far endless ground is from the node.
    Distance,
    /// The way out of endless ground.
    Normal,
    /// A point of a list.
    Point(usize),
    /// The middle of an edge, where a point is added after this one.
    Insert(usize),
    /// A handle that bends a line beside one of its points.
    Handle(Pole),
}

impl Grip {
    /// What is held with Alt down: a point gives its handles, a handle moves without its mate.
    pub fn apart(self) -> Grip {
        match self {
            Grip::Point(point) => Grip::Handle(Pole {
                point,
                leaves: true,
                alone: false,
            }),
            Grip::Handle(pole) => Grip::Handle(Pole {
                alone: true,
                ..pole
            }),
            other => other,
        }
    }
}

/// The list of points of a node.
struct List {
    key: &'static str,
    points: Vec<Vec2>,
    /// The fewest it is any use with.
    least: usize,
    closed: bool,
    /// Whether points can come and go one at a time.
    loose: bool,
}

fn list(tree: &SceneTree, node: Handle<Node>) -> Option<List> {
    let kind = tree.node(node)?.kind();
    let shape = match tree.property(node, "shape") {
        Some(Variant::Str(s)) => s.as_str(),
        _ => "",
    };
    let (key, least, closed, loose) = match (kind, shape) {
        ("Polygon2D" | "CollisionPolygon2D" | "LightOccluder2D", _) => ("polygon", 3, true, true),
        ("Line2D" | "Path2D", _) => ("points", 2, flag(tree, node, "closed", false), true),
        (_, "polygon") if own_shape(tree, node) => ("polygon", 3, true, true),
        (_, "lines") if own_shape(tree, node) => ("segments", 2, false, false),
        _ => return None,
    };
    let points = orbe_collision::points(tree, node, key);
    (!points.is_empty() && points.len() <= MAX_POINTS).then_some(List {
        key,
        points,
        least,
        closed,
        loose,
    })
}

/// Whether `node` has a collision shape in its own properties.
fn own_shape(tree: &SceneTree, node: Handle<Node>) -> bool {
    let Some(kind) = tree.node(node).map(Node::kind) else {
        return false;
    };
    is_shape(kind)
        || kind == "ShapeCast2D"
        || (has_shapes(kind) && sources(tree, node).first() == Some(&node))
}

/// The grips of `node` and where they are in its own space.
pub fn grips(tree: &SceneTree, node: Handle<Node>) -> Vec<(Grip, Vec2)> {
    let Some(kind) = tree.node(node).map(Node::kind) else {
        return Vec::new();
    };
    let number =
        |key: &str, default: f32| orbe_collision::number(tree, node, key).unwrap_or(default);
    let mut out = Vec::new();
    match kind {
        "RayCast2D" | "ShapeCast2D" => {
            let to = orbe_collision::vector(tree, node, "target_position");
            out.push((
                Grip::Place("target_position"),
                to.unwrap_or(Vec2::new(0.0, 50.0)),
            ));
        }
        "DampedSpringJoint2D" | "GrooveJoint2D" => {
            out.push((Grip::Length, Vec2::new(0.0, number("length", 50.0))));
        }
        _ => {}
    }
    if let Some(bends) = Bends::of(tree, node) {
        let flat = |p: Vec3| Vec2::new(p.x, p.y);
        let points = bends.points();
        out.extend((0..).map(Grip::Point).zip(points.iter().map(|p| flat(*p))));
        let poles = bends.poles().into_iter();
        out.extend(poles.map(|(pole, at)| (Grip::Handle(pole), flat(at))));
        if points.len() < MAX_POINTS {
            let closed = flag(tree, node, "closed", false);
            let stretches = points.len() - usize::from(!closed);
            out.extend((0..stretches).map(|i| (Grip::Insert(i), flat(bends.middle(i)))));
        }
        return out;
    }
    if let Some(list) = list(tree, node) {
        let count = list.points.len();
        let place = list.points.iter().enumerate();
        out.extend(place.map(|(i, p)| (Grip::Point(i), *p)));
        if list.loose && count < MAX_POINTS {
            let next = list.points.iter().skip(1).chain(list.points.first());
            let edges = if list.closed { count } else { count - 1 };
            for (i, (a, b)) in list.points.iter().zip(next).take(edges).enumerate() {
                out.push((Grip::Insert(i), (*a + *b) * 0.5));
            }
        }
        return out;
    }
    if !own_shape(tree, node) {
        return out;
    }
    match figure(tree, node) {
        Figure::Circle { radius } => out.push((Grip::Radius, Vec2::new(radius, 0.0))),
        Figure::Box { half } => out.extend(
            [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .map(|(x, y)| (Grip::Corner, Vec2::new(half.x * x, half.y * y))),
        ),
        Figure::Capsule { b, radius, .. } => {
            out.push((Grip::Radius, Vec2::new(radius, 0.0)));
            out.push((Grip::Height, Vec2::new(0.0, b.y + radius)));
        }
        Figure::Lines(lines) => {
            if let [(a, b)] = lines.as_slice() {
                out.push((Grip::Place("a"), *a));
                out.push((Grip::Place("b"), *b));
            }
        }
        Figure::Boundary { normal, distance } => {
            let at = normal * distance;
            out.push((Grip::Distance, at));
            out.push((Grip::Normal, at + normal * WAY));
        }
        Figure::Polygon(_) => {}
    }
    out
}

/// A drag of one grip.
#[derive(Clone, Debug)]
pub struct Drag {
    grip: Grip,
    /// From the world to the node's own space.
    back: Transform2D,
    /// From the node's own space to its parent's.
    local: Transform2D,
    /// The corner across from the one being dragged.
    across: Vec2,
    key: &'static str,
    points: Vec<Vec2>,
    /// The line whose points and handles are moved, and what the handle across does.
    bends: Option<(Bends, Mate)>,
    normal: Vec2,
    distance: f32,
}

/// Values for properties of the node, by name.
pub type Values = Vec<(&'static str, Variant)>;

fn stored(points: &[Vec2]) -> Variant {
    Variant::Array(points.iter().copied().map(Variant::Vec2).collect())
}

fn float(n: f32) -> Variant {
    Variant::Float(f64::from(n))
}

impl Drag {
    /// Starts dragging `grip` of `node` with the pointer at `pointer`, in the world.
    pub fn begin(grip: Grip, tree: &SceneTree, node: Handle<Node>, pointer: Vec2) -> Option<Drag> {
        let back = orbe_render::world_transform(tree, node).inverse()?;
        let at = back.apply(pointer);
        if !at.is_finite() {
            return None;
        }
        let across = grips(tree, node)
            .into_iter()
            .filter(|(g, _)| *g == Grip::Corner)
            .map(|(_, p)| p)
            .max_by(|a, b| (*a - at).length().total_cmp(&(*b - at).length()))
            .unwrap_or(Vec2::ZERO);
        let (grip, bends) = match Bends::of(tree, node) {
            Some(bends) => bent(grip, bends),
            None => (grip, None),
        };
        let (key, mut points) = match (grip, list(tree, node)) {
            _ if bends.is_some() => ("", Vec::new()),
            (Grip::Handle(_), _) => return None,
            (Grip::Point(_) | Grip::Insert(_), Some(l)) => (l.key, l.points),
            (Grip::Point(_) | Grip::Insert(_), None) => return None,
            _ => ("", Vec::new()),
        };
        let grip = match grip {
            Grip::Insert(i) if i < points.len() => {
                points.insert(i + 1, at);
                Grip::Point(i + 1)
            }
            other => other,
        };
        let (normal, distance) = match figure(tree, node) {
            Figure::Boundary { normal, distance } => (normal, distance),
            _ => (Vec2::new(0.0, -1.0), 0.0),
        };
        Some(Drag {
            grip,
            back,
            local: local_transform(tree, node),
            across,
            key,
            points,
            bends,
            normal,
            distance,
        })
    }

    /// The values to set with the pointer now at `pointer`, in the world. Empty when it gives none.
    pub fn update(&mut self, pointer: Vec2) -> Values {
        let at = self.back.apply(pointer);
        if !at.is_finite() {
            return Vec::new();
        }
        if let Some((bends, mate)) = self.bends.as_mut() {
            let at = Vec3::new(at.x, at.y, 0.0);
            match self.grip {
                Grip::Point(i) => bends.place(i, at),
                Grip::Handle(pole) => bends.pull(pole, at, *mate),
                _ => return Vec::new(),
            }
            return bends.values();
        }
        match self.grip {
            Grip::Corner => {
                let by = at - self.across;
                // A corner taken past the other one turns the box inside out, not negative.
                let far = |d: f32| if d < 0.0 { d.min(-LEAST) } else { d.max(LEAST) };
                let by = Vec2::new(far(by.x), far(by.y));
                let centre = self.local.apply(self.across + by * 0.5);
                vec![
                    ("size", Variant::Vec2(Vec2::new(by.x.abs(), by.y.abs()))),
                    ("position", Variant::Vec2(centre)),
                ]
            }
            Grip::Radius => vec![("radius", float(at.x.abs().max(LEAST)))],
            Grip::Height => vec![("height", float((at.y.abs() * 2.0).max(LEAST)))],
            Grip::Length => vec![("length", float(at.y.max(LEAST)))],
            Grip::Place(key) => vec![(key, Variant::Vec2(at))],
            Grip::Distance => vec![("distance", float(at.dot(self.normal)))],
            Grip::Normal => match (at - self.normal * self.distance).normalized() {
                Some(way) => vec![("normal", Variant::Vec2(way))],
                None => Vec::new(),
            },
            Grip::Point(i) => {
                let Some(p) = self.points.get_mut(i) else {
                    return Vec::new();
                };
                *p = at;
                vec![(self.key, stored(&self.points))]
            }
            Grip::Insert(_) | Grip::Handle(_) => Vec::new(),
        }
    }
}

/// The grip a drag of `grip` goes on with and the line as it is then: a point is added first
/// where there was none.
fn bent(grip: Grip, mut bends: Bends) -> (Grip, Option<(Bends, Mate)>) {
    let (grip, mate) = match grip {
        Grip::Insert(i) => {
            bends.insert(i);
            (Grip::Point(i + 1), Mate::Stays)
        }
        Grip::Handle(pole) => {
            let mut pole = pole;
            // The last point of an open line has only the one it comes in by.
            pole.leaves = pole.leaves && bends.out_of(pole.point).leaves;
            (Grip::Handle(pole), bends.mate(pole))
        }
        Grip::Point(i) => (Grip::Point(i), Mate::Stays),
        other => return (other, None),
    };
    (grip, Some((bends, mate)))
}

/// What `node` is without its point `i`; `None` when it would be left with too few.
pub fn without(tree: &SceneTree, node: Handle<Node>, i: usize) -> Option<Values> {
    if let Some(mut bends) = Bends::of(tree, node) {
        return bends.remove(i).then(|| bends.values());
    }
    let mut l = list(tree, node)?;
    if !l.loose || l.points.len() <= l.least || i >= l.points.len() {
        return None;
    }
    l.points.remove(i);
    Some(vec![(l.key, stored(&l.points))])
}

/// The lines of the selected node, in the world, when it is more than a box around what it draws.
pub fn strokes(tree: &SceneTree, node: Handle<Node>) -> Vec<(Vec<Vec2>, bool)> {
    if let Some(guide) = orbe_render::guide(tree, node) {
        return guide.lines().to_vec();
    }
    match list(tree, node) {
        Some(l) => {
            let world = orbe_render::world_transform(tree, node);
            let line = orbe_collision::route::flat(tree, node);
            let points = if line.is_empty() { &l.points } else { &line };
            let points = points.iter().map(|p| world.apply(*p)).collect();
            vec![(points, l.closed)]
        }
        None => Vec::new(),
    }
}

/// What a new node of `kind` starts with, so that there is something to see and hold.
pub fn fresh(kind: &str) -> Option<(&'static str, Variant)> {
    let square = [(-32.0, -32.0), (32.0, -32.0), (32.0, 32.0), (-32.0, 32.0)];
    let square = square.map(|(x, y)| Vec2::new(x, y));
    match kind {
        "Polygon2D" | "CollisionPolygon2D" | "LightOccluder2D" => {
            Some(("polygon", stored(&square)))
        }
        "Line2D" | "Path2D" => Some((
            "points",
            stored(&[Vec2::new(-48.0, 0.0), Vec2::new(48.0, 0.0)]),
        )),
        _ => None,
    }
}

/// What else changes when the shape of `node` becomes `shape`: one made of points starts as the
/// outline it had.
pub fn reshaped(
    tree: &SceneTree,
    node: Handle<Node>,
    shape: &str,
) -> Option<(&'static str, Variant)> {
    let key = match shape {
        "polygon" => "polygon",
        "lines" => "segments",
        _ => return None,
    };
    if tree.property(node, key).is_some() {
        return None;
    }
    let outline = match figure(tree, node) {
        // Few enough points to take hold of.
        Figure::Circle { radius } => (0..8)
            .map(|i| Vec2::new(radius, 0.0).rotated(std::f32::consts::TAU * i as f32 / 8.0))
            .collect(),
        Figure::Capsule { a, b, radius } => {
            let r = Vec2::new(radius, 0.0);
            let turn = std::f32::consts::FRAC_PI_4;
            let around = |c: Vec2, from: usize| {
                (from..from + 5).map(move |i| c + r.rotated(turn * i as f32))
            };
            around(b, 0).chain(around(a, 4)).collect()
        }
        Figure::Polygon(p) => p,
        other => other
            .outline()
            .into_iter()
            .find(|(_, closed)| *closed)
            .map(|(p, _)| p)
            .unwrap_or_default(),
    };
    if outline.len() < 3 {
        return fresh("Polygon2D").map(|(_, square)| (key, square));
    }
    if key == "polygon" {
        return Some((key, stored(&outline)));
    }
    let next = outline.iter().skip(1).chain(outline.first());
    let pairs: Vec<Vec2> = outline
        .iter()
        .zip(next)
        .flat_map(|(a, b)| [*a, *b])
        .collect();
    Some((key, stored(&pairs)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    fn with(kind: &str, set: &[(&str, Variant)]) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        t.set_property(root, "scale", Variant::Vec2(v(2.0, 2.0)))
            .unwrap();
        let n = t.add_child(root, "N", kind).unwrap();
        t.set_property(n, "position", Variant::Vec2(v(10.0, 10.0)))
            .unwrap();
        for (k, value) in set {
            t.set_property(n, k, value.clone()).unwrap();
        }
        (t, n)
    }

    fn text(s: &str) -> Variant {
        Variant::Str(s.into())
    }

    #[test]
    fn a_corner_moves_and_the_one_across_stays() {
        let (t, n) = with(
            "CollisionShape2D",
            &[("size", Variant::Vec2(v(20.0, 20.0)))],
        );
        // The box goes from (0, 0) to (20, 20) in its parent, drawn twice as large.
        let mut d = Drag::begin(Grip::Corner, &t, n, v(40.0, 40.0)).unwrap();
        assert_eq!(
            d.update(v(80.0, 60.0)),
            [
                ("size", Variant::Vec2(v(40.0, 30.0))),
                ("position", Variant::Vec2(v(20.0, 15.0)))
            ]
        );
        // Past the other corner it turns over.
        assert_eq!(
            d.update(v(-20.0, 40.0)),
            [
                ("size", Variant::Vec2(v(10.0, 20.0))),
                ("position", Variant::Vec2(v(-5.0, 10.0)))
            ]
        );
        assert!(d.update(v(f32::NAN, 0.0)).is_empty());
    }

    #[test]
    fn round_shapes_joints_and_rays_have_their_measures() {
        let round = |shape: &str, grip: Grip, to: Vec2| {
            let (t, n) = with("CollisionShape2D", &[("shape", text(shape))]);
            assert!(grips(&t, n).iter().any(|(g, _)| *g == grip), "{shape}");
            let mut d = Drag::begin(grip, &t, n, v(50.0, 50.0)).unwrap();
            d.update(to)
        };
        let far = v(80.0, 100.0);
        assert_eq!(
            round("circle", Grip::Radius, far),
            [("radius", float(30.0))]
        );
        assert_eq!(
            round("capsule", Grip::Radius, far),
            [("radius", float(30.0))]
        );
        assert_eq!(
            round("capsule", Grip::Height, far),
            [("height", float(80.0))]
        );
        assert_eq!(
            round("segment", Grip::Place("b"), far),
            [("b", Variant::Vec2(v(30.0, 40.0)))]
        );
        assert_eq!(
            round("boundary", Grip::Distance, v(20.0, 0.0)),
            [("distance", float(10.0))]
        );
        assert_eq!(
            round("boundary", Grip::Normal, v(80.0, 20.0)),
            [("normal", Variant::Vec2(v(1.0, 0.0)))]
        );
        let (t, n) = with("GrooveJoint2D", &[]);
        assert_eq!(grips(&t, n), [(Grip::Length, v(0.0, 50.0))]);
        let mut d = Drag::begin(Grip::Length, &t, n, far).unwrap();
        assert_eq!(d.update(far), [("length", float(40.0))]);
        let (t, n) = with("RayCast2D", &[]);
        let key = "target_position";
        let mut d = Drag::begin(Grip::Place(key), &t, n, far).unwrap();
        assert_eq!(d.update(far), [(key, Variant::Vec2(v(30.0, 40.0)))]);
    }

    #[test]
    fn points_move_come_and_go() {
        let (key, square) = fresh("Polygon2D").unwrap();
        let (mut t, n) = with("Polygon2D", &[(key, square)]);
        assert_eq!(grips(&t, n).len(), 8);
        let mut d = Drag::begin(Grip::Insert(3), &t, n, v(-44.0, 20.0)).unwrap();
        let got = d.update(v(-60.0, 20.0));
        let [(_, Variant::Array(five))] = got.as_slice() else {
            panic!("{got:?}");
        };
        assert_eq!(five.last(), Some(&Variant::Vec2(v(-40.0, 0.0))));
        assert_eq!(five.len(), 5);
        t.set_property(n, "polygon", Variant::Array(five.clone()))
            .unwrap();
        for left in [4, 3] {
            let (key, less) = without(&t, n, 0).unwrap().swap_remove(0);
            assert!(matches!(&less, Variant::Array(a) if a.len() == left));
            t.set_property(n, key, less).unwrap();
        }
        assert_eq!(without(&t, n, 0), None);
        assert_eq!(without(&t, n, 99), None);
    }

    #[test]
    fn an_open_line_has_no_edge_back_to_its_start() {
        let (key, line) = fresh("Line2D").unwrap();
        let (mut t, n) = with("Line2D", &[(key, line)]);
        assert_eq!(grips(&t, n).len(), 3);
        t.set_property(n, "closed", Variant::Bool(true)).unwrap();
        assert_eq!(grips(&t, n).len(), 4);
        assert_eq!(strokes(&t, n).len(), 1);
    }

    #[test]
    fn a_shape_made_of_points_starts_as_what_it_was() {
        for (from, polygon, lines) in [("box", 4, 8), ("circle", 8, 16), ("capsule", 10, 20)] {
            let (t, n) = with("CollisionShape2D", &[("shape", text(from))]);
            for (to, count) in [("polygon", polygon), ("lines", lines)] {
                let (_, value) = reshaped(&t, n, to).unwrap();
                assert!(
                    matches!(&value, Variant::Array(a) if a.len() == count),
                    "{from} to {to}: {value:?}"
                );
            }
        }
        let (t, n) = with("CollisionShape2D", &[("shape", text("boundary"))]);
        assert!(reshaped(&t, n, "polygon").is_some());
        assert!(reshaped(&t, n, "circle").is_none());
    }

    #[test]
    fn a_body_with_shapes_of_its_own_has_no_grips() {
        let (mut t, n) = with("RigidBody2D", &[]);
        assert_eq!(grips(&t, n).len(), 4);
        t.add_child(n, "Shape", "CollisionShape2D").unwrap();
        assert!(grips(&t, n).is_empty());
    }
}
