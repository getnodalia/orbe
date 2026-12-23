// SPDX-License-Identifier: MIT
//! Convex solids with flat faces.

use crate::matrix::Mat3;
use orbe_math::Vec3;

/// Most corners a [`Hull`] keeps; of more points, the ones that stand out the most.
pub const MAX_CORNERS: usize = 64;
/// Most points a [`Hull`] is made from.
pub const MAX_POINTS: usize = 100_000;
/// Flat sides a cylinder is made of.
const SIDES: usize = 24;

/// How much of something there is: for one unit of mass per unit of volume.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bulk {
    pub(crate) volume: f32,
    pub(crate) centre: Vec3,
    /// The moment of inertia around the centre for each unit of mass.
    pub(crate) inertia: Mat3,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Face {
    pub(crate) normal: Vec3,
    /// Its corners, anticlockwise from outside.
    pub(crate) around: Vec<usize>,
}

/// An edge between two corners and the places of the faces it joins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Edge {
    pub(crate) a: usize,
    pub(crate) b: usize,
    pub(crate) left: usize,
    pub(crate) right: usize,
}

/// The smallest convex solid around some points.
#[derive(Clone, Debug, PartialEq)]
pub struct Hull {
    pub(crate) corners: Vec<Vec3>,
    pub(crate) faces: Vec<Face>,
    pub(crate) edges: Vec<Edge>,
    pub(crate) bulk: Bulk,
    /// It has no inside: a point, a line or a triangle.
    pub(crate) flat: bool,
}

const NOTHING: Bulk = Bulk {
    volume: 0.0,
    centre: Vec3::ZERO,
    inertia: Mat3::ZERO,
};

/// Two directions square to `n` and to each other, with `a x b = n`.
pub(crate) fn across(n: Vec3) -> (Vec3, Vec3) {
    let least = if n.x.abs() < 0.6 { Vec3::X } else { Vec3::Y };
    let a = least.cross(n).normalized().unwrap_or(Vec3::Z);
    (a, n.cross(a))
}

/// The corners of the flat shape around `points`, which lie on a plane with normal `n`,
/// anticlockwise as seen against `n`. Points on the straight between two others are left out.
fn ring(points: &[Vec3], on: &[usize], n: Vec3, slack: f32) -> Vec<usize> {
    let (u, v) = across(n);
    let mut flat: Vec<(f32, f32, usize)> = on
        .iter()
        .filter_map(|&i| points.get(i).map(|p| (p.dot(u), p.dot(v), i)))
        .collect();
    flat.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let half = |walk: &mut dyn Iterator<Item = &(f32, f32, usize)>| {
        let mut out: Vec<(f32, f32, usize)> = Vec::new();
        for &p in walk {
            while let [.., a, b] = out.as_slice() {
                let (dx, dy) = (p.0 - a.0, p.1 - a.1);
                let turn = (b.0 - a.0) * dy - (b.1 - a.1) * dx;
                // How far `b` stands out of the straight from `a` to `p`.
                if turn > slack * dx.hypot(dy) {
                    break;
                }
                out.pop();
            }
            out.push(p);
        }
        out.pop();
        out
    };
    let mut around = half(&mut flat.iter());
    around.extend(half(&mut flat.iter().rev()));
    around.into_iter().map(|p| p.2).collect()
}

/// The points that stand out the most, looking from all around.
fn outstanding(points: &[Vec3]) -> Vec<Vec3> {
    let golden = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    let mut kept: Vec<Vec3> = Vec::new();
    for i in 0..MAX_CORNERS {
        let y = 1.0 - 2.0 * (i as f32 + 0.5) / MAX_CORNERS as f32;
        let r = (1.0 - y * y).max(0.0).sqrt();
        let (s, c) = (golden * i as f32).sin_cos();
        let way = Vec3::new(r * c, y, r * s);
        let best = points
            .iter()
            .max_by(|a, b| a.dot(way).total_cmp(&b.dot(way)));
        if let Some(p) = best.filter(|p| !kept.contains(p)) {
            kept.push(*p);
        }
    }
    kept
}

impl Hull {
    /// The hull of `points`. `None` when a number is not finite or they do not enclose anything.
    pub fn new(points: &[Vec3]) -> Option<Hull> {
        if points.len() > MAX_POINTS || !points.iter().all(|p| p.is_finite()) {
            return None;
        }
        let first = *points.first()?;
        let size = points
            .iter()
            .map(|p| (*p - first).length())
            .fold(0.0, f32::max);
        let slack = size * 1e-4;
        let mut apart: Vec<Vec3> = Vec::new();
        for p in points {
            let known = |q: &Vec3| (*q - *p).length() <= slack;
            if apart.len() <= MAX_CORNERS && !apart.iter().any(known) {
                apart.push(*p);
            }
        }
        let apart = if apart.len() > MAX_CORNERS {
            outstanding(points)
        } else {
            apart
        };
        let mut found: Vec<(Vec<usize>, Vec3)> = Vec::new();
        for (i, a) in apart.iter().enumerate() {
            for (j, b) in apart.iter().enumerate().skip(i + 1) {
                for (k, c) in apart.iter().enumerate().skip(j + 1) {
                    let square = (*b - *a).cross(*c - *a);
                    if square.length() <= slack * size {
                        continue;
                    }
                    let known = |(on, _): &(Vec<usize>, Vec3)| {
                        [i, j, k].iter().all(|x| on.binary_search(x).is_ok())
                    };
                    if found.iter().any(known) {
                        continue;
                    }
                    let Some(n) = square.normalized() else {
                        continue;
                    };
                    let (mut above, mut below) = (false, false);
                    for p in &apart {
                        let out = (*p - *a).dot(n);
                        above |= out > slack;
                        below |= out < -slack;
                        if above && below {
                            break;
                        }
                    }
                    let n = match (above, below) {
                        (true, true) => continue,
                        // All of them on one plane enclose nothing.
                        (false, false) => return None,
                        (true, false) => -n,
                        (false, true) => n,
                    };
                    let on = apart.iter().enumerate();
                    let on = on.filter(|(_, p)| (**p - *a).dot(n).abs() <= slack);
                    found.push((on.map(|(i, _)| i).collect(), n));
                }
            }
        }
        let faces = found
            .into_iter()
            .map(|(on, normal)| Face {
                around: ring(&apart, &on, normal, slack),
                normal,
            })
            .filter(|f| f.around.len() >= 3)
            .collect();
        Hull::made_of(&apart, faces)
    }

    /// Puts a solid together from its faces, which name places in `points`.
    fn made_of(points: &[Vec3], mut faces: Vec<Face>) -> Option<Hull> {
        let mut used: Vec<usize> = faces.iter().flat_map(|f| f.around.clone()).collect();
        used.sort_unstable();
        used.dedup();
        for i in faces.iter_mut().flat_map(|f| f.around.iter_mut()) {
            *i = used.binary_search(i).ok()?;
        }
        let corners: Vec<Vec3> = used
            .iter()
            .filter_map(|i| points.get(*i).copied())
            .collect();
        let mut sides: Vec<(usize, usize, usize)> = Vec::new();
        for (i, f) in faces.iter().enumerate() {
            let next = f.around.iter().cycle().skip(1);
            sides.extend(f.around.iter().zip(next).map(|(a, b)| (*a, *b, i)));
        }
        let edges = sides.iter().filter(|(a, b, _)| a < b).filter_map(|s| {
            let other = sides.iter().find(|o| o.0 == s.1 && o.1 == s.0)?;
            Some(Edge {
                a: s.0,
                b: s.1,
                left: s.2,
                right: other.2,
            })
        });
        let edges = edges.collect();
        let bulk = weigh(&corners, &faces)?;
        (faces.len() >= 4).then_some(Hull {
            corners,
            faces,
            edges,
            bulk,
            flat: false,
        })
    }

    /// The box that reaches `half` to every side.
    pub(crate) fn cuboid(half: Vec3) -> Option<Hull> {
        let ends = [-1.0, 1.0];
        let mut corners = Vec::with_capacity(8);
        for x in ends {
            for y in ends {
                for z in ends {
                    corners.push(Vec3::new(half.x * x, half.y * y, half.z * z));
                }
            }
        }
        let face = |normal: Vec3, around: [usize; 4]| Face {
            normal,
            around: around.to_vec(),
        };
        // A corner's place is 4 for its x, 2 for its y and 1 for its z.
        let faces = vec![
            face(Vec3::X, [4, 6, 7, 5]),
            face(-Vec3::X, [0, 1, 3, 2]),
            face(Vec3::Y, [2, 3, 7, 6]),
            face(-Vec3::Y, [0, 4, 5, 1]),
            face(Vec3::Z, [1, 5, 7, 3]),
            face(-Vec3::Z, [0, 2, 6, 4]),
        ];
        Hull::made_of(&corners, faces)
    }

    /// A cylinder around the y axis, of flat sides.
    pub(crate) fn cylinder(radius: f32, half: f32) -> Option<Hull> {
        let turn = |i: usize| std::f32::consts::TAU * i as f32 / SIDES as f32;
        let mut corners = Vec::with_capacity(SIDES * 2);
        for y in [-half, half] {
            for i in 0..SIDES {
                let (s, c) = turn(i).sin_cos();
                corners.push(Vec3::new(radius * c, y, radius * s));
            }
        }
        let mut faces = vec![
            Face {
                normal: -Vec3::Y,
                around: (0..SIDES).collect(),
            },
            Face {
                normal: Vec3::Y,
                around: (SIDES..SIDES * 2).rev().collect(),
            },
        ];
        for i in 0..SIDES {
            let next = (i + 1) % SIDES;
            let (s, c) = ((turn(i) + turn(i + 1)) * 0.5).sin_cos();
            faces.push(Face {
                normal: Vec3::new(c, 0.0, s),
                around: vec![i, i + SIDES, next + SIDES, next],
            });
        }
        Hull::made_of(&corners, faces)
    }

    /// A single point.
    pub(crate) fn point() -> Hull {
        Hull {
            corners: vec![Vec3::ZERO],
            faces: Vec::new(),
            edges: Vec::new(),
            bulk: NOTHING,
            flat: true,
        }
    }

    /// A line along the y axis that reaches `half` both ways.
    pub(crate) fn line(half: f32) -> Hull {
        Hull {
            corners: vec![Vec3::Y * -half, Vec3::Y * half],
            // The faces are ones it does not have.
            edges: vec![Edge {
                a: 0,
                b: 1,
                left: usize::MAX,
                right: usize::MAX,
            }],
            ..Hull::point()
        }
    }

    /// What every triangle has in common. Its first face is the one that is anticlockwise.
    pub(crate) fn triangle() -> Hull {
        let edge = |a: usize, b: usize| Edge {
            a,
            b,
            left: 0,
            right: 1,
        };
        let face = |normal: Vec3, around: [usize; 3]| Face {
            normal,
            around: around.to_vec(),
        };
        Hull {
            corners: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            faces: vec![face(Vec3::Z, [0, 1, 2]), face(-Vec3::Z, [0, 2, 1])],
            edges: vec![edge(0, 1), edge(1, 2), edge(2, 0)],
            bulk: NOTHING,
            flat: true,
        }
    }

    /// Its corners.
    pub fn corners(&self) -> &[Vec3] {
        &self.corners
    }

    /// The two corners of each of its edges.
    pub fn edges(&self) -> impl Iterator<Item = (Vec3, Vec3)> + '_ {
        self.edges.iter().filter_map(|e| {
            let (a, b) = (self.corners.get(e.a)?, self.corners.get(e.b)?);
            Some((*a, *b))
        })
    }
}

/// Adds up the wedges from a point inside to every face.
fn weigh(corners: &[Vec3], faces: &[Face]) -> Option<Bulk> {
    let middle = corners.iter().fold(Vec3::ZERO, |sum, p| sum + *p) / corners.len().max(1) as f32;
    let at = |i: &usize| corners.get(*i).map(|p| *p - middle);
    let (mut volume, mut centre, mut spread) = (0.0, Vec3::ZERO, Mat3::ZERO);
    for f in faces {
        let a = at(f.around.first()?)?;
        for (b, c) in f.around.iter().skip(1).zip(f.around.iter().skip(2)) {
            let (b, c) = (at(b)?, at(c)?);
            let six = a.dot(b.cross(c));
            let sum = a + b + c;
            volume += six / 6.0;
            centre = centre + sum * (six / 24.0);
            let own = [a, b, c, sum]
                .iter()
                .fold(Mat3::ZERO, |m, p| m.plus(Mat3::outer(*p, *p)));
            spread = spread.plus(own.scaled(six / 120.0));
        }
    }
    if !(volume > 0.0 && volume.is_finite()) {
        return None;
    }
    let centre = centre / volume;
    let spread = spread.scaled(1.0 / volume);
    let spread = spread.plus(Mat3::outer(centre, centre).scaled(-1.0));
    let all = Vec3::new(1.0, 1.0, 1.0) * spread.trace();
    Some(Bulk {
        volume,
        centre: centre + middle,
        inertia: Mat3::diagonal(all).plus(spread.scaled(-1.0)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// Every face looks out, is flat, and every edge is where two of them meet.
    fn sound(h: &Hull) {
        // Corners less edges plus faces is two for every solid without holes.
        assert_eq!(h.corners.len() + h.faces.len(), h.edges.len() + 2, "{h:?}");
        for f in &h.faces {
            let on = h.corners[f.around[0]].dot(f.normal);
            for p in &h.corners {
                assert!(p.dot(f.normal) <= on + 1e-3);
            }
            let (a, b, c) = (
                h.corners[f.around[0]],
                h.corners[f.around[1]],
                h.corners[f.around[2]],
            );
            assert!((b - a).cross(c - b).dot(f.normal) > 0.0, "clockwise");
        }
    }

    #[test]
    fn a_box_weighs_what_the_book_says() {
        let h = Hull::cuboid(v(1.0, 2.0, 3.0)).unwrap();
        sound(&h);
        assert_eq!((h.corners.len(), h.edges.len()), (8, 12));
        assert!((h.bulk.volume - 48.0).abs() < 1e-3);
        assert!(h.bulk.centre.length() < 1e-5);
        let i = h.bulk.inertia;
        assert!((i.x.x - 13.0 / 3.0).abs() < 1e-3, "{i:?}");
        assert!((i.y.y - 10.0 / 3.0).abs() < 1e-3);
        assert!((i.z.z - 5.0 / 3.0).abs() < 1e-3);
        assert!(i.x.y.abs() < 1e-4 && i.y.z.abs() < 1e-4);
    }

    #[test]
    fn a_cylinder_is_close_to_a_round_one() {
        let h = Hull::cylinder(1.0, 2.0).unwrap();
        sound(&h);
        let round = std::f32::consts::PI * 4.0;
        assert!((h.bulk.volume / round - 1.0).abs() < 0.02);
        assert!((h.bulk.inertia.y.y - 0.5).abs() < 0.02);
        assert!((h.bulk.inertia.x.x - (0.25 + 16.0 / 12.0)).abs() < 0.02);
    }

    #[test]
    fn points_inside_and_on_faces_are_left_out() {
        let mut points: Vec<Vec3> = Hull::cuboid(v(1.0, 1.0, 1.0)).unwrap().corners;
        points.extend([
            v(0.0, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(1.0, 1.0, 0.0),
            v(1.0, 1.0, 1.0),
        ]);
        let h = Hull::new(&points).unwrap();
        sound(&h);
        assert_eq!((h.corners.len(), h.faces.len()), (8, 6));
        assert!((h.bulk.volume - 8.0).abs() < 1e-3);
        // A corner cut off moves the middle away from it.
        let tip = Hull::new(&[v(0.0, 0.0, 0.0), Vec3::X, Vec3::Y, Vec3::Z]).unwrap();
        sound(&tip);
        assert!((tip.bulk.volume - 1.0 / 6.0).abs() < 1e-5);
        assert!((tip.bulk.centre - v(0.25, 0.25, 0.25)).length() < 1e-5);
    }

    #[test]
    fn a_cloud_of_points_becomes_a_solid_of_few_corners() {
        let mut points = Vec::new();
        for i in 0..40 {
            for j in 0..40 {
                let (s, c) = (i as f32 * 0.16).sin_cos();
                let (t, d) = (j as f32 * 0.08).sin_cos();
                points.push(v(s * t, d, c * t) * 2.0);
            }
        }
        let h = Hull::new(&points).unwrap();
        sound(&h);
        assert!(h.corners.len() <= MAX_CORNERS);
        let ball = 4.0 / 3.0 * std::f32::consts::PI * 8.0;
        assert!((0.85..1.0).contains(&(h.bulk.volume / ball)));
    }

    #[test]
    fn what_encloses_nothing_is_refused() {
        let flat = [Vec3::ZERO, Vec3::X, Vec3::Y, v(1.0, 1.0, 0.0)];
        assert!(Hull::new(&flat).is_none());
        assert!(Hull::new(&[]).is_none());
        assert!(Hull::new(&[Vec3::ZERO; 9]).is_none());
        assert!(Hull::new(&[Vec3::ZERO, Vec3::X, Vec3::Y, v(0.0, 0.0, f32::NAN)]).is_none());
    }
}
