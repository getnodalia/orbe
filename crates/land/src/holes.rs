// SPDX-License-Identifier: MIT
//! Holes in the ground, for caves and tunnels. Each point says how open the ground is there, and
//! it is missing wherever that, between the points, is one half or more; so the edge of a hole is
//! round however large the cells are.

use crate::{Land, Tool};
use orbe_math::Vec3;

/// How open the ground is where its edge runs, out of 255.
const EDGE: f32 = 127.5;
/// The smallest reach of a brush that opens holes, in cells: less would fall between the points.
const LEAST: f32 = 0.75;

/// What is left of a triangle whose corners are as open as `open`: its corners in order, each as
/// how much it has of each of the three. There are none, three or four.
pub fn left(open: [f32; 3]) -> Vec<[f32; 3]> {
    const WHOLE: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    if open.iter().all(|v| *v < 0.5) {
        return WHOLE.to_vec();
    }
    let mut out = Vec::with_capacity(4);
    let corners = WHOLE.into_iter().zip(open);
    let after = corners.clone().cycle().skip(1);
    for ((a, open_a), (b, open_b)) in corners.zip(after) {
        if open_a < 0.5 {
            out.push(a);
        }
        if (open_a < 0.5) != (open_b < 0.5) {
            // From the lower one, so the triangle beyond gets the very same place.
            let ((a, open_a), (b, open_b)) = if open_a < 0.5 {
                ((a, open_a), (b, open_b))
            } else {
                ((b, open_b), (a, open_a))
            };
            let t = ((0.5 - open_a) / (open_b - open_a)).clamp(0.0, 1.0);
            let mut at = [0.0; 3];
            for (to, (a, b)) in at.iter_mut().zip(a.into_iter().zip(b)) {
                *to = a + (b - a) * t;
            }
            out.push(at);
        }
    }
    out
}

/// The triangles of a shape with its corners in order.
pub fn fan<T: Copy>(corners: &[T]) -> impl Iterator<Item = [T; 3]> + '_ {
    let first = corners.first().copied();
    let rest = corners.get(1..).unwrap_or_default();
    rest.windows(2).filter_map(move |w| match w {
        [b, c] => Some([first?, *b, *c]),
        _ => None,
    })
}

impl Land {
    /// Whether there is any hole.
    pub fn has_holes(&self) -> bool {
        !self.open.is_empty()
    }

    /// How open the ground is at a point, from 0 to 1; at the nearest one when it is outside.
    pub fn open(&self, x: usize, z: usize) -> f32 {
        let i = z.min(self.cells) * (self.cells + 1) + x.min(self.cells);
        self.open.get(i).map_or(0.0, |v| f32::from(*v) / 255.0)
    }

    /// Whether a place of a terrain of `side` metres is in a hole.
    pub fn is_hole(&self, at: Vec3, side: f32) -> bool {
        self.has_holes()
            && self
                .place(at, side)
                .is_some_and(|(x, z)| self.missing(x, z))
    }

    /// Whether the ground is missing at a place given in cells.
    pub(crate) fn missing(&self, x: f32, z: f32) -> bool {
        if !self.has_holes() {
            return false;
        }
        let (at, fx, fz) = self.around(x, z);
        let of = |i: usize| self.open.get(i).map_or(0.0, |v| f32::from(*v));
        crate::between(at.map(of), fx, fz) >= EDGE
    }

    /// Opens the ground around a place given in cells, or closes it. Whether anything changed.
    pub(crate) fn pierce(&mut self, (mx, mz): (f32, f32), reach: f32, tool: Tool) -> bool {
        let shut = tool == Tool::Close;
        if shut && !self.has_holes() {
            return false;
        }
        let was = self.open.clone();
        let across = self.cells + 1;
        self.open.resize(across * across, 0);
        let reach = reach.max(LEAST);
        for (i, v) in self.open.iter_mut().enumerate() {
            let far = ((i % across) as f32 - mx).hypot((i / across) as f32 - mz);
            // How far inside the circle it is, one half on its edge and all a cell from there.
            let inside = (0.5 + (reach - far) * 0.5).clamp(0.0, 1.0) * 255.0;
            *v = match shut {
                true => (*v).min((255.0 - inside) as u8),
                false => (*v).max(inside as u8),
            };
        }
        self.trim();
        self.open != was
    }

    /// Forgets how open the ground is when it is so nowhere.
    pub(crate) fn trim(&mut self) {
        if self.open.iter().all(|v| f32::from(*v) < EDGE) {
            self.open = Vec::new();
        }
    }

    /// The triangles of the ground, in the space of a terrain of `side` metres, of the cells from
    /// `first` to before `first` and `many` more along x and z.
    pub fn triangles(&self, first: (usize, usize), many: usize, side: f32) -> Vec<[Vec3; 3]> {
        let step = side / self.cells as f32;
        let corner = |(x, z): (usize, usize)| {
            let out = |v: usize| v as f32 * step - side * 0.5;
            Vec3::new(out(x), self.point(x as isize, z as isize), out(z))
        };
        let to = |from: usize| from..(from + many).min(self.cells);
        let mut out = Vec::new();
        for (z, x) in to(first.1).flat_map(|z| to(first.0).map(move |x| (z, x))) {
            let (b, c) = ((x + 1, z), (x, z + 1));
            for points in [[(x, z), c, b], [b, c, (x + 1, z + 1)]] {
                let [p, q, r] = points.map(corner);
                if !self.has_holes() {
                    out.push([p, q, r]);
                    continue;
                }
                let left = left(points.map(|(x, z)| self.open(x, z)));
                let left: Vec<Vec3> = left
                    .iter()
                    .map(|[a, b, c]| p * *a + q * *b + r * *c)
                    .collect();
                out.extend(fan(&left));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Form, Stroke};

    fn work(land: &mut Land, at: (f32, f32), radius: f32, tool: Tool) -> bool {
        let at = Vec3::new(at.0, 0.0, at.1);
        land.brush(&Stroke { at, radius, tool }, 64.0)
    }

    /// The area of the ground from above, in square metres.
    fn area(land: &Land) -> f32 {
        let all = land.triangles((0, 0), land.cells(), 64.0);
        let each = all.iter().map(|[a, b, c]| (*b - *a).cross(*c - *a).y * 0.5);
        each.sum()
    }

    #[test]
    fn a_hole_is_as_round_as_its_brush() {
        let mut land = Land::flat(64);
        assert_eq!(area(&land), 64.0 * 64.0);
        assert!(work(&mut land, (3.3, -7.9), 6.0, Tool::Open));
        let gone = 64.0 * 64.0 - area(&land);
        let round = std::f32::consts::PI * 36.0;
        assert!((gone / round - 1.0).abs() < 0.02, "{gone} {round}");
        for i in 0..32 {
            let turn = i as f32 * 0.196;
            let at = |far: f32| Vec3::new(3.3 + turn.cos() * far, 0.0, -7.9 + turn.sin() * far);
            assert!(land.is_hole(at(5.8), 64.0), "{i}");
            assert!(!land.is_hole(at(6.2), 64.0), "{i}");
        }
        // No two corners of what is left are turned over.
        let up = |[a, b, c]: &[Vec3; 3]| (*b - *a).cross(*c - *a).y >= -1e-4;
        assert!(land.triangles((0, 0), 64, 64.0).iter().all(up));
        // Closing it leaves nothing behind.
        assert!(!work(&mut land, (3.3, -7.9), 6.0, Tool::Open));
        assert!(work(&mut land, (3.3, -7.9), 8.0, Tool::Close));
        assert_eq!(land, Land::flat(64));
        assert!(!work(&mut land, (0.0, 0.0), 8.0, Tool::Close));
    }

    #[test]
    fn a_small_brush_opens_something_wherever_it_is() {
        for n in 0..25 {
            let mut land = Land::flat(64);
            let at = (n % 5) as f32 * 0.25;
            let other = (n / 5) as f32 * 0.25;
            assert!(
                work(&mut land, (at, other), 0.1, Tool::Open),
                "{at} {other}"
            );
            assert!(area(&land) < 64.0 * 64.0 - 0.2, "{at} {other}");
        }
    }

    #[test]
    fn holes_are_kept_in_the_scene_and_through_other_details() {
        let mut land = Land::made(Form::Hills, 64, 64.0, 6.0, 1.0, 5);
        let whole = land.encode();
        assert_eq!(whole.split(';').count(), 6);
        work(&mut land, (10.0, 10.0), 5.0, Tool::Open);
        land.round();
        let text = land.encode();
        assert_eq!(Land::decode(&text), Some(land.clone()));
        // Where there are none, nothing more is written.
        assert!(text.starts_with(&whole));
        let finer = land.with_cells(256);
        for far in [0.0, 3.5, 4.5] {
            assert!(finer.is_hole(Vec3::new(10.0 + far, 0.0, 10.0), 64.0));
        }
        assert!(!finer.is_hole(Vec3::new(16.0, 0.0, 10.0), 64.0));
        // What does not read as holes is no terrain.
        assert_eq!(Land::decode(&format!("{whole};?")), None);
    }

    #[test]
    fn a_hole_on_the_side_of_a_hill_leaves_its_heights() {
        let mut land = Land::made(Form::Hills, 64, 64.0, 6.0, 1.0, 5);
        let before = land.heights().to_vec();
        work(&mut land, (0.0, 0.0), 9.0, Tool::Open);
        assert_eq!(land.heights(), before);
        let (at, side) = (Vec3::new(2.0, 50.0, 1.0), 64.0);
        assert!(land.is_hole(at, side) && land.height(at, side).is_some());
        // Every corner left is on the ground.
        for p in land.triangles((0, 0), 64, side).iter().flatten() {
            let high = land.height(*p, side).unwrap();
            assert!((high - p.y).abs() < 1e-3, "{p:?} {high}");
        }
    }
}
