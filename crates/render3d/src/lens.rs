// SPDX-License-Identifier: MIT
//! How a camera lays the world on its picture: with things smaller the farther they are, or flat,
//! with everything as large wherever it stands, as strategy games and plans are drawn.

use crate::scene::Camera3d;
use orbe_math::{Mat4, Vec3};

/// A camera ready to lay points on a picture of a given shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    /// Where the camera stands.
    pub eye: Vec3,
    /// Unit vector to what it looks at.
    pub ahead: Vec3,
    /// What a place to the side is multiplied by to reach the edge of the picture at 1, for a
    /// place one unit away from the camera when things get smaller with distance.
    pub across: f32,
    /// The same, for a place above.
    pub up: f32,
    /// The stored depth of a place `d` ahead is `bend - slope * d`, over `d` unless it is flat.
    pub slope: f32,
    /// See [`Lens::slope`].
    pub bend: f32,
    /// Distance of the nearest thing it sees.
    pub near: f32,
    /// Whether everything is as large wherever it stands.
    pub flat: bool,
    /// What is taken off every distance, for a flat camera that was drawn back.
    pub drawn_back: f32,
}

impl Camera3d {
    /// Where it is taken to stand, which is what distances are measured from.
    pub fn stand(&self) -> Vec3 {
        let back = if self.tall.is_some() {
            self.drawn_back
        } else {
            0.0
        };
        self.world.transform_point(Vec3::new(0.0, 0.0, -back))
    }

    /// What half the height of a picture `aspect` times as wide as it is high covers, one unit away
    /// from the camera. For a flat one, this is only for the sky.
    pub fn high(&self, aspect: f32) -> f32 {
        (self.fov_y / 2.0).tan() / self.narrow(aspect)
    }

    /// How much of the world fits from the bottom to the top of such a picture, when it is flat.
    pub fn tall_on(&self, aspect: f32) -> Option<f32> {
        self.tall.map(|tall| tall / self.narrow(aspect))
    }

    /// What its angle and size are divided by to measure them from top to bottom.
    fn narrow(&self, aspect: f32) -> f32 {
        if self.keep_width {
            aspect
        } else {
            1.0
        }
    }

    /// World to view space, where the middle of the picture is straight ahead along -Z even when
    /// the camera looks past it.
    pub fn inside(&self) -> Option<Mat4> {
        let [x, y] = self.shift;
        let mut slant = Mat4::IDENTITY;
        if self.tall.is_none() {
            slant.cols[2] = [x, y, 1.0, 0.0];
        }
        Some(slant * self.world.inverse()?)
    }

    /// The ways to the right edge, to the top edge and to the middle of a picture `aspect` times
    /// as wide as it is high, for what is as far as the sky. A flat picture sees one place of it;
    /// it is given the sky of a camera with an angle.
    pub fn sky_axes(&self, aspect: f32) -> [Vec3; 3] {
        let [x, y] = if self.tall.is_none() {
            self.shift
        } else {
            [0.0; 2]
        };
        let high = self.high(aspect);
        [
            Vec3::X * (high * aspect),
            Vec3::Y * high,
            Vec3::new(x, y, -1.0),
        ]
        .map(|v| self.world.transform_vector(v))
    }

    /// What lays the world on a picture `aspect` times as wide as it is high. `None` for a camera
    /// that cannot see.
    pub fn lens(&self, aspect: f32) -> Option<Lens> {
        let (near, far) = (self.near, self.far);
        let wide = self.fov_y > 0.0 && self.fov_y < std::f32::consts::PI;
        let tall = self.tall_on(aspect).unwrap_or(1.0);
        let fits = near > 0.0 && far > near && far.is_finite();
        let whole = tall > 0.0 && tall.is_finite() && aspect > 0.0 && aspect.is_finite();
        let straight = self.shift.iter().all(|s| s.is_finite());
        if !(wide && fits && whole && straight) {
            return None;
        }
        let eye = self.world.transform_point(Vec3::ZERO);
        let ahead = self.world.transform_vector(-Vec3::Z).normalized()?;
        let flat = self.tall.is_some();
        let up = if flat {
            2.0 / tall
        } else {
            1.0 / self.high(aspect)
        };
        let over = if flat { 1.0 } else { far };
        Some(Lens {
            eye,
            ahead,
            across: up / aspect,
            up,
            slope: over / (near - far),
            bend: near * over / (near - far),
            near,
            flat,
            drawn_back: if flat { self.drawn_back.max(0.0) } else { 0.0 },
        })
    }
}

impl Lens {
    /// View space (looking along -Z) to clip space, depth from 0 to 1.
    pub(crate) fn projection(&self) -> Mat4 {
        let (away, still) = if self.flat { (0.0, 1.0) } else { (-1.0, 0.0) };
        let mut p = Mat4::IDENTITY;
        p.cols = [
            [self.across, 0.0, 0.0, 0.0],
            [0.0, self.up, 0.0, 0.0],
            [0.0, 0.0, self.slope, away],
            [0.0, 0.0, self.bend, still],
        ];
        p
    }

    /// What a place `away` from the camera is divided by to land on the picture.
    pub fn over(&self, away: f32) -> f32 {
        if self.flat {
            1.0
        } else {
            away
        }
    }

    /// How far ahead of the camera something with this stored depth is.
    pub fn away(&self, depth: f32) -> f32 {
        if self.flat {
            (self.bend - depth) / self.slope
        } else {
            self.bend / (depth + self.slope)
        }
    }

    /// How far ahead of the camera a place in clip space is.
    pub(crate) fn away_of(&self, clip: [f32; 4]) -> f32 {
        let [_, _, z, w] = clip;
        if self.flat {
            self.away(z)
        } else {
            w
        }
    }

    /// The size of what is seen `away` from the camera, to tell small steps from large ones.
    pub(crate) fn measure(&self, away: f32) -> f32 {
        if self.flat {
            1.0 / self.up
        } else {
            away
        }
    }

    /// How far `point` is from the camera, as the fog counts it.
    pub fn far_of(&self, point: Vec3) -> f32 {
        ((point - self.eye_of(point)).length() - self.drawn_back).max(0.0)
    }

    /// Where the ray through the place `across` and `up` of the picture, both from -1 to 1, starts
    /// and how far it goes for each unit ahead. `axes` are the camera's [`Camera3d::sky_axes`].
    pub(crate) fn ray(&self, axes: [Vec3; 3], (across, up): (f32, f32)) -> (Vec3, Vec3) {
        let [right, above, middle] = axes;
        if !self.flat {
            return (self.eye, right * across + above * up + middle);
        }
        let side = |axis: Vec3, by: f32| axis.normalized().unwrap_or(Vec3::ZERO) * by;
        let from = self.eye + side(right, across / self.across) + side(above, up / self.up);
        (from, self.ahead)
    }

    /// The place `point` is seen from: the camera's, or the one on its plane straight behind it.
    pub fn eye_of(&self, point: Vec3) -> Vec3 {
        if self.flat {
            point - self.ahead * (point - self.eye).dot(self.ahead)
        } else {
            self.eye
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shadow::clip_space;

    fn cameras() -> [Camera3d; 2] {
        let camera = Camera3d {
            world: Mat4::from_translation(Vec3::new(1.0, 2.0, 5.0)),
            near: 0.5,
            far: 40.0,
            ..Camera3d::default()
        };
        [
            camera,
            Camera3d {
                tall: Some(8.0),
                ..camera
            },
        ]
    }

    #[test]
    fn both_ways_of_seeing_tell_how_far_things_are_from_their_depth() {
        for camera in cameras() {
            let lens = camera.lens(1.5).unwrap();
            let to_clip = crate::view_projection(&camera, 1.5).unwrap();
            for away in [0.5f32, 3.0, 17.0, 40.0] {
                let clip = clip_space(&to_clip, Vec3::new(1.0, 2.0, 5.0 - away));
                let depth = clip[2] / clip[3];
                assert!((-1e-4..=1.0001).contains(&depth), "{depth}");
                let near = |v: f32| (v - away).abs() < away * 0.01;
                assert!(near(lens.away(depth)), "{} for {away}", lens.away(depth));
                assert!(near(lens.away_of(clip)));
                assert_eq!(clip[3], lens.over(clip[3]));
            }
        }
    }

    #[test]
    fn a_flat_camera_shows_things_as_large_wherever_they_stand() {
        let [_, flat] = cameras();
        let at = |x: f32, z: f32| flat.project(Vec3::new(x, 2.0, z), 1.0).unwrap();
        for z in [4.0, -3.0, -30.0] {
            let (u, v) = at(5.0, z);
            assert!((u - 1.0).abs() < 1e-5 && (v - 0.5).abs() < 1e-5, "{u} {v}");
        }
        let lens = flat.lens(1.0).unwrap();
        let eye = lens.eye_of(Vec3::new(4.0, 0.0, -2.0));
        assert!((eye - Vec3::new(4.0, 0.0, 5.0)).length() < 1e-5);
        let ray = flat.ray(1.0, 0.5, 1.0).unwrap();
        assert!((ray.origin - Vec3::new(5.0, 2.0, 5.0)).length() < 1e-5);
        assert!((ray.direction + Vec3::Z).length() < 1e-5);
    }

    #[test]
    fn a_camera_that_keeps_the_width_shows_as_much_to_the_sides_on_any_picture() {
        for camera in cameras() {
            let wide = Camera3d {
                keep_width: true,
                ..camera
            };
            let square = camera.lens(1.0).unwrap();
            for aspect in [0.5, 1.0, 2.0] {
                let lens = wide.lens(aspect).unwrap();
                assert!((lens.across - square.across).abs() < 1e-5);
                assert!((lens.up - square.up * aspect).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn a_camera_looks_past_the_middle_without_turning() {
        let [camera, _] = cameras();
        let aside = Camera3d {
            shift: [0.5, -0.25],
            ..camera
        };
        // What is straight ahead at any distance moves by as much, and lines that go away from
        // the camera do not lean.
        for away in [2.0, 20.0] {
            let middle = Vec3::new(1.0 + away * 0.5, 2.0 - away * 0.25, 5.0 - away);
            let (u, v) = aside.project(middle, 1.5).unwrap();
            assert!((u - 0.5).abs() < 1e-5 && (v - 0.5).abs() < 1e-5, "{u} {v}");
        }
        let ray = aside.ray(0.2, 0.7, 1.5).unwrap();
        let (u, v) = aside
            .project(ray.origin + ray.direction * 9.0, 1.5)
            .unwrap();
        assert!((u - 0.2).abs() < 1e-5 && (v - 0.7).abs() < 1e-5, "{u} {v}");
        let to_clip = crate::view_projection(&aside, 1.5).unwrap();
        let clip = clip_space(&to_clip, ray.origin + ray.direction * 9.0);
        assert!((clip[0] / clip[3] + 0.6).abs() < 1e-5);
        // The sky is seen along the same ways.
        let [right, up, middle] = aside.sky_axes(1.5);
        let way = (right * -0.6 + up * -0.4 + middle).normalized().unwrap();
        assert!((way - ray.direction).length() < 1e-5);
        let bad = Camera3d {
            shift: [f32::NAN, 0.0],
            ..camera
        };
        assert!(bad.lens(1.0).is_none());
    }

    #[test]
    fn a_camera_with_no_height_sees_nothing() {
        let [_, flat] = cameras();
        for tall in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            let bad = Camera3d {
                tall: Some(tall),
                ..flat
            };
            assert!(bad.lens(1.0).is_none());
            assert!(bad.ray(0.5, 0.5, 1.0).is_none());
        }
    }
}
