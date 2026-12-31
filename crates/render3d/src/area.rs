// SPDX-License-Identifier: MIT
//! Light from a rectangle: a window, a screen, a panel on the ceiling or a tube.
//!
//! What a dull surface gets is exact: Lambert's formula for the light a polygon throws on a point,
//! with the part of it under the surface's horizon cut off. What a shiny one shows is close to it:
//! the rectangle's nearest point to where the surface mirrors the eye stands for all of it, as
//! wide as the surface's own blur leaves it. The graphics card's shader does the same sums.

use crate::light::RigLight;
use orbe_math::Vec3;

/// Points a shadow's edge is made of.
pub(crate) const SHADOW_TAPS: usize = 32;
/// Points that look for what is in the way.
pub(crate) const SEARCH_TAPS: usize = 16;
/// How many of [`SHADOW_TAPS`] are looked at before the rest is found needless.
pub(crate) const FIRST_TAPS: usize = 8;
/// Most that a shadow widens, in widths of the light.
pub(crate) const WIDEST_SHADOW: f32 = 2.0;

/// The `i`th of points spread evenly over the square from -1 to 1.
pub(crate) fn spread(i: usize) -> (f32, f32) {
    let i = i as f32;
    (
        (0.5 + i * 0.754_877_7).fract() * 2.0 - 1.0,
        (0.5 + i * 0.569_840_3).fract() * 2.0 - 1.0,
    )
}

/// What the part of a horizon between two corners adds, both seen from the point it lights.
fn edge(a: Vec3, b: Vec3, normal: Vec3) -> f32 {
    let size = a.length() * b.length();
    if size.is_nan() || size <= 1e-12 {
        return 0.0;
    }
    let turn = a.cross(b) * (1.0 / size);
    let sine = turn.length();
    let angle = if sine > 1e-6 {
        sine.atan2(a.dot(b) / size) / sine
    } else {
        1.0
    };
    turn.dot(normal) * angle
}

impl RigLight {
    /// Its middle to its right side and to its top.
    pub(crate) fn sides(&self) -> (Vec3, Vec3) {
        (self.axis, self.upward)
    }

    /// The share of its range left at `at`, measured from the nearest point of the rectangle, or
    /// `None` behind it and too far away.
    pub(crate) fn area_part(&self, at: Vec3) -> Option<f32> {
        let (right, up) = self.sides();
        let from = at - self.vector;
        if up.cross(right).dot(from) <= 0.0 {
            return None;
        }
        let along = |side: Vec3| (from.dot(side) / side.dot(side).max(1e-12)).clamp(-1.0, 1.0);
        let gap = (from - right * along(right) - up * along(up)).length();
        let window = (1.0 - (gap * self.inv_range).powi(4)).max(0.0);
        let part = (window * window).powf(self.attenuation);
        (window > 0.0 && part.is_finite()).then_some(part)
    }

    /// The light a rectangle of brightness 1 throws on a surface at `at` that faces `normal`, from
    /// 0 to π.
    pub(crate) fn area_irradiance(&self, at: Vec3, normal: Vec3) -> f32 {
        let (right, up) = self.sides();
        let middle = self.vector - at;
        let corners = [
            middle - right - up,
            middle + right - up,
            middle + right + up,
            middle - right + up,
        ];
        let mut sum = 0.0;
        let (mut leaves, mut enters) = (Vec3::ZERO, Vec3::ZERO);
        let next = corners.iter().cycle().skip(1);
        for (&a, &b) in corners.iter().zip(next) {
            let (above_a, above_b) = (a.dot(normal), b.dot(normal));
            if above_a <= 0.0 && above_b <= 0.0 {
                continue;
            }
            let (mut from, mut to) = (a, b);
            if above_a <= 0.0 {
                from = a + (b - a) * (above_a / (above_a - above_b));
                enters = from;
            }
            if above_b <= 0.0 {
                to = a + (b - a) * (above_a / (above_a - above_b));
                leaves = to;
            }
            sum += edge(from, to, normal);
        }
        // Along the horizon, between where the rectangle sinks and where it rises.
        sum += edge(leaves, enters, normal);
        (sum * 0.5).max(0.0)
    }

    /// The way from `at` to the point of the rectangle nearest to where `mirrored` goes, and the
    /// solid angle of the rectangle that a shine whose brightest is `peak` gathers there.
    pub(crate) fn area_shine(&self, at: Vec3, mirrored: Vec3, peak: f32) -> Option<(Vec3, f32)> {
        let (right, up) = self.sides();
        let middle = self.vector - at;
        let ahead = up.cross(right).normalized()?;
        // Where the mirrored way meets the light's plane, or far along it when it never does.
        let depth = -middle.dot(ahead);
        let reach = depth / (-mirrored.dot(ahead)).max(1e-3);
        let hit = mirrored * reach - middle;
        let along = |side: Vec3| (hit.dot(side) / side.dot(side).max(1e-12)).clamp(-1.0, 1.0);
        let near = (middle + right * along(right) + up * along(up)).length();
        // The middle of what the shine, as wide as it is there, covers of each side.
        let covered = |side: Vec3| {
            let size = side.dot(side).max(1e-12);
            let (at, wide) = (hit.dot(side) / size, near / (peak * size).sqrt());
            ((at - wide).clamp(-1.0, 1.0) + (at + wide).clamp(-1.0, 1.0)) * 0.5
        };
        let to = middle + right * covered(right) + up * covered(up);
        let distance = to.length();
        if !distance.is_finite() || distance <= 1e-6 {
            return None;
        }
        let towards = to * (1.0 / distance);
        // How wide each side looks, and how much of that the shine is wide enough to gather.
        let gathered = |side: Vec3| {
            let seen = side - towards * side.dot(towards);
            let angle = 2.0 * (seen.length() / distance).atan();
            angle / (1.0 + angle * angle * peak).sqrt()
        };
        Some((towards, gathered(right) * gathered(up)))
    }
}

#[cfg(test)]
mod tests {
    use crate::light::{rig, Light, LightKind, RigLight};
    use crate::scene::Scene3d;
    use orbe_math::{Color, Vec3};

    fn panel(right: Vec3, up: Vec3) -> RigLight {
        let mut scene = Scene3d::default();
        scene.lights.push(Light {
            kind: LightKind::Area {
                position: Vec3::new(0.0, 2.0, 0.0),
                right,
                up,
                range: 1.0e6,
                attenuation: 1.0,
            },
            ..Light::directional(Vec3::X, Color::new(1.0, 1.0, 1.0, 1.0), 1.0)
        });
        rig(&scene, 1.0).lights[0]
    }

    /// `f` of the way to each of many small parts of the light and its solid angle, added up.
    fn summed(light: &RigLight, at: Vec3, mut f: impl FnMut(Vec3) -> f32) -> f32 {
        const N: i32 = 400;
        let (right, up) = light.sides();
        let area = 4.0 * right.length() * up.length() / (N * N) as f32;
        let ahead = up.cross(right).normalized().unwrap();
        let mut sum = 0.0f64;
        for i in 0..N * N {
            let place = |k: i32| (k as f32 + 0.5) / N as f32 * 2.0 - 1.0;
            let to = light.vector + right * place(i % N) + up * place(i / N) - at;
            let l = to.normalized().unwrap();
            let solid = area * (-l.dot(ahead)).max(0.0) / to.dot(to);
            sum += f64::from(f(l) * solid);
        }
        sum as f32
    }

    #[test]
    fn dull_surfaces_get_what_every_part_of_the_light_adds_up_to() {
        // It shines down, along up x right.
        let light = panel(Vec3::X * 1.5, -Vec3::Z * 0.5);
        for (at, normal) in [
            (Vec3::ZERO, Vec3::Y),
            (Vec3::new(3.0, 0.5, 1.0), Vec3::Y),
            // Half of it is under this one's horizon.
            (Vec3::new(0.2, 0.0, 0.1), Vec3::X),
            (
                Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(-0.8, 0.1, 0.6).normalized().unwrap(),
            ),
            (Vec3::new(0.0, -40.0, 9.0), Vec3::Y),
        ] {
            let exact = summed(&light, at, |l| l.dot(normal).max(0.0));
            let ours = light.area_irradiance(at, normal);
            assert!(
                (ours - exact).abs() < exact * 0.004,
                "{at:?} {ours} {exact}"
            );
        }
        // Facing away from it, and behind it.
        assert_eq!(light.area_irradiance(Vec3::ZERO, -Vec3::Y), 0.0);
        assert_eq!(light.area_part(Vec3::new(0.0, 3.0, 0.0)), None);
        assert!(light.area_part(Vec3::ZERO).unwrap() > 0.99);
    }

    #[test]
    fn shiny_surfaces_show_about_what_every_part_adds_up_to() {
        let light = panel(Vec3::X * 0.8, -Vec3::Z * 0.4);
        for roughness in [0.15f32, 0.3, 0.5, 0.8] {
            for x in [0.0f32, 1.0, 2.0] {
                let view = Vec3::new(-x, 2.0, 0.0).normalized().unwrap();
                let at = Vec3::new(x * 0.5, 0.0, 0.0);
                let n = Vec3::Y;
                let a2 = roughness.powi(4);
                let bright = |l: Vec3| {
                    let h = (l + view).normalized().unwrap();
                    let d = n.dot(h).powi(2) * (a2 - 1.0) + 1.0;
                    a2 / (std::f32::consts::PI * d * d) / (4.0 * n.dot(view))
                };
                let exact = summed(&light, at, bright);
                let peak = 1.0 / (std::f32::consts::PI * a2) / (4.0 * n.dot(view));
                let mirrored = n * (2.0 * n.dot(view)) - view;
                let (l, solid) = light.area_shine(at, mirrored, peak).unwrap();
                let ours = bright(l) * solid;
                // A surface that mirrors it whole shows a brightness of 1.
                assert!((ours - exact).abs() < 0.02, "{ours} {exact}");
            }
        }
    }
}
