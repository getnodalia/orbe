// SPDX-License-Identifier: MIT
//! Narrow-phase collision tests.

use crate::shape::Placed;
use orbe_math::Vec2;

/// One contact point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// World position of the contact.
    pub point: Vec2,
    /// How deep the shapes overlap there; positive when overlapping.
    pub depth: f32,
}

/// The contact between two shapes: a normal pointing from the first shape to the second and one
/// or two points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Manifold {
    /// Unit normal from the first shape to the second.
    pub normal: Vec2,
    /// The contact points; `count` of them are valid.
    pub points: [Contact; 2],
    /// How many of `points` are valid (1 or 2).
    pub count: usize,
}

impl Manifold {
    pub(crate) fn one(normal: Vec2, point: Vec2, depth: f32) -> Manifold {
        let c = Contact { point, depth };
        Manifold {
            normal,
            points: [c, c],
            count: 1,
        }
    }

    /// The valid contact points.
    pub fn contacts(&self) -> &[Contact] {
        self.points.get(..self.count).unwrap_or(&[])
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
    /// The distance between their edges; negative by how deep they overlap.
    pub distance: f32,
    /// Unit vector from the first shape to the second: the shortest way apart.
    pub normal: Vec2,
    /// The point of the first shape's edge closest to the second.
    pub point: Vec2,
}

/// The side of `a` that `b` is furthest outside of.
#[derive(Clone, Copy)]
struct Face {
    /// How far outside `b` is; negative when it reaches in.
    separation: f32,
    /// Which side: the corner it starts at.
    side: usize,
    normal: Vec2,
    /// The normal is the end of a line, not one of its sides.
    end: bool,
}

/// The side of `a` that most separates it from `b`; `None` when `a` is a single point.
fn best_face(a: &[Vec2], b: &[Vec2]) -> Option<Face> {
    let n = a.len();
    if n < 2 {
        return None;
    }
    let mut best: Option<Face> = None;
    let mut consider = |side: usize, normal: Vec2, from: Vec2, end: bool| {
        let separation = b
            .iter()
            .map(|p| normal.dot(*p - from))
            .fold(f32::INFINITY, f32::min);
        if best.is_none_or(|f| separation > f.separation) {
            best = Some(Face {
                separation,
                side,
                normal,
                end,
            });
        }
    };
    for i in 0..n {
        let (p, q) = (*a.get(i)?, *a.get((i + 1) % n)?);
        let along = (q - p).normalized()?;
        consider(i, Vec2::new(along.y, -along.x), p, false);
        if n == 2 {
            consider(i, along, q, true);
        }
    }
    best
}

/// The point of the line from `a` to `b` closest to `p`.
fn closest_on(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let along = b - a;
    let long = along.length_squared();
    if long <= 0.0 {
        return a;
    }
    a + along * ((p - a).dot(along) / long).clamp(0.0, 1.0)
}

/// The closest points of the outlines of `a` and `b`.
fn closest(a: &[Vec2], b: &[Vec2]) -> Option<(Vec2, Vec2)> {
    let mut best: Option<(f32, Vec2, Vec2)> = None;
    let mut look = |points: &[Vec2], sides: &[Vec2], flip: bool| {
        let n = sides.len();
        for &p in points {
            for i in 0..n {
                let (Some(&s), Some(&t)) = (sides.get(i), sides.get((i + 1) % n)) else {
                    continue;
                };
                let q = closest_on(p, s, t);
                let d = (q - p).length_squared();
                if best.is_none_or(|(least, _, _)| d < least) {
                    best = Some(if flip { (d, q, p) } else { (d, p, q) });
                }
            }
        }
    };
    look(a, b, false);
    look(b, a, true);
    best.map(|(_, p, q)| (p, q))
}

/// The gap between the points of the two shapes, without their radii, and the side it was found
/// on: `true` for a side of `a`.
fn core_gap(a: &[Vec2], b: &[Vec2]) -> Option<(Gap, Option<(Face, bool)>)> {
    let (fa, fb) = (best_face(a, b), best_face(b, a));
    // Prefer A's side unless B's is clearly better, so contacts do not flicker between them.
    let face = match (fa, fb) {
        (Some(f), Some(g)) if g.separation > f.separation + 0.000_5 => Some((g, false)),
        (Some(f), _) => Some((f, true)),
        (None, Some(g)) => Some((g, false)),
        (None, None) => None,
    };
    let (p, q) = closest(a, b)?;
    if let Some((f, of_a)) = face.filter(|(f, _)| f.separation <= 0.0) {
        let normal = if of_a { f.normal } else { -f.normal };
        return Some((
            Gap {
                distance: f.separation,
                normal,
                point: p,
            },
            face,
        ));
    }
    let apart = q - p;
    let distance = apart.length();
    if !distance.is_finite() {
        return None;
    }
    let normal = apart.normalized().unwrap_or(Vec2::new(0.0, 1.0));
    // The nearest points are two corners: neither side faces the other.
    let face = face.filter(|(f, _)| distance - f.separation <= 0.000_5 + distance * 1e-4);
    Some((
        Gap {
            distance,
            normal,
            point: p,
        },
        face,
    ))
}

/// How far apart two shapes are, and which way.
pub fn gap(a: &Placed, b: &Placed) -> Option<Gap> {
    let (g, _) = core_gap(a.points(), b.points())?;
    let distance = g.distance - a.radius - b.radius;
    distance.is_finite().then_some(Gap {
        distance,
        normal: g.normal,
        point: g.point + g.normal * a.radius,
    })
}

/// The contact between two shapes, or `None` when they do not overlap.
pub fn touch(a: &Placed, b: &Placed) -> Option<Manifold> {
    let (g, face) = core_gap(a.points(), b.points())?;
    let reach = a.radius + b.radius;
    let depth = reach - g.distance;
    if depth.is_nan() || depth <= 0.0 {
        return None;
    }
    let single = Manifold::one(
        g.normal,
        g.point + g.normal * (a.radius - depth / 2.0),
        depth,
    );
    let Some((face, of_a)) = face.filter(|(f, _)| !f.end) else {
        return Some(single);
    };
    let (reference, incident, other_radius) = if of_a {
        (a.points(), b.points(), b.radius)
    } else {
        (b.points(), a.points(), a.radius)
    };
    if incident.len() < 2 {
        return Some(single);
    }
    let found = clipped(reference, incident, face, reach, other_radius);
    Some(match found {
        Some(m) if of_a => m,
        Some(m) => m.flipped(),
        None => single,
    })
}

/// The part of the other shape's facing side that lies over the reference side.
fn clipped(
    reference: &[Vec2],
    incident: &[Vec2],
    face: Face,
    reach: f32,
    other_radius: f32,
) -> Option<Manifold> {
    let normal = face.normal;
    let v1 = *reference.get(face.side)?;
    let v2 = *reference.get((face.side + 1) % reference.len())?;
    let tangent = Vec2::new(-normal.y, normal.x);
    let m = incident.len();
    let mut facing: Option<(f32, Vec2, Vec2)> = None;
    for i in 0..m {
        let (p, q) = (*incident.get(i)?, *incident.get((i + 1) % m)?);
        let side = (q - p).normalized()?;
        let d = normal.dot(Vec2::new(side.y, -side.x));
        if facing.is_none_or(|(least, _, _)| d < least) {
            facing = Some((d, p, q));
        }
    }
    let (_, p, q) = facing?;
    let seg = clip([p, q], -tangent, -tangent.dot(v1))?;
    let seg = clip(seg, tangent, tangent.dot(v2))?;
    let mut points = [Contact {
        point: Vec2::ZERO,
        depth: 0.0,
    }; 2];
    let mut count = 0;
    for p in seg {
        let depth = reach - normal.dot(p - v1);
        if depth >= 0.0 {
            if let Some(slot) = points.get_mut(count) {
                *slot = Contact {
                    point: p - normal * other_radius,
                    depth,
                };
                count += 1;
            }
        }
    }
    (count > 0).then_some(Manifold {
        normal,
        points,
        count,
    })
}

/// Clips the segment `seg` to the half plane `dot(normal, p) <= offset`.
fn clip(seg: [Vec2; 2], normal: Vec2, offset: f32) -> Option<[Vec2; 2]> {
    let d0 = normal.dot(seg[0]) - offset;
    let d1 = normal.dot(seg[1]) - offset;
    let mut out = Vec::with_capacity(3);
    if d0 <= 0.0 {
        out.push(seg[0]);
    }
    if d1 <= 0.0 {
        out.push(seg[1]);
    }
    if d0 * d1 < 0.0 {
        let t = d0 / (d0 - d1);
        out.push(seg[0] + (seg[1] - seg[0]) * t);
    }
    match out[..] {
        [a, b] | [a, b, _] => Some([a, b]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::{Hull, Piece, Shape};

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    fn put(shape: Shape, x: f32, y: f32, angle: f32) -> Placed {
        Placed::new(&Piece::from(shape), v(x, y), angle)
    }

    fn circle(x: f32, y: f32, radius: f32) -> Placed {
        put(Shape::Circle { radius }, x, y, 0.0)
    }

    fn boxed(x: f32, y: f32, w: f32, h: f32) -> Placed {
        put(Shape::Box { half: v(w, h) }, x, y, 0.0)
    }

    fn capsule(x: f32, y: f32, half: f32, radius: f32) -> Placed {
        let shape = Shape::Capsule {
            a: v(-half, 0.0),
            b: v(half, 0.0),
            radius,
        };
        put(shape, x, y, 0.0)
    }

    #[test]
    fn circles() {
        let m = touch(&circle(0.0, 0.0, 1.0), &circle(1.5, 0.0, 1.0)).unwrap();
        assert_eq!(m.normal, v(1.0, 0.0));
        assert!((m.points[0].depth - 0.5).abs() < 1e-6);
        assert!(touch(&circle(0.0, 0.0, 1.0), &circle(2.0, 0.0, 1.0)).is_none());
        assert!(touch(&circle(0.0, 0.0, 1.0), &circle(f32::NAN, 0.0, 1.0)).is_none());
        // Coincident centres still produce a usable normal.
        let same = touch(&circle(1.0, 1.0, 1.0), &circle(1.0, 1.0, 1.0)).unwrap();
        assert_eq!(same.normal.length(), 1.0);
    }

    #[test]
    fn boxes_overlapping_and_apart() {
        let a = boxed(0.0, 0.0, 1.0, 1.0);
        let b = boxed(1.8, 0.0, 1.0, 1.0);
        let m = touch(&a, &b).unwrap();
        assert!((m.normal.x - 1.0).abs() < 1e-5 && m.normal.y.abs() < 1e-5);
        assert_eq!(m.count, 2);
        assert!((m.points[0].depth - 0.2).abs() < 1e-4);
        assert!(touch(&a, &boxed(3.0, 0.0, 1.0, 1.0)).is_none());
        // The normal always points from the first shape to the second.
        let m = touch(&b, &a).unwrap();
        assert!((m.normal.x + 1.0).abs() < 1e-5);
    }

    #[test]
    fn rotated_box_corner_hits_face() {
        let floor = boxed(0.0, 5.0, 10.0, 1.0);
        let shape = Shape::Box { half: v(1.0, 1.0) };
        let diamond = put(shape, 0.0, 3.5, std::f32::consts::FRAC_PI_4);
        let m = touch(&floor, &diamond).unwrap();
        assert!(m.normal.y < -0.99, "{:?}", m.normal);
        assert!(m.points[0].depth > 0.0);
    }

    #[test]
    fn circle_against_box() {
        let b = boxed(0.0, 0.0, 1.0, 1.0);
        // Circle above the box: the manifold from circle to box points downwards.
        let m = touch(&circle(0.0, -1.4, 0.5), &b).unwrap();
        assert!(m.normal.y > 0.99);
        assert!((m.points[0].depth - 0.1).abs() < 1e-5);
        assert!(touch(&circle(0.0, -2.0, 0.5), &b).is_none());
        // Centre inside the box: out through the closest side.
        let m = touch(&circle(0.7, 0.1, 0.2), &b).unwrap();
        assert!(m.normal.x < -0.99);
        assert!((m.points[0].depth - 0.5).abs() < 1e-5);
        // Near a corner.
        assert!(touch(&circle(1.3, -1.3, 0.5), &b).is_some());
        assert!(touch(&circle(1.5, -1.5, 0.5), &b).is_none());
    }

    #[test]
    fn a_capsule_lying_on_a_box_rests_on_both_ends() {
        let floor = boxed(0.0, 2.0, 10.0, 1.0);
        let m = touch(&capsule(0.0, 0.6, 2.0, 0.5), &floor).unwrap();
        assert_eq!(m.count, 2);
        assert!(m.normal.y > 0.999);
        for c in m.contacts() {
            assert!((c.depth - 0.1).abs() < 1e-4, "{c:?}");
            assert!((c.point.x.abs() - 2.0).abs() < 1e-4, "{c:?}");
        }
        assert!(touch(&capsule(0.0, 0.4, 2.0, 0.5), &floor).is_none());
        // Its round end meets the corner of a box along the line between them.
        let corner = boxed(4.0, 2.0, 1.5, 1.5);
        let m = touch(&capsule(0.0, 0.0, 2.0, 0.8), &corner).unwrap();
        assert_eq!(m.count, 1);
        assert!((m.normal - v(0.5, 0.5) * 2.0_f32.sqrt()).length() < 1e-4);
    }

    #[test]
    fn capsules_against_capsules() {
        let a = capsule(0.0, 0.0, 2.0, 0.5);
        assert_eq!(touch(&a, &capsule(0.0, 0.9, 2.0, 0.5)).unwrap().count, 2);
        // End to end, on the same line.
        let m = touch(&a, &capsule(4.9, 0.0, 2.0, 0.5)).unwrap();
        assert!((m.normal.x - 1.0).abs() < 1e-5);
        assert!((m.points[0].depth - 0.1).abs() < 1e-4);
        assert!(touch(&a, &capsule(5.1, 0.0, 2.0, 0.5)).is_none());
        // Crossed.
        let up = Shape::Capsule {
            a: v(0.0, -2.0),
            b: v(0.0, 2.0),
            radius: 0.5,
        };
        assert!(touch(&a, &put(up, 0.3, 0.2, 0.0)).is_some());
    }

    #[test]
    fn a_triangle_is_hit_on_its_slope() {
        let hull = Hull::new(&[v(0.0, 0.0), v(4.0, 4.0), v(0.0, 4.0)]).unwrap();
        let slope = put(Shape::Polygon(hull), 0.0, 0.0, 0.0);
        let m = touch(&circle(2.5, 1.5, 0.8), &slope).unwrap();
        assert!((m.normal - v(-0.5, 0.5) * 2.0_f32.sqrt()).length() < 1e-4);
        assert!(touch(&circle(3.0, 1.0, 0.8), &slope).is_none());
        assert!(touch(&boxed(3.0, 1.2, 1.0, 1.0), &slope).is_some());
    }

    #[test]
    fn a_gap_measures_the_way_between_shapes() {
        let g = gap(&circle(0.0, 0.0, 1.0), &boxed(5.0, 0.0, 1.0, 1.0)).unwrap();
        assert!((g.distance - 3.0).abs() < 1e-5);
        assert!((g.point - v(1.0, 0.0)).length() < 1e-5);
        assert!((g.normal - v(1.0, 0.0)).length() < 1e-5);
        let g = gap(&boxed(0.0, 0.0, 1.0, 1.0), &boxed(4.0, 5.0, 1.0, 1.0)).unwrap();
        assert!((g.distance - 13.0_f32.sqrt()).abs() < 1e-4);
        let g = gap(&boxed(0.0, 0.0, 1.0, 1.0), &boxed(1.5, 0.0, 1.0, 1.0)).unwrap();
        assert!((g.distance + 0.5).abs() < 1e-5);
    }

    #[test]
    fn degenerate_input_never_panics() {
        let nasty = [f32::NAN, f32::INFINITY, 0.0, 1e30, -1e30];
        let b = boxed(0.0, 0.0, 1.0, 1.0);
        for &x in &nasty {
            for &y in &nasty {
                let a = put(Shape::Box { half: v(y, x) }, x, y, x);
                let c = capsule(x, y, x, y);
                for other in [&a, &b, &c, &circle(x, y, y)] {
                    let _ = touch(&a, other);
                    let _ = touch(&b, other);
                    let _ = touch(&c, other);
                    let _ = gap(other, &a);
                    let _ = other.bounds();
                }
            }
        }
    }
}
