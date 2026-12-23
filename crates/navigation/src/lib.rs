// SPDX-License-Identifier: MIT
//! Navigation: walkable surfaces and the shortest ways across them.
//!
//! A [`Map`] joins the [`Area`]s of a scene and finds the way between two points. An [`Agent`]
//! follows one and says what happens on it. Both work in space; a flat scene uses the ground plane,
//! its y as z. [`triangles`] cuts a flat outline with holes into the polygons of an area.
//!
//! Everything is hostile input: non-finite points are rejected, sizes are capped
//! ([`MAX_VERTICES`], [`MAX_POLYGONS`]) and loops are bounded.

mod agent;
mod avoid;
mod map;
pub use agent::{Agent, Event, Goal};
pub use avoid::{safe_velocity, Mover, Wall, Wish, MAX_NEIGHBOURS};
pub use map::{length, Area, Link, Map, Margins, Shape, MAX_POLYGONS};

use orbe_math::Vec2;

/// Most vertices (outline plus holes) one mesh accepts.
pub const MAX_VERTICES: usize = 2_000;
const EPS: f32 = 1e-5;

fn at(p: &[Vec2], i: usize) -> Vec2 {
    p.get(i).copied().unwrap_or_default()
}

fn area2(p: &[Vec2]) -> f32 {
    let mut a = 0.0;
    for i in 0..p.len() {
        let (u, v) = (at(p, i), at(p, (i + 1) % p.len()));
        a += u.x * v.y - v.x * u.y;
    }
    a
}

fn orient(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    (b - a).cross(c - a)
}

fn same(a: Vec2, b: Vec2) -> bool {
    a.x == b.x && a.y == b.y
}

fn in_triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    orient(a, b, p) >= -EPS && orient(b, c, p) >= -EPS && orient(c, a, p) >= -EPS
}

/// Whether segments `ab` and `cd` cross at a point interior to both.
fn crosses(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let (d1, d2) = (orient(a, b, c), orient(a, b, d));
    let (d3, d4) = (orient(c, d, a), orient(c, d, b));
    ((d1 > EPS && d2 < -EPS) || (d1 < -EPS && d2 > EPS))
        && ((d3 > EPS && d4 < -EPS) || (d3 < -EPS && d4 > EPS))
}

fn clean(poly: &[Vec2]) -> Vec<Vec2> {
    let mut out: Vec<Vec2> = Vec::with_capacity(poly.len());
    for &p in poly {
        if out.last().is_none_or(|l| !same(*l, p)) {
            out.push(p);
        }
    }
    while out.len() > 1
        && out
            .first()
            .zip(out.last())
            .is_some_and(|(a, b)| same(*a, *b))
    {
        out.pop();
    }
    out
}

/// Whether `m` sees `v` without crossing any edge of the polygons.
fn visible(m: Vec2, v: Vec2, polys: &[&[Vec2]]) -> bool {
    for poly in polys {
        for i in 0..poly.len() {
            let (c, d) = (at(poly, i), at(poly, (i + 1) % poly.len()));
            if crosses(m, v, c, d) {
                return false;
            }
        }
    }
    true
}

fn bridge(outline: &mut Vec<Vec2>, hole: &[Vec2], rest: &[Vec<Vec2>]) -> bool {
    let Some((mi, &m)) = hole
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.x.total_cmp(&b.1.x))
    else {
        return true;
    };
    let mut order: Vec<usize> = (0..outline.len()).collect();
    order.sort_by(|&a, &b| {
        (at(outline, a) - m)
            .length_squared()
            .total_cmp(&(at(outline, b) - m).length_squared())
    });
    let mut polys: Vec<&[Vec2]> = vec![outline.as_slice(), hole];
    polys.extend(rest.iter().map(|h| h.as_slice()));
    let Some(&iv) = order.iter().find(|&&i| visible(m, at(outline, i), &polys)) else {
        return false;
    };
    let v = at(outline, iv);
    let mut merged: Vec<Vec2> = outline.get(..=iv).unwrap_or_default().to_vec();
    for k in 0..hole.len() {
        merged.push(at(hole, (mi + k) % hole.len()));
    }
    merged.push(m);
    merged.push(v);
    merged.extend_from_slice(outline.get(iv + 1..).unwrap_or_default());
    *outline = merged;
    true
}

fn ear_clip(poly: &[Vec2]) -> Option<Vec<[usize; 3]>> {
    let mut idx: Vec<usize> = (0..poly.len()).collect();
    let mut tris = Vec::new();
    let mut guard = poly.len() * poly.len() + 16;
    while idx.len() > 3 {
        if guard == 0 {
            return None;
        }
        guard -= 1;
        let n = idx.len();
        let mut clipped = false;
        for k in 0..n {
            let pick = |j: usize| idx.get(j).copied().unwrap_or_default();
            let (ia, ib, ic) = (pick((k + n - 1) % n), pick(k), pick((k + 1) % n));
            let (a, b, c) = (at(poly, ia), at(poly, ib), at(poly, ic));
            let o = orient(a, b, c);
            if o.abs() <= EPS {
                idx.remove(k);
                clipped = true;
                break;
            }
            if o < 0.0 {
                continue;
            }
            let blocked = idx.iter().any(|&j| {
                let p = at(poly, j);
                j != ia
                    && j != ib
                    && j != ic
                    && !same(p, a)
                    && !same(p, b)
                    && !same(p, c)
                    && in_triangle(p, a, b, c)
            });
            if !blocked {
                tris.push([ia, ib, ic]);
                idx.remove(k);
                clipped = true;
                break;
            }
        }
        if !clipped {
            return None;
        }
    }
    if let [a, b, c] = idx[..] {
        if orient(at(poly, a), at(poly, b), at(poly, c)).abs() > EPS {
            tris.push([a, b, c]);
        }
    }
    Some(tris)
}

/// Cuts a walkable `outline` with `holes` in it into triangles: their corners, and each triangle as
/// three places among them. `None` when the input is degenerate, too big, non-finite, or a hole
/// cannot be joined to the outline.
pub fn triangles(outline: &[Vec2], holes: &[Vec<Vec2>]) -> Option<(Vec<Vec2>, Vec<[usize; 3]>)> {
    let total = outline.len() + holes.iter().map(Vec::len).sum::<usize>();
    if total > MAX_VERTICES
        || outline
            .iter()
            .chain(holes.iter().flatten())
            .any(|p| !p.is_finite())
    {
        return None;
    }
    let mut poly = clean(outline);
    if poly.len() < 3 || area2(&poly).abs() <= EPS {
        return None;
    }
    if area2(&poly) < 0.0 {
        poly.reverse();
    }
    let mut hs: Vec<Vec<Vec2>> = holes
        .iter()
        .map(|h| clean(h))
        .filter(|h| h.len() >= 3 && area2(h).abs() > EPS)
        .collect();
    for h in &mut hs {
        if area2(h) > 0.0 {
            h.reverse();
        }
    }
    hs.sort_by(|a, b| {
        let mx = |h: &Vec<Vec2>| h.iter().map(|p| p.x).fold(f32::MIN, f32::max);
        mx(b).total_cmp(&mx(a))
    });
    while !hs.is_empty() {
        let hole = hs.remove(0);
        if !bridge(&mut poly, &hole, &hs) {
            return None;
        }
    }
    let tris = ear_clip(&poly)?;
    if tris.is_empty() {
        return None;
    }
    Some((poly, tris))
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }
    fn square(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
        vec![v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1)]
    }
    fn covered(outline: &[Vec2], holes: &[Vec<Vec2>]) -> f32 {
        let (corners, triangles) = triangles(outline, holes).unwrap();
        triangles
            .iter()
            .map(|t| orient(corners[t[0]], corners[t[1]], corners[t[2]]) / 2.0)
            .inspect(|a| assert!(*a > 0.0, "a triangle the wrong way round"))
            .sum()
    }

    #[test]
    fn triangles_cover_the_outline_but_not_its_holes() {
        let room = square(0.0, 0.0, 100.0, 100.0);
        assert_eq!(triangles(&room, &[]).unwrap().1.len(), 2);
        let holes = [
            square(20.0, 20.0, 40.0, 40.0),
            square(60.0, 60.0, 80.0, 80.0),
        ];
        assert!((covered(&room, &holes) - 9200.0).abs() < 0.1);
        let mut clockwise = room.clone();
        clockwise.reverse();
        assert!((covered(&clockwise, &holes[..1]) - 9600.0).abs() < 0.1);
        let bend = [
            v(0.0, 0.0),
            v(100.0, 0.0),
            v(100.0, 100.0),
            v(80.0, 100.0),
            v(80.0, 20.0),
            v(0.0, 20.0),
        ];
        assert!((covered(&bend, &[]) - 3600.0).abs() < 0.1);
    }

    #[test]
    fn an_outline_that_is_no_outline_gives_nothing() {
        assert!(triangles(&[v(0.0, 0.0), v(f32::NAN, 1.0), v(1.0, 1.0)], &[]).is_none());
        assert!(triangles(&[v(0.0, 0.0), v(1.0, 1.0)], &[]).is_none());
        assert!(triangles(&[v(0.0, 0.0), v(1.0, 1.0), v(2.0, 2.0)], &[]).is_none());
        let big: Vec<Vec2> = (0..MAX_VERTICES + 1)
            .map(|i| v(i as f32, (i * i % 7) as f32))
            .collect();
        assert!(triangles(&big, &[]).is_none());
    }
}
