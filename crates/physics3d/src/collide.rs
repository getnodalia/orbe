// SPDX-License-Identifier: MIT
//! Narrow-phase collision tests.

use crate::hull::across;
use crate::shape::Placed;
use crate::simplex::{closest, furthest};
use orbe_math::Vec3;

/// Most points one contact has.
const POINTS: usize = 4;
/// How much better a side of the second shape, or two edges, have to be to hold a contact.
const BETTER: f32 = 0.000_5;
/// Overlap this small is what nearly everything at rest has. A contact then takes the way out
/// through a face without trying each pair of edges, which could only be better by less than this.
const SHALLOW: f32 = 0.01;
/// Two directions with at least this cosine between them count as one.
const ALIKE: f32 = 0.999_9;

/// One contact point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Contact {
    /// World position of the contact.
    pub point: Vec3,
    /// How deep the shapes overlap there; positive when overlapping.
    pub depth: f32,
}

/// The contact between two shapes: a normal pointing from the first shape to the second and one to
/// four points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Manifold {
    /// Unit normal from the first shape to the second.
    pub normal: Vec3,
    points: [Contact; POINTS],
    count: usize,
}

impl Manifold {
    fn new(normal: Vec3, points: &[Contact]) -> Option<Manifold> {
        let mut own = [Contact::default(); POINTS];
        for (slot, c) in own.iter_mut().zip(points) {
            *slot = *c;
        }
        (!points.is_empty() && normal.is_finite()).then_some(Manifold {
            normal,
            points: own,
            count: points.len().min(POINTS),
        })
    }

    /// Two shapes that just reach each other at `point`.
    pub(crate) fn reached(normal: Vec3, point: Vec3) -> Option<Manifold> {
        Manifold::new(normal, &[Contact { point, depth: 0.0 }])
    }

    /// The contact points.
    pub fn contacts(&self) -> &[Contact] {
        self.points.get(..self.count).unwrap_or(&[])
    }

    /// How deep the deepest of them is.
    pub fn depth(&self) -> f32 {
        self.contacts().iter().map(|c| c.depth).fold(0.0, f32::max)
    }

    fn flipped(self) -> Manifold {
        Manifold {
            normal: -self.normal,
            ..self
        }
    }
}

/// How far apart two shapes are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    /// The distance between them; negative by how deep they overlap.
    pub distance: f32,
    /// Unit vector from the first shape to the second: the shortest way apart.
    pub normal: Vec3,
    /// The point of the first shape closest to the second.
    pub point: Vec3,
}

/// A side one shape has towards the other.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    /// This face of the first shape.
    First(usize),
    /// This face of the second.
    Second(usize),
    /// Two edges, or a corner.
    Neither,
}

/// How far apart the insides of two shapes are, without their radii.
#[derive(Clone, Copy, Debug)]
struct Probe {
    distance: f32,
    normal: Vec3,
    /// The point of the first one closest to the second.
    at: Vec3,
    side: Side,
}

/// Whether something behind a triangle only stopped from the front may not touch it.
fn behind(shape: &Placed, other: &Placed) -> bool {
    let front = shape.sheet.filter(|s| !s.both);
    let Some((n, at)) = front.and(shape.normals.first().zip(shape.points.first())) else {
        return false;
    };
    (other.middle() - *at).dot(*n) <= 0.0
}

/// The face of `a` that `b` is furthest outside of, and how far.
fn best_face(a: &Placed, b: &[Vec3]) -> Option<(f32, usize)> {
    let one_sided = a.sheet.is_some_and(|s| !s.both);
    let mut best: Option<(f32, usize)> = None;
    for (i, (n, f)) in a.normals.iter().zip(&a.hull.faces).enumerate() {
        if one_sided && i > 0 {
            break;
        }
        let from = f.around.first().and_then(|c| a.points.get(*c))?.dot(*n);
        let out = b.iter().map(|p| p.dot(*n)).fold(f32::INFINITY, f32::min) - from;
        if best.is_none_or(|(most, _)| out > most) {
            best = Some((out, i));
        }
    }
    best
}

/// Whether an edge of each solid can be where they are closest: their faces have to face each other
/// across it, which is when the arcs between the faces' normals cross on the unit sphere.
fn cross(a: (Vec3, Vec3), b: (Vec3, Vec3), along_a: Vec3, along_b: Vec3) -> bool {
    let (c, d) = (-b.0, -b.1);
    let (cba, dba) = (c.dot(along_a), d.dot(along_a));
    let (adc, bdc) = (a.0.dot(along_b), a.1.dot(along_b));
    cba * dba < 0.0 && adc * bdc < 0.0 && cba * bdc > 0.0
}

/// How far a shape goes along `n`, which is square to the edge through `at` between the faces
/// `beside` it. `None` when some other part of it goes further.
fn reach(of: &Placed, beside: Option<(Vec3, Vec3)>, at: Vec3, n: Vec3) -> Option<f32> {
    if of.hull.flat {
        let far = of.points.iter().map(|p| p.dot(n));
        return Some(far.fold(f32::NEG_INFINITY, f32::max));
    }
    let (x, y) = beside?;
    let turn = x.cross(y);
    let between = x.cross(n).dot(turn) >= 0.0 && n.cross(y).dot(turn) >= 0.0;
    (between && n.dot(x + y) > 0.0).then(|| at.dot(n))
}

/// The two edges that hold the shapes furthest apart: how far, and the way from `a` to `b`.
fn best_edges(a: &Placed, b: &Placed) -> Option<(f32, Vec3)> {
    let (centre_a, centre_b) = (a.middle(), b.middle());
    // A shape without an inside turns its edges every way.
    let flat = a.hull.flat || b.hull.flat;
    let mut best: Option<(f32, Vec3)> = None;
    let front = |of: &Placed| {
        let one = of.sheet.filter(|s| !s.both);
        one.and(of.normals.first().copied())
    };
    let (front_a, front_b) = (front(a), front(b));
    let mut consider = |out: f32, n: Vec3| {
        let backwards =
            front_a.is_some_and(|f| n.dot(f) <= 0.0) || front_b.is_some_and(|f| n.dot(f) >= 0.0);
        if !backwards && best.is_none_or(|(most, _)| out > most) {
            best = Some((out, n));
        }
    };
    let faces = |of: &Placed, l: usize, r: usize| {
        let (l, r) = (of.normals.get(l), of.normals.get(r));
        l.copied().zip(r.copied())
    };
    for e in &a.hull.edges {
        let (Some(p), Some(q)) = (a.points.get(e.a), a.points.get(e.b)) else {
            continue;
        };
        let along_a = *q - *p;
        let beside_a = faces(a, e.left, e.right);
        for f in &b.hull.edges {
            let (Some(r), Some(s)) = (b.points.get(f.a), b.points.get(f.b)) else {
                continue;
            };
            let along_b = *s - *r;
            if !flat {
                let Some((x, y)) = beside_a.zip(faces(b, f.left, f.right)) else {
                    continue;
                };
                if !cross(x, y, along_a, along_b) {
                    continue;
                }
            }
            let square = along_a.cross(along_b);
            // Edges side by side are what faces are for.
            if square.length_squared() <= along_a.length_squared() * along_b.length_squared() * 1e-6
            {
                continue;
            }
            let Some(n) = square.normalized() else {
                continue;
            };
            if flat {
                let beside_b = faces(b, f.left, f.right);
                for n in [n, -n] {
                    let most = reach(a, beside_a, *p, n);
                    if let Some((x, y)) = most.zip(reach(b, beside_b, *r, -n)) {
                        consider(-y - x, n);
                    }
                }
            } else {
                let n = if n.dot(*p - centre_a) < 0.0 { -n } else { n };
                consider((*r - *p).dot(n), n);
            }
        }
    }
    // Two lines that cross, or a line through a point, say nothing about which way is out.
    if best.is_none() && a.normals.is_empty() && b.normals.is_empty() {
        let n = (centre_b - centre_a).normalized().unwrap_or(Vec3::Y);
        best = Some((0.0, n));
    }
    best
}

/// Which face looks along `n`, if any does.
fn facing(of: &Placed, n: Vec3) -> Option<usize> {
    let alike = |m: &Vec3| m.dot(n) >= ALIKE;
    of.normals.iter().position(alike)
}

/// The insides of `a` and `b`, neither of them a floor. `None` when they are further apart than
/// `reach`, or one is behind a triangle that does not stop it. An overlap under `shallow` through a
/// face counts as the smallest there is.
fn probe(a: &Placed, b: &Placed, reach: f32, shallow: f32) -> Option<Probe> {
    if behind(a, b) || behind(b, a) {
        return None;
    }
    let (fa, fb) = (best_face(a, &b.points), best_face(b, &a.points));
    let mut best = match (fa, fb) {
        (Some((x, i)), Some((y, j))) => {
            // Prefer A's side unless B's is clearly better, so contacts do not flicker.
            if y > x + BETTER {
                Some((y, Side::Second(j)))
            } else {
                Some((x, Side::First(i)))
            }
        }
        (Some((x, i)), None) => Some((x, Side::First(i))),
        (None, Some((y, j))) => Some((y, Side::Second(j))),
        (None, None) => None,
    }
    .and_then(|(out, side)| {
        let n = match side {
            Side::First(i) => *a.normals.get(i)?,
            Side::Second(j) => -*b.normals.get(j)?,
            Side::Neither => return None,
        };
        Some((out, n, side))
    });
    if best.is_some_and(|(out, _, _)| out > reach) {
        return None;
    }
    // Shapes that are apart have the same distance whichever way it is looked for.
    let apart = closest(&a.points, &b.points);
    if let Some((p, q)) = apart {
        let long = (q - p).length();
        let least = best.map_or(0.0, |(out, _, _)| out);
        // The way between points this close is mostly rounding; what the faces say is better.
        let fine = 1e-4 + (p.length() + q.length()) * 1e-6;
        if long > fine.max(least * 0.99) || best.is_none() {
            let n = (q - p).normalized()?;
            let side = facing(a, n)
                .map(Side::First)
                .or_else(|| facing(b, -n).map(Side::Second));
            return (long <= reach).then_some(Probe {
                distance: long,
                normal: n,
                at: p,
                side: side.unwrap_or(Side::Neither),
            });
        }
    }
    let enough = best.is_some_and(|(out, _, _)| out > -shallow);
    if let Some((out, n)) = (!enough).then(|| best_edges(a, b)).flatten() {
        if best.is_none_or(|(most, _, _)| out > most + BETTER) {
            best = Some((out, n, Side::Neither));
        }
    }
    let (distance, normal, side) = best.filter(|b| b.0 <= reach)?;
    let at = match apart {
        Some((p, _)) => p,
        None => inmost(a, b, normal)?,
    };
    Some(Probe {
        distance,
        normal,
        at,
        side,
    })
}

/// A point of `a` that is deepest in `b` along `n`: in the middle of where its edge crosses the
/// other's, when that is what touches.
fn inmost(a: &Placed, b: &Placed, n: Vec3) -> Option<Vec3> {
    let (p, q) = (furthest(&a.points, n)?, furthest(&b.points, -n)?);
    // All points as far out as the furthest: one, the two of an edge, or a face.
    let rim = |of: &[Vec3], most: Vec3, way: Vec3| -> Vec<Vec3> {
        let near = |x: &&Vec3| (most - **x).dot(way) <= 1e-3;
        of.iter().filter(near).copied().collect()
    };
    let (own, other) = (rim(&a.points, p, n), rim(&b.points, q, -n));
    // Laid on one plane, the closest points are where they cross.
    let down = |x: &Vec3| *x - n * (*x - p).dot(n);
    let flat: Vec<Vec3> = other.iter().map(down).collect();
    let own: Vec<Vec3> = own.iter().map(down).collect();
    if let Some((x, _)) = closest(&own, &flat) {
        return Some(x);
    }
    match (own.as_slice(), flat.as_slice()) {
        ([x, y], [z, w]) => {
            let (u, v) = (*y - *x, *w - *z);
            let square = u.cross(v);
            let t = (*z - *x).cross(v).dot(square) / square.length_squared();
            Some(if t.is_finite() {
                *x + u * t.clamp(0.0, 1.0)
            } else {
                *x
            })
        }
        ([x], _) => Some(*x),
        (_, [x]) => Some(*x),
        _ => Some(p),
    }
}

/// How far apart two shapes are, and which way. `None` when a triangle does not stop what is behind
/// it, or both are floors.
pub fn gap(a: &Placed, b: &Placed) -> Option<Gap> {
    if let Some((n, offset)) = b.floor {
        let at = furthest(&a.points, -n)?;
        return Some(Gap {
            distance: at.dot(n) - offset - a.radius,
            normal: -n,
            point: at - n * a.radius,
        });
    }
    if a.floor.is_some() {
        let g = gap(b, a)?;
        return Some(Gap {
            distance: g.distance,
            normal: -g.normal,
            point: g.point + g.normal * g.distance,
        });
    }
    let g = probe(a, b, f32::INFINITY, 0.0)?;
    let distance = g.distance - a.radius - b.radius;
    distance.is_finite().then_some(Gap {
        distance,
        normal: g.normal,
        point: g.at + g.normal * a.radius,
    })
}

/// The contact between two shapes, or `None` when they do not overlap.
pub fn touch(a: &Placed, b: &Placed) -> Option<Manifold> {
    if b.floor.is_some() {
        return on_floor(a, b);
    }
    if a.floor.is_some() {
        return on_floor(b, a).map(Manifold::flipped);
    }
    let reach = a.radius + b.radius;
    let mut g = probe(a, b, reach, SHALLOW)?;
    if g.distance >= reach || g.distance.is_nan() {
        return None;
    }
    // Where a surface goes on flat there is no edge to get caught on.
    let smooth = passes(a, &g) || passes(b, &g);
    if passes(a, &g) && facing(a, g.normal).is_none() {
        g.side = Side::First(front(a, g.normal));
    } else if passes(b, &g) && facing(b, -g.normal).is_none() {
        g.side = Side::Second(front(b, -g.normal));
    }
    let found = match g.side {
        Side::First(i) => clipped(a, i, b, reach),
        Side::Second(i) => clipped(b, i, a, reach).map(Manifold::flipped),
        Side::Neither => None,
    };
    if found.is_some() || smooth {
        return found;
    }
    let depth = reach - g.distance;
    let single = Contact {
        point: g.at + g.normal * (a.radius - depth * 0.5),
        depth,
    };
    Manifold::new(g.normal, &[single])
}

/// The side of a triangle that looks along `n`.
fn front(of: &Placed, n: Vec3) -> usize {
    usize::from(of.normals.first().is_some_and(|f| f.dot(n) < 0.0))
}

/// Whether the edge of a triangle closest to the contact is not one of the surface.
fn passes(of: &Placed, g: &Probe) -> bool {
    let Some(sheet) = of.sheet else { return false };
    let mut nearest = (f32::INFINITY, false);
    for (e, ridge) in of.hull.edges.iter().zip(sheet.ridges) {
        let (Some(p), Some(q)) = (of.points.get(e.a), of.points.get(e.b)) else {
            continue;
        };
        let along = *q - *p;
        let t = (g.at - *p).dot(along) / along.length_squared();
        let far = (*p + along * t.clamp(0.0, 1.0) - g.at).length();
        // At a corner either of its edges can be the one that sticks out.
        if (far - nearest.0).abs() <= 1e-4 {
            nearest.1 |= ridge;
        } else if far < nearest.0 {
            nearest = (far, ridge);
        }
    }
    !nearest.1
}

/// The face of `of` that looks most along `n`, or all of a shape that has none.
fn towards(of: &Placed, n: Vec3) -> Vec<Vec3> {
    let mut best: Option<(f32, usize)> = None;
    for (i, m) in of.normals.iter().enumerate() {
        let d = m.dot(n);
        if best.is_none_or(|(most, _)| d > most + 1e-5) {
            best = Some((d, i));
        }
    }
    match best.and_then(|(_, i)| of.hull.faces.get(i)) {
        Some(f) => {
            let at = f.around.iter().filter_map(|i| of.points.get(*i));
            at.copied().collect()
        }
        None => of.points.clone(),
    }
}

/// Everything of `shape` that is below the plane.
fn on_floor(shape: &Placed, floor: &Placed) -> Option<Manifold> {
    let (n, offset) = floor.floor?;
    let found: Vec<Contact> = towards(shape, -n)
        .into_iter()
        .map(|p| Contact {
            point: p - n * shape.radius,
            depth: offset + shape.radius - p.dot(n),
        })
        .filter(|c| c.depth > 0.0)
        .collect();
    Manifold::new(-n, &few(found, n))
}

/// The part of the face of `other` that looks at this face of `of` and lies over it.
fn clipped(of: &Placed, face: usize, other: &Placed, reach: f32) -> Option<Manifold> {
    let n = *of.normals.get(face)?;
    let around = &of.hull.faces.get(face)?.around;
    let corner = |i: &usize| of.points.get(*i).copied();
    let start = corner(around.first()?)?;
    let mut left = towards(other, -n);
    for (i, j) in around.iter().zip(around.iter().cycle().skip(1)) {
        let (p, q) = (corner(i)?, corner(j)?);
        // Out of the face, along its plane.
        let out = (q - p).cross(n).normalized()?;
        left = cut(&left, out, p.dot(out) + 1e-5);
    }
    let found = left
        .into_iter()
        .map(|p| Contact {
            point: p - n * other.radius,
            depth: reach - (p - start).dot(n),
        })
        .filter(|c| c.depth > 0.0)
        .collect();
    Manifold::new(n, &few(found, n))
}

/// What is left of a flat shape on the side of a plane where `n · p` is at most `offset`.
fn cut(shape: &[Vec3], n: Vec3, offset: f32) -> Vec<Vec3> {
    let mut out: Vec<Vec3> = Vec::with_capacity(shape.len() + 2);
    let mut put = |p: Vec3| {
        if !out.contains(&p) {
            out.push(p);
        }
    };
    for (p, q) in shape.iter().zip(shape.iter().cycle().skip(1)) {
        let (from, to) = (p.dot(n) - offset, q.dot(n) - offset);
        if from <= 0.0 {
            put(*p);
        }
        if from * to < 0.0 {
            put(*p + (*q - *p) * (from / (from - to)));
        }
    }
    out
}

/// The few points that hold as well as all of them: the deepest and those that span the most.
fn few(all: Vec<Contact>, n: Vec3) -> Vec<Contact> {
    if all.len() <= POINTS {
        return all;
    }
    let pick = |by: &dyn Fn(&Contact) -> f32| {
        let mut best: Option<(f32, Contact)> = None;
        for c in &all {
            let v = by(c);
            if best.is_none_or(|(most, _)| v > most) {
                best = Some((v, *c));
            }
        }
        best.map(|(_, c)| c)
    };
    let (u, v) = across(n);
    // Nearly the same depth is the same depth, so that a flat rest keeps its points.
    let Some(a) = pick(&|c| (c.depth * 1e3).round() + c.point.dot(u + v * 0.1) * 1e-3) else {
        return Vec::new();
    };
    let mut out = vec![a];
    if let Some(b) = pick(&|c| (c.point - a.point).length_squared()) {
        let side = (b.point - a.point).cross(n);
        out.push(b);
        out.extend(pick(&|c| (c.point - a.point).dot(side)));
        out.extend(pick(&|c| -(c.point - a.point).dot(side)));
    }
    let mut own: Vec<Contact> = Vec::with_capacity(POINTS);
    for c in out {
        if !own.contains(&c) {
            own.push(c);
        }
    }
    own
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Mesh;
    use crate::shape::{Piece, Region, Shape};
    use orbe_math::Quat;
    use std::sync::Arc;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn everywhere() -> Region {
        let far = v(1e6, 1e6, 1e6);
        (-far, far).into()
    }

    fn put(shape: Shape, at: Vec3, turn: Quat) -> Placed {
        let mut out = Vec::new();
        Piece::new(shape)
            .unwrap()
            .put(at, turn, &everywhere(), &mut out);
        out.remove(0)
    }

    fn cube(at: Vec3, turn: Quat) -> Placed {
        let half = v(1.0, 1.0, 1.0);
        put(Shape::Box { half }, at, turn)
    }

    fn ball(at: Vec3) -> Placed {
        put(Shape::Sphere { radius: 0.5 }, at, Quat::IDENTITY)
    }

    fn turned(axis: Vec3, degrees: f32) -> Quat {
        Quat::from_axis_angle(axis, degrees.to_radians()).unwrap()
    }

    fn near(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 2e-3
    }

    #[test]
    fn a_box_on_a_box_rests_on_four_points() {
        let (a, b) = (
            cube(Vec3::ZERO, Quat::IDENTITY),
            cube(v(0.5, 1.99, 0.3), Quat::IDENTITY),
        );
        let m = touch(&a, &b).unwrap();
        assert!(near(m.normal, Vec3::Y));
        assert_eq!(m.contacts().len(), 4);
        for c in m.contacts() {
            assert!((c.depth - 0.01).abs() < 1e-4);
            assert!((-0.5..=1.001).contains(&c.point.x), "{:?}", c.point);
            assert!((-0.701..=1.001).contains(&c.point.z), "{:?}", c.point);
        }
        assert!(near(touch(&b, &a).unwrap().normal, -Vec3::Y));
        assert!(touch(&a, &cube(v(0.5, 2.01, 0.3), Quat::IDENTITY)).is_none());
    }

    #[test]
    fn two_edges_meet_in_one_point() {
        let a = cube(Vec3::ZERO, turned(Vec3::X, 45.0));
        let high = 2.0_f32.sqrt() * 2.0;
        let b = cube(v(0.2, high - 0.02, 0.1), turned(Vec3::Z, 45.0));
        let m = touch(&a, &b).unwrap();
        assert!(near(m.normal, Vec3::Y), "{m:?}");
        assert_eq!(m.contacts().len(), 1);
        let c = m.contacts()[0];
        assert!((c.depth - 0.02).abs() < 1e-3);
        assert!((c.point - v(0.2, high / 2.0, 0.0)).length() < 0.03, "{c:?}");
        let up = cube(v(0.2, high + 0.5, 0.0), turned(Vec3::Z, 45.0));
        let g = gap(&a, &up).unwrap();
        assert!((g.distance - 0.5).abs() < 1e-3 && near(g.normal, Vec3::Y));
    }

    #[test]
    fn a_ball_meets_faces_edges_and_the_inside() {
        let a = cube(Vec3::ZERO, Quat::IDENTITY);
        let m = touch(&a, &ball(v(0.2, 1.4, 0.1))).unwrap();
        assert!(near(m.normal, Vec3::Y) && (m.depth() - 0.1).abs() < 1e-4);
        assert!((m.contacts()[0].point - v(0.2, 1.0, 0.1)).length() < 0.11);
        let m = touch(&a, &ball(v(1.3, 1.3, 0.1))).unwrap();
        assert!(near(m.normal, v(0.5, 0.5, 0.0) * 2.0_f32.sqrt()));
        let m = touch(&ball(v(0.9, 0.0, 0.1)), &a).unwrap();
        assert!(near(m.normal, -Vec3::X), "leaves by the nearest side");
        assert!((m.depth() - 0.6).abs() < 1e-3);
        assert!(touch(&a, &ball(v(1.4, 1.4, 0.0))).is_none());
    }

    #[test]
    fn a_lying_capsule_rests_on_two_points() {
        let shape = Shape::Capsule {
            radius: 0.5,
            half: 0.6,
        };
        let c = put(shape.clone(), v(0.0, 1.49, 0.0), turned(Vec3::Z, 90.0));
        let m = touch(&cube(Vec3::ZERO, Quat::IDENTITY), &c).unwrap();
        assert_eq!(m.contacts().len(), 2);
        assert!(near(m.normal, Vec3::Y) && (m.depth() - 0.01).abs() < 1e-3);
        // Two of them crossed meet between their lines.
        let d = put(shape, v(0.1, 2.4, 0.1), turned(Vec3::X, 90.0));
        let m = touch(&c, &d).unwrap();
        assert!(near(m.normal, Vec3::Y) && (m.depth() - 0.09).abs() < 1e-3);
        assert_eq!(m.contacts().len(), 1);
    }

    #[test]
    fn a_floor_has_no_end() {
        let normal = Vec3::Y * 2.0;
        let floor = put(
            Shape::Floor {
                normal,
                offset: 1.0,
            },
            Vec3::ZERO,
            Quat::IDENTITY,
        );
        let far = cube(v(900.0, 1.9, -400.0), Quat::IDENTITY);
        let m = touch(&far, &floor).unwrap();
        assert_eq!(m.contacts().len(), 4);
        assert!(near(m.normal, -Vec3::Y) && (m.depth() - 0.1).abs() < 1e-3);
        assert!(near(touch(&floor, &far).unwrap().normal, Vec3::Y));
        let g = gap(&ball(v(0.0, 4.0, 0.0)), &floor).unwrap();
        assert!((g.distance - 2.5).abs() < 1e-4 && near(g.point, v(0.0, 3.5, 0.0)));
        let g = gap(&floor, &ball(v(0.0, 4.0, 0.0))).unwrap();
        assert!(near(g.point, v(0.0, 1.0, 0.0)) && near(g.normal, Vec3::Y));
    }

    fn surface(both: bool) -> Vec<Placed> {
        let flat = Mesh::heights(5, &[0.0; 25]).unwrap();
        let all: Vec<_> = flat.triangles().collect();
        let mesh = Arc::new(Mesh::new(&all, both).unwrap());
        let mut out = Vec::new();
        let piece = Piece::new(Shape::Mesh(mesh)).unwrap();
        piece.put(Vec3::ZERO, Quat::IDENTITY, &everywhere(), &mut out);
        out
    }

    #[test]
    fn a_flat_surface_never_pushes_sideways() {
        let tiles = surface(false);
        for i in 0..200 {
            let along = i as f32 * 0.013 - 1.3;
            let half = v(0.25, 0.25, 0.25);
            let small = Shape::Box { half };
            let turn = turned(Vec3::Y, i as f32 * 7.0);
            let shapes = [
                ball(v(along, 0.49, 0.3 - along * 0.7)),
                put(small, v(along, 0.24, along * 0.3), turn),
            ];
            for s in shapes {
                let hits: Vec<_> = tiles.iter().filter_map(|t| touch(t, &s)).collect();
                assert!(!hits.is_empty(), "nothing holds it at {along}");
                for m in hits {
                    assert!(near(m.normal, Vec3::Y), "{along}: {m:?}");
                    assert!((m.depth() - 0.01).abs() < 1e-3, "{along}: {m:?}");
                }
            }
        }
    }

    #[test]
    fn a_surface_stops_only_from_the_front_unless_told() {
        let below = ball(v(0.3, -0.45, 0.2));
        assert!(surface(false).iter().all(|t| touch(t, &below).is_none()));
        assert!(surface(false).iter().all(|t| gap(t, &below).is_none()));
        let both = surface(true);
        let hit = both.iter().find_map(|t| touch(t, &below)).unwrap();
        assert!(near(hit.normal, -Vec3::Y), "{hit:?}");
    }

    #[test]
    fn touching_moves_shapes_apart_for_any_pair() {
        let mut seed = 3_u32;
        let mut next = |size: f32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 16) as f32 / 65_536.0 - 0.5) * 2.0 * size
        };
        let shapes = [
            Shape::Sphere { radius: 0.6 },
            Shape::Box {
                half: v(0.4, 0.7, 1.0),
            },
            Shape::Capsule {
                radius: 0.4,
                half: 0.6,
            },
            Shape::Cylinder {
                radius: 0.6,
                half: 0.5,
            },
        ];
        let mut met = 0;
        for i in 0..1_200 {
            let mut one = |k: usize| {
                let turn = Quat {
                    x: next(1.0),
                    y: next(1.0),
                    z: next(1.0),
                    w: next(1.0) + 0.01,
                };
                let at = v(next(0.9), next(0.9), next(0.9));
                put(shapes[k % 4].clone(), at, turn.normalized().unwrap())
            };
            let (a, mut b) = (one(i), one(i / 4));
            let Some(m) = touch(&a, &b) else {
                assert!(gap(&a, &b).unwrap().distance > -2e-3, "{i}");
                continue;
            };
            met += 1;
            assert!((m.normal.length() - 1.0).abs() < 1e-4);
            let g = gap(&a, &b).unwrap();
            assert!((g.distance + m.depth()).abs() < 0.02, "{i}: {g:?} {m:?}");
            // Its own depth is enough to part them, and half of it is not.
            b.shift(m.normal * (m.depth() * 0.5));
            assert!(gap(&a, &b).unwrap().distance < 1e-3, "{i}");
            b.shift(m.normal * (m.depth() * 0.5 + 2e-3));
            assert!(gap(&a, &b).unwrap().distance > -1e-3, "{i}: {m:?}");
        }
        assert!(met > 300, "{met}");
    }
}
