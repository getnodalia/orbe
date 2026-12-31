// SPDX-License-Identifier: MIT
//! Shapes that never move, laid out so that thousands of small balls can ask what is in their way.
//!
//! The answers are simpler than those of a [`crate::World`]: a ball sees a solid with flat sides
//! as if those sides were moved out by its radius, corners included, and the triangles of a surface
//! as if they ended square at their edges.

use crate::hull::Hull;
use crate::shape::{around, joined, Bounds, Core, Piece, NOWHERE};
use orbe_math::{Quat, Vec3};
use std::sync::Arc;

/// Things that are looked at one by one instead of being split further.
const LEAF: usize = 4;
/// Most things that are kept in one [`Form`] and in one [`Still`].
const MOST: usize = 1_000_000;
/// The least radius of a ball, so that one that rests on a surface is not behind it.
const THIN: f32 = 1.0e-3;

/// What a small ball met on its way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bump {
    /// Where its middle was when they touched, or where it is out of what it was in.
    pub at: Vec3,
    /// How much of the way was free, from 0 to 1.
    pub fraction: f32,
    /// Unit vector out of what it met.
    pub normal: Vec3,
}

/// Boxes inside boxes around numbered things.
#[derive(Clone, Debug, Default)]
struct Sorted {
    nodes: Vec<Node>,
}

#[derive(Clone, Copy, Debug)]
struct Node {
    bounds: Bounds,
    /// The first thing, or the second of the two nodes inside; the first one comes right after.
    from: usize,
    /// How many things; none when there are nodes inside.
    count: usize,
}

/// The way a ball goes, ready to be held against boxes.
struct Way {
    from: Vec3,
    /// One over its length along each axis.
    over: Vec3,
    radius: f32,
    /// The box around all of it.
    all: Bounds,
    long: f32,
}

impl Way {
    fn new(from: Vec3, way: Vec3, radius: f32) -> Way {
        Way {
            from,
            over: Vec3::new(1.0 / way.x, 1.0 / way.y, 1.0 / way.z),
            radius,
            all: {
                let (lo, hi) = around([from, from + way]);
                let r = Vec3::new(radius, radius, radius);
                (lo - r, hi + r)
            },
            long: way.x.abs().max(way.y.abs()).max(way.z.abs()),
        }
    }

    /// Whether the ball may come across a box before `far` of its way.
    fn crosses(&self, (lo, hi): &Bounds, far: f32) -> bool {
        let (from, to) = &self.all;
        let apart = (from.x > hi.x)
            | (from.y > hi.y)
            | (from.z > hi.z)
            | (to.x < lo.x)
            | (to.y < lo.y)
            | (to.z < lo.z);
        // For a way shorter than the box a closer look is not worth it.
        !apart && (self.long < hi.x - lo.x || self.comes_across(lo, hi, far))
    }

    fn comes_across(&self, lo: &Vec3, hi: &Vec3, far: f32) -> bool {
        let axis = |from: f32, over: f32, lo: f32, hi: f32| {
            let (lo, hi) = (lo - self.radius, hi + self.radius);
            if over.is_infinite() {
                // It does not move along this axis.
                return if from >= lo && from <= hi {
                    (0.0, 1.0)
                } else {
                    (1.0, 0.0)
                };
            }
            let (a, b) = ((lo - from) * over, (hi - from) * over);
            (a.min(b), a.max(b))
        };
        let x = axis(self.from.x, self.over.x, lo.x, hi.x);
        let y = axis(self.from.y, self.over.y, lo.y, hi.y);
        let z = axis(self.from.z, self.over.z, lo.z, hi.z);
        x.0.max(y.0).max(z.0).max(0.0) <= x.1.min(y.1).min(z.1).min(far)
    }
}

impl Sorted {
    /// Puts the things in the order they are looked at in, so that neighbours lie together.
    fn new<T>(things: Vec<(T, Bounds)>) -> (Sorted, Vec<T>) {
        let (things, bounds): (Vec<T>, Vec<Bounds>) = things.into_iter().unzip();
        let mut all: Vec<(usize, Bounds)> = bounds.into_iter().enumerate().collect();
        let mut nodes = Vec::with_capacity(all.len() / 2 + 1);
        if !all.is_empty() {
            split(&mut all, 0, &mut nodes);
        }
        let mut things: Vec<Option<T>> = things.into_iter().map(Some).collect();
        let take = |(i, _): (usize, Bounds)| things.get_mut(i).and_then(Option::take);
        (Sorted { nodes }, all.into_iter().filter_map(take).collect())
    }

    /// Shows `look` what the way comes across. It says how much of the way still matters.
    fn along(&self, way: &Way, mut far: f32, mut look: impl FnMut(usize) -> f32) {
        // As deep as there are digits in the number of things, twice over.
        let mut open = [0_usize; 64];
        let mut left = usize::from(!self.nodes.is_empty());
        while let Some(i) = left.checked_sub(1).and_then(|top| open.get(top).copied()) {
            left -= 1;
            let Some(node) = self.nodes.get(i).filter(|n| way.crosses(&n.bounds, far)) else {
                continue;
            };
            if node.count == 0 {
                for next in [node.from, i + 1] {
                    if let Some(slot) = open.get_mut(left) {
                        *slot = next;
                        left += 1;
                    }
                }
                continue;
            }
            for i in node.from..node.from + node.count {
                far = look(i);
            }
        }
    }
}

fn split(all: &mut [(usize, Bounds)], from: usize, nodes: &mut Vec<Node>) {
    let bounds = all.iter().fold(NOWHERE, |b, (_, own)| joined(b, *own));
    let (place, count) = (nodes.len(), all.len());
    nodes.push(Node {
        bounds,
        from,
        count,
    });
    if count <= LEAF {
        return;
    }
    let size = bounds.1 - bounds.0;
    let along = move |(_, (lo, hi)): &(usize, Bounds)| {
        let sum = *lo + *hi;
        if size.x >= size.y && size.x >= size.z {
            sum.x
        } else if size.y >= size.z {
            sum.y
        } else {
            sum.z
        }
    };
    let half = count / 2;
    all.select_nth_unstable_by(half, |a, b| along(a).total_cmp(&along(b)));
    let (first, second) = all.split_at_mut(half);
    split(first, from, nodes);
    let other = nodes.len();
    split(second, from + half, nodes);
    if let Some(n) = nodes.get_mut(place) {
        (n.from, n.count) = (other, 0);
    }
}

/// One convex part, where it stands in its form.
#[derive(Clone, Debug)]
enum Part {
    /// All that is within a radius of a line, or of a point.
    Rod(Vec3, Vec3, f32),
    /// All that is behind these planes, moved out by a radius.
    Block(Vec<(Vec3, f32)>, f32),
    /// A triangle and its normal, and whether it stops what is behind it.
    Face([Vec3; 3], Vec3, bool),
}

/// The free share of the way, and the normal of what ends it. A share below nothing is how deep
/// the ball already is.
type Met = (f32, Vec3);

fn plane(n: Vec3, offset: f32, from: Vec3, to: Vec3, r: f32) -> Option<Met> {
    let (a, b) = (from.dot(n) - offset - r, to.dot(n) - offset - r);
    if a < 0.0 {
        return Some((a, n));
    }
    (b < 0.0).then_some((a / (a - b), n))
}

fn block(planes: &[(Vec3, f32)], from: Vec3, to: Vec3, r: f32) -> Option<Met> {
    let (mut enters, mut leaves) = ((f32::NEG_INFINITY, Vec3::Y), 1.0_f32);
    let mut nearest = (f32::NEG_INFINITY, Vec3::Y);
    for (n, offset) in planes {
        let (a, b) = (from.dot(*n) - offset - r, to.dot(*n) - offset - r);
        if a >= 0.0 && b >= 0.0 {
            return None;
        }
        if a > nearest.0 {
            nearest = (a, *n);
        }
        let t = a / (a - b);
        if a >= 0.0 && t > enters.0 {
            enters = (t, *n);
        } else if a < 0.0 && b >= 0.0 {
            leaves = leaves.min(t);
        }
    }
    if nearest.0 < 0.0 {
        return Some(nearest);
    }
    (enters.0 <= leaves).then_some(enters)
}

/// The nearest point to `p` on the line from `a` to `b`.
fn on_line(a: Vec3, b: Vec3, p: Vec3) -> Vec3 {
    let along = b - a;
    let long = along.dot(along);
    if long <= 0.0 {
        return a;
    }
    a + along * ((p - a).dot(along) / long).clamp(0.0, 1.0)
}

fn rod(a: Vec3, b: Vec3, from: Vec3, to: Vec3, r: f32) -> Option<Met> {
    let way = to - from;
    let long = way.length();
    let mut t = 0.0;
    // It goes as far as it is sure to be free, again and again, until it is there.
    for step in 0..32 {
        let p = from + way * t;
        let gap = p - on_line(a, b, p);
        let free = gap.length() - r;
        let out = gap.normalized().unwrap_or(Vec3::Y);
        if step == 0 && free < 0.0 {
            return Some((free, out));
        }
        if way.dot(out) >= 0.0 || long <= 0.0 {
            return None;
        }
        if free <= r * 1.0e-3 + 1.0e-6 {
            return Some((t, out));
        }
        t += free / long;
        if t > 1.0 {
            return None;
        }
    }
    None
}

fn face(
    corners: &[Vec3; 3],
    normal: Vec3,
    both: bool,
    from: Vec3,
    to: Vec3,
    r: f32,
) -> Option<Met> {
    let [a, b, c] = *corners;
    let (mut n, mut before) = (normal, (from - a).dot(normal));
    if before < 0.0 {
        if !both {
            return None;
        }
        (n, before) = (-n, -before);
    }
    let after = (to - a).dot(n);
    if after >= before || after >= r {
        return None;
    }
    let inside = |p: Vec3| {
        [(a, b), (b, c), (c, a)].into_iter().all(|(p1, p2)| {
            let side = (p2 - p1).cross(p - p1).dot(normal);
            side >= -1.0e-4 * (p2 - p1).dot(p2 - p1)
        })
    };
    let at = |height: f32| from + (to - from) * ((before - height) / (before - after));
    if before < r {
        return inside(from).then_some((before - r, n));
    }
    // Where it touches, or where its middle goes through: between two faces that meet in an edge
    // it touches neither.
    let touches = inside(at(r)) || (after < 0.0 && inside(at(0.0)));
    touches.then_some(((before - r) / (before - after), n))
}

impl Part {
    fn meet(&self, from: Vec3, to: Vec3, r: f32) -> Option<Met> {
        match self {
            Part::Rod(a, b, own) => rod(*a, *b, from, to, own + r),
            Part::Block(planes, own) => block(planes, from, to, own + r),
            Part::Face(corners, normal, both) => face(corners, *normal, *both, from, to, r),
        }
    }

    fn bounds(&self, hull: Option<&Hull>, to: impl Fn(Vec3) -> Vec3) -> Bounds {
        let (corners, r) = match self {
            Part::Rod(a, b, r) => (around([*a, *b]), *r),
            Part::Face(corners, ..) => (around(*corners), 0.0),
            Part::Block(_, r) => {
                let corners = hull.map(|h| h.corners().iter().map(|p| to(*p)));
                (around(corners.into_iter().flatten()), *r)
            }
        };
        let r = Vec3::new(r, r, r);
        (corners.0 - r, corners.1 + r)
    }
}

/// The pieces of a body, sorted. It takes a while to make for a large surface, and can be kept and
/// placed again and again.
#[derive(Clone, Debug, Default)]
pub struct Form {
    parts: Vec<Part>,
    sorted: Sorted,
    /// Planes without end.
    floors: Vec<(Vec3, f32)>,
}

impl Form {
    /// The form of a body made of these pieces.
    pub fn new(pieces: &[Piece]) -> Form {
        let mut form = Form::default();
        let mut parts = Vec::new();
        for piece in pieces {
            let (turn, offset) = (piece.rotation(), piece.offset());
            let to = |p: Vec3| offset + turn.rotate(p);
            let mut keep = |part: Part, hull: Option<&Hull>| {
                if parts.len() < MOST {
                    let bounds = part.bounds(hull, to);
                    parts.push((part, bounds));
                }
            };
            match piece.core() {
                Core::Round(hull, r) if hull.flat || hull.faces.is_empty() => {
                    let mut ends = hull.corners().iter().map(|p| to(*p));
                    if let Some(a) = ends.next() {
                        keep(Part::Rod(a, ends.next().unwrap_or(a), *r), None);
                    }
                }
                Core::Round(hull, r) => {
                    let planes = hull.faces.iter().filter_map(|f| {
                        let n = turn.rotate(f.normal);
                        let corner = f.around.first().and_then(|i| hull.corners().get(*i))?;
                        Some((n, to(*corner).dot(n)))
                    });
                    keep(Part::Block(planes.collect(), *r), Some(hull));
                }
                Core::Floor(n, far) => {
                    let n = turn.rotate(*n);
                    form.floors.push((n, far + offset.dot(n)));
                }
                Core::Mesh(mesh) => {
                    for t in mesh.all() {
                        let corners = t.corners.map(to);
                        keep(
                            Part::Face(corners, turn.rotate(t.normal), mesh.both()),
                            None,
                        );
                    }
                }
            }
        }
        (form.sorted, form.parts) = Sorted::new(parts);
        form
    }

    /// Whether there is nothing.
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.floors.is_empty()
    }

    fn bounds(&self) -> Bounds {
        self.sorted.nodes.first().map_or(NOWHERE, |n| n.bounds)
    }

    fn meet(&self, from: Vec3, to: Vec3, r: f32, far: f32) -> Option<Met> {
        let mut best: Option<Met> = None;
        let better =
            |met: Met, best: &Option<Met>| met.0 <= far && best.is_none_or(|b: Met| met.0 < b.0);
        for (n, offset) in &self.floors {
            if let Some(met) = plane(*n, *offset, from, to, r).filter(|m| better(*m, &best)) {
                best = Some(met);
            }
        }
        let way = Way::new(from, to - from, r);
        let start = best.map_or(far, |b| b.0.max(0.0));
        self.sorted.along(&way, start, |i| {
            let met = self.parts.get(i).and_then(|p| p.meet(from, to, r));
            if let Some(met) = met.filter(|m| better(*m, &best)) {
                best = Some(met);
            }
            best.map_or(far, |b| b.0.max(0.0))
        });
        best
    }
}

/// Bodies that stay where they are.
#[derive(Clone, Debug, Default)]
pub struct Still {
    forms: Vec<(Arc<Form>, Vec3, Quat)>,
    /// The places in `forms` of those that end somewhere, in the order they are looked at in.
    ended: Vec<u32>,
    sorted: Sorted,
    endless: Vec<u32>,
}

impl Still {
    /// These bodies, each at a place and turned; those whose numbers are not usable are left out.
    pub fn new(forms: impl IntoIterator<Item = (Arc<Form>, Vec3, Quat)>) -> Still {
        let mut still = Still::default();
        let mut ended = Vec::new();
        for (form, at, turn) in forms.into_iter().take(MOST) {
            let Some(turn) = turn.normalized().filter(|_| at.is_finite()) else {
                continue;
            };
            if form.is_empty() {
                continue;
            }
            let place = still.forms.len() as u32;
            if form.floors.is_empty() {
                let bounds = crate::shape::carried(form.bounds(), |p| at + turn.rotate(p));
                ended.push((place, bounds));
            } else {
                still.endless.push(place);
            }
            still.forms.push((form, at, turn));
        }
        (still.sorted, still.ended) = Sorted::new(ended);
        still
    }

    /// Whether there is nothing.
    pub fn is_empty(&self) -> bool {
        self.forms.is_empty()
    }

    /// The first thing a ball of `radius` meets on its way from `from` to `to`, or what it is
    /// deepest in when it already is in something. One that leaves what it touches meets nothing.
    pub fn bump(&self, from: Vec3, to: Vec3, radius: f32) -> Option<Bump> {
        let r = radius.max(THIN);
        if !(from.is_finite() && to.is_finite() && radius.is_finite()) {
            return None;
        }
        let mut best: Option<Met> = None;
        let mut look = |place: Option<&u32>| {
            let far = best.map_or(1.0, |b| b.0.max(0.0));
            if let Some((form, at, turn)) = place.and_then(|i| self.forms.get(*i as usize)) {
                let back = turn.conjugate();
                let own = |p: Vec3| back.rotate(p - *at);
                let met = form.meet(own(from), own(to), r, far);
                if let Some((t, n)) = met.filter(|m| best.is_none_or(|b| m.0 < b.0)) {
                    best = Some((t, turn.rotate(n)));
                }
            }
            best.map_or(1.0, |b| b.0.max(0.0))
        };
        let mut far = 1.0;
        for i in &self.endless {
            far = look(Some(i));
        }
        let way = Way::new(from, to - from, r);
        self.sorted.along(&way, far, |i| look(self.ended.get(i)));
        let (t, normal) = best?;
        Some(if t < 0.0 {
            // Out by the shortest way, and a hair more so that it is not in again by rounding.
            let hair = 1.0e-5 * (1.0 + from.length());
            Bump {
                at: from + normal * (hair - t),
                fraction: 0.0,
                normal,
            }
        } else {
            Bump {
                at: from + (to - from) * t,
                fraction: t,
                normal,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mesh, Shape};

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn one(shape: Shape) -> Arc<Form> {
        Arc::new(Form::new(&[Piece::new(shape).unwrap()]))
    }

    fn cube(half: f32) -> Arc<Form> {
        one(Shape::Box {
            half: v(half, half, half),
        })
    }

    fn at(form: Arc<Form>, place: Vec3) -> Still {
        Still::new([(form, place, Quat::IDENTITY)])
    }

    #[track_caller]
    fn near(b: Option<Bump>, place: Vec3, normal: Vec3) {
        let b = b.expect("it meets something");
        assert!((b.at - place).length() < 2e-3, "{b:?}");
        assert!((b.normal - normal).length() < 1e-2, "{b:?}");
    }

    #[test]
    fn every_shape_stops_a_ball_at_its_radius() {
        let half = 1.0;
        let shapes = [
            Shape::Sphere { radius: 1.0 },
            Shape::Box {
                half: v(1.0, 1.0, 1.0),
            },
            Shape::Capsule {
                radius: 0.5,
                half: 0.5,
            },
            Shape::Cylinder { radius: 1.0, half },
            Shape::Floor {
                normal: Vec3::Y,
                offset: 1.0,
            },
            Shape::Hull(Arc::new(
                Hull::new(&[
                    v(-1.0, 1.0, -1.0),
                    v(1.0, 1.0, -1.0),
                    v(0.0, 1.0, 1.0),
                    v(0.0, -1.0, 0.0),
                ])
                .unwrap(),
            )),
        ];
        for shape in shapes {
            let still = at(one(shape.clone()), v(5.0, 2.0, 0.0));
            // Far faster than they are thick, and it stops on top.
            let b = still.bump(v(5.0, 30.0, 0.0), v(5.0, -30.0, 0.0), 0.25);
            near(b, v(5.0, 3.25, 0.0), Vec3::Y);
            let b = b.unwrap();
            // It leaves freely, and slides along.
            assert_eq!(still.bump(b.at, b.at + Vec3::Y, 0.25), None, "{shape:?}");
            // One inside is taken out.
            let b = still.bump(v(5.0, 2.9, 0.0), v(5.0, 2.8, 0.0), 0.25);
            near(b, v(5.0, 3.25, 0.0), Vec3::Y);
        }
        let still = at(cube(1.0), Vec3::ZERO);
        assert_eq!(still.bump(v(3.0, 5.0, 0.0), v(3.0, -5.0, 0.0), 0.25), None);
        assert_eq!(still.bump(v(0.0, 5.0, 0.0), v(0.0, 2.0, 0.0), 0.25), None);
    }

    #[test]
    fn the_first_of_many_turned_bodies_is_met() {
        let quarter = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_4).unwrap();
        let row = (0..400).map(|i| (cube(0.5), v(i as f32 * 3.0, 0.0, 0.0), quarter));
        let still = Still::new(row);
        let b = still.bump(v(-9.0, 0.0, 0.0), v(2000.0, 0.0, 0.0), 0.1);
        let b = b.unwrap();
        // The edge of the first one, a little further out than it is.
        assert!(b.at.x > -0.9 && b.at.x < -0.7, "{b:?}");
        for i in 0..400 {
            let x = i as f32 * 3.0 + 0.2;
            let b = still.bump(v(x, 5.0, 0.0), v(x, -5.0, 0.0), 0.1).unwrap();
            assert!(
                (b.normal - v(1.0, 1.0, 0.0) * std::f32::consts::FRAC_1_SQRT_2).length() < 1e-3,
                "{b:?}"
            );
        }
        assert_eq!(still.bump(v(1.5, 5.0, 0.0), v(1.5, -5.0, 0.0), 0.1), None);
    }

    #[test]
    fn a_surface_has_no_gaps_and_lets_what_is_behind_go() {
        // Ups and downs, one unit apart.
        let heights: Vec<f32> = (0..400).map(|i| ((i * 7) % 5) as f32 * 0.4).collect();
        let hills = Mesh::heights(20, &heights).unwrap();
        let still = at(one(Shape::Mesh(Arc::new(hills))), Vec3::ZERO);
        for i in 0..2000 {
            let (x, z) = (
                (i as f32 * 0.618).fract() * 18.0 - 9.0,
                (i as f32 * 0.414).fract() * 18.0 - 9.0,
            );
            for r in [0.0, 0.05] {
                // In one long step, and in many.
                let b = still.bump(v(x, 9.0, z), v(x + 0.3, -9.0, z), r);
                assert!(b.is_some_and(|b| b.at.y > -0.01), "{x} {z} {b:?}");
                let mut p = v(x, 3.0, z);
                let stopped = (0..60).any(|_| {
                    let to = p - Vec3::Y * 0.1;
                    let met = still.bump(p, to, r).is_some();
                    p = to;
                    met
                });
                assert!(stopped, "{x} {z}");
            }
            assert_eq!(still.bump(v(x, -9.0, z), v(x, 9.0, z), 0.05), None);
        }
        let pane = [[v(-1.0, 0.0, -1.0), v(0.0, 0.0, 1.0), v(1.0, 0.0, -1.0)]];
        let pane = Mesh::new(&pane, true).unwrap();
        let still = at(one(Shape::Mesh(Arc::new(pane))), Vec3::ZERO);
        let b = still.bump(v(0.0, -2.0, 0.0), v(0.0, 2.0, 0.0), 0.1);
        near(b, v(0.0, -0.1, 0.0), -Vec3::Y);
    }

    #[test]
    fn nonsense_meets_nothing() {
        assert!(Still::new([]).is_empty());
        assert!(Form::new(&[]).is_empty());
        let still = Still::new([
            (cube(1.0), v(f32::NAN, 0.0, 0.0), Quat::IDENTITY),
            (cube(1.0), Vec3::ZERO, Quat::IDENTITY),
        ]);
        for bad in [f32::NAN, f32::INFINITY] {
            assert_eq!(still.bump(v(bad, 0.0, 0.0), Vec3::ZERO, 0.1), None);
            assert_eq!(still.bump(Vec3::X * 5.0, Vec3::ZERO, bad), None);
        }
        // One that stands still inside is taken out, and outside it meets nothing.
        assert!(still.bump(Vec3::ZERO, Vec3::ZERO, 0.1).is_some());
        assert_eq!(still.bump(Vec3::X * 5.0, Vec3::X * 5.0, 0.1), None);
    }
}
