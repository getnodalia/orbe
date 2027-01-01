// SPDX-License-Identifier: MIT
//! The light that comes from all around: what a surface shows of the sky, sharp in a mirror and
//! blurred on something rough, and the soft light a dull surface gets from it.
//!
//! [`SkyLight`] is a small table worked out once from the sky, which both renderers read, so the
//! processor and the graphics card cannot disagree about it.

use crate::environment::{panorama_uv, Sky};
use crate::probe::{blended, Placed};
use crate::scene::Scene3d;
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

/// Places in one table.
const TABLE: usize = SKY_COLUMNS * SKY_ROWS;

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
pub(crate) fn towards(u: f32, v: f32) -> Vec3 {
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

/// What a table of all directions shows towards `direction`, smoothed between its places. It has
/// rows of `columns` colours, from straight up to straight down.
pub(crate) fn looked_up(table: &[[f32; 3]], columns: usize, direction: Vec3) -> [f32; 3] {
    let rows = table.len() / columns.max(1);
    let (u, v) = panorama_uv(direction);
    let x = u * columns as f32 - 0.5;
    let y = v * rows as f32 - 0.5;
    let (x0, y0) = (x.floor(), y.floor());
    let at = |dx: i64, dy: i64| {
        let col = (x0 as i64 + dx).rem_euclid(columns.max(1) as i64) as usize;
        let row = (y0 as i64 + dy).clamp(0, rows.max(1) as i64 - 1) as usize;
        table.get(row * columns + col).copied().unwrap_or([0.0; 3])
    };
    let top = between(at(0, 0), at(1, 0), x - x0);
    let bottom = between(at(0, 1), at(1, 1), x - x0);
    between(top, bottom, y - y0)
}

impl SkyLight {
    /// Works out the tables for a sky, or for the picture shown in its place. The soft light is
    /// `energy` times as bright as the sky.
    pub fn new(sky: &Sky, panorama: Option<&Texture>, energy: f32) -> SkyLight {
        SkyLight::seen_by(&|way| seen(sky, panorama, way), energy)
    }

    /// Works out the tables for whatever `look` shows in each direction.
    pub(crate) fn seen_by(look: &dyn Fn(Vec3) -> [f32; 3], energy: f32) -> SkyLight {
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
                for step in 0..LOOKS * LOOKS {
                    let off = |k: usize| (k as f32 + 0.5) / LOOKS as f32 - 0.5;
                    let way = towards(
                        u + off(step % LOOKS) / SKY_COLUMNS as f32,
                        v + off(step / LOOKS) / SKY_ROWS as f32,
                    );
                    add(&mut sum, look(way), 1.0);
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

    /// Gives a dull surface the same soft light on every side.
    pub(crate) fn fill_soft(&mut self, light: [f32; 3]) {
        for texel in self.texels.iter_mut().skip(SKY_LEVELS * TABLE) {
            *texel = light;
        }
    }

    /// The table `level` towards `direction`, smoothed between its places.
    fn look(&self, level: usize, direction: Vec3) -> [f32; 3] {
        let table = self.texels.get(level * TABLE..(level + 1) * TABLE);
        looked_up(table.unwrap_or(&[]), SKY_COLUMNS, direction)
    }

    /// The soft light on a dull surface that faces `normal`.
    pub(crate) fn soft(&self, normal: Vec3) -> [f32; 3] {
        self.look(SKY_LEVELS, normal)
    }

    /// What a surface of `roughness` shows towards `direction`, where `sharp` tells what a mirror
    /// would.
    pub(crate) fn reflected(
        &self,
        direction: Vec3,
        roughness: f32,
        sharp: &dyn Fn(Vec3) -> [f32; 3],
    ) -> [f32; 3] {
        let level = roughness.clamp(0.0, 1.0) * (SKY_LEVELS - 1) as f32;
        let low = (level as usize).min(SKY_LEVELS - 2);
        let sharp = if low == 0 {
            sharp(direction)
        } else {
            self.look(low, direction)
        };
        between(sharp, self.look(low + 1, direction), level - low as f32)
    }
}

/// What is around a scene as its surfaces see it.
#[derive(Clone)]
pub(crate) struct Surroundings {
    ambient: [f32; 3],
    /// How much of the soft light is the sky's rather than the ambient colour.
    share: f32,
    sky: Option<(Sky, Option<Arc<Texture>>, Arc<SkyLight>)>,
    /// What rules where a probe reaches.
    probes: Vec<Placed>,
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
                (sky, panorama, Arc::new(light))
            }),
            probes: Vec::new(),
        }
    }

    /// What surrounds `scene`, without its probes.
    pub(crate) fn of(scene: &Scene3d) -> Surroundings {
        let env = &scene.environment;
        Surroundings::new(
            scene.ambient,
            env.sky_light,
            env.sky_energy,
            env.sky,
            scene.panorama.clone(),
        )
    }

    /// Nothing at all.
    pub(crate) fn dark() -> Surroundings {
        Surroundings::new(Color::new(0.0, 0.0, 0.0, 1.0), 0.0, 0.0, None, None)
    }

    /// The same with `probes` in it.
    pub(crate) fn with(&self, probes: Vec<Placed>) -> Surroundings {
        Surroundings {
            probes,
            ..self.clone()
        }
    }

    /// The soft light on a dull surface that faces `normal`, whatever probes there are.
    pub(crate) fn wide_soft(&self, normal: Vec3) -> [f32; 3] {
        match &self.sky {
            Some((_, _, light)) if self.share > 0.0 => {
                between(self.ambient, light.soft(normal), self.share)
            }
            _ => self.ambient,
        }
    }

    /// The soft light on a dull surface at `position` that faces `normal`.
    pub(crate) fn soft(&self, position: Vec3, normal: Vec3) -> [f32; 3] {
        blended(&self.probes, position, self.wide_soft(normal), |p| {
            p.soft(normal)
        })
    }

    /// What a surface of `roughness` at `position` shows of its surroundings towards `way`.
    pub(crate) fn reflected(&self, position: Vec3, way: Vec3, roughness: f32) -> [f32; 3] {
        let wide = match &self.sky {
            Some((sky, panorama, light)) => {
                light.reflected(way, roughness, &|way| seen(sky, panorama.as_deref(), way))
            }
            None => self.ambient,
        };
        blended(&self.probes, position, wide, |p| {
            p.reflected(position, way, roughness)
        })
    }

    /// What is seen towards `way` where there is nothing.
    pub(crate) fn behind(&self, way: Vec3) -> [f32; 3] {
        match &self.sky {
            Some((sky, panorama, _)) => seen(sky, panorama.as_deref(), way),
            None => self.ambient,
        }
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
        let blue = |rough| around.reflected(Vec3::ZERO, Vec3::Y, rough)[2];
        assert!(blue(0.0) > 0.99);
        assert!(blue(0.0) > blue(0.5) && blue(0.5) > blue(1.0));
        assert!(around.soft(Vec3::ZERO, Vec3::Y)[2] > 0.6);
        assert!(around.soft(Vec3::ZERO, -Vec3::Y)[2] < 0.25);
        let dim = Surroundings::new(Color::new(0.0, 0.0, 0.0, 1.0), 1.0, 0.5, Some(sky()), None);
        assert!(
            (dim.soft(Vec3::ZERO, Vec3::Y)[2] * 2.0 - around.soft(Vec3::ZERO, Vec3::Y)[2]).abs()
                < 1e-5
        );
    }

    #[test]
    fn without_a_sky_or_a_share_the_ambient_colour_is_all_there_is() {
        let c = Color::new(0.2, 0.3, 0.4, 1.0);
        let plain = Surroundings::new(c, 1.0, 1.0, None, None);
        assert_eq!(plain.soft(Vec3::ZERO, Vec3::Y), [0.2, 0.3, 0.4]);
        assert_eq!(plain.reflected(Vec3::ZERO, Vec3::X, 0.2), [0.2, 0.3, 0.4]);
        let none = Surroundings::new(c, f32::NAN, 1.0, Some(sky()), None);
        assert_eq!(none.soft(Vec3::ZERO, Vec3::Y), [0.2, 0.3, 0.4]);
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
