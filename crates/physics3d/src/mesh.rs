// SPDX-License-Identifier: MIT
//! Surfaces made of triangles.

use crate::hull::Hull;
use crate::shape::{around, joined, Bounds, Region, MAX_EXTENT, NOWHERE};
use orbe_math::Vec3;
use std::collections::HashMap;
use std::sync::Arc;

/// Most triangles a [`Mesh`] has.
pub const MAX_TRIANGLES: usize = 1_000_000;
/// Triangles that are looked at one by one instead of being split further.
const LEAF: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Triangle {
    pub(crate) corners: [Vec3; 3],
    pub(crate) normal: Vec3,
    pub(crate) ridges: [bool; 3],
}

/// A box around some of the triangles.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Node {
    bounds: Bounds,
    /// The first triangle, or the second of the two nodes inside; the first one comes right after.
    from: usize,
    /// How many triangles; none when there are nodes inside.
    count: usize,
}

/// A surface of any form, sorted so that what is near something is found fast.
#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    triangles: Vec<Triangle>,
    nodes: Vec<Node>,
    shared: Arc<Hull>,
    both: bool,
}

type Corner = [u32; 3];

fn key(p: Vec3) -> Corner {
    // Adding zero makes one zero of the two there are.
    [p.x, p.y, p.z].map(|v| (v + 0.0).to_bits())
}

impl Mesh {
    /// The surface of these triangles, each anticlockwise as seen from outside. With `both` they
    /// also stop what comes from behind. Triangles without a surface are left out. `None` when none
    /// is left, there are too many or a number is not usable.
    pub fn new(triangles: &[[Vec3; 3]], both: bool) -> Option<Mesh> {
        let fits = |p: &Vec3| p.is_finite() && p.length() <= MAX_EXTENT;
        if triangles.len() > MAX_TRIANGLES || !triangles.iter().flatten().all(fits) {
            return None;
        }
        let mut found: Vec<Triangle> = triangles
            .iter()
            .filter_map(|&corners| {
                let [a, b, c] = corners;
                Some(Triangle {
                    normal: (b - a).cross(c - a).normalized()?,
                    corners,
                    ridges: [true; 3],
                })
            })
            .collect();
        if found.is_empty() {
            return None;
        }
        smooth(&mut found);
        let mut nodes = Vec::with_capacity(found.len() / 2 + 1);
        split(&mut found, 0, &mut nodes);
        Some(Mesh {
            triangles: found,
            nodes,
            shared: Arc::new(Hull::triangle()),
            both,
        })
    }

    /// A landscape: `heights` of a grid of points one unit apart, `across` of them for each row
    /// along x, centred on the origin. Points whose height is not a number make holes.
    pub fn heights(across: usize, heights: &[f32]) -> Option<Mesh> {
        let rows = heights.len().checked_div(across)?;
        if across < 2 || rows < 2 || rows * across != heights.len() {
            return None;
        }
        if heights.len() > MAX_TRIANGLES / 2 {
            return None;
        }
        let middle = ((across - 1) as f32 * 0.5, (rows - 1) as f32 * 0.5);
        let at = |x: usize, z: usize| {
            let h = heights.get(z * across + x).copied().unwrap_or(f32::NAN);
            Vec3::new(x as f32 - middle.0, h, z as f32 - middle.1)
        };
        let mut triangles = Vec::with_capacity(heights.len() * 2);
        for z in 0..rows - 1 {
            for x in 0..across - 1 {
                let (a, b, c, d) = (at(x, z), at(x + 1, z), at(x, z + 1), at(x + 1, z + 1));
                for t in [[a, c, b], [b, c, d]] {
                    if t.iter().all(|p| p.is_finite()) {
                        triangles.push(t);
                    }
                }
            }
        }
        Mesh::new(&triangles, false)
    }

    /// Its triangles, in no particular order.
    pub fn triangles(&self) -> impl Iterator<Item = [Vec3; 3]> + '_ {
        self.triangles.iter().map(|t| t.corners)
    }

    pub(crate) fn all(&self) -> &[Triangle] {
        &self.triangles
    }

    pub(crate) fn triangle(&self) -> &Arc<Hull> {
        &self.shared
    }

    pub(crate) fn both(&self) -> bool {
        self.both
    }

    pub(crate) fn bounds(&self) -> Bounds {
        self.nodes.first().map_or(NOWHERE, |n| n.bounds)
    }

    /// Hands over the triangles whose boxes `within` comes across.
    pub(crate) fn within(&self, within: &Region, mut each: impl FnMut(&Triangle)) {
        let mut open = vec![0];
        while let Some(i) = open.pop() {
            let Some(node) = self.nodes.get(i).filter(|n| within.reaches(n.bounds)) else {
                continue;
            };
            if node.count == 0 {
                open.extend([node.from, i + 1]);
                continue;
            }
            let inside = self.triangles.iter().skip(node.from).take(node.count);
            for t in inside.filter(|t| within.reaches(around(t.corners))) {
                each(t);
            }
        }
    }
}

/// Finds the edges where the surface goes on flat or bends inwards.
fn smooth(triangles: &mut [Triangle]) {
    let ends = |t: &Triangle| {
        let [a, b, c] = t.corners;
        [(a, b, c), (b, c, a), (c, a, b)]
    };
    let mut sides: HashMap<(Corner, Corner), Vec<Vec3>> = HashMap::new();
    for t in triangles.iter() {
        for (a, b, across) in ends(t) {
            let (a, b) = (key(a), key(b));
            sides.entry((a.min(b), a.max(b))).or_default().push(across);
        }
    }
    for t in triangles.iter_mut() {
        let mut ridges = [true; 3];
        for (ridge, (a, b, own)) in ridges.iter_mut().zip(ends(t)) {
            let (ka, kb) = (key(a), key(b));
            let Some(there) = sides.get(&(ka.min(kb), ka.max(kb))) else {
                continue;
            };
            let mut others = there.iter().filter(|p| **p != own).peekable();
            let bends = |p: &&Vec3| {
                let to = **p - a;
                to.dot(t.normal) < -0.01 * to.length()
            };
            *ridge = others.peek().is_none() || others.any(|p| bends(&p));
        }
        t.ridges = ridges;
    }
}

/// Sorts the triangles into boxes inside boxes.
fn split(triangles: &mut [Triangle], from: usize, nodes: &mut Vec<Node>) {
    let bounds = triangles
        .iter()
        .fold(NOWHERE, |b, t| joined(b, around(t.corners)));
    let place = nodes.len();
    let count = triangles.len();
    nodes.push(Node {
        bounds,
        from,
        count,
    });
    if count <= LEAF {
        return;
    }
    let size = bounds.1 - bounds.0;
    let along = move |t: &Triangle| {
        let [a, b, c] = t.corners;
        let sum = a + b + c;
        if size.x >= size.y && size.x >= size.z {
            sum.x
        } else if size.y >= size.z {
            sum.y
        } else {
            sum.z
        }
    };
    // Halves make the tree no deeper than there are digits in the number of triangles.
    let half = count / 2;
    triangles.select_nth_unstable_by(half, |a, b| along(a).total_cmp(&along(b)));
    let (first, second) = triangles.split_at_mut(half);
    split(first, from, nodes);
    let other = nodes.len();
    split(second, from + half, nodes);
    if let Some(n) = nodes.get_mut(place) {
        (n.from, n.count) = (other, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::meet;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn what_is_near_is_found_and_nothing_else() {
        let heights: Vec<f32> = (0..900).map(|i| ((i * 37) % 11) as f32 * 0.1).collect();
        let m = Mesh::heights(30, &heights).unwrap();
        assert_eq!(m.triangles().count(), 29 * 29 * 2);
        for i in 0..50 {
            let lo = v(i as f32 * 0.5 - 14.0, 0.2, 10.0 - i as f32 * 0.4);
            let within = (lo, lo + v(1.3, 0.4, 0.7));
            let mut found = 0;
            m.within(&within.into(), |t| {
                assert!(meet(around(t.corners), within));
                found += 1;
            });
            let all = m.triangles().filter(|t| meet(around(*t), within)).count();
            assert_eq!(found, all);
            // Moving through it finds what is on the way.
            let region = Region {
                bounds: (lo, lo),
                motion: v(3.0, 0.5, -2.0),
            };
            let mut found = Vec::new();
            m.within(&region, |t| found.push(t.corners));
            for k in 0..=100 {
                let at = lo + region.motion * (k as f32 / 100.0);
                for t in m.triangles().filter(|t| meet(around(*t), (at, at))) {
                    assert!(found.contains(&t));
                }
            }
        }
    }

    #[test]
    fn only_edges_that_stick_out_are_ridges() {
        // A flat square of two triangles, and one that goes down from its right side.
        let (a, b, c, d) = (
            v(0.0, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(0.0, 0.0, 1.0),
            v(1.0, 0.0, 1.0),
        );
        let e = v(2.0, -1.0, 0.0);
        let m = Mesh::new(&[[a, c, b], [b, c, d], [b, d, e]], false).unwrap();
        let ridges = |has: Vec3, side: (Vec3, Vec3)| {
            let t = m.triangles.iter().find(|t| t.corners.contains(&has));
            let t = t.unwrap();
            let [p, q, r] = t.corners;
            let sides = [(p, q), (q, r), (r, p)];
            let i = sides
                .iter()
                .position(|s| *s == side || (s.1, s.0) == side)
                .unwrap();
            t.ridges[i]
        };
        assert!(!ridges(a, (b, c)), "the diagonal of the square");
        assert!(ridges(a, (a, b)), "the rim");
        assert!(ridges(e, (b, d)), "where it goes down");
        // The same bend seen from below is a valley.
        let m = Mesh::new(&[[b, c, a], [d, c, b], [e, d, b]], false).unwrap();
        let t = m.triangles.iter().find(|t| t.corners.contains(&e)).unwrap();
        assert_eq!(t.ridges.iter().filter(|r| !**r).count(), 1);
    }

    #[test]
    fn holes_and_nonsense() {
        assert!(Mesh::new(&[], false).is_none());
        assert!(Mesh::new(&[[Vec3::ZERO; 3]], false).is_none());
        assert!(Mesh::new(&[[Vec3::ZERO, Vec3::X, v(0.0, f32::NAN, 0.0)]], false).is_none());
        assert!(Mesh::heights(0, &[]).is_none());
        assert!(Mesh::heights(2, &[0.0; 3]).is_none());
        let mut h = [0.0; 9];
        h[4] = f32::NAN;
        // The middle point is part of six of the eight triangles.
        assert_eq!(Mesh::heights(3, &h).unwrap().triangles().count(), 2);
        let up = Mesh::heights(2, &[0.0; 4]).unwrap();
        assert!(up.triangles.iter().all(|t| t.normal == Vec3::Y));
    }
}
