// SPDX-License-Identifier: MIT
//! What 3D emitters draw: a small mesh or a rectangle per particle, and ribbons for their trails.

use std::sync::Arc;

use orbe_collision::space::{vector, world_transform};
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Mat4, Quat, Vec3};
use orbe_particles::{Particle, Patch, Source, Surroundings};
use orbe_render::Filter;
use orbe_scene::{Node, SceneTree};

use crate::csg_scene;
use crate::land::Land;
use crate::scene::{
    alpha_of, color, drawn, facing, finite, float, is_on, mesh_of, named, pictures, soft_of,
    string_of, surface_of,
};
use crate::shape::Shape;
use crate::{Facing, Material, Mesh, Model3d, Models, Object, Skin};

/// Most frames the picture of a particle may have.
const MAX_FRAMES: f32 = 256.0;

/// The emitters of one scene.
#[derive(Default)]
pub(crate) struct Emitters {
    /// What stands around them, read for the first.
    around: Option<Surroundings>,
}

/// How the particles of one emitter look.
struct Look {
    source: Handle<Node>,
    /// The mesh of each frame of the picture, or the only one.
    frames: Vec<Arc<Mesh>>,
    flat: bool,
    facing: Option<Facing>,
    base: Color,
    material: Material,
    skin: Skin,
}

impl Look {
    fn object(&self, mesh: &Arc<Mesh>, world: Mat4, c: Color, facing: Option<Facing>) -> Object {
        let base = self.base;
        Object {
            mesh: Arc::clone(mesh),
            world,
            material: Material {
                albedo: Color::new(c.r * base.r, c.g * base.g, c.b * base.b, c.a * base.a),
                ..self.material
            },
            skin: self.skin.clone(),
            source: Some(self.source),
            facing,
            showing: crate::Showing::default(),
        }
    }

    /// The object that shows particle `q`; `outer` places the emitter's space in the scene.
    fn particle(&self, q: &Particle, outer: &Mat4) -> Option<Object> {
        let frame = (q.lived * self.frames.len() as f32) as usize;
        let mesh = self.frames.get(frame).or(self.frames.last())?;
        // One that does not face the camera turns where it is.
        let axis = if self.flat { Vec3::Z } else { Vec3::Y };
        let turned = Quat::from_axis_angle(axis, q.rotation).filter(|_| self.facing.is_none());
        let world = *outer
            * Mat4::from_translation(q.position)
            * q.basis
            * turned.map_or(Mat4::IDENTITY, Mat4::from_quat)
            * Mat4::from_scale(Vec3::new(q.scale, q.scale, q.scale));
        let facing = self.facing.map(|f| Facing {
            turn: q.rotation,
            ..f
        });
        (finite(&world) && q.scale > 0.0).then(|| self.object(mesh, world, q.color, facing))
    }

    /// The ribbon behind particle `q`, narrower towards its end, in one piece a stretch.
    fn trail(&self, q: &Particle, outer: &Mat4, wide: f32, pieces: &[Arc<Mesh>]) -> Vec<Object> {
        let places = || std::iter::once(&q.position).chain(&q.trail);
        let wide = wide * q.scale * outer.transform_vector(q.basis.axes()[0]).length();
        let whole = pieces.len().max(1) as f32;
        let stretches = places().zip(places().skip(1)).zip(pieces).enumerate();
        stretches
            .filter_map(|(i, ((head, tail), mesh))| {
                let (head, tail) = (outer.transform_point(*head), outer.transform_point(*tail));
                let long = (head - tail).length();
                let up = (head - tail).normalized()?;
                let helper = if up.x.abs() < 0.9 { Vec3::X } else { Vec3::Z };
                let side = (helper - up * helper.dot(up)).normalized()?;
                let wide = wide * (1.0 - (i as f32 + 0.5) / whole);
                let world = Mat4::from_translation(head.lerp(tail, 0.5))
                    * Mat4::from_quat(Quat::from_axes(side, up)?)
                    * Mat4::from_scale(Vec3::new(wide, long, 1.0));
                let ribbon = Facing {
                    along: true,
                    ..Facing::default()
                };
                (finite(&world) && wide > 0.0)
                    .then(|| self.object(mesh, world, q.color, Some(ribbon)))
            })
            .collect()
    }
}

/// Most triangles of a model particles are born over.
const MAX_FACES: usize = 20_000;

/// What the node `h` draws, cut for particles to be born all over it: each triangle with the way out
/// of it and its colour in the middle.
fn skin_of(tree: &SceneTree, h: Handle<Node>, models: &Models) -> Option<Source> {
    let kind = tree.node(h)?.kind();
    let objects = if csg_scene::is_csg(kind) {
        let part = |p: csg_scene::Part| Object {
            mesh: p.mesh,
            world: Mat4::IDENTITY,
            material: surface_of(tree, p.wears),
            skin: pictures(tree, p.wears, models),
            source: None,
            facing: None,
            showing: crate::Showing::default(),
        };
        let parts = csg_scene::parts(tree, h, models);
        parts.into_iter().map(part).collect()
    } else {
        drawn(tree, h, Mat4::IDENTITY, models, &Land::default())
    };
    // A heavy model is covered by a part of its triangles, taken evenly all over it.
    let all: usize = objects.iter().map(|o| o.mesh.indices().len() / 3).sum();
    let every = all.div_ceil(MAX_FACES).max(1);
    let patches = objects.iter().flat_map(|o| {
        let (mesh, albedo) = (&o.mesh, o.material.albedo);
        mesh.indices()
            .as_chunks::<3>()
            .0
            .iter()
            .step_by(every)
            .filter_map(move |t| {
                let corner = |i: u32| {
                    let p = mesh.positions().get(i as usize)?;
                    Some(o.world.transform_point(*p))
                };
                let [a, b, c] = *t;
                let corners = [corner(a)?, corner(b)?, corner(c)?];
                let [p, q, r] = corners;
                let texel = o.skin.texture.as_ref().and_then(|picture| {
                    let uv = |i: u32| mesh.uvs().get(i as usize);
                    let ([ax, ay], [bx, by], [cx, cy]) = (uv(a)?, uv(b)?, uv(c)?);
                    let (u, v) = ((ax + bx + cx) / 3.0, (ay + by + cy) / 3.0);
                    Some(picture.sample(u.rem_euclid(1.0), v.rem_euclid(1.0), Filter::Nearest))
                });
                let [r_, g, b_, _] = texel.unwrap_or([1.0; 4]);
                Some(Patch {
                    out: (q - p).cross(r - p).normalized().unwrap_or(Vec3::ZERO),
                    color: Color::new(albedo.r * r_, albedo.g * g, albedo.b * b_, 1.0),
                    ..Patch::triangle(corners)
                })
            })
    });
    Source::new(patches)
}

impl Emitters {
    /// What the emitter `h`, placed at `world`, draws: for each live particle its `mesh`, or a
    /// rectangle that shows its `texture` and turns to the camera, or its trail. The `hframes` by
    /// `vframes` frames of the picture pass by once in a life.
    pub(crate) fn objects(
        &mut self,
        tree: &SceneTree,
        h: Handle<Node>,
        models: &Models,
        world: Mat4,
    ) -> Vec<Object> {
        let picture = named(tree, h, "texture", models).and_then(Model3d::picture_texture);
        let shape = string_of(tree, h, "mesh");
        let trails = is_on(tree, h, "trail_enabled");
        let flat = trails || shape == Some("quad") || (shape.is_none() && picture.is_some());
        let cells = |key| {
            let n = float(tree, h, key).unwrap_or(1.0);
            n.clamp(1.0, MAX_FRAMES).floor()
        };
        let (across, down) = (cells("hframes"), cells("vframes"));
        let size = vector(tree, h, "size").unwrap_or_else(|| {
            // As wide as one unit, with the proportions of a frame.
            let tall = picture.map_or(1.0, |t| {
                (t.height() as f32 / down) / (t.width() as f32 / across)
            });
            Vec3::new(1.0, tall, 1.0)
        });
        let frames: Vec<Arc<Mesh>> = if flat && !trails {
            let count = (across * down).min(MAX_FRAMES) as usize;
            (0..count)
                .filter_map(|i| {
                    let (column, row) = (i as f32 % across, (i as f32 / across).floor());
                    let part = [
                        column / across,
                        row / down,
                        (column + 1.0) / across,
                        (row + 1.0) / down,
                    ];
                    Shape::Rectangle(size.x, size.y, part).mesh()
                })
                .collect()
        } else {
            mesh_of(tree, h)
                .or_else(|| Shape::Block(Vec3::new(0.1, 0.1, 0.1)).mesh())
                .into_iter()
                .collect()
        };
        let turning = match tree.property(h, "billboard") {
            _ if !flat || is_on(tree, h, "particle_flag_align_y") => None,
            Some(Variant::Int(_)) => facing(tree, h),
            _ => Some(Facing::default()),
        };
        let aligned = flat && is_on(tree, h, "particle_flag_align_y");
        let unlit = match tree.property(h, "unlit") {
            Some(Variant::Bool(on)) => *on,
            _ => picture.is_some() || trails,
        };
        let base = color(tree, h, "albedo").unwrap_or(Color::new(1.0, 1.0, 1.0, 1.0));
        // The particles are where the tree says; `outer` is what moves their emitter besides that.
        let place = world_transform(tree, h);
        let around = self.around.get_or_insert_with(|| {
            let place = |n| world_transform(tree, n);
            let around = Surroundings::read(tree, place).on_land(crate::land::of(tree, models));
            around.with_shapes(tree, place, |n| skin_of(tree, n, models))
        });
        let live = orbe_particles::live_in(tree, h, &|n| world_transform(tree, n), around);
        let outer = place.inverse().map_or(Mat4::IDENTITY, |back| world * back);
        let clear = picture.is_some() || base.a < 1.0 || live.iter().any(|q| q.color.a < 1.0);
        let (blend, cutoff) = alpha_of(tree, h, clear);
        let look = Look {
            source: h,
            frames,
            flat,
            facing: if aligned {
                Some(Facing {
                    along: true,
                    ..Facing::default()
                })
            } else {
                turning
            },
            base,
            material: Material {
                unlit,
                ..surface_of(tree, h)
            },
            skin: Skin {
                texture: picture.cloned(),
                double_sided: flat || is_on(tree, h, "double_sided"),
                blend,
                cutoff,
                soft: soft_of(tree, h),
                ..Skin::default()
            },
        };
        if !trails {
            return live
                .iter()
                .filter_map(|q| look.particle(q, &outer))
                .collect();
        }
        // The picture is laid along the whole ribbon, its upper edge at the head.
        let sections = live.iter().map(|q| q.trail.len()).max().unwrap_or(0);
        let pieces: Vec<Arc<Mesh>> = (0..sections)
            .filter_map(|i| {
                let at = |i: usize| i as f32 / sections as f32;
                Shape::Rectangle(1.0, 1.0, [0.0, at(i), 1.0, at(i + 1)]).mesh()
            })
            .collect();
        let wide = if picture.is_some() || vector(tree, h, "size").is_some() {
            size.x
        } else {
            0.1
        };
        live.iter()
            .flat_map(|q| look.trail(q, &outer, wide, &pieces))
            .collect()
    }
}
