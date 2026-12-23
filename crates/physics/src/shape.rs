// SPDX-License-Identifier: MIT
//! Shapes, the pieces a body is made of, and their mass.

use orbe_math::Vec2;
use std::f32::consts::PI;

/// Most corners of one convex [`Hull`]; rounder outlines are cut into several.
pub const MAX_CORNERS: usize = 8;
/// Most corners an outline given to [`hulls`] may have.
pub const MAX_OUTLINE: usize = 1_024;
/// Most pieces one body is made of.
pub const MAX_PIECES: usize = 1_024;
/// Largest shape dimension and position accepted.
pub(crate) const MAX_EXTENT: f32 = 1.0e6;

/// A convex polygon of three to [`MAX_CORNERS`] corners, in the order that makes its area positive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hull {
    corners: [Vec2; MAX_CORNERS],
    count: usize,
}

impl Hull {
    /// The hull with these corners, in either order. `None` when there are too few or too many,
    /// or they do not go round a convex polygon.
    pub fn new(corners: &[Vec2]) -> Option<Hull> {
        let points = tidy(corners)?;
        (points.len() <= MAX_CORNERS && convex(&points)).then(|| Hull::of(&points))
    }

    fn of(points: &[Vec2]) -> Hull {
        let mut corners = [Vec2::ZERO; MAX_CORNERS];
        for (slot, p) in corners.iter_mut().zip(points) {
            *slot = *p;
        }
        Hull {
            corners,
            count: points.len().min(MAX_CORNERS),
        }
    }

    /// The corners.
    pub fn corners(&self) -> &[Vec2] {
        self.corners.get(..self.count).unwrap_or(&[])
    }
}

/// A piece's shape, in the piece's own space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// A circle around the origin.
    Circle {
        /// Radius.
        radius: f32,
    },
    /// A box centred on the origin.
    Box {
        /// Half the width and half the height.
        half: Vec2,
    },
    /// Everything within `radius` of the line from `a` to `b`. A radius of zero makes a bare line,
    /// which only bodies that do not move by themselves can have.
    Capsule {
        /// One end of the line.
        a: Vec2,
        /// The other end.
        b: Vec2,
        /// How far it reaches around the line.
        radius: f32,
    },
    /// A convex polygon.
    Polygon(Hull),
}

/// Area, centre and moment of inertia per unit of mass around that centre.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bulk {
    pub area: f32,
    pub centre: Vec2,
    pub inertia: f32,
}

impl Shape {
    pub(crate) fn bulk(self) -> Bulk {
        match self {
            Shape::Circle { radius } => Bulk {
                area: PI * radius * radius,
                centre: Vec2::ZERO,
                inertia: 0.5 * radius * radius,
            },
            Shape::Box { half } => Bulk {
                area: 4.0 * half.x * half.y,
                centre: Vec2::ZERO,
                inertia: (4.0 * half.x * half.x + 4.0 * half.y * half.y) / 12.0,
            },
            Shape::Capsule { a, b, radius } => {
                let long = (b - a).length();
                let middle = 2.0 * radius * long;
                let ends = PI * radius * radius;
                let area = middle + ends;
                // Each half disc's own centre is this far from the end of the line.
                let bulge = 4.0 * radius / (3.0 * PI);
                let moment = middle * (long * long + 4.0 * radius * radius) / 12.0
                    + ends * (0.5 * radius * radius + 0.25 * long * long + long * bulge);
                Bulk {
                    area,
                    centre: (a + b) * 0.5,
                    inertia: if area > 0.0 { moment / area } else { 0.0 },
                }
            }
            Shape::Polygon(hull) => polygon_bulk(hull.corners()),
        }
    }

    pub(crate) fn valid(self) -> bool {
        let ok = |v: f32| v.is_finite() && v > 0.0 && v <= MAX_EXTENT;
        let near = |p: Vec2| p.is_finite() && p.x.abs() <= MAX_EXTENT && p.y.abs() <= MAX_EXTENT;
        match self {
            Shape::Circle { radius } => ok(radius),
            Shape::Box { half } => ok(half.x) && ok(half.y),
            Shape::Capsule { a, b, radius } => {
                near(a) && near(b) && (ok(radius) || radius == 0.0) && (b - a).length() > 1e-5
            }
            Shape::Polygon(hull) => hull.count >= 3 && hull.corners().iter().all(|p| near(*p)),
        }
    }
}

fn polygon_bulk(points: &[Vec2]) -> Bulk {
    let Some(&origin) = points.first() else {
        return Bulk {
            area: 0.0,
            centre: Vec2::ZERO,
            inertia: 0.0,
        };
    };
    let (mut area, mut centre, mut moment) = (0.0, Vec2::ZERO, 0.0);
    for pair in points.windows(2).skip(1) {
        let [p, q] = pair else { continue };
        let (p, q) = (*p - origin, *q - origin);
        let cross = p.cross(q);
        area += 0.5 * cross;
        centre = centre + (p + q) * (cross / 6.0);
        moment += cross * (p.dot(p) + p.dot(q) + q.dot(q)) / 12.0;
    }
    if area <= 0.0 {
        return Bulk {
            area: 0.0,
            centre: origin,
            inertia: 0.0,
        };
    }
    let centre = centre / area;
    Bulk {
        area,
        centre: origin + centre,
        inertia: moment / area - centre.length_squared(),
    }
}

/// A shape that only stops what moves one way, like a ledge one can jump up through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OneWay {
    /// The way of moving it stops, in the piece's own space.
    pub direction: Vec2,
    /// How deep something may already be inside and still be stopped.
    pub margin: f32,
}

/// One of the shapes a body is made of, and where it is on the body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    /// The shape.
    pub shape: Shape,
    /// Where the shape's origin is, from the body's.
    pub offset: Vec2,
    /// How far the shape is turned on the body, in radians.
    pub angle: f32,
    /// Set when it only stops what moves one way.
    pub one_way: Option<OneWay>,
}

impl From<Shape> for Piece {
    fn from(shape: Shape) -> Piece {
        Piece {
            shape,
            offset: Vec2::ZERO,
            angle: 0.0,
            one_way: None,
        }
    }
}

impl Piece {
    /// Whether a body can be made of it: its numbers are finite and it has a size.
    pub fn valid(&self) -> bool {
        self.shape.valid()
            && self.offset.is_finite()
            && self.offset.length() <= MAX_EXTENT
            && self.angle.is_finite()
            && self
                .one_way
                .is_none_or(|w| w.margin.is_finite() && w.direction.normalized().is_some())
    }
}

/// A piece where it stands in the world: up to [`MAX_CORNERS`] points and a radius around them.
/// One point is a circle, two are a capsule and more are a polygon.
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    points: [Vec2; MAX_CORNERS],
    count: usize,
    pub(crate) radius: f32,
    /// The way it stops, in the world, and its margin.
    pub(crate) one_way: Option<OneWay>,
}

impl Placed {
    /// The piece of a body at `position` turned by `angle`.
    pub fn new(piece: &Piece, position: Vec2, angle: f32) -> Placed {
        let turn = angle + piece.angle;
        let at = position + piece.offset.rotated(angle);
        let mut points = [at; MAX_CORNERS];
        let mut radius = 0.0;
        let mut put = |local: &[Vec2]| {
            for (slot, p) in points.iter_mut().zip(local) {
                *slot = at + p.rotated(turn);
            }
            local.len().min(MAX_CORNERS)
        };
        let count = match piece.shape {
            Shape::Circle { radius: r } => {
                radius = r;
                1
            }
            Shape::Box { half } => put(&[
                Vec2::new(-half.x, -half.y),
                Vec2::new(half.x, -half.y),
                Vec2::new(half.x, half.y),
                Vec2::new(-half.x, half.y),
            ]),
            Shape::Capsule { a, b, radius: r } => {
                radius = r;
                put(&[a, b])
            }
            Shape::Polygon(hull) => put(hull.corners()),
        };
        Placed {
            points,
            count,
            radius,
            one_way: piece.one_way.map(|w| OneWay {
                direction: w.direction.rotated(turn),
                margin: w.margin,
            }),
        }
    }

    pub(crate) fn points(&self) -> &[Vec2] {
        self.points.get(..self.count).unwrap_or(&[])
    }

    pub(crate) fn moved(mut self, by: Vec2) -> Placed {
        for p in &mut self.points {
            *p = *p + by;
        }
        self
    }

    /// Its axis-aligned bounds, as the least and the greatest corner.
    pub fn bounds(&self) -> (Vec2, Vec2) {
        let mut lo = Vec2::new(f32::INFINITY, f32::INFINITY);
        let mut hi = Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
        for p in self.points() {
            lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
        }
        let r = Vec2::new(self.radius, self.radius);
        (lo - r, hi + r)
    }
}

/// The outline without repeated or needless corners, in the order that makes its area positive.
fn tidy(outline: &[Vec2]) -> Option<Vec<Vec2>> {
    if outline.len() > MAX_OUTLINE || outline.iter().any(|p| !p.is_finite()) {
        return None;
    }
    let mut points: Vec<Vec2> = Vec::with_capacity(outline.len());
    for &p in outline {
        if points.last().is_none_or(|q| (p - *q).length() > 1e-4) {
            points.push(p);
        }
    }
    while points.len() > 1 {
        match (points.first(), points.last()) {
            (Some(&a), Some(&b)) if (a - b).length() <= 1e-4 => points.pop(),
            _ => break,
        };
    }
    // Drop the corners in the middle of a straight side.
    let mut i = 0;
    while points.len() >= 3 && i < points.len() {
        let n = points.len();
        let (Some(&a), Some(&b), Some(&c)) = (
            points.get((i + n - 1) % n),
            points.get(i),
            points.get((i + 1) % n),
        ) else {
            return None;
        };
        let (u, v) = (b - a, c - b);
        if u.cross(v).abs() <= 1e-5 * u.length() * v.length() {
            points.remove(i);
            i = i.saturating_sub(1);
        } else {
            i += 1;
        }
    }
    if points.len() < 3 {
        return None;
    }
    let twice: f32 = around(&points).map(|(p, q)| p.cross(q)).sum();
    if twice < 0.0 {
        points.reverse();
    }
    (twice.is_finite() && twice != 0.0).then_some(points)
}

/// Each side of the polygon.
fn around(points: &[Vec2]) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
    let next = points.iter().cycle().skip(1);
    points.iter().copied().zip(next.copied())
}

/// Whether the corners, in positive order, go once round without turning back.
fn convex(points: &[Vec2]) -> bool {
    around(points).all(|(a, b)| {
        points
            .iter()
            .all(|&p| (b - a).cross(p - a) >= -1e-4 * (b - a).length())
    })
}

/// Cuts an outline, convex or not, into convex hulls. Empty when it encloses nothing, has more
/// than [`MAX_OUTLINE`] corners or crosses itself.
pub fn hulls(outline: &[Vec2]) -> Vec<Hull> {
    let Some(points) = tidy(outline) else {
        return Vec::new();
    };
    let Some(triangles) = triangles(&points) else {
        return Vec::new();
    };
    // Put triangles back together while the result stays convex.
    let mut parts: Vec<Vec<usize>> = triangles.into_iter().map(|t| t.to_vec()).collect();
    let mut i = 0;
    while i < parts.len() {
        let mut grew = false;
        for j in (i + 1)..parts.len() {
            let (Some(a), Some(b)) = (parts.get(i), parts.get(j)) else {
                break;
            };
            if let Some(joined) = join(a, b, &points) {
                if let Some(slot) = parts.get_mut(i) {
                    *slot = joined;
                }
                parts.remove(j);
                grew = true;
                break;
            }
        }
        if !grew {
            i += 1;
        }
    }
    parts
        .iter()
        .map(|part| {
            let corners: Vec<Vec2> = part
                .iter()
                .filter_map(|&k| points.get(k).copied())
                .collect();
            Hull::of(&corners)
        })
        .collect()
}

/// `a` and `b` as one polygon when they share a side and the result is a convex one of at most
/// [`MAX_CORNERS`] corners.
fn join(a: &[usize], b: &[usize], points: &[Vec2]) -> Option<Vec<usize>> {
    if a.len() + b.len() - 2 > MAX_CORNERS {
        return None;
    }
    let (n, m) = (a.len(), b.len());
    for i in 0..n {
        let (p, q) = (*a.get(i)?, *a.get((i + 1) % n)?);
        // The neighbour goes along the shared side the other way.
        let Some(j) = (0..m).find(|&j| b.get(j) == Some(&q) && b.get((j + 1) % m) == Some(&p))
        else {
            continue;
        };
        let mut joined: Vec<usize> = (0..n)
            .filter_map(|k| a.get((i + 1 + k) % n))
            .copied()
            .collect();
        joined.extend((2..m).filter_map(|k| b.get((j + k) % m)).copied());
        let corners: Vec<Vec2> = joined
            .iter()
            .filter_map(|&k| points.get(k).copied())
            .collect();
        return convex(&corners).then_some(joined);
    }
    None
}

/// Cuts off one ear after another. `None` when no ear is left, as in an outline that crosses
/// itself.
fn triangles(points: &[Vec2]) -> Option<Vec<[usize; 3]>> {
    let mut left: Vec<usize> = (0..points.len()).collect();
    let mut out = Vec::with_capacity(points.len());
    while left.len() > 3 {
        let n = left.len();
        let ear = (0..n).find(|&i| {
            let corner = |k: usize| left.get(k % n).and_then(|&k| points.get(k)).copied();
            let (Some(a), Some(b), Some(c)) = (corner(i + n - 1), corner(i), corner(i + 1)) else {
                return false;
            };
            if (b - a).cross(c - b) <= 0.0 {
                return false;
            }
            !left.iter().filter_map(|&k| points.get(k)).any(|&p| {
                p != a
                    && p != b
                    && p != c
                    && (b - a).cross(p - a) >= 0.0
                    && (c - b).cross(p - b) >= 0.0
                    && (a - c).cross(p - c) >= 0.0
            })
        })?;
        out.push([
            *left.get((ear + n - 1) % n)?,
            *left.get(ear)?,
            *left.get((ear + 1) % n)?,
        ]);
        left.remove(ear);
    }
    if let [a, b, c] = left[..] {
        out.push([a, b, c]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    fn area(parts: &[Hull]) -> f32 {
        parts.iter().map(|h| polygon_bulk(h.corners()).area).sum()
    }

    #[test]
    fn a_hull_takes_either_order_and_refuses_what_is_not_convex() {
        let square = [v(0.0, 0.0), v(2.0, 0.0), v(2.0, 2.0), v(0.0, 2.0)];
        let mut back = square;
        back.reverse();
        assert!(Hull::new(&square).is_some());
        assert_eq!(area(&[Hull::new(&back).unwrap()]), 4.0);
        let dent = [v(0.0, 0.0), v(2.0, 0.0), v(1.0, 0.5), v(0.0, 2.0)];
        assert!(Hull::new(&dent).is_none());
        assert!(Hull::new(&square[..2]).is_none());
        assert!(Hull::new(&[v(0.0, 0.0), v(1.0, 0.0), v(2.0, 0.0)]).is_none());
        assert!(Hull::new(&[v(f32::NAN, 0.0), v(1.0, 0.0), v(2.0, 1.0)]).is_none());
    }

    #[test]
    fn an_outline_with_dents_is_cut_into_convex_hulls_of_the_same_area() {
        // An L, of area 3.
        let l = [
            v(0.0, 0.0),
            v(2.0, 0.0),
            v(2.0, 1.0),
            v(1.0, 1.0),
            v(1.0, 2.0),
            v(0.0, 2.0),
        ];
        let parts = hulls(&l);
        assert_eq!(parts.len(), 2);
        assert!((area(&parts) - 3.0).abs() < 1e-5);
        assert!(parts.iter().all(|h| convex(h.corners())));
        // A star, whose points no convex hull can hold together.
        let star: Vec<Vec2> = (0..10)
            .map(|i| {
                let r = if i % 2 == 0 { 10.0 } else { 4.0 };
                v(r, 0.0).rotated(i as f32 * PI / 5.0)
            })
            .collect();
        let parts = hulls(&star);
        assert!(parts.len() > 1);
        let whole: f32 = 0.5 * around(&star).map(|(p, q)| p.cross(q)).sum::<f32>();
        assert!((area(&parts) - whole).abs() < 1e-2);
    }

    #[test]
    fn a_round_outline_becomes_hulls_of_few_corners() {
        let round: Vec<Vec2> = (0..32)
            .map(|i| v(5.0, 0.0).rotated(i as f32 * PI / 16.0))
            .collect();
        let parts = hulls(&round);
        assert!(parts.len() >= 4);
        assert!(parts.iter().all(|h| h.corners().len() <= MAX_CORNERS));
        assert!((area(&parts) - 78.03).abs() < 0.1);
    }

    #[test]
    fn hostile_outlines_give_nothing() {
        assert!(hulls(&[]).is_empty());
        assert!(hulls(&[v(0.0, 0.0); 9]).is_empty());
        assert!(hulls(&[v(0.0, 0.0), v(f32::INFINITY, 0.0), v(0.0, 1.0)]).is_empty());
        assert!(hulls(&vec![v(0.0, 1.0); MAX_OUTLINE + 1]).is_empty());
        // A bow tie of no area, and one that crosses itself.
        let _ = hulls(&[v(0.0, 0.0), v(1.0, 1.0), v(1.0, 0.0), v(0.0, 1.0)]);
        let _ = hulls(&[
            v(0.0, 0.0),
            v(3.0, 1.0),
            v(1.0, 0.0),
            v(0.0, 1.0),
            v(9.0, -4.0),
        ]);
    }

    #[test]
    fn the_mass_of_a_polygon_and_a_capsule_is_where_it_should_be() {
        let hull = Hull::new(&[v(1.0, 1.0), v(3.0, 1.0), v(3.0, 5.0), v(1.0, 5.0)]).unwrap();
        let p = Shape::Polygon(hull).bulk();
        let b = Shape::Box { half: v(1.0, 2.0) }.bulk();
        assert!((p.area - b.area).abs() < 1e-4);
        assert!((p.inertia - b.inertia).abs() < 1e-4);
        assert!((p.centre - v(2.0, 3.0)).length() < 1e-5);
        // A capsule on a very short line is a circle.
        let short = Shape::Capsule {
            a: v(0.0, 0.0),
            b: v(1e-4, 0.0),
            radius: 2.0,
        };
        let c = Shape::Circle { radius: 2.0 }.bulk();
        assert!((short.bulk().area - c.area).abs() < 1e-2);
        assert!((short.bulk().inertia - c.inertia).abs() < 1e-2);
    }
}
