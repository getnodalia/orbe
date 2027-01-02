// SPDX-License-Identifier: MIT
//! What surrounds a 3D scene: its background or sky, the light that comes from everywhere, fog
//! and exposure. A `WorldEnvironment` node says them.

use orbe_core::Handle;
use orbe_math::{Color, Vec3};
use orbe_scene::{Node, SceneTree};

use crate::mist::Mist;
use crate::scene::{color, float};
use orbe_core::Variant;

/// The sky drawn behind everything: a horizon that turns into the sky above and the ground below.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sky {
    /// Straight up.
    pub top: Color,
    /// All around, level with the eye.
    pub horizon: Color,
    /// Straight down.
    pub ground: Color,
}

impl Sky {
    /// The colour seen towards `direction`, which need not be of length one.
    pub fn at(&self, direction: Vec3) -> Color {
        let up = direction.normalized().map_or(0.0, |d| d.y);
        let (other, t) = if up >= 0.0 {
            (self.top, up)
        } else {
            (self.ground, -up)
        };
        // The change is quicker near the horizon, as in a clear sky.
        mix(self.horizon, other, t.clamp(0.0, 1.0).sqrt())
    }
}

/// Where an equirectangular picture of the sky is seen towards `direction`: across from 0 to 1
/// once round, with -Z in the middle, and down from straight up to straight down.
pub fn panorama_uv(direction: Vec3) -> (f32, f32) {
    let d = direction.normalized().unwrap_or(-Vec3::Z);
    let u = 0.5 + d.x.atan2(-d.z) / std::f32::consts::TAU;
    let v = d.y.clamp(-1.0, 1.0).acos() / std::f32::consts::PI;
    (u, v)
}

/// Fog that thickens with distance from the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    /// What far things fade into.
    pub color: Color,
    /// How fast they fade, per unit of distance.
    pub density: f32,
}

impl Fog {
    /// The share of the fog's colour at `distance`.
    pub fn amount(&self, distance: f32) -> f32 {
        let a = 1.0 - (-self.density * distance).exp();
        if a.is_finite() {
            a.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

/// The glow around bright things.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    /// How much light spreads out.
    pub intensity: f32,
    /// How bright something has to be, in linear light up to 1, before it glows.
    pub threshold: f32,
}

/// What Hable's curve makes of the light that is to be white.
const FILMIC_WHITE: f32 = 0.725129;

/// How light brighter than white is brought into the picture (`tonemap_mode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tonemap {
    /// As it is: what is brighter than white is white.
    #[default]
    Linear,
    /// `x / (1 + x)`: nothing ever reaches white.
    Reinhard,
    /// Hable's filmic curve, with soft shadows and highlights.
    Filmic,
    /// The fit of the ACES curve used by films.
    Aces,
}

impl Tonemap {
    /// The number stored in `tonemap_mode`, which the graphics card takes too.
    pub fn number(self) -> u8 {
        match self {
            Tonemap::Linear => 0,
            Tonemap::Reinhard => 1,
            Tonemap::Filmic => 2,
            Tonemap::Aces => 3,
        }
    }

    /// The colour channel `x`, at least zero, as the picture shows it, before it is clamped.
    pub fn apply(self, x: f32) -> f32 {
        let x = x.max(0.0);
        match self {
            Tonemap::Linear => x,
            Tonemap::Reinhard => x / (1.0 + x),
            Tonemap::Filmic => {
                let curve = |x: f32| {
                    (x * (0.15 * x + 0.05) + 0.004) / (x * (0.15 * x + 0.5) + 0.06) - 0.02 / 0.3
                };
                curve(x * 2.0) / curve(11.2)
            }
            Tonemap::Aces => (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14),
        }
    }

    /// The light that the picture shows as `y`: the other way of `apply`.
    pub fn invert(self, y: f32) -> f32 {
        let y = y.clamp(0.0, 1.0);
        // The root above zero of `a x² + b x - c`.
        let root = |a: f32, b: f32, c: f32| ((b * b + 4.0 * a * c).max(0.0).sqrt() - b) / (2.0 * a);
        match self {
            Tonemap::Linear => y,
            Tonemap::Reinhard => {
                let y = y.min(0.999);
                y / (1.0 - y)
            }
            Tonemap::Filmic => {
                let y = y * FILMIC_WHITE + 0.02 / 0.3;
                root(0.15 - 0.15 * y, 0.05 - 0.5 * y, 0.06 * y - 0.004).max(0.0) * 0.5
            }
            Tonemap::Aces => root(2.51 - 2.43 * y, 0.03 - 0.59 * y, 0.14 * y).max(0.0),
        }
    }
}

/// What a `WorldEnvironment` adds to a scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Environment {
    /// A plain background in place of the one the picture was asked for.
    pub background: Option<Color>,
    /// The sky, drawn in place of the background.
    pub sky: Option<Sky>,
    /// How much of the soft light on surfaces is the sky's own, from 0 to 1, rather than the
    /// scene's ambient colour. Nothing without a sky.
    pub sky_light: f32,
    /// How bright the soft light of the sky is.
    pub sky_energy: f32,
    /// The dark where things meet, if it is to be drawn.
    pub contact: Option<ContactShadow>,
    /// What smooth surfaces show of the scene itself.
    pub reflections: Option<Reflections>,
    /// The fog.
    pub fog: Option<Fog>,
    /// The fog with a body, which the lights show in.
    pub mist: Option<Mist>,
    /// What the light on surfaces is multiplied by.
    pub exposure: f32,
    /// How bright light on surfaces is brought into the picture.
    pub tonemap: Tonemap,
    /// The glow.
    pub glow: Option<Glow>,
}

impl Default for Environment {
    fn default() -> Self {
        Environment {
            background: None,
            sky: None,
            sky_light: 1.0,
            sky_energy: 1.0,
            contact: None,
            reflections: None,
            fog: None,
            mist: None,
            exposure: 1.0,
            tonemap: Tonemap::Linear,
            glow: None,
        }
    }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    Color::new(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a + (b.a - a.a) * t,
    )
}

fn on(tree: &SceneTree, h: Handle<Node>, key: &str) -> bool {
    matches!(tree.property(h, key), Some(Variant::Bool(true)))
}

/// How the dark where things meet is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactShadow {
    /// How far from a corner it reaches.
    pub radius: f32,
    /// How dark it is: 0 is not at all.
    pub strength: f32,
}

/// Reflections of what the picture shows on what is smooth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reflections {
    /// How far from a surface things are still reflected.
    pub reach: f32,
    /// How thick things are taken to be, as the picture shows only their front.
    pub thickness: f32,
}

/// Reads the `WorldEnvironment` node `h`: the environment, and the ambient light if it says one.
pub(crate) fn read(tree: &SceneTree, h: Handle<Node>) -> (Environment, Option<Color>) {
    let at_least_zero = |key: &str, or: f32| float(tree, h, key).unwrap_or(or).max(0.0);
    let sky = on(tree, h, "sky_enabled").then(|| Sky {
        top: color(tree, h, "sky_top_color").unwrap_or(Color::new(0.12, 0.17, 0.26, 1.0)),
        horizon: color(tree, h, "sky_horizon_color").unwrap_or(Color::new(0.37, 0.39, 0.41, 1.0)),
        ground: color(tree, h, "ground_color").unwrap_or(Color::new(0.033, 0.023, 0.015, 1.0)),
    });
    let fog = on(tree, h, "fog_enabled").then(|| Fog {
        color: color(tree, h, "fog_light_color").unwrap_or(Color::new(0.23, 0.27, 0.33, 1.0)),
        density: at_least_zero("fog_density", 0.01),
    });
    // Pictures end at full white, so a threshold above that would never glow.
    let glow = on(tree, h, "glow_enabled").then(|| Glow {
        intensity: at_least_zero("glow_intensity", 0.8),
        threshold: at_least_zero("glow_hdr_threshold", 0.8).min(0.95),
    });
    let ambient = color(tree, h, "ambient_light_color").map(|c| {
        let e = at_least_zero("ambient_light_energy", 1.0);
        Color::new(c.r * e, c.g * e, c.b * e, 1.0)
    });
    let environment = Environment {
        background: color(tree, h, "background_color"),
        sky,
        sky_light: at_least_zero("ambient_light_sky_contribution", 1.0).min(1.0),
        sky_energy: at_least_zero("ambient_light_energy", 1.0),
        contact: on(tree, h, "ssao_enabled").then(|| ContactShadow {
            radius: at_least_zero("ssao_radius", 1.0).clamp(0.001, 1.0e3),
            strength: at_least_zero("ssao_intensity", 2.0).min(16.0),
        }),
        reflections: on(tree, h, "ssr_enabled").then(|| Reflections {
            reach: at_least_zero("ssr_max_distance", 40.0).clamp(0.01, 1.0e4),
            thickness: at_least_zero("ssr_depth_tolerance", 0.2).clamp(0.001, 1.0e3),
        }),
        fog,
        mist: Mist::of(tree, h),
        exposure: at_least_zero("tonemap_exposure", 1.0),
        tonemap: match tree.property(h, "tonemap_mode") {
            Some(Variant::Int(1)) => Tonemap::Reinhard,
            Some(Variant::Int(2)) => Tonemap::Filmic,
            Some(Variant::Int(3)) => Tonemap::Aces,
            _ => Tonemap::Linear,
        },
        glow,
    };
    (environment, ambient)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_curves_keep_bright_light_below_white_and_rise_with_it() {
        for curve in [Tonemap::Reinhard, Tonemap::Filmic, Tonemap::Aces] {
            assert!(curve.apply(0.0).abs() < 0.001, "{curve:?}");
            assert!(curve.apply(0.5) < curve.apply(1.5), "{curve:?}");
            assert!(curve.apply(1.0) < 1.0, "{curve:?}");
        }
        assert_eq!(Tonemap::Linear.apply(2.0), 2.0);
    }

    #[test]
    fn a_tone_curve_can_be_undone() {
        for curve in [
            Tonemap::Linear,
            Tonemap::Reinhard,
            Tonemap::Filmic,
            Tonemap::Aces,
        ] {
            for x in [0.0, 0.02, 0.2, 0.5, 0.9] {
                let back = curve.invert(curve.apply(x));
                assert!((back - x).abs() < 0.002, "{curve:?} {x} {back}");
            }
            assert!(curve.invert(1.0).is_finite());
        }
    }
}
