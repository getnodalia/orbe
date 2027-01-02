// SPDX-License-Identifier: MIT
//! Shaping the ground: brushes, whole landscapes from a number, and rain that wears them down.

use crate::{Land, LAYERS, TALLEST};
use orbe_math::Vec3;

/// What a brush does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    /// Raises the ground by these metres in the middle, or lowers it.
    Raise(f32),
    /// Takes the ground this much of the way to its surroundings, from 0 to 1.
    Smooth(f32),
    /// Takes the ground this much of the way to a height.
    Flatten {
        /// The height, in metres.
        to: f32,
        /// How much of the way, from 0 to 1.
        by: f32,
    },
    /// Breaks the ground up by these metres.
    Roughen(f32),
    /// Lays a layer over the others, this much of it.
    Paint {
        /// Which, from 0 to 3.
        layer: usize,
        /// How much, from 0 to 1.
        by: f32,
    },
    /// Opens a hole as wide as the brush.
    Open,
    /// Closes the holes there are.
    Close,
}

/// One dab of a brush.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    /// Where its middle is, in the terrain's own space.
    pub at: Vec3,
    /// How far it reaches, in metres.
    pub radius: f32,
    /// What it does.
    pub tool: Tool,
}

/// The landscapes that are made from a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Gentle hills.
    Hills,
    /// Sharp ridges with valleys between them.
    Mountains,
    /// A mountain with the sea all around: the ground goes under zero by the edges.
    Island,
    /// Long waves of sand.
    Dunes,
}

impl Form {
    /// Every one.
    pub const ALL: [Form; 4] = [Form::Hills, Form::Mountains, Form::Island, Form::Dunes];
}

/// Goes from 0 to 1 gently.
pub(crate) fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A number from 0 to 1 that always goes with a point of a grid.
pub(crate) fn chance(x: i32, z: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (z as u32).wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1 << 24) as f32
}

/// Smooth chance around 0, from about -1 to 1: each point of a grid leans its own way.
fn sway(x: f32, z: f32, seed: u32) -> f32 {
    let (fx, fz) = (x.floor(), z.floor());
    let (cx, cz) = (fx as i32, fz as i32);
    let (x, z) = (x - fx, z - fz);
    let lean = |dx: i32, dz: i32| {
        let turn = chance(cx.wrapping_add(dx), cz.wrapping_add(dz), seed) * std::f32::consts::TAU;
        turn.cos() * (x - dx as f32) + turn.sin() * (z - dz as f32)
    };
    let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v) = (fade(x), fade(z));
    let top = lean(0, 0) + (lean(1, 0) - lean(0, 0)) * u;
    let low = lean(0, 1) + (lean(1, 1) - lean(0, 1)) * u;
    (top + (low - top) * v) * 1.5
}

/// Chance with finer chance in it.
pub(crate) fn rough(x: f32, z: f32, seed: u32, times: u32) -> f32 {
    let (mut sum, mut all, mut size, mut much) = (0.0, 0.0, 1.0, 1.0);
    for i in 0..times {
        sum += sway(x * size, z * size, seed.wrapping_add(i * 101)) * much;
        all += much;
        size *= 2.03;
        much *= 0.48;
    }
    sum / all
}

/// Chance with sharp crests, from 0 to 1.
fn ridges(x: f32, z: f32, seed: u32) -> f32 {
    let (mut sum, mut all, mut size, mut much, mut over) = (0.0, 0.0, 1.0, 1.0, 1.0);
    for i in 0..6 {
        let crest = 1.0 - sway(x * size, z * size, seed.wrapping_add(i * 57)).abs();
        let crest = crest * crest * over;
        sum += crest * much;
        all += much;
        // Crests have finer crests; valleys stay smooth.
        over = (crest * 1.6).clamp(0.0, 1.0);
        size *= 2.07;
        much *= 0.5;
    }
    sum / all
}

impl Land {
    /// Lays a dab of a brush on a terrain of `side` metres. Whether anything has changed.
    pub fn brush(&mut self, stroke: &Stroke, side: f32) -> bool {
        let Stroke { at, radius, tool } = *stroke;
        if !(at.is_finite() && radius > 0.0 && radius.is_finite() && side > 0.0) {
            return false;
        }
        let step = side / self.cells as f32;
        let across = self.cells + 1;
        let to = |v: f32| (v + side * 0.5) / step;
        let (mx, mz, reach) = (to(at.x), to(at.z), radius / step);
        if matches!(tool, Tool::Open | Tool::Close) {
            return self.pierce((mx, mz), reach, tool);
        }
        let most = self.cells as f32;
        let range = |m: f32| {
            let from = (m - reach).ceil().clamp(0.0, most + 1.0) as usize;
            let until = (m + reach).floor().clamp(-1.0, most);
            from..(until + 1.0) as usize
        };
        let before = match tool {
            Tool::Smooth(_) => self.heights.clone(),
            _ => Vec::new(),
        };
        let old = |x: isize, z: isize| {
            let at = |v: isize| v.clamp(0, self.cells as isize) as usize;
            before.get(at(z) * across + at(x)).copied().unwrap_or(0.0)
        };
        let mut changed = false;
        for z in range(mz) {
            for x in range(mx) {
                let far = (x as f32 - mx).hypot(z as f32 - mz) / reach;
                let force = ease(1.0 - far);
                let i = z * across + x;
                let (Some(h), Some(layers)) = (self.heights.get_mut(i), self.layers.get_mut(i))
                else {
                    continue;
                };
                let was = (*h, *layers);
                match tool {
                    Tool::Raise(by) => *h += by * force,
                    Tool::Smooth(by) => {
                        let (x, z) = (x as isize, z as isize);
                        let mut sum = 0.0;
                        for dz in -2..=2 {
                            for dx in -2..=2 {
                                sum += old(x + dx, z + dz);
                            }
                        }
                        *h += (sum / 25.0 - *h) * (by * force).clamp(0.0, 1.0);
                    }
                    Tool::Flatten { to, by } => *h += (to - *h) * (by * force).clamp(0.0, 1.0),
                    Tool::Roughen(by) => {
                        let (x, z) = (x as f32 * step, z as f32 * step);
                        *h += rough(x * 0.35, z * 0.35, 7, 4) * by * force;
                    }
                    Tool::Paint { layer, by } => {
                        let by = (by * force).clamp(0.0, 1.0);
                        lay(layers, layer.min(LAYERS - 1), by);
                    }
                    Tool::Open | Tool::Close => {}
                }
                *h = if h.is_finite() {
                    h.clamp(-TALLEST, TALLEST)
                } else {
                    was.0
                };
                changed |= was != (*h, *layers);
            }
        }
        changed
    }

    /// Ground of `cells` along each side and `side` metres, made from the number `seed` and up to
    /// about `tall` metres high. `large` says how large what it has is, 1 being the usual.
    pub fn made(form: Form, cells: usize, side: f32, tall: f32, large: f32, seed: u32) -> Land {
        let mut land = Land::flat(cells);
        let across = land.cells + 1;
        // How many of what it has fit along a side.
        let many = 4.0 / large.clamp(0.1, 10.0);
        let tall = tall.clamp(0.0, TALLEST);
        let step = side / land.cells as f32;
        for (i, h) in land.heights.iter_mut().enumerate() {
            let u = (i % across) as f32 / land.cells as f32;
            let v = (i / across) as f32 / land.cells as f32;
            let (x, z) = (u * many, v * many);
            // Bent a little, so nothing follows the grid.
            let bent = (rough(x, z, seed ^ 11, 2), rough(x, z, seed ^ 29, 2));
            let (x, z) = (x + bent.0 * 0.35, z + bent.1 * 0.35);
            let part = match form {
                Form::Hills => rough(x, z, seed, 5) * 0.75 + 0.35,
                Form::Mountains => {
                    let base = ease(rough(x * 0.5, z * 0.5, seed ^ 5, 3) * 0.9 + 0.55);
                    ridges(x * 0.8, z * 0.8, seed) * (0.25 + 0.85 * base)
                }
                Form::Island => {
                    let out = (u - 0.5).hypot(v - 0.5) * 2.0;
                    let coast = out + rough(x * 1.2, z * 1.2, seed ^ 3, 4) * 0.3;
                    let inside = ease((0.95 - coast) / 0.75);
                    let rise = ridges(x * 0.7, z * 0.7, seed) * 0.75 + 0.15;
                    inside * inside * rise + inside * 0.1 - 0.08
                }
                Form::Dunes => {
                    let wave = x * 1.6 + rough(x * 0.7, z * 0.7, seed, 2) * 1.5;
                    let t = wave - wave.floor();
                    // Up slowly with the wind, and down at once.
                    let crest = if t < 0.72 {
                        ease(t / 0.72)
                    } else {
                        1.0 - ease((t - 0.72) / 0.28)
                    };
                    let size = rough(x * 0.5, z * 0.5, seed ^ 9, 2) * 0.6 + 0.6;
                    crest * size.max(0.1) * 0.85 + rough(x, z, seed ^ 4, 2) * 0.15
                }
            };
            *h = (part * tall).clamp(-TALLEST, TALLEST);
        }
        land.dress(form, tall, step, seed);
        land
    }

    /// Takes the heights of a picture `wide` dots across, laid over the whole ground: what is 1 in
    /// it ends `tall` metres high. `step` is how far apart two of its heights that follow each
    /// other are; the terraces that leaves are smoothed away. The layers stay as they are. `false`
    /// when there is no such picture.
    pub fn lay(&mut self, values: &[f32], wide: usize, step: f32, tall: f32) -> bool {
        let long = values.len().checked_div(wide).unwrap_or(0);
        if wide < 2 || long < 2 || !(tall.is_finite() && step.is_finite()) {
            return false;
        }
        let value = |x: usize, z: usize| {
            let i = z.min(long - 1) * wide + x.min(wide - 1);
            values
                .get(i)
                .copied()
                .filter(|v| v.is_finite())
                .unwrap_or(0.0)
        };
        let between = |x: f32, z: f32| {
            let (cx, cz) = (x.max(0.0) as usize, z.max(0.0) as usize);
            let (fx, fz) = (x.max(0.0) - cx as f32, z.max(0.0) - cz as f32);
            let row = |z: usize| value(cx, z) + (value(cx + 1, z) - value(cx, z)) * fx;
            let (top, low) = (row(cz), row(cz + 1));
            top + (low - top) * fz
        };
        let cells = self.cells as f32;
        // How many dots there are for each cell: all of them count.
        let (sx, sz) = ((wide - 1) as f32 / cells, (long - 1) as f32 / cells);
        let many = |s: f32| (s.ceil() as usize).clamp(1, 32);
        let (nx, nz) = (many(sx), many(sz));
        let across = self.cells + 1;
        for (i, h) in self.heights.iter_mut().enumerate() {
            let (x, z) = ((i % across) as f32, (i / across) as f32);
            let off = |k: usize, n: usize| (k as f32 + 0.5) / n as f32 - 0.5;
            let mut all = 0.0;
            for kz in 0..nz {
                for kx in 0..nx {
                    all += between((x + off(kx, nx)) * sx, (z + off(kz, nz)) * sz);
                }
            }
            *h = all / (nx * nz) as f32;
        }
        if step > 1e-3 {
            self.even(step * 0.5);
        }
        let tall = tall.clamp(-TALLEST, TALLEST);
        for h in &mut self.heights {
            *h *= tall;
        }
        true
    }

    /// Smooths the ground without taking any point further than `most` from where it is.
    fn even(&mut self, most: f32) {
        let was = self.heights.clone();
        let across = self.cells + 1;
        for _ in 0..8 {
            let before = self.clone();
            for (i, (h, was)) in self.heights.iter_mut().zip(&was).enumerate() {
                let (x, z) = ((i % across) as isize, (i / across) as isize);
                let sides = before.point(x - 1, z)
                    + before.point(x + 1, z)
                    + before.point(x, z - 1)
                    + before.point(x, z + 1);
                *h = (*h * 0.5 + sides * 0.125).clamp(was - most, was + most);
            }
        }
    }

    /// Lays the layers that suit a landscape: bare earth in patches, and sand by the water.
    fn dress(&mut self, form: Form, tall: f32, step: f32, seed: u32) {
        let across = self.cells + 1;
        let whole = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        for (i, (h, l)) in self.heights.iter().zip(&mut self.layers).enumerate() {
            let (x, z) = ((i % across) as f32 * step, (i / across) as f32 * step);
            let patch = ease((rough(x * 0.045, z * 0.045, seed ^ 77, 4) - 0.18) * 5.0) * 0.8;
            let sand = match form {
                Form::Dunes => 1.0,
                // A beach up to a tenth of the way, or 2 m.
                Form::Island => 1.0 - ease((h / (tall * 0.06).clamp(0.2, 2.5) - 0.6) * 2.0),
                Form::Hills | Form::Mountains => 0.0,
            };
            *l = [whole(patch * (1.0 - sand)), whole(sand), 0];
        }
    }

    /// Lets it rain: `drops` of water run down, each taking ground where it goes fast and leaving
    /// it where it slows, so gullies open and valleys fill up. `side` is in metres.
    pub fn wear(&mut self, side: f32, drops: usize, seed: u32) {
        let step = (side / self.cells as f32).max(1e-3);
        let across = self.cells + 1;
        let most = self.cells as f32 - 1.001;
        for n in 0..drops.min(1 << 20) {
            let n = n as i32;
            let (mut x, mut z) = (chance(n, 1, seed) * most, chance(n, 2, seed) * most);
            let (mut dx, mut dz) = (0.0_f32, 0.0_f32);
            let (mut speed, mut water, mut load) = (1.0_f32, 1.0_f32, 0.0_f32);
            for _ in 0..48 {
                let (at, fx, fz) = self.around(x, z);
                let [a, b, c, d] = at.map(|i| self.heights.get(i).copied().unwrap_or(0.0));
                let here = (a + (b - a) * fx) * (1.0 - fz) + (c + (d - c) * fx) * fz;
                // How steep it is, in metres for each metre.
                let sx = ((b - a) * (1.0 - fz) + (d - c) * fz) / step;
                let sz = ((c - a) * (1.0 - fx) + (d - b) * fx) / step;
                dx = dx * 0.1 - sx * 0.9;
                dz = dz * 0.1 - sz * 0.9;
                let long = dx.hypot(dz);
                if long < 1e-5 {
                    break;
                }
                (dx, dz) = (dx / long, dz / long);
                (x, z) = (x + dx, z + dz);
                if !((0.0..=most).contains(&x) && (0.0..=most).contains(&z)) {
                    break;
                }
                let fall = here - self.smooth(x, z);
                let slope = fall / step;
                let holds = slope.max(0.01) * speed * water * 1.2 * step;
                let give = if fall < 0.0 {
                    // Uphill: it fills the hole behind it.
                    load.min(-fall)
                } else if load > holds {
                    (load - holds) * 0.3
                } else {
                    -((holds - load) * 0.3).min(fall)
                };
                load -= give;
                let shares = [
                    (1.0 - fx) * (1.0 - fz),
                    fx * (1.0 - fz),
                    (1.0 - fx) * fz,
                    fx * fz,
                ];
                for (i, share) in at.into_iter().zip(shares) {
                    self.add(i, give * share * 0.8);
                    // A little to each side, so gullies are not a single point wide.
                    for near in [i.wrapping_sub(1), i + 1, i.wrapping_sub(across), i + across] {
                        self.add(near, give * share * 0.05);
                    }
                }
                speed = (speed * speed + slope * 4.0).max(0.0).sqrt().min(4.0);
                water *= 0.97;
            }
        }
    }

    fn add(&mut self, i: usize, by: f32) {
        if let Some(h) = self.heights.get_mut(i) {
            let now = *h + by;
            if now.is_finite() {
                *h = now.clamp(-TALLEST, TALLEST);
            }
        }
    }
}

/// Puts `by` of a layer over what there is.
fn lay(layers: &mut [u8; 3], layer: usize, by: f32) {
    for (i, v) in layers.iter_mut().enumerate() {
        let now = f32::from(*v);
        let to = if i + 1 == layer { 255.0 } else { 0.0 };
        let next = now + (to - now) * by;
        // It always gets there, however little is laid each time.
        let next = if to > now { next.ceil() } else { next.floor() };
        if by > 0.0 {
            *v = next.clamp(0.0, 255.0) as u8;
        }
    }
}
