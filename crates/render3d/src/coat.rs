// SPDX-License-Identifier: MIT
//! Paints on the surfaces of a scene: what each node set of its own, and how they move a mesh.

use crate::model::{Blend, Model3d, Models};
use crate::scene::{alpha_of, is_on, string_of, Object};
use orbe_core::{Handle, Variant};
use orbe_math::{Mat4, Vec3};
use orbe_paint::{Look, Output, Paint, Spot, Values, MAX_PICTURES};
use orbe_render::{Filter, Texture};
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The property of a node that names its paint.
pub const PAINT: &str = "paint";
/// The property of a node with what it sets of its paint, by name.
pub const PAINT_VALUES: &str = "paint_values";

/// How far apart the points are that say which way a moved surface faces.
pub const COAT_STEP: f32 = 0.004;

/// A paint with everything it needs to be laid on a surface.
#[derive(Clone, Debug, PartialEq)]
pub struct Coat {
    /// What it does.
    pub paint: Arc<Paint>,
    /// What is set of it.
    pub values: Values,
    /// Its pictures; one that is not there is white.
    pub pictures: [Option<Arc<Texture>>; MAX_PICTURES],
    /// How much of the surface is left once its node has faded it.
    pub left: f32,
}

/// Whether the bytes and the name are those of a paint.
pub fn is_paint_path(value: &str) -> bool {
    value.to_ascii_lowercase().ends_with(".paint")
}

/// A colour or numbers of a node as a paint takes them.
pub fn paint_value(value: &Variant) -> Option<[f32; 4]> {
    let number = |v: &Variant| match v {
        Variant::Int(i) => Some(*i as f32),
        Variant::Float(f) => Some(*f as f32),
        _ => None,
    };
    Some(match value {
        Variant::Color(c) => [c.r, c.g, c.b, c.a],
        Variant::Vec2(v) => [v.x, v.y, 0.0, 0.0],
        Variant::Vec3(v) => [v.x, v.y, v.z, 0.0],
        Variant::Array(list) => {
            let mut out = [0.0; 4];
            for (to, from) in out.iter_mut().zip(list) {
                *to = number(from)?;
            }
            out
        }
        Variant::Bool(on) => [f32::from(*on), 0.0, 0.0, 0.0],
        other => [number(other)?, 0.0, 0.0, 0.0],
    })
}

/// Whether anything in `tree` wears a paint that goes on by itself.
pub fn flows(tree: &SceneTree, models: &Models) -> bool {
    tree.subtree(tree.root()).into_iter().any(|h| {
        string_of(tree, h, PAINT)
            .and_then(|file| models.get(file)?.coat.as_ref())
            .is_some_and(|coat| coat.paint.is_alive())
    })
}

/// What a node sets of its paint.
fn own_values(tree: &SceneTree, h: Handle<Node>) -> Option<&BTreeMap<String, Variant>> {
    match tree.property(h, PAINT_VALUES) {
        Some(Variant::Dict(set)) if !set.is_empty() => Some(set),
        _ => None,
    }
}

/// The paint a node wears, with what it sets.
fn coat_of(tree: &SceneTree, h: Handle<Node>, models: &Models) -> Option<Arc<Coat>> {
    let coat = models.get(string_of(tree, h, PAINT)?)?.coat.as_ref()?;
    let Some(set) = own_values(tree, h) else {
        return Some(Arc::clone(coat));
    };
    let mut own = Coat::clone(coat);
    for (name, value) in set {
        if let Some(value) = paint_value(value) {
            own.values.set(&own.paint, name, value);
        }
    }
    for (picture, to) in own.paint.pictures().iter().zip(&mut own.pictures) {
        let Some(Variant::Str(file)) = set.get(&picture.name) else {
            continue;
        };
        let model = models.get(file);
        *to = if picture.numbers {
            model.and_then(Model3d::picture_data)
        } else {
            model.and_then(Model3d::picture_texture).cloned()
        };
    }
    Some(Arc::new(own))
}

/// The paint of a node and the pictures it gives it, by their files.
pub(crate) fn paint_paths(tree: &SceneTree, h: Handle<Node>) -> impl Iterator<Item = &str> {
    let paint = string_of(tree, h, PAINT);
    let set = paint.and_then(|_| own_values(tree, h));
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
}

impl Coat {
    /// The paint on its own, with the pictures its file names.
    pub(crate) fn new(paint: Paint, pictures: [Option<Arc<Texture>>; MAX_PICTURES]) -> Coat {
        Coat {
            values: Values::of(&paint),
            paint: Arc::new(paint),
            pictures,
            left: 1.0,
        }
    }

    /// Whether it moves the surface.
    pub fn moves(&self) -> bool {
        self.paint.sets(Output::Move)
    }

    fn picture(&self, i: usize, [u, v]: [f32; 2]) -> [f32; 4] {
        let wrap = |v: f32| v - v.floor();
        match self.pictures.get(i) {
            Some(Some(t)) => t.sample(wrap(u), wrap(v), Filter::Linear),
            _ => [1.0; 4],
        }
    }

    fn spot(point: &Point, origin: Vec3, time: f32, look: Look) -> Spot {
        Spot {
            uv: point.uv,
            time,
            place: three(point.place),
            world: three(point.still),
            origin: three(origin),
            normal: three(point.normal.normalized().unwrap_or(Vec3::Y)),
            view: three(point.view),
            look,
        }
    }

    /// How a point looks, from how it would without the paint.
    pub(crate) fn look(&self, point: &Point, origin: Vec3, time: f32, look: Look) -> Look {
        let spot = Coat::spot(point, origin, time, look);
        let mut out = self
            .paint
            .look(&spot, &self.values, &|i, uv| self.picture(i, uv));
        out.alpha *= self.left;
        out
    }

    /// How much of a point there is.
    pub(crate) fn alpha(&self, point: &Point, origin: Vec3, time: f32, alpha: f32) -> f32 {
        let look = Look {
            alpha,
            ..Look::default()
        };
        let spot = Coat::spot(point, origin, time, look);
        let pictures = |i, uv| self.picture(i, uv);
        self.paint.alpha(&spot, &self.values, &pictures) * self.left
    }

    fn moved(&self, point: &Point, origin: Vec3, time: f32) -> Vec3 {
        let spot = Coat::spot(point, origin, time, Look::default());
        let pictures = |i, uv| self.picture(i, uv);
        vector(self.paint.moved(&spot, &self.values, &pictures))
    }
}

/// Where the corners of a mesh end up in the world and which way they face there, when its paint
/// moves them. `normals` is the inverse transpose of the object's transform.
pub(crate) fn moved(object: &Object, normals: &Mat4, time: f32) -> Option<Vec<(Vec3, Vec3)>> {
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
                    };
                    coat.moved(&point, origin, time)
                };
                let (right, up) = sides_of(facing);
                let here = at(Vec3::ZERO);
                let a = right * COAT_STEP + at(right * COAT_STEP) - here;
                let b = up * COAT_STEP + at(up * COAT_STEP) - here;
                (still + here, b.cross(a).normalized().unwrap_or(facing))
            })
            .collect(),
    )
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
        };
        most = most.max(coat.moved(&point, origin, time).length());
    }
    // The corners looked at may not be those that go farthest.
    most * 1.5
}
