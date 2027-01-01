// SPDX-License-Identifier: MIT
//! Terrains (`Terrain3D` nodes), shared by the renderer, the runtime and the editor.
//!
//! A terrain is a square of ground around its node, seen from above as a grid of points with a
//! height each, and up to four layers of ground painted over it. It has these properties:
//!
//! - `side`: how long each side is, in metres (128);
//! - `detail`: how many cells there are along each side: 64, 128, 256 or 512 (128);
//! - `land`: the heights, the layers and the holes, as [`Land::encode`] writes them; flat without it.

mod code;
mod holes;
mod shape;
mod sow;
mod splash;
mod water;

pub use holes::{fan, left};
pub use shape::{Form, Stroke, Tool};
pub use sow::{is_seed, seeds, sown_on, Plant, Scatter, Sown, DENSEST, SCATTER};
pub use splash::{Splash, SPLASHES};
pub use water::{Water, Waves, WATER, WAVES, WIDEST};

use orbe_core::{Handle, Variant};
use orbe_math::Vec3;
use orbe_scene::{Node, SceneTree};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, PoisonError};

/// The kind of the nodes that are terrains.
pub const KIND: &str = "Terrain3D";
/// The property that holds the heights and the layers.
pub const LAND: &str = "land";
/// How many cells a terrain may have along each side.
pub const DETAILS: [usize; 4] = [64, 128, 256, 512];
/// The cells along each side of a terrain that does not say.
pub const DETAIL: usize = 128;
/// The side of a terrain that does not say, in metres.
pub const SIDE: f32 = 128.0;
/// How many layers of ground there are.
pub const LAYERS: usize = 4;
/// Furthest a point may be from the height of its node, in metres.
pub const TALLEST: f32 = 4096.0;

/// How many terrains are kept read.
const KEPT: usize = 12;

/// The heights and the layers of a terrain.
#[derive(Clone, Debug, PartialEq)]
pub struct Land {
    /// Cells along each side; there is one point more.
    cells: usize,
    /// The height of each point in metres, a row along x after another along z.
    heights: Vec<f32>,
    /// How much there is of the second, the third and the fourth layer at each point; the first is
    /// what is left.
    layers: Vec<[u8; 3]>,
    /// How open the ground is at each point, where one half or more is a hole; nothing when there
    /// is none.
    open: Vec<u8>,
}

/// What four numbers around a cell are inside it, on the two triangles it is drawn with, which
/// meet between the second and the third.
pub(crate) fn between([a, b, c, d]: [f32; 4], fx: f32, fz: f32) -> f32 {
    if fx + fz <= 1.0 {
        a + (b - a) * fx + (c - a) * fz
    } else {
        d + (c - d) * (1.0 - fx) + (b - d) * (1.0 - fz)
    }
}

impl Land {
    /// Flat ground, all of the first layer, with `cells` along each side.
    pub fn flat(cells: usize) -> Land {
        let cells = cells.clamp(1, 512);
        let points = (cells + 1) * (cells + 1);
        Land {
            cells,
            heights: vec![0.0; points],
            layers: vec![[0; 3]; points],
            open: Vec::new(),
        }
    }

    /// Cells along each side.
    pub fn cells(&self) -> usize {
        self.cells
    }

    /// The height of each point, a row along x after another along z.
    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    /// How much there is of the second, the third and the fourth layer at each point.
    pub fn layers(&self) -> &[[u8; 3]] {
        &self.layers
    }

    /// Whether it has never been shaped nor painted.
    pub fn is_bare(&self) -> bool {
        !self.has_holes()
            && self.heights.iter().all(|h| *h == 0.0)
            && self.layers.iter().all(|l| *l == [0; 3])
    }

    /// The lowest and the highest point.
    pub fn reach(&self) -> (f32, f32) {
        let all = self.heights.iter();
        all.fold((f32::MAX, f32::MIN), |(lo, hi), h| (lo.min(*h), hi.max(*h)))
    }

    /// The height of a point; of the nearest one when it is outside.
    pub fn point(&self, x: isize, z: isize) -> f32 {
        let at = |v: isize| v.clamp(0, self.cells as isize) as usize;
        let i = at(z) * (self.cells + 1) + at(x);
        self.heights.get(i).copied().unwrap_or(0.0)
    }

    /// The same ground with other cells along each side.
    pub fn with_cells(&self, cells: usize) -> Land {
        let mut out = Land::flat(cells);
        let step = self.cells as f32 / out.cells as f32;
        let across = out.cells + 1;
        for (i, (h, l)) in out.heights.iter_mut().zip(&mut out.layers).enumerate() {
            let (x, z) = ((i % across) as f32 * step, (i / across) as f32 * step);
            *h = self.smooth(x, z);
            *l = self.mixed(x, z).map(|v| (v * 255.0).round() as u8);
        }
        if self.has_holes() {
            let places = 0..across * across;
            let open = places.map(|i| {
                let (x, z) = ((i % across) as f32 * step, (i / across) as f32 * step);
                let (at, fx, fz) = self.around(x, z);
                let of = |i: usize| self.open.get(i).map_or(0.0, |v| f32::from(*v));
                between(at.map(of), fx, fz).round() as u8
            });
            out.open = open.collect();
            out.trim();
        }
        out
    }

    /// The four points around a place given in cells, and how far into their cell it is.
    fn around(&self, x: f32, z: f32) -> ([usize; 4], f32, f32) {
        let most = self.cells as f32;
        let (x, z) = (x.clamp(0.0, most), z.clamp(0.0, most));
        let last = self.cells - 1;
        let (cx, cz) = ((x as usize).min(last), (z as usize).min(last));
        let i = cz * (self.cells + 1) + cx;
        let below = i + self.cells + 1;
        let (fx, fz) = (x - cx as f32, z - cz as f32);
        ([i, i + 1, below, below + 1], fx, fz)
    }

    /// The height between four points, without the crease of the triangles.
    fn smooth(&self, x: f32, z: f32) -> f32 {
        let (at, fx, fz) = self.around(x, z);
        let [a, b, c, d] = at.map(|i| self.heights.get(i).copied().unwrap_or(0.0));
        let (top, low) = (a + (b - a) * fx, c + (d - c) * fx);
        top + (low - top) * fz
    }

    /// The height of the ground as it is drawn, at a place given in cells.
    fn drawn(&self, x: f32, z: f32) -> f32 {
        let (at, fx, fz) = self.around(x, z);
        between(
            at.map(|i| self.heights.get(i).copied().unwrap_or(0.0)),
            fx,
            fz,
        )
    }

    /// How much there is of each layer but the first, from 0 to 1, at a place given in cells.
    fn mixed(&self, x: f32, z: f32) -> [f32; 3] {
        let (at, fx, fz) = self.around(x, z);
        let shares = [
            (1.0 - fx) * (1.0 - fz),
            fx * (1.0 - fz),
            (1.0 - fx) * fz,
            fx * fz,
        ];
        let mut out = [0.0; 3];
        for (i, share) in at.into_iter().zip(shares) {
            let here = self.layers.get(i).copied().unwrap_or_default();
            for (to, v) in out.iter_mut().zip(here) {
                *to += f32::from(v) / 255.0 * share;
            }
        }
        out
    }

    /// A place of a terrain of `side` metres, in cells. `None` outside.
    fn place(&self, at: Vec3, side: f32) -> Option<(f32, f32)> {
        let most = self.cells as f32;
        let to = |v: f32| (v / side + 0.5) * most;
        let (x, z) = (to(at.x), to(at.z));
        let inside = |v: f32| (0.0..=most).contains(&v);
        (inside(x) && inside(z)).then_some((x, z))
    }

    /// The height of the ground over or under `at`, in the terrain's own space, when the terrain
    /// is `side` metres long; what it would be when there is a hole. `None` outside.
    pub fn height(&self, at: Vec3, side: f32) -> Option<f32> {
        let (x, z) = self.place(at, side)?;
        Some(self.drawn(x, z))
    }

    /// The layer there is most of at a place, from 0. `None` outside.
    pub fn layer(&self, at: Vec3, side: f32) -> Option<usize> {
        let (x, z) = self.place(at, side)?;
        let [b, c, d] = self.mixed(x, z);
        let mut best = (0, 1.0 - b - c - d);
        for (i, v) in [b, c, d].into_iter().enumerate() {
            if v > best.1 {
                best = (i + 1, v);
            }
        }
        Some(best.0)
    }

    /// Which way the ground faces at a point, for cells of `step` metres.
    pub fn normal(&self, x: usize, z: usize, step: f32) -> Vec3 {
        let (x, z) = (x as isize, z as isize);
        let across = self.point(x - 1, z) - self.point(x + 1, z);
        let down = self.point(x, z - 1) - self.point(x, z + 1);
        Vec3::new(across, 2.0 * step, down)
            .normalized()
            .unwrap_or(Vec3::Y)
    }

    /// Where a ray that starts at `from` and goes along `way` meets the ground from above, in the
    /// terrain's own space.
    pub fn hit(&self, from: Vec3, way: Vec3, side: f32) -> Option<Vec3> {
        if !(from.is_finite() && way.is_finite()) {
            return None;
        }
        let (low, high) = self.reach();
        let half = side * 0.5;
        let (mut enter, mut leave) = (0.0_f32, f32::MAX);
        for (at, along, lo, hi) in [
            (from.x, way.x, -half, half),
            (from.y, way.y, low - 0.01, high + 0.01),
            (from.z, way.z, -half, half),
        ] {
            if along.abs() < 1e-9 {
                if at < lo || at > hi {
                    return None;
                }
                continue;
            }
            let (a, b) = ((lo - at) / along, (hi - at) / along);
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
        }
        if !(enter <= leave && leave.is_finite()) {
            return None;
        }
        let over = |t: f32| {
            let p = from + way * t;
            let edge = Vec3::new(p.x.clamp(-half, half), p.y, p.z.clamp(-half, half));
            p.y - self.height(edge, side).unwrap_or(low)
        };
        let step = side / self.cells as f32;
        let flat = way.x.hypot(way.z);
        let steps = ((leave - enter) * flat / (step * 0.5)).ceil();
        let steps = steps.clamp(1.0, 4096.0) as usize;
        let at = |i: usize| enter + (leave - enter) * (i as f32 / steps as f32);
        let mut before = enter;
        if over(before) < 0.0 {
            return None;
        }
        for i in 1..=steps {
            let now = at(i);
            if over(now) <= 0.0 {
                let (mut a, mut b) = (before, now);
                for _ in 0..24 {
                    let middle = (a + b) * 0.5;
                    if over(middle) > 0.0 {
                        a = middle;
                    } else {
                        b = middle;
                    }
                }
                return Some(from + way * b);
            }
            before = now;
        }
        None
    }
}

/// How long each side of the terrain `h` is, in metres.
pub fn side(tree: &SceneTree, h: Handle<Node>) -> f32 {
    let said = match tree.property(h, "side") {
        Some(Variant::Float(f)) => *f as f32,
        Some(Variant::Int(i)) => *i as f32,
        _ => SIDE,
    };
    if said.is_finite() {
        said.clamp(1.0, 100_000.0)
    } else {
        SIDE
    }
}

/// How many cells the terrain `h` has along each side.
pub fn detail(tree: &SceneTree, h: Handle<Node>) -> usize {
    let said = match tree.property(h, "detail") {
        Some(Variant::Int(i)) => usize::try_from(*i).unwrap_or(DETAIL),
        _ => DETAIL,
    };
    let near = DETAILS.into_iter().min_by_key(|d| d.abs_diff(said));
    near.unwrap_or(DETAIL)
}

type Read = Vec<((u64, usize), Arc<Land>)>;

static READ: Mutex<Read> = Mutex::new(Vec::new());

fn key(text: &str, cells: usize) -> (u64, usize) {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    (hasher.finish(), cells)
}

fn keep(key: (u64, usize), land: &Arc<Land>) {
    let mut read = READ.lock().unwrap_or_else(PoisonError::into_inner);
    read.retain(|(k, _)| *k != key);
    if read.len() >= KEPT {
        read.remove(0);
    }
    read.push((key, Arc::clone(land)));
}

/// A number that changes when the shape or the size of the terrain `h` does.
pub fn print_of(tree: &SceneTree, h: Handle<Node>) -> u64 {
    let text = match tree.property(h, LAND) {
        Some(Variant::Str(s)) => s.as_str(),
        _ => "",
    };
    let mut hasher = DefaultHasher::new();
    (text, detail(tree, h), side(tree, h).to_bits()).hash(&mut hasher);
    hasher.finish()
}

/// The ground of the terrain `h`.
pub fn of(tree: &SceneTree, h: Handle<Node>) -> Arc<Land> {
    let text = match tree.property(h, LAND) {
        Some(Variant::Str(s)) => s.as_str(),
        _ => "",
    };
    let cells = detail(tree, h);
    let key = key(text, cells);
    let known = {
        let read = READ.lock().unwrap_or_else(PoisonError::into_inner);
        read.iter()
            .find(|(k, _)| *k == key)
            .map(|(_, land)| Arc::clone(land))
    };
    if let Some(land) = known {
        return land;
    }
    let land = match Land::decode(text) {
        Some(land) if land.cells == cells => land,
        Some(land) => land.with_cells(cells),
        None => Land::flat(cells),
    };
    let land = Arc::new(land);
    keep(key, &land);
    land
}

/// The `land` property that holds `land`, which [`of`] then finds already read.
pub fn kept(mut land: Land) -> Variant {
    land.round();
    let text = land.encode();
    let key = key(&text, land.cells);
    keep(key, &Arc::new(land));
    Variant::Str(text)
}

#[cfg(test)]
mod tests;
