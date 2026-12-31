// SPDX-License-Identifier: MIT
//! Contact shadows: the dark where things meet, in corners and under what stands on a floor,
//! where the light from all around hardly reaches. Found from the depth of the picture.

use crate::environment::ContactShadow;
use crate::light::axes;
use crate::scene::{Camera3d, Scene3d};
use crate::shadow::{clip_space, DepthMap};
use orbe_math::{Mat4, Vec3};
use std::f32::consts::TAU;

/// Looks taken around a point.
const LOOKS: u32 = 16;
/// The part of a turn between one look and the next that spreads them evenly.
const GOLDEN: f32 = 0.618_034;
/// Steps that go around evenly beside [`GOLDEN`].
const STEPS: [f32; 2] = [0.754_878, 0.569_84];

/// A number from 0 to 63 for each place of a square of eight, neighbours far from each other.
fn scattered((x, y): (usize, usize)) -> usize {
    (0..3).fold(0, |all, bit| {
        let (a, b) = ((x >> bit) & 1, (y >> bit) & 1);
        all * 4 + (a ^ b) * 2 + b
    })
}

/// World to clip space for a camera whose picture is `aspect` times as wide as it is high, depth
/// from 0 to 1. Nothing when the camera cannot see.
pub fn view_projection(camera: &Camera3d, aspect: f32) -> Option<Mat4> {
    let ok = camera.fov_y.is_finite()
        && camera.fov_y > 0.0
        && camera.fov_y < std::f32::consts::PI
        && camera.near.is_finite()
        && camera.near > 0.0
        && camera.far.is_finite()
        && camera.far > camera.near
        && aspect.is_finite()
        && aspect > 0.0;
    if !ok {
        return None;
    }
    let view = camera.world.inverse()?;
    let focal = 1.0 / (camera.fov_y / 2.0).tan();
    let (near, far) = (camera.near, camera.far);
    let mut p = Mat4::IDENTITY;
    p.cols = [
        [focal / aspect, 0.0, 0.0, 0.0],
        [0.0, focal, 0.0, 0.0],
        [0.0, 0.0, far / (near - far), -1.0],
        [0.0, 0.0, near * far / (near - far), 0.0],
    ];
    Some(p * view)
}

/// The depth of a picture and how to look things up in it.
pub(crate) struct Contact {
    settings: ContactShadow,
    seen: DepthMap,
    to_clip: Mat4,
    near: f32,
    far: f32,
}

impl Contact {
    /// Draws the depth of the scene at the size of the picture, when it wants contact shadows.
    pub(crate) fn new(
        scene: &Scene3d,
        camera: &Camera3d,
        aspect: f32,
        size: (usize, usize),
    ) -> Option<Contact> {
        let settings = scene.environment.contact?;
        let to_clip = view_projection(camera, aspect)?;
        Some(Contact {
            settings,
            seen: DepthMap::new(scene, &to_clip, size, false, |o| {
                !o.skin.see_through() && o.showing.seen_by(camera.layers)
            }),
            to_clip,
            near: camera.near,
            far: camera.far,
        })
    }

    /// How much of the light from all around reaches `position` on a surface facing `normal`,
    /// drawn at the pixel `at`.
    pub(crate) fn open(&self, position: Vec3, normal: Vec3, at: (usize, usize)) -> f32 {
        let Some(n) = normal.normalized() else {
            return 1.0;
        };
        let (right, up, n) = axes(n);
        // Neighbours look different ways: the same ones everywhere would draw copies of what
        // stands on a floor around it.
        let part = |v: f32| v - v.floor();
        let turn = scattered(at) as f32;
        let [lift, away] = STEPS.map(|step| part(turn * step));
        let reach = self.settings.radius;
        let (a, b) = (
            self.far / (self.near - self.far),
            self.near * self.far / (self.near - self.far),
        );
        let mut dark = 0.0;
        for i in 0..LOOKS {
            let i = i as f32;
            let high = 1.0 - (i + lift) / LOOKS as f32 * 0.95;
            let flat = (1.0 - high * high).sqrt();
            let (sin, cos) = ((i * GOLDEN + turn / 64.0) * TAU).sin_cos();
            let spread = part(i * GOLDEN * GOLDEN + away);
            let way = right * (cos * flat) + up * (sin * flat) + n * high;
            let p = position + way * (reach * (0.1 + 0.9 * spread * spread));
            let c = clip_space(&self.to_clip, p);
            if c[3].is_nan() || c[3] <= self.near {
                continue;
            }
            let x = (c[0] / c[3] * 0.5 + 0.5) * self.seen.width as f32;
            let y = (0.5 - c[1] / c[3] * 0.5) * self.seen.height as f32;
            let Some(depth) = self.seen.at(x, y).filter(|d| *d < 1.0) else {
                continue;
            };
            // How far the point lies behind what the picture shows there.
            let behind = c[3] - b / (depth + a);
            if behind > reach * 0.02 + c[3] * 0.001 {
                // What is much nearer to the camera is something else, not a corner.
                let near = (reach / behind).min(1.0);
                dark += near * near;
            }
        }
        (1.0 - dark / LOOKS as f32)
            .clamp(0.0, 1.0)
            .powf(self.settings.strength)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_projection_puts_the_near_plane_at_nothing_and_the_far_one_at_one() {
        let camera = Camera3d {
            world: Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0)),
            ..Camera3d::default()
        };
        let m = view_projection(&camera, 2.0).unwrap();
        let depth = |d: f32| {
            let c = clip_space(&m, Vec3::new(1.0, 2.0, 3.0 - d));
            assert!((c[3] - d).abs() < d * 1e-3);
            c[2] / c[3]
        };
        assert!(depth(camera.near).abs() < 1e-3);
        assert!((depth(camera.far) - 1.0).abs() < 1e-3);
        let broken = Camera3d {
            near: f32::NAN,
            ..camera
        };
        assert!(view_projection(&broken, 1.0).is_none());
        assert!(view_projection(&camera, 0.0).is_none());
    }
}
