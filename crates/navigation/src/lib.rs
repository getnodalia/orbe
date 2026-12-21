// SPDX-License-Identifier: MIT
//! 2D navigation meshes and shortest paths.
//!
//! [`NavMesh::build`] takes a walkable outline and any number of holes (obstacles), joins the holes
//! to the outline with bridges and triangulates the result by ear clipping. [`NavMesh::path`] finds
//! the corridor of triangles with A* and pulls the string tight across it (the funnel algorithm), so
//! the answer is the true shortest path around the corners, not a line through triangle centres.
//!
//! Everything is hostile input: non-finite points are rejected, sizes are capped
//! ([`MAX_VERTICES`]) and loops are bounded.

use orbe_math::Vec2;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

/// Most vertices (outline plus holes) one mesh accepts.
pub const MAX_VERTICES: usize = 2_000;
const EPS: f32 = 1e-5;

type Edge = ((u32, u32), (u32, u32));

/// A triangulated walkable area.
#[derive(Clone, Debug)]
pub struct NavMesh {
    pts: Vec<Vec2>,
    tris: Vec<[usize; 3]>,
    /// For each triangle edge `i` (from corner `i` to `i + 1`), the triangle across it.
    next: Vec<[Option<usize>; 3]>,
}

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

impl NavMesh {
    /// Builds a mesh from a walkable `outline` and the `holes` inside it. `None` when the input is
    /// degenerate, too big, non-finite, or a hole cannot be joined to the outline.
    pub fn build(outline: &[Vec2], holes: &[Vec<Vec2>]) -> Option<NavMesh> {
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
        let key = |p: Vec2| (p.x.to_bits(), p.y.to_bits());
        let mut edges: HashMap<Edge, (usize, usize)> = HashMap::new();
        for (t, tri) in tris.iter().enumerate() {
            for e in 0..3 {
                let corner = |i: usize| tri.get(i % 3).copied().unwrap_or_default();
                let (a, b) = (at(&poly, corner(e)), at(&poly, corner(e + 1)));
                edges.insert((key(a), key(b)), (t, e));
            }
        }
        let mut next = vec![[None; 3]; tris.len()];
        for (t, tri) in tris.iter().enumerate() {
            for e in 0..3 {
                let corner = |i: usize| tri.get(i % 3).copied().unwrap_or_default();
                let (a, b) = (at(&poly, corner(e)), at(&poly, corner(e + 1)));
                if let Some(&(u, _)) = edges.get(&(key(b), key(a))) {
                    if u != t {
                        if let Some(slot) = next.get_mut(t).and_then(|n| n.get_mut(e)) {
                            *slot = Some(u);
                        }
                    }
                }
            }
        }
        Some(NavMesh {
            pts: poly,
            tris,
            next,
        })
    }

    /// How many triangles the mesh has.
    pub fn triangle_count(&self) -> usize {
        self.tris.len()
    }

    fn corner(&self, t: usize, i: usize) -> Vec2 {
        self.tris
            .get(t)
            .and_then(|tri| tri.get(i % 3))
            .and_then(|&v| self.pts.get(v))
            .copied()
            .unwrap_or_default()
    }

    fn centroid(&self, t: usize) -> Vec2 {
        (self.corner(t, 0) + self.corner(t, 1) + self.corner(t, 2)) / 3.0
    }

    /// The triangle holding `p`, if any.
    pub fn locate(&self, p: Vec2) -> Option<usize> {
        (0..self.tris.len())
            .find(|&t| in_triangle(p, self.corner(t, 0), self.corner(t, 1), self.corner(t, 2)))
    }

    /// The nearest point of the mesh to `p` and the triangle holding it.
    pub fn closest(&self, p: Vec2) -> Option<(Vec2, usize)> {
        if let Some(t) = self.locate(p) {
            return Some((p, t));
        }
        let mut best: Option<(f32, Vec2, usize)> = None;
        for t in 0..self.tris.len() {
            for e in 0..3 {
                let (a, b) = (self.corner(t, e), self.corner(t, e + 1));
                let ab = b - a;
                let len2 = ab.length_squared();
                let s = if len2 > 0.0 {
                    ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let q = a + ab * s;
                let d = (p - q).length_squared();
                if best.is_none_or(|(bd, _, _)| d < bd) {
                    best = Some((d, q, t));
                }
            }
        }
        best.map(|(_, q, t)| (q, t))
    }

    fn corridor(&self, from: usize, to: usize) -> Option<Vec<usize>> {
        if from == to {
            return Some(vec![from]);
        }
        let goal = self.centroid(to);
        let mut g = vec![f32::INFINITY; self.tris.len()];
        let mut came: Vec<Option<usize>> = vec![None; self.tris.len()];
        let mut open = BinaryHeap::new();
        *g.get_mut(from)? = 0.0;
        open.push(Reverse((0u32, from)));
        while let Some(Reverse((_, t))) = open.pop() {
            if t == to {
                let mut path = vec![t];
                let mut cur = t;
                while let Some(Some(p)) = came.get(cur) {
                    path.push(*p);
                    cur = *p;
                }
                path.reverse();
                return Some(path);
            }
            let here = self.centroid(t);
            let gt = *g.get(t)?;
            for n in self.next.get(t)?.iter().flatten() {
                let cost = gt + (self.centroid(*n) - here).length();
                if cost < *g.get(*n)? {
                    *g.get_mut(*n)? = cost;
                    *came.get_mut(*n)? = Some(t);
                    let f = cost + (goal - self.centroid(*n)).length();
                    open.push(Reverse((f.to_bits(), *n)));
                }
            }
        }
        None
    }

    /// The shortest path from `from` to `to`, both first moved onto the mesh. It starts at `from`
    /// (moved onto the mesh) and ends at `to` (moved onto the mesh). Empty when the mesh is empty or
    /// the two are in separate parts.
    pub fn path(&self, from: Vec2, to: Vec2) -> Vec<Vec2> {
        let (Some((a, ta)), Some((b, tb))) = (self.closest(from), self.closest(to)) else {
            return Vec::new();
        };
        let Some(tris) = self.corridor(ta, tb) else {
            return Vec::new();
        };
        let mut left = vec![a];
        let mut right = vec![a];
        for w in tris.windows(2) {
            let (Some(&t), Some(&u)) = (w.first(), w.get(1)) else {
                continue;
            };
            let e = self
                .next
                .get(t)
                .and_then(|n| n.iter().position(|x| *x == Some(u)));
            if let Some(e) = e {
                left.push(self.corner(t, e + 1));
                right.push(self.corner(t, e));
            }
        }
        left.push(b);
        right.push(b);
        funnel(&left, &right)
    }
}

fn tri2(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    orient(a, b, c)
}

fn funnel(left: &[Vec2], right: &[Vec2]) -> Vec<Vec2> {
    let n = left.len().min(right.len());
    let (Some(&start), Some(&end)) = (left.first(), left.get(n.wrapping_sub(1))) else {
        return Vec::new();
    };
    let mut out = vec![start];
    let (mut apex, mut pl, mut pr) = (start, start, start);
    let (mut li, mut ri) = (0usize, 0usize);
    let mut i = 1;
    let mut budget = n * n + 16;
    while i < n && budget > 0 {
        budget -= 1;
        let (l, r) = (at(left, i), at(right, i));
        // Tighten the right side.
        if tri2(apex, pr, r) >= 0.0 {
            if same(apex, pr) || tri2(apex, pl, r) < 0.0 {
                pr = r;
                ri = i;
            } else {
                out.push(pl);
                apex = pl;
                let at = li;
                pl = apex;
                pr = apex;
                li = at;
                ri = at;
                i = at + 1;
                continue;
            }
        }
        // Tighten the left side.
        if tri2(apex, pl, l) <= 0.0 {
            if same(apex, pl) || tri2(apex, pr, l) > 0.0 {
                pl = l;
                li = i;
            } else {
                out.push(pr);
                apex = pr;
                let at = ri;
                pl = apex;
                pr = apex;
                li = at;
                ri = at;
                i = at + 1;
                continue;
            }
        }
        i += 1;
    }
    if out.last().is_none_or(|l| !same(*l, end)) {
        out.push(end);
    }
    out
}

/// Length of a path.
pub fn length(path: &[Vec2]) -> f32 {
    path.windows(2)
        .map(|w| {
            w.first()
                .zip(w.get(1))
                .map_or(0.0, |(a, b)| (*b - *a).length())
        })
        .sum()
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
    fn close(a: Vec2, b: Vec2) -> bool {
        (a - b).length() < 1e-3
    }

    #[test]
    fn an_open_room_gives_a_straight_line() {
        let m = NavMesh::build(&square(0.0, 0.0, 100.0, 100.0), &[]).unwrap();
        assert_eq!(m.triangle_count(), 2);
        let p = m.path(v(10.0, 10.0), v(90.0, 80.0));
        assert_eq!(p.len(), 2);
        assert!(close(p[0], v(10.0, 10.0)) && close(p[1], v(90.0, 80.0)));
    }

    #[test]
    fn a_wall_is_walked_round_by_its_corner() {
        // An L-shaped corridor: go right, then up.
        let l = vec![
            v(0.0, 0.0),
            v(100.0, 0.0),
            v(100.0, 100.0),
            v(80.0, 100.0),
            v(80.0, 20.0),
            v(0.0, 20.0),
        ];
        let m = NavMesh::build(&l, &[]).unwrap();
        let p = m.path(v(5.0, 10.0), v(90.0, 95.0));
        assert_eq!(p.len(), 3, "{p:?}");
        assert!(close(p[1], v(80.0, 20.0)), "{p:?}");
        assert!(close(p[2], v(90.0, 95.0)));
    }

    #[test]
    fn a_hole_is_gone_round_and_the_path_is_shortest() {
        let hole = vec![square(40.0, 30.0, 60.0, 70.0)];
        let m = NavMesh::build(&square(0.0, 0.0, 100.0, 100.0), &hole).unwrap();
        let p = m.path(v(10.0, 50.0), v(90.0, 50.0));
        assert!(p.len() >= 3, "{p:?}");
        // Round a corner of the obstacle, never through it.
        for w in p.windows(2) {
            for i in 0..=20 {
                let q = w[0].lerp(w[1], i as f32 / 20.0);
                assert!(
                    !(q.x > 40.1 && q.x < 59.9 && q.y > 30.1 && q.y < 69.9),
                    "{q:?}"
                );
            }
        }
        let want = 2.0 * ((30.0f32 * 30.0 + 20.0 * 20.0).sqrt()) + 20.0;
        assert!((length(&p) - want).abs() < 0.05, "{} vs {want}", length(&p));
    }

    #[test]
    fn a_point_outside_is_moved_onto_the_mesh() {
        let m = NavMesh::build(&square(0.0, 0.0, 100.0, 100.0), &[]).unwrap();
        let p = m.path(v(-50.0, 50.0), v(150.0, 50.0));
        assert!(close(p[0], v(0.0, 50.0)) && close(*p.last().unwrap(), v(100.0, 50.0)));
    }

    #[test]
    fn two_holes_and_hostile_input() {
        let holes = vec![
            square(20.0, 20.0, 40.0, 40.0),
            square(60.0, 60.0, 80.0, 80.0),
        ];
        let m = NavMesh::build(&square(0.0, 0.0, 100.0, 100.0), &holes).unwrap();
        assert!(!m.path(v(5.0, 5.0), v(95.0, 95.0)).is_empty());
        assert!(NavMesh::build(&[v(0.0, 0.0), v(f32::NAN, 1.0), v(1.0, 1.0)], &[]).is_none());
        assert!(NavMesh::build(&[v(0.0, 0.0), v(1.0, 1.0)], &[]).is_none());
        assert!(NavMesh::build(&[v(0.0, 0.0), v(1.0, 1.0), v(2.0, 2.0)], &[]).is_none());
        let big: Vec<Vec2> = (0..MAX_VERTICES + 1)
            .map(|i| v(i as f32, (i * i % 7) as f32))
            .collect();
        assert!(NavMesh::build(&big, &[]).is_none());
    }

    #[test]
    fn clockwise_outlines_work_too() {
        let mut o = square(0.0, 0.0, 10.0, 10.0);
        o.reverse();
        let m = NavMesh::build(&o, &[]).unwrap();
        assert_eq!(m.path(v(1.0, 1.0), v(9.0, 9.0)).len(), 2);
    }
}
