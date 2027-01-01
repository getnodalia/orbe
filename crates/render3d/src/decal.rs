// SPDX-License-Identifier: MIT
//! Pictures laid on whatever stands inside a box: a stain on a wall, a footprint, the paint of a
//! road or a scorch mark.
//!
//! The box looks down its own -Y axis: the right of the picture is its +X and the bottom its +Z. A
//! decal changes what a surface is before it is lit, so it is in the light, the shadow and the fog
//! of what wears it.

use crate::light::Rig;
use crate::projector::Slide;
use crate::scene::{color, float, layers, Camera3d, ALL_LAYERS};
use crate::{Model3d, Models};
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Mat4, Vec3};
use orbe_scene::{Node, SceneTree};
use std::sync::Arc;

/// Most decals that are laid at once: with more, those nearest the camera.
pub const MAX_DECALS: usize = 128;
/// Most pictures the lights and the decals of a scene may use at once; a decal goes without those
/// that do not fit.
pub const MAX_LAID: usize = 32;

/// The pictures of a [`Decal`], in the order of [`RigDecal::pictures`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Laid {
    /// The colour, and with its alpha how much of everything but the glow there is.
    pub color: Option<Arc<Slide>>,
    /// A normal map.
    pub normal: Option<Arc<Slide>>,
    /// How open to the light all around (red), how rough (green) and how metallic (blue) it is.
    pub surface: Option<Arc<Slide>>,
    /// The light it gives off.
    pub glow: Option<Arc<Slide>>,
}

/// A picture laid on the surfaces inside a box.
#[derive(Clone, Debug, PartialEq)]
pub struct Decal {
    /// The box's place, turn and scale.
    pub world: Mat4,
    /// How large the box is before its scale.
    pub size: Vec3,
    /// What it lays.
    pub pictures: Laid,
    /// Multiplies the colour; its alpha is how much of the decal there is.
    pub tint: Color,
    /// How much of its colour it gives, from 0 to 1; the rest of it stays as strong.
    pub mix: f32,
    /// What the light it gives off is multiplied by.
    pub glow: f32,
    /// How quickly it fades towards the top and the bottom of the box: 0 for not at all.
    pub fade: [f32; 2],
    /// How much a surface has to look up at it to have it: 0 for any way, towards 1 for only those
    /// that face it.
    pub facing: f32,
    /// From how far from the camera it fades, and over how much more it is gone.
    pub far: Option<(f32, f32)>,
    /// The layers that have it, one bit each.
    pub layers: u32,
}

/// A [`Decal`] ready to lay.
#[derive(Clone, Debug, PartialEq)]
pub struct RigDecal {
    /// World to the box, whose sides are at -1 and 1.
    pub to_box: Mat4,
    /// The places of its colour, normal, surface and glow in [`Rig::slides`].
    pub pictures: [Option<usize>; 4],
    /// As [`Decal::tint`].
    pub tint: [f32; 4],
    /// As [`Decal::mix`].
    pub mix: f32,
    /// As [`Decal::glow`].
    pub glow: f32,
    /// As [`Decal::fade`].
    pub fade: [f32; 2],
    /// As [`Decal::facing`].
    pub facing: f32,
    /// How much is left of it at its distance from the camera, above 0 and up to 1.
    pub left: f32,
    /// As [`Decal::layers`].
    pub layers: u32,
}

/// What a surface is where a decal may be laid on it.
pub(crate) struct Ground {
    pub(crate) color: Vec3,
    pub(crate) roughness: f32,
    pub(crate) metallic: f32,
    pub(crate) glow: Vec3,
    pub(crate) normal: Vec3,
    /// How much of the light from all around gets there.
    pub(crate) open: f32,
}

impl Decal {
    /// The decal a node describes.
    pub(crate) fn of(
        tree: &SceneTree,
        h: Handle<Node>,
        world: Mat4,
        models: &Models,
    ) -> Option<Decal> {
        let or = |key: &str, d: f32| float(tree, h, key).unwrap_or(d);
        let named = |key: &str| crate::scene::named(tree, h, key, models);
        let numbers = |key: &str| named(key).and_then(Model3d::picture_numbers);
        let colours = |key: &str| named(key).and_then(Model3d::picture_slide);
        let pictures = Laid {
            color: colours("texture_albedo"),
            normal: numbers("texture_normal"),
            surface: numbers("texture_orm"),
            glow: colours("texture_emission"),
        };
        if pictures == Laid::default() {
            return None;
        }
        let size = match tree.property(h, "size") {
            Some(Variant::Vec3(v)) if v.is_finite() => *v,
            _ => Vec3::new(2.0, 2.0, 2.0),
        };
        let fades = matches!(
            tree.property(h, "distance_fade_enabled"),
            Some(Variant::Bool(true))
        );
        Some(Decal {
            world,
            size,
            pictures,
            tint: color(tree, h, "modulate").unwrap_or(Color::new(1.0, 1.0, 1.0, 1.0)),
            mix: or("albedo_mix", 1.0),
            glow: or("emission_energy", 1.0),
            fade: [or("upper_fade", 0.3), or("lower_fade", 0.3)],
            facing: or("normal_fade", 0.0),
            far: fades.then(|| {
                (
                    or("distance_fade_begin", 40.0),
                    or("distance_fade_length", 10.0),
                )
            }),
            layers: layers(tree, h, "cull_mask", ALL_LAYERS),
        })
    }

    fn ready(&self, eye: Option<Vec3>) -> Option<(f32, RigDecal)> {
        let half = self.size * 0.5;
        if !(half.x > 0.0 && half.y > 0.0 && half.z > 0.0) {
            return None;
        }
        let to_box = (self.world * Mat4::from_scale(half)).inverse()?;
        let middle = self.world.transform_point(Vec3::ZERO);
        let away = eye.map_or(0.0, |eye| (middle - eye).length());
        let left = match self.far {
            Some((begin, over)) if over > 0.0 => (1.0 - (away - begin) / over).clamp(0.0, 1.0),
            Some((begin, _)) => f32::from(u8::from(away <= begin)),
            None => 1.0,
        };
        let whole = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let Color { r, g, b, a } = self.tint;
        // `NaN` is not above 0 either.
        (left > 0.0 && crate::scene::finite(&to_box)).then_some((
            away,
            RigDecal {
                to_box,
                pictures: [None; 4],
                tint: [r, g, b, a].map(|v| whole(v).min(1.0)),
                mix: whole(self.mix).min(1.0),
                glow: whole(self.glow),
                fade: self.fade.map(whole),
                facing: whole(self.facing).min(0.999),
                left,
                layers: self.layers,
            },
        ))
    }
}

/// Adds to the lights' pictures those of the decals, and the decals themselves.
pub(crate) fn lay(decals: &[Decal], camera: Option<&Camera3d>, rig: &mut Rig) {
    let eye = camera.map(|c| c.stand());
    let mut ready: Vec<(usize, f32, RigDecal)> = (decals.iter().enumerate())
        .filter_map(|(i, d)| d.ready(eye).map(|(away, made)| (i, away, made)))
        .collect();
    if ready.len() > MAX_DECALS {
        ready.sort_by(|a, b| a.1.total_cmp(&b.1));
        ready.truncate(MAX_DECALS);
        // The later ones still lie over the earlier ones.
        ready.sort_by_key(|r| r.0);
    }
    for (i, _, mut made) in ready {
        let Some(Laid {
            color,
            normal,
            surface,
            glow,
        }) = decals.get(i).map(|d| &d.pictures)
        else {
            continue;
        };
        for (to, own) in made.pictures.iter_mut().zip([color, normal, surface, glow]) {
            let Some(own) = own else { continue };
            let known = rig.slides.iter().position(|s| Arc::ptr_eq(s, own));
            if known.is_none() && rig.slides.len() < MAX_LAID {
                rig.slides.push(Arc::clone(own));
                *to = Some(rig.slides.len() - 1);
            } else {
                *to = known;
            }
        }
        if made.pictures.iter().any(Option::is_some) {
            rig.decals.push(made);
        }
    }
}

impl RigDecal {
    /// Lays it on the surface at `at`, whose shape faces `face`, a unit vector.
    pub(crate) fn lay(&self, slides: &[Arc<Slide>], at: Vec3, face: Vec3, to: &mut Ground) {
        let p = self.to_box.transform_point(at);
        if !(p.x.abs() <= 1.0 && p.y.abs() <= 1.0 && p.z.abs() <= 1.0) {
            return;
        }
        let row = |i: usize| {
            let [a, b, c, _] = self.to_box.cols;
            let of = |col: [f32; 4]| col.get(i).copied().unwrap_or(0.0);
            Vec3::new(of(a), of(b), of(c))
        };
        let [upper, lower] = self.fade;
        let towards = if p.y > 0.0 { upper } else { lower };
        let mut left = self.left * (1.0 - p.y.abs()).max(1e-5).powf(towards);
        if self.facing > 0.0 {
            let up = row(1).normalized().unwrap_or(Vec3::Y);
            let seen = ((face.dot(up) * 0.5 + 0.5 - self.facing) / (1.0 - self.facing)).max(0.0);
            left *= seen * seen * (3.0 - 2.0 * seen);
        }
        let uv = (p.x * 0.5 + 0.5, p.z * 0.5 + 0.5);
        let [color, normal, surface, glow] = self
            .pictures
            .map(|i| slides.get(i?).map(|slide| slide.sample(uv, false)));
        if let Some([r, g, b, _]) = glow {
            to.glow = to.glow + Vec3::new(r, g, b) * (self.glow * left);
        }
        let [red, green, blue, alpha] = self.tint;
        left *= alpha;
        if let Some([r, g, b, a]) = color {
            let own = Vec3::new(r * red, g * green, b * blue);
            let share = left * self.mix;
            to.color = to.color * (1.0 - a * share) + own * share;
            left *= a;
        }
        if let Some(texel) = normal {
            let bent = crate::raster::bend(to.normal, (row(0), -row(2)), texel, 1.0);
            to.normal = to.normal.lerp(bent, left).normalized().unwrap_or(to.normal);
        }
        if let Some([open, rough, metal, _]) = surface {
            to.open *= 1.0 + (open - 1.0) * left;
            to.roughness += (rough.max(0.04) - to.roughness) * left;
            to.metallic += (metal - to.metallic) * left;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_scene3d_with, model_paths, rig, Scene3d};
    use orbe_render::Texture;

    fn slide(colour: [u8; 4]) -> Arc<Slide> {
        Arc::new(Slide::new(&Texture::from_rgba8(1, 1, &colour).unwrap()))
    }

    fn red() -> Decal {
        Decal {
            world: Mat4::IDENTITY,
            size: Vec3::new(2.0, 2.0, 4.0),
            pictures: Laid {
                color: Some(slide([255, 0, 0, 255])),
                ..Laid::default()
            },
            tint: Color::new(1.0, 1.0, 1.0, 1.0),
            mix: 1.0,
            glow: 1.0,
            fade: [0.0, 0.0],
            facing: 0.0,
            far: None,
            layers: ALL_LAYERS,
        }
    }

    fn laid(decals: Vec<Decal>, at: Vec3, face: Vec3) -> Ground {
        let scene = Scene3d {
            decals,
            ..Scene3d::default()
        };
        let rig = rig(&scene, 1.0);
        let mut ground = Ground {
            color: Vec3::ONE,
            roughness: 1.0,
            metallic: 0.0,
            glow: Vec3::ZERO,
            normal: face,
            open: 1.0,
        };
        for decal in &rig.decals {
            decal.lay(&rig.slides, at, face, &mut ground);
        }
        ground
    }

    const RED: Vec3 = Vec3::X;

    #[test]
    fn a_decal_is_laid_only_inside_its_box_and_fades_to_its_ends() {
        let color = |d: &Decal, at| laid(vec![d.clone()], at, Vec3::Y).color;
        assert_eq!(color(&red(), Vec3::new(0.9, 0.9, 1.9)), RED);
        assert_eq!(color(&red(), Vec3::new(1.1, 0.0, 0.0)), Vec3::ONE);
        assert_eq!(color(&red(), Vec3::new(0.0, 0.0, 2.1)), Vec3::ONE);
        let soft = Decal {
            fade: [1.0, 0.0],
            ..red()
        };
        let near = |v: Vec3, g: f32| (v - Vec3::new(1.0, g, g)).length() < 1e-4;
        assert!(near(color(&soft, Vec3::Y * 0.5), 0.5));
        assert!(near(color(&soft, Vec3::Y * -0.5), 0.0));
        let part = Decal {
            tint: Color::new(1.0, 1.0, 1.0, 0.5),
            mix: 0.5,
            ..red()
        };
        assert!(near(color(&part, Vec3::ZERO), 0.75));
    }

    #[test]
    fn a_wall_can_be_kept_clean_and_the_last_decal_lies_on_top() {
        let floors = Decal {
            facing: 0.6,
            ..red()
        };
        let on = |face| laid(vec![floors.clone()], Vec3::ZERO, face).color;
        assert!((on(Vec3::Y) - RED).length() < 1e-4);
        assert_eq!(on(Vec3::X), Vec3::ONE);
        let blue = Decal {
            pictures: Laid {
                color: Some(slide([0, 0, 255, 255])),
                ..Laid::default()
            },
            ..red()
        };
        assert_eq!(laid(vec![red(), blue], Vec3::ZERO, Vec3::Y).color, Vec3::Z);
    }

    #[test]
    fn its_numbers_change_the_surface_and_its_glow_is_its_own() {
        let numbers = |c: [u8; 4]| {
            let picture = Texture::from_data8(1, 1, &c).unwrap();
            Some(Arc::new(Slide::numbers(&picture)))
        };
        let wet = Decal {
            pictures: Laid {
                color: None,
                normal: numbers([255, 128, 128, 0]),
                surface: numbers([0, 51, 255, 0]),
                glow: Some(slide([0, 255, 0, 255])),
            },
            glow: 3.0,
            ..red()
        };
        let on = laid(vec![wet], Vec3::ZERO, Vec3::Y);
        assert_eq!(on.color, Vec3::ONE);
        assert_eq!(on.glow, Vec3::new(0.0, 3.0, 0.0));
        assert!((on.roughness - 0.2).abs() < 1e-3 && on.metallic > 0.999 && on.open < 1e-3);
        // The red of a normal map leans to the right of the picture.
        assert!(on.normal.x > 0.99, "{:?}", on.normal);
    }

    #[test]
    fn far_decals_are_gone_and_too_many_keep_the_nearest() {
        let at = |x: f32| Decal {
            world: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)),
            far: Some((10.0, 10.0)),
            ..red()
        };
        let one = red().pictures;
        let mut scene = Scene3d {
            decals: vec![at(5.0), at(15.0), at(25.0)],
            camera: Some(Camera3d::default()),
            ..Scene3d::default()
        };
        let left = |s: &Scene3d| {
            rig(s, 1.0)
                .decals
                .iter()
                .map(|d| d.left)
                .collect::<Vec<_>>()
        };
        let found = left(&scene);
        assert!(found.len() == 2 && found[0] == 1.0 && (found[1] - 0.5).abs() < 1e-5);
        scene.decals = (0..MAX_DECALS + 20)
            .map(|i| Decal {
                far: None,
                pictures: one.clone(),
                ..at(200.0 - i as f32)
            })
            .collect();
        let made = rig(&scene, 1.0);
        assert_eq!((made.decals.len(), made.slides.len()), (MAX_DECALS, 1));
        // The last is the nearest, and it is still the last.
        let middle = made.decals.last().unwrap().to_box.inverse().unwrap();
        assert_eq!(middle.transform_point(Vec3::ZERO).x, 200.0 - 147.0);
        // Nothing for a box of no size or a broken number.
        scene.decals = vec![
            Decal {
                size: Vec3::new(1.0, 0.0, 1.0),
                ..red()
            },
            Decal {
                far: Some((f32::NAN, 1.0)),
                ..red()
            },
        ];
        assert!(rig(&scene, 1.0).decals.is_empty());
    }

    #[test]
    fn a_node_is_read_with_the_pictures_it_names() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let root = t.root();
        let d = t.add_child(root, "Stain", "Decal").unwrap();
        for (key, value) in [
            ("texture_albedo", Variant::Str("a.svg".into())),
            ("texture_normal", Variant::Str("n.svg".into())),
            ("cull_mask", Variant::Int(4)),
            ("size", Variant::Vec3(Vec3::new(1.0, 2.0, 3.0))),
        ] {
            t.set_property(d, key, value).unwrap();
        }
        let paths: Vec<_> = model_paths(&t).into_iter().collect();
        assert_eq!(paths, ["a.svg", "n.svg"]);
        let mut models = Models::default();
        assert!(build_scene3d_with(&t, &models).decals.is_empty());
        let svg = b"<svg xmlns='http://www.w3.org/2000/svg' width='4' height='2'/>";
        for name in ["a.svg", "n.svg"] {
            let model = Model3d::read(svg, &mut |_| Err(String::new())).unwrap();
            models.insert(name, model);
        }
        let read = build_scene3d_with(&t, &models).decals;
        let [one] = read.as_slice() else {
            panic!("{read:?}")
        };
        assert_eq!((one.size, one.layers), (Vec3::new(1.0, 2.0, 3.0), 4));
        assert!(one.pictures.color.is_some() && one.pictures.normal.is_some());
        assert!(one.pictures.surface.is_none() && one.pictures.glow.is_none());
        // Hidden, it is not there.
        t.set_property(d, "visible", Variant::Bool(false)).unwrap();
        assert!(build_scene3d_with(&t, &models).decals.is_empty());
    }
}
