// SPDX-License-Identifier: MIT
//! Paints on the surfaces of a scene: what each node set of its own, and how they move a mesh.

use crate::environment::Tonemap;
use crate::model::{Blend, Model3d, Models};
use crate::raster::{normal_matrix, out_of_sight};
use crate::scene::{alpha_of, is_on, string_of, Object, Scene3d};
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Mat4, Vec3};
use orbe_paint::{Look, Output, Spot, BEHIND, GAP, NOTHING_BEHIND, OWN};
use orbe_render::{paint_of, paint_settings, share, Backdrop, Coat, Filter, Texture};
use orbe_scene::{Node, SceneTree};
use std::sync::Arc;

/// How far apart the points are that say which way a moved surface faces.
pub const COAT_STEP: f32 = 0.004;

/// Whether anything in `tree` wears a paint that goes on by itself.
pub fn flows(tree: &SceneTree, models: &Models) -> bool {
    tree.subtree(tree.root()).into_iter().any(|h| {
        let water = tree.node(h).is_some_and(|n| n.kind() == orbe_land::WATER);
        if water || crate::scatter::is_windy(tree, h) {
            return true;
        }
        paint_of(tree, h)
            .and_then(|file| models.get(file)?.coat.as_ref())
            .is_some_and(|coat| coat.paint.is_alive())
    })
}

/// The paint a node wears, with what it sets.
fn coat_of(tree: &SceneTree, h: Handle<Node>, models: &Models) -> Option<Arc<Coat>> {
    let coat = models.get(paint_of(tree, h)?)?.coat.as_ref()?;
    Some(coat.worn_by(tree, h, &|file, numbers| {
        let model = models.get(file);
        if numbers {
            model.and_then(Model3d::picture_data)
        } else {
            model.and_then(Model3d::picture_texture).cloned()
        }
    }))
}

/// The paint of a node and the pictures it gives it, by their files.
pub(crate) fn paint_paths(tree: &SceneTree, h: Handle<Node>) -> impl Iterator<Item = &str> {
    let paint = paint_of(tree, h);
    let set = paint.and_then(|_| paint_settings(tree, h));
    let pictures = set.into_iter().flatten().filter_map(|(_, v)| match v {
        Variant::Str(file) if !file.is_empty() => Some(file.as_str()),
        _ => None,
    });
    paint.into_iter().chain(pictures)
}

/// Lays the paint a node wears, if any, on what it draws.
pub(crate) fn wear(tree: &SceneTree, h: Handle<Node>, models: &Models, objects: &mut [Object]) {
    let Some(coat) = coat_of(tree, h, models) else {
        return;
    };
    let asked = string_of(tree, h, "alpha_mode").is_some_and(|mode| mode != "auto");
    let both = is_on(tree, h, "double_sided");
    for object in objects {
        let skin = &mut object.skin;
        if asked {
            (skin.blend, skin.cutoff) = alpha_of(tree, h, false);
        } else if coat.paint.sets(Output::Alpha)
            && skin.blend == Blend::Opaque
            && skin.cutoff.is_none()
        {
            skin.blend = Blend::Mix;
        }
        // It is drawn after what it sees.
        if coat.sees_behind() && skin.blend == Blend::Opaque {
            skin.blend = Blend::Mix;
        }
        skin.double_sided |= both;
        skin.coat = Some(Arc::clone(&coat));
    }
}

fn three(v: Vec3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn vector([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3::new(x, y, z)
}

/// A point of a painted surface as the renderer knows it.
#[derive(Clone, Copy)]
pub(crate) struct Point {
    pub(crate) uv: [f32; 2],
    pub(crate) place: Vec3,
    /// Before it is moved.
    pub(crate) still: Vec3,
    pub(crate) normal: Vec3,
    pub(crate) view: Vec3,
    /// How far from the eye it is.
    pub(crate) away: f32,
}

/// Where on the screen a painted point is, and what is drawn behind it.
#[derive(Clone, Copy, Default)]
pub(crate) struct Sight<'a> {
    /// From 0 to 1, from the top left.
    pub(crate) screen: [f32; 2],
    /// How many pixels the screen has.
    pub(crate) size: [f32; 2],
    pub(crate) behind: Option<&'a Backdrop>,
    /// How far what is behind is, and the point itself, along the way the camera looks.
    pub(crate) beyond: Option<(&'a Beyond, f32)>,
    /// What will be made of the light of the surface, so what is behind comes out as it was:
    /// nothing for one that is not lit.
    pub(crate) shown: Option<(f32, Tonemap)>,
}

/// How far the solid things are, a number for each sample of a picture by rows from the top.
pub(crate) struct Beyond {
    pub(crate) size: (usize, usize),
    pub(crate) away: Vec<f32>,
}

impl Beyond {
    /// That at a place from 0 to 1, without end where there is nothing.
    fn at(&self, [x, y]: [f32; 2]) -> f32 {
        let (wide, tall) = self.size;
        let on = |v: f32, size: usize| {
            ((v.clamp(0.0, 1.0) * size as f32) as usize).min(size.saturating_sub(1))
        };
        let at = on(y, tall) * wide + on(x, wide);
        self.away.get(at).copied().unwrap_or(f32::INFINITY)
    }
}

impl Sight<'_> {
    fn gap(&self, place: [f32; 2]) -> f32 {
        let gap = self
            .beyond
            .map_or(f32::INFINITY, |(b, own)| b.at(place) - own);
        gap.min(NOTHING_BEHIND)
    }

    fn light(&self, place: [f32; 2]) -> [f32; 4] {
        let [r, g, b, a] = self.behind.map_or([0.0; 4], |b| b.light(place));
        let [r, g, b] = [r, g, b].map(|v| match self.shown {
            Some((exposure, _)) if exposure <= 0.0 => 0.0,
            Some((exposure, tonemap)) => tonemap.invert(v) / exposure,
            None => v,
        });
        [r, g, b, a]
    }
}

/// What is under a paint: the picture of the surface and the colour that dyes it.
#[derive(Clone, Copy)]
pub(crate) struct Under<'a> {
    pub(crate) texture: Option<&'a Texture>,
    pub(crate) color: Color,
    pub(crate) sight: Sight<'a>,
}

impl Under<'_> {
    /// Nothing but white.
    const NONE: Under<'static> = Under {
        texture: None,
        color: Color::new(1.0, 1.0, 1.0, 1.0),
        sight: Sight {
            screen: [0.0; 2],
            size: [0.0; 2],
            behind: None,
            beyond: None,
            shown: None,
        },
    };

    fn at(&self, [u, v]: [f32; 2]) -> [f32; 4] {
        let wrap = |v: f32| v - v.floor();
        let [r, g, b, a] = match self.texture {
            Some(t) => t.sample(wrap(u), wrap(v), Filter::Linear),
            None => [1.0; 4],
        };
        let c = self.color;
        [r * c.r, g * c.g, b * c.b, a * c.a]
    }

    fn pixel(&self) -> [f32; 2] {
        match self.texture {
            Some(t) => [1.0 / t.width() as f32, 1.0 / t.height() as f32],
            None => [0.0; 2],
        }
    }

    fn pictures<'a>(&'a self, coat: &'a Coat) -> impl Fn(usize, [f32; 2]) -> [f32; 4] + 'a {
        move |i, uv| match i {
            OWN => self.at(uv),
            BEHIND => self.sight.light(uv),
            GAP => [self.sight.gap(uv), 0.0, 0.0, 0.0],
            i => coat.picture(i, uv),
        }
    }

    fn spot(&self, point: &Point, origin: Vec3, time: f32, look: Look) -> Spot {
        Spot {
            uv: point.uv,
            time,
            place: three(point.place),
            world: three(point.still),
            origin: three(origin),
            pixel: self.pixel(),
            screen: self.sight.screen,
            screen_size: self.sight.size,
            normal: three(point.normal.normalized().unwrap_or(Vec3::Y)),
            view: three(point.view),
            away: point.away,
            look,
        }
    }

    /// How a point looks with a paint, from how it would without it.
    pub(crate) fn look(
        &self,
        coat: &Coat,
        point: &Point,
        origin: Vec3,
        time: f32,
        look: Look,
    ) -> Look {
        let spot = self.spot(point, origin, time, look);
        let mut out = coat.paint.look(&spot, &coat.values, &self.pictures(coat));
        out.alpha *= coat.left;
        out
    }

    /// How much of a point there is with a paint.
    pub(crate) fn alpha(
        &self,
        coat: &Coat,
        point: &Point,
        origin: Vec3,
        time: f32,
        alpha: f32,
    ) -> f32 {
        let look = Look {
            alpha,
            ..Look::default()
        };
        let spot = self.spot(point, origin, time, look);
        coat.paint.alpha(&spot, &coat.values, &self.pictures(coat)) * coat.left
    }
}

/// How far a paint takes a point.
fn pushed(coat: &Coat, point: &Point, origin: Vec3, time: f32) -> Vec3 {
    let under = Under::NONE;
    let spot = under.spot(point, origin, time, Look::default());
    let pictures = under.pictures(coat);
    vector(coat.paint.moved(&spot, &coat.values, &pictures))
}

/// Where the corners of a mesh end up in the world and which way they face there, when its paint
/// moves them. `normals` is the inverse transpose of the object's transform.
fn moved(object: &Object, normals: &Mat4, time: f32) -> Option<Vec<(Vec3, Vec3)>> {
    let coat = object.skin.coat.as_deref().filter(|c| c.moves())?;
    let mesh = &object.mesh;
    let slopes = mesh.uv_slopes();
    let origin = object.world.transform_point(Vec3::ZERO);
    // The transpose of the inverse transpose brings a way in the world back to the mesh.
    let [x, y, z, _] = normals.cols.map(|[x, y, z, _]| Vec3::new(x, y, z));
    let back = |way: Vec3| Vec3::new(x.dot(way), y.dot(way), z.dot(way));
    let corners = mesh.positions().iter().zip(mesh.normals()).enumerate();
    Some(
        corners
            .map(|(i, (&place, n))| {
                let still = object.world.transform_point(place);
                let normal = x * n.x + y * n.y + z * n.z;
                let facing = normal.normalized().unwrap_or(Vec3::Y);
                let [u, v] = mesh.uvs().get(i).copied().unwrap_or([0.0; 2]);
                let (along_u, along_v) = slopes.get(i).copied().unwrap_or_default();
                let at = |way: Vec3| {
                    let step = back(way);
                    let point = Point {
                        uv: [u + along_u.dot(step), v + along_v.dot(step)],
                        place: place + step,
                        still: still + way,
                        normal: facing,
                        view: facing,
                        away: 0.0,
                    };
                    pushed(coat, &point, origin, time)
                };
                let here = at(Vec3::ZERO);
                // The wind turns what it sways too little to tell.
                if object.skin.passing {
                    return (still + here, facing);
                }
                let (right, up) = sides_of(facing);
                let a = right * COAT_STEP + at(right * COAT_STEP) - here;
                let b = up * COAT_STEP + at(up * COAT_STEP) - here;
                (still + here, b.cross(a).normalized().unwrap_or(facing))
            })
            .collect(),
    )
}

/// Where the paints of a scene take the corners of its meshes, found once for all that draws them.
pub(crate) struct Moves {
    all: Vec<Option<Vec<(Vec3, Vec3)>>>,
}

impl Moves {
    /// The moves of each object `wanted` picks.
    pub(crate) fn of(scene: &Scene3d, wanted: impl Fn(&Object) -> bool + Sync) -> Moves {
        let mut all = vec![None; scene.objects.len()];
        let jobs = (all.iter_mut().zip(&scene.objects))
            .filter(|(_, o)| o.skin.coat.as_ref().is_some_and(|c| c.moves()) && wanted(o))
            .collect();
        share(
            jobs,
            |(to, object): (&mut Option<Vec<(Vec3, Vec3)>>, &Object)| {
                *to = normal_matrix(&object.world).and_then(|n| moved(object, &n, scene.time));
            },
        );
        Moves { all }
    }

    /// Where the corners of the object at `i` are and which way they face, when they are moved.
    pub(crate) fn at(&self, i: usize) -> Option<&[(Vec3, Vec3)]> {
        self.all.get(i)?.as_deref()
    }
}

/// Whether nothing of `object` can show in what `view` sees.
pub(crate) fn is_out_of(view: &Mat4, object: &Object) -> bool {
    let coat = object.skin.coat.as_ref();
    let anywhere = coat.is_some_and(|c| c.moves() && !c.reach.is_finite());
    !anywhere && out_of_sight(view, &object.reached_corners())
}

/// Two ways across a surface that faces `n`. The card picks the same.
fn sides_of(n: Vec3) -> (Vec3, Vec3) {
    let helper = if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let right = n.cross(helper).normalized().unwrap_or(Vec3::X);
    (right, right.cross(n))
}

/// About how far the paint of an object takes it from its place at most, told by some of its
/// corners.
pub(crate) fn sway(object: &Object, time: f32) -> f32 {
    let Some(coat) = object.skin.coat.as_deref().filter(|c| c.moves()) else {
        return 0.0;
    };
    let mesh = &object.mesh;
    let origin = object.world.transform_point(Vec3::ZERO);
    let count = mesh.positions().len();
    let mut most = 0.0f32;
    for i in (0..count).step_by(count / 64 + 1) {
        let (Some(&place), Some(&n)) = (mesh.positions().get(i), mesh.normals().get(i)) else {
            continue;
        };
        let normal = object.world.transform_vector(n);
        let point = Point {
            uv: mesh.uvs().get(i).copied().unwrap_or([0.0; 2]),
            place,
            still: object.world.transform_point(place),
            normal,
            view: normal,
            away: 0.0,
        };
        most = most.max(pushed(coat, &point, origin, time).length());
    }
    // The corners looked at may not be those that go farthest.
    most * 1.5
}
