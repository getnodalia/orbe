// SPDX-License-Identifier: MIT
//! The distance between two convex shapes that are apart.

use orbe_math::Vec3;
use std::ops::{Add, Mul, Sub};

/// Most rounds of getting closer.
const ROUNDS: usize = 48;

/// Three numbers with twice the digits: the ground of a race track is thousands of times longer
/// than the gap under a wheel, and the short ones lose the gap.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Wide {
    x: f64,
    y: f64,
    z: f64,
}

impl Wide {
    const ZERO: Wide = Wide {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    fn of(v: Vec3) -> Wide {
        let [x, y, z] = [v.x, v.y, v.z].map(f64::from);
        Wide { x, y, z }
    }

    fn short(self) -> Vec3 {
        Vec3::new(self.x as f32, self.y as f32, self.z as f32)
    }

    fn dot(self, o: Wide) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    fn cross(self, o: Wide) -> Wide {
        Wide {
            x: self.y * o.z - self.z * o.y,
            y: self.z * o.x - self.x * o.z,
            z: self.x * o.y - self.y * o.x,
        }
    }

    fn length_squared(self) -> f64 {
        self.dot(self)
    }
}

impl Add for Wide {
    type Output = Wide;
    fn add(self, o: Wide) -> Wide {
        Wide {
            x: self.x + o.x,
            y: self.y + o.y,
            z: self.z + o.z,
        }
    }
}

impl Sub for Wide {
    type Output = Wide;
    fn sub(self, o: Wide) -> Wide {
        self + o * -1.0
    }
}

impl Mul<f64> for Wide {
    type Output = Wide;
    fn mul(self, by: f64) -> Wide {
        Wide {
            x: self.x * by,
            y: self.y * by,
            z: self.z * by,
        }
    }
}

/// A point of the difference of two shapes, and the points it comes from.
#[derive(Clone, Copy, Debug)]
struct Corner {
    apart: Wide,
    a: Wide,
    b: Wide,
}

/// The point that lies furthest `way`.
pub(crate) fn furthest(points: &[Vec3], way: Vec3) -> Option<Vec3> {
    let mut best: Option<(f32, Vec3)> = None;
    for &p in points {
        let d = p.dot(way);
        if best.is_none_or(|(most, _)| d > most) {
            best = Some((d, p));
        }
    }
    best.map(|(_, p)| p)
}

/// The same, for a way with more digits.
fn furthest_wide(points: &[Vec3], way: Wide) -> Option<Wide> {
    let mut best: Option<(f64, Wide)> = None;
    for p in points.iter().map(|p| Wide::of(*p)) {
        let d = p.dot(way);
        if best.is_none_or(|(most, _)| d > most) {
            best = Some((d, p));
        }
    }
    best.map(|(_, p)| p)
}

/// How much of each corner makes the point of them that is closest to zero, when that point is
/// between them and not on the rim.
fn shares(of: &[Corner]) -> Option<[f64; 3]> {
    let inside = |v: f64| v >= 0.0;
    match of {
        [_] => Some([1.0, 0.0, 0.0]),
        [p, q] => {
            let along = q.apart - p.apart;
            let t = -p.apart.dot(along) / along.length_squared();
            (inside(t) && inside(1.0 - t)).then_some([1.0 - t, t, 0.0])
        }
        [p, q, r] => {
            let (u, v) = (q.apart - p.apart, r.apart - p.apart);
            let (uu, uv, vv) = (u.dot(u), u.dot(v), v.dot(v));
            let (up, vp) = (-p.apart.dot(u), -p.apart.dot(v));
            let all = uu * vv - uv * uv;
            let (s, t) = ((vv * up - uv * vp) / all, (uu * vp - uv * up) / all);
            (inside(s) && inside(t) && inside(1.0 - s - t)).then_some([1.0 - s - t, s, t])
        }
        _ => None,
    }
}

/// Whether zero is inside the four corners.
fn encloses([p, q, r, s]: [Corner; 4]) -> bool {
    let side = |a: Wide, b: Wide, c: Wide, d: Wide| {
        let n = (b - a).cross(c - a);
        let (zero, other) = (-n.dot(a), n.dot(d - a));
        zero * other >= 0.0 && other != 0.0
    };
    let (p, q, r, s) = (p.apart, q.apart, r.apart, s.apart);
    side(p, q, r, s) && side(q, r, s, p) && side(r, s, p, q) && side(s, p, q, r)
}

/// The closest points of the smallest convex solids around `a` and `b`; `None` when they meet.
pub(crate) fn closest(a: &[Vec3], b: &[Vec3]) -> Option<(Vec3, Vec3)> {
    let (first, second) = (Wide::of(*a.first()?), Wide::of(*b.first()?));
    let mut simplex = vec![Corner {
        apart: second - first,
        a: first,
        b: second,
    }];
    let mut best = (second - first, first, second);
    for _ in 0..ROUNDS {
        let way = best.0;
        let long = way.length_squared();
        if long <= 0.0 || !long.is_finite() {
            return None;
        }
        let (pa, pb) = (furthest_wide(a, way)?, furthest_wide(b, way * -1.0)?);
        let new = Corner {
            apart: pb - pa,
            a: pa,
            b: pb,
        };
        // Nothing is closer than what is already known, as far as numbers go.
        let known = simplex.iter().any(|c| c.a == pa && c.b == pb);
        if known || long - new.apart.dot(way) <= long * 1e-9 {
            break;
        }
        simplex.push(new);
        if let [p, q, r, s] = simplex[..] {
            if encloses([p, q, r, s]) {
                return None;
            }
        }
        // The closest point is on one of the parts the new corner belongs to.
        let last = simplex.len() - 1;
        let mut found: Option<(Wide, Wide, Wide, Vec<Corner>)> = None;
        for parts in 0_u32..1 << last {
            let part: Vec<Corner> = simplex
                .iter()
                .enumerate()
                .filter(|(i, _)| *i == last || parts & (1 << i) != 0)
                .map(|(_, c)| *c)
                .collect();
            let Some(share) = shares(&part) else { continue };
            let sum = |of: fn(&Corner) -> Wide| {
                let each = part.iter().zip(share);
                each.fold(Wide::ZERO, |sum, (c, s)| sum + of(c) * s)
            };
            let at = sum(|c| c.apart);
            let closer = |to: Wide| at.length_squared() < to.length_squared();
            if found.as_ref().is_none_or(|f| closer(f.0)) {
                found = Some((at, sum(|c| c.a), sum(|c| c.b), part));
            }
        }
        let (at, pa, pb, part) = found?;
        if at.length_squared() >= long {
            break;
        }
        best = (at, pa, pb);
        simplex = part;
    }
    Some((best.1.short(), best.2.short()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn cube(at: Vec3, h: f32) -> Vec<Vec3> {
        let e = [-h, h];
        let mut out = Vec::new();
        for x in e {
            for y in e {
                for z in e {
                    out.push(at + v(x, y, z));
                }
            }
        }
        out
    }

    #[test]
    fn corners_edges_and_faces() {
        let a = cube(Vec3::ZERO, 1.0);
        let far = |b: &[Vec3]| closest(&a, b).map(|(p, q)| (q - p).length());
        let near = |d: Option<f32>, want: f32| (d.unwrap() - want).abs() < 1e-4;
        assert!(near(far(&[v(0.3, 4.0, 0.2)]), 3.0));
        assert!(near(far(&[v(4.0, 5.0, 0.2)]), 5.0));
        assert!(near(far(&[v(2.0, 3.0, 3.0)]), 3.0));
        assert!(near(far(&cube(v(3.0, 0.5, 0.1), 1.0)), 1.0));
        assert!(near(far(&[v(-9.0, 2.0, 0.0), v(9.0, 2.0, 0.5)]), 1.0));
        assert!(far(&[v(0.1, 0.2, 0.3)]).is_none());
        assert!(far(&cube(v(1.5, 1.5, 1.5), 1.0)).is_none());
        assert!(closest(&a, &[]).is_none());
    }

    #[test]
    fn a_huge_floor_is_as_exact_as_a_small_one() {
        let half = v(200.0, 0.5, 2000.0);
        let floor: Vec<Vec3> = cube(Vec3::ZERO, 1.0)
            .iter()
            .map(|p| v(p.x * half.x, p.y * half.y - 0.5, p.z * half.z))
            .collect();
        for i in 0..400 {
            let at = v(
                (i as f32 * 0.37).sin() * 150.0,
                0.02 + 0.01 * (i % 90) as f32,
                (i as f32 * 0.71).cos() * 1900.0,
            );
            let (p, q) = closest(&floor, &[at]).unwrap();
            assert!((q - p).length() - at.y < 1e-3, "{at:?} {p:?}");
            assert!((p - v(at.x, 0.0, at.z)).length() < 1e-2, "{at:?} {p:?}");
        }
    }

    #[test]
    fn it_agrees_with_looking_everywhere() {
        // Points of a triangle against points of another, many ways round.
        let mut seed = 7_u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 65_536.0 * 4.0 - 2.0
        };
        for _ in 0..200 {
            let a = [(); 3].map(|()| v(next(), next(), next()));
            let b = [(); 3].map(|()| v(next(), next(), next() + 3.0));
            let grid = |t: [Vec3; 3]| {
                let mut out = Vec::new();
                for i in 0..=20 {
                    for j in 0..=20 - i {
                        let (s, u) = (i as f32 / 20.0, j as f32 / 20.0);
                        out.push(t[0] * (1.0 - s - u) + t[1] * s + t[2] * u);
                    }
                }
                out
            };
            let (ga, gb) = (grid(a), grid(b));
            let least = ga
                .iter()
                .flat_map(|p| gb.iter().map(move |q| (*q - *p).length()))
                .fold(f32::INFINITY, f32::min);
            let found = closest(&a, &b).map_or(0.0, |(p, q)| (q - p).length());
            assert!(found <= least + 1e-3, "{found} {least}");
            assert!(found >= least - 0.3, "{found} {least}");
        }
    }
}
