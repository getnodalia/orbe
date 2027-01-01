// SPDX-License-Identifier: MIT
//! Pictures that lights throw on what they reach: the window of a church, the cone of a torch or a
//! film on a wall.
//!
//! A spotlight's picture fills the square around its cone and a bulb's is wrapped around it like a
//! picture of the whole sky. A light with one gives in each direction only the light the picture
//! lets through, so a see-through or black part of it gives none. Decals lay pictures made the same
//! way.

use crate::environment::panorama_uv;
use crate::light::{Light, LightKind, RigLight};
use orbe_math::Vec3;
use orbe_render::Texture;
use std::sync::Arc;

/// Longest side of a picture as it is thrown; larger ones are halved until they fit.
pub const MAX_SLIDE_SIDE: usize = 512;
/// Most pictures a scene's lights may throw at once; a light with another shines without it.
pub const MAX_SLIDES: usize = 8;
/// Most lights that may throw a picture at once; the others shine without theirs.
pub const MAX_PROJECTORS: usize = 16;
/// Widest half angle a spotlight's picture opens to: beyond it the picture's edge goes on.
const WIDEST: f32 = 80.0 * std::f32::consts::PI / 180.0;

/// A picture as light goes through it or as a decal lays it.
#[derive(Clone, Debug, PartialEq)]
pub struct Slide {
    across: usize,
    down: usize,
    colours: Vec<[f32; 4]>,
}

impl Slide {
    /// The light `picture` lets through, at a size that is quick to look up.
    pub fn new(picture: &Texture) -> Slide {
        let mut out = Slide {
            across: picture.width() as usize,
            down: picture.height() as usize,
            colours: picture
                .texels()
                .iter()
                .map(|&[r, g, b, a]| [r * a, g * a, b * a, a])
                .collect(),
        };
        while out.across.max(out.down) > MAX_SLIDE_SIDE {
            out = out.halved();
        }
        out
    }

    /// The numbers of `picture`, whatever its alpha: a normal map for one.
    pub fn numbers(picture: &Texture) -> Slide {
        let mut plain = Slide {
            across: picture.width() as usize,
            down: picture.height() as usize,
            colours: (picture.texels().iter())
                .map(|&[r, g, b, _]| [r, g, b, 1.0])
                .collect(),
        };
        while plain.across.max(plain.down) > MAX_SLIDE_SIDE {
            plain = plain.halved();
        }
        plain
    }

    fn halved(&self) -> Slide {
        let (across, down) = (self.across.div_ceil(2), self.down.div_ceil(2));
        let mut colours = Vec::with_capacity(across * down);
        for y in 0..down {
            for x in 0..across {
                let mut sum = [0.0; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let near = self.at((2 * x + dx) as i64, (2 * y + dy) as i64, false);
                    for (s, c) in sum.iter_mut().zip(near) {
                        *s += c / 4.0;
                    }
                }
                colours.push(sum);
            }
        }
        Slide {
            across,
            down,
            colours,
        }
    }

    /// How many colours it is across and down.
    pub fn size(&self) -> (usize, usize) {
        (self.across, self.down)
    }

    /// The linear colours times their alpha and the alpha itself, row by row from the top.
    pub fn colours(&self) -> &[[f32; 4]] {
        &self.colours
    }

    /// The colour in a place; past an edge the edge's, or from the other side when it goes round.
    fn at(&self, x: i64, y: i64, round: bool) -> [f32; 4] {
        let (across, down) = (self.across.max(1) as i64, self.down.max(1) as i64);
        let x = if round {
            x.rem_euclid(across)
        } else {
            x.clamp(0, across - 1)
        };
        let i = y.clamp(0, down - 1) * across + x;
        self.colours.get(i as usize).copied().unwrap_or([0.0; 4])
    }

    /// The colour at `(u, v)`, from 0 to 1 across and down, blended from the four nearest.
    pub(crate) fn sample(&self, (u, v): (f32, f32), round: bool) -> [f32; 4] {
        let x = u * self.across as f32 - 0.5;
        let y = v * self.down as f32 - 0.5;
        let (left, top) = (x.floor(), y.floor());
        let (fx, fy) = (x - left, y - top);
        let (left, top) = (left as i64, top as i64);
        let mut out = [0.0; 4];
        for (dx, dy, part) in [
            (0, 0, (1.0 - fx) * (1.0 - fy)),
            (1, 0, fx * (1.0 - fy)),
            (0, 1, (1.0 - fx) * fy),
            (1, 1, fx * fy),
        ] {
            let near = self.at(left + dx, top + dy, round);
            for (to, c) in out.iter_mut().zip(near) {
                *to += c * part;
            }
        }
        out
    }
}

/// The picture a [`Light`] throws and how the light holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Projector {
    /// The picture.
    pub slide: Arc<Slide>,
    /// The way to the picture's right side.
    pub right: Vec3,
    /// The way to its top. The light looks ahead at right angles to both.
    pub up: Vec3,
}

/// A [`Projector`] ready to shade with.
#[derive(Clone, Debug, PartialEq)]
pub struct RigProjector {
    /// Its picture's place in [`crate::Rig::slides`].
    pub slide: usize,
    /// Unit vector to the picture's right side.
    pub right: Vec3,
    /// Unit vector to its top.
    pub up: Vec3,
    /// Unit vector to its middle.
    pub ahead: Vec3,
    /// How far from the middle its edges are at a distance of 1; zero for a picture that goes all
    /// around.
    pub spread: f32,
}

impl RigProjector {
    /// `None` for a sun and a rectangle, which have no one place to throw a picture from.
    pub(crate) fn new(light: &Light, ready: &RigLight, slide: usize) -> Option<RigProjector> {
        let of = light.projector.as_ref()?;
        let right = of.right.normalized()?;
        let up = (of.up - right * right.dot(of.up)).normalized()?;
        let spread = match light.kind {
            LightKind::Directional { .. } | LightKind::Area { .. } => return None,
            LightKind::Point { .. } => 0.0,
            LightKind::Spot { .. } => ready.cos_angle.acos().min(WIDEST).tan(),
        };
        Some(RigProjector {
            slide,
            right,
            up,
            ahead: up.cross(right),
            spread,
        })
    }

    /// The share of each colour the light has on its way along `way`, a unit vector.
    pub(crate) fn through(&self, slide: &Slide, way: Vec3) -> [f32; 3] {
        let (x, y, z) = (self.right.dot(way), self.up.dot(way), self.ahead.dot(way));
        if self.spread <= 0.0 {
            let [r, g, b, _] = slide.sample(panorama_uv(Vec3::new(x, y, -z)), true);
            return [r, g, b];
        }
        let reach = 0.5 / (z.max(1e-4) * self.spread);
        let place = |v: f32| (0.5 + v * reach).clamp(0.0, 1.0);
        let [r, g, b, _] = slide.sample((place(x), place(-y)), false);
        [r, g, b]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::light::rig;
    use crate::scene::Scene3d;
    use orbe_math::Color;

    /// Red and green above, blue and white below.
    fn four() -> Texture {
        let bytes = [
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [255, 255, 255, 255],
        ];
        Texture::from_rgba8(2, 2, &bytes.concat()).unwrap()
    }

    fn light(kind: LightKind, slide: &Arc<Slide>) -> Light {
        Light {
            kind,
            color: Color::new(1.0, 1.0, 1.0, 1.0),
            energy: 1.0,
            shine: 1.0,
            darkness: 1.0,
            mist: 1.0,
            shadows: false,
            blur: 1.0,
            layers: crate::ALL_LAYERS,
            casters: crate::ALL_LAYERS,
            far: None,
            projector: Some(Projector {
                slide: Arc::clone(slide),
                right: Vec3::X,
                up: Vec3::Y,
            }),
        }
    }

    fn spot(angle: f32) -> LightKind {
        LightKind::Spot {
            position: Vec3::ZERO,
            direction: -Vec3::Z,
            range: 10.0,
            attenuation: 1.0,
            angle,
            angle_attenuation: 1.0,
        }
    }

    const BULB: LightKind = LightKind::Point {
        position: Vec3::ZERO,
        range: 10.0,
        attenuation: 1.0,
    };

    fn through(kind: LightKind, slide: &Arc<Slide>, way: Vec3) -> [f32; 3] {
        let scene = Scene3d {
            lights: vec![light(kind, slide)],
            ..Scene3d::default()
        };
        let made = rig(&scene, 1.0);
        let projector = &made.projectors[made.lights[0].projector.unwrap()];
        projector.through(&made.slides[projector.slide], way.normalized().unwrap())
    }

    #[test]
    fn a_spotlight_fills_the_square_around_its_cone() {
        let slide = Arc::new(Slide::new(&four()));
        let kind = spot(45f32.to_radians());
        let corner = |x, y| through(kind, &slide, Vec3::new(x, y, -1.0));
        assert_eq!(corner(-0.99, 0.99), [1.0, 0.0, 0.0]);
        assert_eq!(corner(0.99, 0.99), [0.0, 1.0, 0.0]);
        assert_eq!(corner(-0.99, -0.99), [0.0, 0.0, 1.0]);
        assert_eq!(corner(0.99, -0.99), [1.0, 1.0, 1.0]);
        // The middle has a quarter of each, and what is beside or behind the light is a number too.
        assert!(corner(0.0, 0.0).iter().all(|c| (c - 0.5).abs() < 1e-3));
        for way in [Vec3::X, Vec3::Z, Vec3::new(-1.0, 3.0, 0.5)] {
            let wide = through(spot(3.0), &slide, way);
            assert!(wide.iter().all(|c| c.is_finite()), "{way:?}");
        }
    }

    #[test]
    fn a_bulb_wears_its_picture_all_around() {
        let row = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
        let picture = Texture::from_rgba8(3, 1, &row.concat()).unwrap();
        let slide = Arc::new(Slide::new(&picture));
        assert_eq!(through(BULB, &slide, -Vec3::Z), [0.0, 1.0, 0.0]);
        // Behind it the two ends meet.
        let behind = through(BULB, &slide, Vec3::Z);
        assert!((behind[0] - 0.5).abs() < 1e-3 && (behind[2] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn large_pictures_shrink_and_see_through_ones_give_no_light() {
        let bytes = [255, 255, 255, 0].repeat(1500 * 3);
        let slide = Slide::new(&Texture::from_rgba8(1500, 3, &bytes).unwrap());
        assert_eq!(slide.size(), (375, 1));
        assert!(slide.colours().iter().all(|c| *c == [0.0; 4]));
        // Halving keeps the light.
        let bytes: Vec<u8> = [[255, 255, 255, 255], [0, 0, 0, 255]].concat().repeat(512);
        let slide = Slide::new(&Texture::from_rgba8(1024, 1, &bytes).unwrap());
        assert_eq!(slide.size(), (512, 1));
        assert!(slide.colours().iter().all(|c| (c[0] - 0.5).abs() < 1e-3));
    }

    #[test]
    fn a_picture_is_shared_and_too_many_leave_plain_lights() {
        let one = Arc::new(Slide::new(&four()));
        let mut scene = Scene3d {
            lights: vec![light(BULB, &one), light(spot(0.5), &one)],
            ..Scene3d::default()
        };
        let made = rig(&scene, 1.0);
        assert_eq!((made.projectors.len(), made.slides.len()), (2, 1));

        let suns = LightKind::Directional {
            direction: -Vec3::Y,
        };
        scene.lights = vec![light(suns, &one)];
        assert!(rig(&scene, 1.0).lights[0].projector.is_none());

        scene.lights = (0..MAX_SLIDES + 1)
            .map(|_| light(BULB, &Arc::new(Slide::new(&four()))))
            .collect();
        let made = rig(&scene, 1.0);
        assert_eq!(made.slides.len(), MAX_SLIDES);
        assert!(made.lights[MAX_SLIDES].projector.is_none());

        scene.lights = vec![light(BULB, &one); MAX_PROJECTORS + 2];
        let made = rig(&scene, 1.0);
        assert_eq!(made.projectors.len(), MAX_PROJECTORS);
        assert_eq!(made.lights.len(), MAX_PROJECTORS + 2);
    }
}
