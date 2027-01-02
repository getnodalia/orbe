// SPDX-License-Identifier: MIT
//! What of the scene itself smooth surfaces show: a wet floor, a lake, polished metal. Found by
//! following the way light came through the picture, so only what the picture shows is mirrored.

use crate::environment::Reflections;
use crate::lens::Lens;
use crate::shadow::clip_space;
use orbe_math::{Mat4, Vec3};

/// Places looked at along the way.
const STEPS: u32 = 48;
/// Halvings that find where the way meets a surface.
const HALVINGS: u32 = 5;
/// Samples taken around that place for a surface that is not quite smooth.
const TAPS: u32 = 8;
/// The part of a turn between one sample and the next that spreads them evenly.
const GOLDEN: f32 = 0.618_034;

/// The solid things of the scene without reflections, and how to look things up among them.
pub(crate) struct Mirror {
    pub(crate) settings: Reflections,
    pub(crate) size: (usize, usize),
    /// The light of each sample before it is brought into the picture.
    pub(crate) light: Vec<[f32; 3]>,
    pub(crate) depth: Vec<f32>,
    pub(crate) to_clip: Mat4,
    pub(crate) lens: Lens,
}

/// The way from a surface on the picture: places in `-1..=1` and one over the distance, or the
/// distance itself when the picture is flat, which is what changes evenly along it.
struct Way {
    flat: bool,
    from: [f32; 3],
    to: [f32; 3],
}

impl Way {
    /// A distance from what is kept of it, and the other way round.
    fn off(&self, kept: f32) -> f32 {
        if self.flat {
            kept
        } else {
            1.0 / kept
        }
    }

    fn at(&self, part: f32) -> (f32, f32, f32) {
        let mix = |a: f32, b: f32| a + (b - a) * part;
        let ([x, y, w], [x1, y1, w1]) = (self.from, self.to);
        (mix(x, x1), mix(y, y1), self.off(mix(w, w1)))
    }
}

impl Mirror {
    /// The sample at a place of the picture, counted from the first.
    fn sample(&self, x: f32, y: f32) -> Option<usize> {
        let (w, h) = self.size;
        (x >= 0.0 && x < w as f32 && y >= 0.0 && y < h as f32)
            .then(|| y as usize * w + x as usize)
            .filter(|i| self.depth.get(*i).is_some_and(|d| *d < 1.0))
    }

    fn place(&self, x: f32, y: f32) -> (f32, f32) {
        let (w, h) = self.size;
        ((x * 0.5 + 0.5) * w as f32, (0.5 - y * 0.5) * h as f32)
    }

    /// How far behind what the picture shows a place of the way is. Below 0 it is in front.
    fn behind(&self, (x, y, far_off): (f32, f32, f32)) -> f32 {
        let (x, y) = self.place(x, y);
        let depth = self.sample(x, y).and_then(|i| self.depth.get(i));
        depth.map_or(-f32::MAX, |d| far_off - self.lens.away(*d))
    }

    /// The light that reaches `position` from `way` off something the picture shows, and how much
    /// of what is seen there it is. `normal` is the surface's, `ahead` the way it is looked at and
    /// `at` the sample drawn.
    pub(crate) fn look(
        &self,
        position: Vec3,
        normal: Vec3,
        ahead: Vec3,
        way: Vec3,
        roughness: f32,
        at: (usize, usize),
    ) -> (Vec3, f32) {
        let none = (Vec3::ZERO, 0.0);
        // Rough surfaces blur it away, and of what looks back at the camera the picture shows
        // only the other side.
        let mut part = ((0.7 - roughness) / 0.4).clamp(0.0, 1.0)
            * (way.dot(ahead) * 4.0 + 1.0).clamp(0.0, 1.0);
        let (settings, away) = (&self.settings, clip_space(&self.to_clip, position));
        let away = self.lens.measure(self.lens.away_of(away));
        let start = position + normal * (away * 0.002);
        // Places over the picture and how far they are.
        let seen = |p: Vec3| {
            let c = clip_space(&self.to_clip, p);
            [c[0], c[1], self.lens.away_of(c)]
        };
        let a = seen(start);
        let mut b = seen(start + way * settings.reach);
        let nearest = self.lens.near * 1.01;
        if !(part > 0.0 && a[2] > nearest) {
            return none;
        }
        let mut whole = 1.0;
        if b[2] < nearest {
            whole = (a[2] - nearest) / (a[2] - b[2]);
            for (b, a) in b.iter_mut().zip(a) {
                *b = a + (*b - a) * whole;
            }
        }
        let flat = self.lens.flat;
        let laid = |[x, y, away]: [f32; 3]| {
            let over = self.lens.over(away);
            [x / over, y / over, if flat { away } else { 1.0 / away }]
        };
        let along = Way {
            flat,
            from: laid(a),
            to: laid(b),
        };
        // The way ends where it leaves the picture.
        let mut end = 1.0_f32;
        for i in 0..2 {
            let (Some(&p), Some(&q)) = (along.from.get(i), along.to.get(i)) else {
                continue;
            };
            if q.abs() > 1.0 && (q - p).abs() > 1e-6 {
                end = end.min((q.signum() - p) / (q - p));
            }
        }
        if end.is_nan() || end <= 0.0 {
            return none;
        }
        // Four neighbouring samples look at different places and are averaged into one pixel.
        let turn = ((at.0 & 1) + (at.1 & 1) * 2) as f32;
        let (mut last, mut last_off) = (0.0, along.at(0.0).2);
        let mut met = None;
        for i in 0..STEPS {
            let now = end * (i as f32 + (turn + 1.0) / 4.0) / STEPS as f32;
            let place = along.at(now);
            let behind = self.behind(place);
            let deep = (place.2 - last_off).abs();
            if behind > self.lens.measure(place.2) * 0.001 && behind < settings.thickness + deep {
                let (mut low, mut high) = (last, now);
                for _ in 0..HALVINGS {
                    let middle = (low + high) * 0.5;
                    if self.behind(along.at(middle)) > 0.0 {
                        high = middle;
                    } else {
                        low = middle;
                    }
                }
                if self.behind(along.at(high)) < settings.thickness {
                    met = Some(high);
                    break;
                }
            }
            (last, last_off) = (now, place.2);
        }
        let Some(met) = met else {
            return none;
        };
        let (x, y, far_off) = along.at(met);
        let straight = if flat { 1.0 } else { along.to[2] * far_off };
        let gone = met * straight * whole;
        // It fades towards the edges of the picture and the end of its reach.
        part *= ((1.0 - x.abs().max(y.abs())) * 10.0).clamp(0.0, 1.0);
        part *= ((1.0 - gone) * 4.0).clamp(0.0, 1.0);
        let focal = self.lens.up * self.size.1 as f32 * 0.5;
        let wide =
            roughness * roughness * gone * settings.reach / self.lens.over(far_off) * focal * 0.5;
        let wide = wide.min(self.size.1 as f32 * 0.05);
        let taps = if wide > 0.5 { TAPS } else { 1 };
        let (x, y) = self.place(x, y);
        let (mut light, mut found) = (Vec3::ZERO, 0.0);
        for i in 0..taps {
            let i = i as f32;
            let (sin, cos) = ((i + turn * 0.25) * GOLDEN * std::f32::consts::TAU).sin_cos();
            let out = if taps > 1 {
                ((i + 0.5) / TAPS as f32).sqrt() * wide
            } else {
                0.0
            };
            let sample = self.sample(x + cos * out, y + sin * out);
            if let Some([r, g, b]) = sample.and_then(|i| self.light.get(i)) {
                light = light + Vec3::new(*r, *g, *b);
                found += 1.0;
            }
        }
        if found < 1.0 {
            return none;
        }
        (light * (1.0 / found), part * found / taps as f32)
    }
}
