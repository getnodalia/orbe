// SPDX-License-Identifier: MIT
//! The light that comes from all around: what a surface shows of the sky, sharp in a mirror and
//! blurred on something rough, and the soft light a dull surface gets from it.
//!
//! [`SkyLight`] is a small table worked out once from the sky, which both renderers read, so the
//! processor and the graphics card cannot disagree about it.

use crate::environment::{panorama_uv, Sky};
use orbe_math::{Color, Vec3};
use orbe_render::{Filter, Texture};
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

/// Directions round the horizon in one table of [`SkyLight`].
pub const SKY_COLUMNS: usize = 32;
/// Directions from straight up to straight down in one table of [`SkyLight`].
pub const SKY_ROWS: usize = 16;
/// Tables of reflections, from a mirror to fully rough.
pub const SKY_LEVELS: usize = 5;

/// The sky seen through surfaces of growing roughness, and last the light it gives a dull one.
#[derive(Clone, Debug, PartialEq)]
pub struct SkyLight {
    /// Linear colours: [`SKY_LEVELS`] tables and then the dull one, each [`SKY_ROWS`] rows of
    /// [`SKY_COLUMNS`].
    texels: Vec<[f32; 3]>,
}

/// The sky towards `direction`: the picture's colour, or the gradient's.
pub(crate) fn seen(sky: &Sky, panorama: Option<&Texture>, direction: Vec3) -> [f32; 3] {
    let clean = |v: f32| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    match panorama {
        Some(picture) => {
            let (u, v) = panorama_uv(direction);
            let [r, g, b, _] = picture.sample(u, v, Filter::Linear);
            [r, g, b].map(clean)
        }
        None => {
            let c = sky.at(direction);
            [c.r, c.g, c.b].map(clean)
        }
    }
}

/// The way to a place in a table, across and down from 0 to 1.
fn towards(u: f32, v: f32) -> Vec3 {
    let (sin, cos) = (v * PI).sin_cos();
    let (east, south) = ((u - 0.5) * TAU).sin_cos();
    Vec3::new(sin * east, cos, -sin * south)
}

fn add(sum: &mut [f32; 3], c: [f32; 3], weight: f32) {
    for (s, c) in sum.iter_mut().zip(c) {
        *s += c * weight;
    }
}

fn between(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let mut out = a;
    for (o, b) in out.iter_mut().zip(b) {
        *o += (b - *o) * t;
    }
    out
}

impl SkyLight {
    /// Works out the tables for a sky, or for the picture shown in its place. The soft light is
    /// `energy` times as bright as the sky.
    pub fn new(sky: &Sky, panorama: Option<&Texture>, energy: f32) -> SkyLight {
        let energy = if energy.is_finite() {
            energy.max(0.0)
        } else {
            0.0
        };
        let middle = |i: usize| {
            (
                ((i % SKY_COLUMNS) as f32 + 0.5) / SKY_COLUMNS as f32,
                ((i / SKY_COLUMNS) as f32 + 0.5) / SKY_ROWS as f32,
            )
        };
        let count = SKY_COLUMNS * SKY_ROWS;
        // What each place of the table shows, averaged over several looks at it, with the share
        // of the whole sky it covers.
        const LOOKS: usize = 4;
        let base: Vec<(Vec3, [f32; 3], f32)> = (0..count)
            .map(|i| {
                let (u, v) = middle(i);
                let mut sum = [0.0; 3];
                for look in 0..LOOKS * LOOKS {
                    let off = |k: usize| (k as f32 + 0.5) / LOOKS as f32 - 0.5;
                    let way = towards(
                        u + off(look % LOOKS) / SKY_COLUMNS as f32,
                        v + off(look / LOOKS) / SKY_ROWS as f32,
                    );
                    add(&mut sum, seen(sky, panorama, way), 1.0);
                }
                let looks = (LOOKS * LOOKS) as f32;
                (towards(u, v), sum.map(|c| c / looks), (v * PI).sin())
            })
            .collect();
        let gather = |weight: &dyn Fn(f32) -> f32| -> Vec<[f32; 3]> {
            base.iter()
                .map(|(n, own, _)| {
                    let (mut sum, mut total) = ([0.0; 3], 0.0);
                    for (l, c, share) in &base {
                        let cosine = n.dot(*l);
                        if cosine > 0.0 {
                            let w = weight(cosine) * share;
                            add(&mut sum, *c, w);
                            total += w;
                        }
                    }
                    if total > 0.0 {
                        sum.map(|c| c / total)
                    } else {
                        *own
                    }
                })
                .collect()
        };
        let mut texels: Vec<[f32; 3]> = base.iter().map(|(_, c, _)| *c).collect();
        for level in 1..SKY_LEVELS {
            let rough = level as f32 / (SKY_LEVELS - 1) as f32;
            let a2 = rough.powi(4);
            // The lobe of a surface seen from straight above: the half vector's share, and the
            // slant of what arrives.
            texels.extend(gather(&|cosine| {
                let half = (1.0 + cosine) / 2.0;
                let d = half * (a2 - 1.0) + 1.0;
                cosine * a2 / (d * d).max(1e-9)
            }));
        }
        let soft = gather(&|cosine| cosine);
        texels.extend(soft.into_iter().map(|c| c.map(|v| v * energy)));
        SkyLight { texels }
    }

    /// The tables one under the other, as rows of [`SKY_COLUMNS`] colours.
    pub fn texels(&self) -> &[[f32; 3]] {
        &self.texels
    }

    /// The table `level` towards `direction`, smoothed between its places.
    fn look(&self, level: usize, direction: Vec3) -> [f32; 3] {
        let (u, v) = panorama_uv(direction);
        let x = u * SKY_COLUMNS as f32 - 0.5;
        let y = v * SKY_ROWS as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let at = |dx: i64, dy: i64| {
            let col = (x0 as i64 + dx).rem_euclid(SKY_COLUMNS as i64) as usize;
            let row = (y0 as i64 + dy).clamp(0, SKY_ROWS as i64 - 1) as usize;
            let i = (level * SKY_ROWS + row) * SKY_COLUMNS + col;
            self.texels.get(i).copied().unwrap_or([0.0; 3])
        };
        let top = between(at(0, 0), at(1, 0), x - x0);
        let bottom = between(at(0, 1), at(1, 1), x - x0);
        between(top, bottom, y - y0)
    }
}

/// What is around a scene as its surfaces see it.
pub(crate) struct Surroundings {
    ambient: [f32; 3],
    /// How much of the soft light is the sky's rather than the ambient colour.
    share: f32,
    sky: Option<(Sky, Option<Arc<Texture>>, SkyLight)>,
}

impl Surroundings {
    pub(crate) fn new(
        ambient: Color,
        share: f32,
        energy: f32,
        sky: Option<Sky>,
        panorama: Option<Arc<Texture>>,
    ) -> Surroundings {
        let clean = |v: f32| if v.is_finite() { v } else { 0.0 };
        Surroundings {
            ambient: [ambient.r, ambient.g, ambient.b].map(clean),
            share: clean(share).clamp(0.0, 1.0),
            sky: sky.map(|sky| {
                let light = SkyLight::new(&sky, panorama.as_deref(), energy);
                (sky, panorama, light)
            }),
        }
    }

    /// The soft light on a dull surface that faces `normal`.
    pub(crate) fn soft(&self, normal: Vec3) -> [f32; 3] {
        match &self.sky {
            Some((_, _, light)) if self.share > 0.0 => {
                between(self.ambient, light.look(SKY_LEVELS, normal), self.share)
            }
            _ => self.ambient,
        }
    }

    /// What a surface of `roughness` shows of its surroundings towards `direction`.
    pub(crate) fn reflected(&self, direction: Vec3, roughness: f32) -> [f32; 3] {
        let Some((sky, panorama, light)) = &self.sky else {
            return self.ambient;
        };
        let level = roughness.clamp(0.0, 1.0) * (SKY_LEVELS - 1) as f32;
        let low = (level as usize).min(SKY_LEVELS - 2);
        let sharp = if low == 0 {
            seen(sky, panorama.as_deref(), direction)
        } else {
            light.look(low, direction)
        };
        between(sharp, light.look(low + 1, direction), level - low as f32)
    }
}

/// How much of its surroundings a surface throws back when seen at a slant of `n_dot_v`: a part
/// that its own colour tints and a part that stays white. The fit of Karis (2014).
pub(crate) fn thrown_back(roughness: f32, n_dot_v: f32) -> (f32, f32) {
    let x = 1.0 - roughness;
    let y = -0.0275 * roughness + 0.0425;
    let z = -0.572 * roughness + 1.04;
    let w = 0.022 * roughness - 0.04;
    let a = (x * x).min((-9.28 * n_dot_v).exp2()) * x + y;
    // The fit strays a little past the ends for a mirror seen from its side.
    ((z - 1.04 * a).max(0.0), (w + 1.04 * a).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sky() -> Sky {
        Sky {
            top: Color::new(0.0, 0.0, 1.0, 1.0),
            horizon: Color::new(0.5, 0.5, 0.5, 1.0),
            ground: Color::new(0.4, 0.2, 0.0, 1.0),
        }
    }

    #[test]
    fn a_table_place_and_the_way_to_it_agree() {
        for (u, v) in [(0.1, 0.3), (0.5, 0.5), (0.9, 0.8)] {
            let (a, b) = panorama_uv(towards(u, v));
            assert!((a - u).abs() < 1e-4 && (b - v).abs() < 1e-4, "{u} {v}");
        }
    }

    #[test]
    fn an_even_sky_gives_its_own_colour_at_every_roughness() {
        let c = Color::new(0.3, 0.6, 0.9, 1.0);
        let even = Sky {
            top: c,
            horizon: c,
            ground: c,
        };
        for texel in SkyLight::new(&even, None, 1.0).texels() {
            for (got, want) in texel.iter().zip([0.3, 0.6, 0.9]) {
                assert!((got - want).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn roughness_blurs_the_sky_and_a_surface_is_lit_from_its_side() {
        let around = Surroundings::new(Color::new(0.0, 0.0, 0.0, 1.0), 1.0, 1.0, Some(sky()), None);
        let blue = |rough| around.reflected(Vec3::Y, rough)[2];
        assert!(blue(0.0) > 0.99);
        assert!(blue(0.0) > blue(0.5) && blue(0.5) > blue(1.0));
        assert!(around.soft(Vec3::Y)[2] > 0.6);
        assert!(around.soft(-Vec3::Y)[2] < 0.25);
        let dim = Surroundings::new(Color::new(0.0, 0.0, 0.0, 1.0), 1.0, 0.5, Some(sky()), None);
        assert!((dim.soft(Vec3::Y)[2] * 2.0 - around.soft(Vec3::Y)[2]).abs() < 1e-5);
    }

    #[test]
    fn without_a_sky_or_a_share_the_ambient_colour_is_all_there_is() {
        let c = Color::new(0.2, 0.3, 0.4, 1.0);
        let plain = Surroundings::new(c, 1.0, 1.0, None, None);
        assert_eq!(plain.soft(Vec3::Y), [0.2, 0.3, 0.4]);
        assert_eq!(plain.reflected(Vec3::X, 0.2), [0.2, 0.3, 0.4]);
        let none = Surroundings::new(c, f32::NAN, 1.0, Some(sky()), None);
        assert_eq!(none.soft(Vec3::Y), [0.2, 0.3, 0.4]);
    }

    #[test]
    fn what_is_thrown_back_never_exceeds_what_arrives() {
        for r in 0..=10 {
            for v in 0..=10 {
                let (tinted, white) = thrown_back(r as f32 / 10.0, v as f32 / 10.0);
                assert!(tinted >= -0.01 && white >= -0.01, "{r} {v}");
                assert!(tinted + white <= 1.01, "{r} {v}");
            }
        }
    }
}
