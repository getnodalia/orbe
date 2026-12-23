// SPDX-License-Identifier: MIT
//! The distance between two convex shapes that are apart.

use orbe_math::Vec3;

/// Most rounds of getting closer.
const ROUNDS: usize = 48;

/// A point of the difference of two shapes, and the points it comes from.
#[derive(Clone, Copy, Debug)]
struct Corner {
    apart: Vec3,
    a: Vec3,
    b: Vec3,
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

/// How much of each corner makes the point of them that is closest to zero, when that point is
/// between them and not on the rim.
fn shares(of: &[Corner]) -> Option<[f32; 3]> {
    let inside = |v: f32| v >= 0.0;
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
    let side = |a: Vec3, b: Vec3, c: Vec3, d: Vec3| {
        let n = (b - a).cross(c - a);
        let (zero, other) = (-n.dot(a), n.dot(d - a));
        zero * other >= 0.0 && other != 0.0
    };
    let (p, q, r, s) = (p.apart, q.apart, r.apart, s.apart);
    side(p, q, r, s) && side(q, r, s, p) && side(r, s, p, q) && side(s, p, q, r)
}

/// The closest points of the smallest convex solids around `a` and `b`; `None` when they meet.
pub(crate) fn closest(a: &[Vec3], b: &[Vec3]) -> Option<(Vec3, Vec3)> {
    let (first, second) = (*a.first()?, *b.first()?);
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
        let (pa, pb) = (furthest(a, way)?, furthest(b, -way)?);
        let new = Corner {
            apart: pb - pa,
            a: pa,
            b: pb,
        };
        // Nothing is closer than what is already known, as far as numbers go.
        let known = simplex.iter().any(|c| c.a == pa && c.b == pb);
        if known || long - new.apart.dot(way) <= long * 1e-6 {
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
        let mut found: Option<(Vec3, Vec3, Vec3, Vec<Corner>)> = None;
        for parts in 0_u32..1 << last {
            let part: Vec<Corner> = simplex
                .iter()
                .enumerate()
                .filter(|(i, _)| *i == last || parts & (1 << i) != 0)
                .map(|(_, c)| *c)
                .collect();
            let Some(share) = shares(&part) else { continue };
            let sum = |of: fn(&Corner) -> Vec3| {
                let each = part.iter().zip(share);
                each.fold(Vec3::ZERO, |sum, (c, s)| sum + of(c) * s)
            };
            let at = sum(|c| c.apart);
            let closer = |to: Vec3| at.length_squared() < to.length_squared();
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
    Some((best.1, best.2))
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
