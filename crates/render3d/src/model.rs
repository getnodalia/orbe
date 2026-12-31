// SPDX-License-Identifier: MIT
//! Model files (`.glb`, `.gltf`) ready to draw, and the store a scene's meshes look them up in.

use crate::projector::Slide;
use crate::scene::Material;
use crate::{mesh::Mesh, MeshError};
use orbe_gltf::Root;
use orbe_math::{Color, Mat4, Vec3};
use orbe_render::Texture;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

/// Whether a `mesh` value names a model file.
pub fn is_model_path(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    [".glb", ".gltf", ".obj"].iter().any(|e| lower.ends_with(e))
}

/// How a surface goes over what is behind it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Blend {
    /// It hides what is behind it, whatever its alpha.
    #[default]
    Opaque,
    /// Its alpha says how much of it is seen: glass, smoke, the soft edge of a picture.
    Mix,
    /// It adds its light to what is behind it: fire, sparks, rays.
    Add,
}

/// The least alpha with which a see-through surface throws a shadow.
const SHADOW_ALPHA: f32 = 0.5;

/// How a surface takes its colour picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skin {
    /// The picture that multiplies the base colour.
    pub texture: Option<Arc<Texture>>,
    /// Numbers that vary the roughness (green) and the metal (blue) point by point.
    pub metal_rough: Option<Arc<Texture>>,
    /// The picture that colours the light the surface gives off.
    pub glow: Option<Arc<Texture>>,
    /// A tangent-space normal map (numbers, not colour) and how strongly it tilts the surface.
    pub normal: Option<(Arc<Texture>, f32)>,
    /// Texels with less alpha than this are left out.
    pub cutoff: Option<f32>,
    /// Both sides of the triangles are drawn.
    pub double_sided: bool,
    /// How it goes over what is behind it.
    pub blend: Blend,
    /// How far in front of what is solid a see-through surface begins to fade, to vanish where
    /// they touch. With 0 it is cut there.
    pub soft: f32,
}

impl Skin {
    /// Whether what is behind it shows through.
    pub fn see_through(&self) -> bool {
        self.blend != Blend::Opaque
    }

    /// The part of a see-through surface at `depth` that is left so near the solid thing behind
    /// it, whose depth is `solid`, for a camera that sees from `near` to `far`.
    pub(crate) fn softened(&self, depth: f32, solid: f32, (near, far): (f32, f32)) -> f32 {
        if !(self.soft > 0.0 && self.see_through() && solid < 1.0) {
            return 1.0;
        }
        let (a, b) = (far / (near - far), near * far / (near - far));
        ((b / (solid + a) - b / (depth + a)) / self.soft).clamp(0.0, 1.0)
    }

    /// The least alpha that stops the light. A surface that adds light never does.
    pub(crate) fn shadow_cutoff(&self) -> Option<f32> {
        match self.blend {
            Blend::Opaque => self.cutoff,
            Blend::Mix => Some(self.cutoff.unwrap_or(0.0).max(SHADOW_ALPHA)),
            Blend::Add => Some(f32::INFINITY),
        }
    }
}

/// One mesh of a model with its material, placed in the model's own space.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelPart {
    /// The node of the model's rig that places it, when an animation can move it.
    pub node: Option<usize>,
    /// The joints that carry it, when it has a skeleton.
    pub bones: Option<Arc<orbe_gltf::Skinning>>,
    /// Its shape keys.
    pub shapes: Option<Arc<orbe_gltf::Morph>>,
    /// The geometry.
    pub mesh: Arc<Mesh>,
    /// The surface.
    pub material: Material,
    /// Its picture.
    pub skin: Skin,
}

/// A rectangle facing +Z, `width` by `height`, showing the part of a picture between
/// `[left, top, right, bottom]` (from 0 to 1).
pub(crate) fn picture_mesh(width: f32, height: f32, part: [f32; 4]) -> Result<Mesh, MeshError> {
    let (x, y) = (width / 2.0, height / 2.0);
    let [left, top, right, bottom] = part;
    let positions = vec![
        Vec3::new(-x, -y, 0.0),
        Vec3::new(x, -y, 0.0),
        Vec3::new(x, y, 0.0),
        Vec3::new(-x, y, 0.0),
    ];
    let normals = vec![Vec3::new(0.0, 0.0, 1.0); 4];
    Mesh::new(positions, normals, vec![0, 1, 2, 0, 2, 3])?.with_uvs(vec![
        [left, bottom],
        [right, bottom],
        [right, top],
        [left, top],
    ])
}

/// A model ready to draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model3d {
    /// Everything with geometry.
    pub parts: Vec<ModelPart>,
    /// The model's node tree and animations.
    pub rig: orbe_gltf::Rig,
    /// What was left out, in plain words.
    pub warnings: Vec<String>,
    /// The picture of a picture model read as numbers, once something asks for it.
    data: OnceLock<Arc<Texture>>,
    /// That picture as a light throws it, once one does.
    slide: OnceLock<Arc<Slide>>,
}

/// Whether the bytes begin like a PNG, JPEG or SVG picture.
fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG")
        || bytes.starts_with(&[0xff, 0xd8, 0xff])
        || bytes.trim_ascii_start().starts_with(b"<")
}

impl Model3d {
    /// A model of these parts, without animations.
    #[must_use]
    pub fn of(parts: Vec<ModelPart>) -> Model3d {
        Model3d {
            parts,
            ..Model3d::default()
        }
    }

    /// The picture of a picture model.
    pub(crate) fn picture_texture(&self) -> Option<&Arc<Texture>> {
        self.parts.first()?.skin.texture.as_ref()
    }

    /// That picture as numbers, which a normal map is.
    pub(crate) fn picture_data(&self) -> Option<Arc<Texture>> {
        let picture = self.picture_texture()?;
        if let Some(known) = self.data.get() {
            return Some(Arc::clone(known));
        }
        let made = Arc::new(picture.as_data().ok()?);
        Some(Arc::clone(self.data.get_or_init(|| made)))
    }

    /// That picture as a light throws it.
    pub(crate) fn picture_slide(&self) -> Option<Arc<Slide>> {
        let picture = self.picture_texture()?;
        let made = self.slide.get_or_init(|| Arc::new(Slide::new(picture)));
        Some(Arc::clone(made))
    }

    /// A flat, unlit picture as a model: one rectangle as many units wide and high as the picture
    /// has pixels, centred on the origin and facing +Z. A `Sprite3D` scales it by its
    /// `pixel_size`.
    fn picture(bytes: &[u8]) -> Result<Model3d, String> {
        let texture = Texture::from_image(bytes).map_err(|e| e.to_string())?;
        let (w, h) = (texture.width() as f32, texture.height() as f32);
        let mesh = picture_mesh(w, h, [0.0, 0.0, 1.0, 1.0]).map_err(|e| e.to_string())?;
        Ok(Model3d {
            parts: vec![ModelPart {
                node: None,
                bones: None,
                shapes: None,
                mesh: Arc::new(mesh),
                material: Material {
                    albedo: Color::new(1.0, 1.0, 1.0, 1.0),
                    unlit: true,
                    ..Material::default()
                },
                skin: Skin {
                    texture: Some(Arc::new(texture)),
                    metal_rough: None,
                    glow: None,
                    normal: None,
                    cutoff: Some(0.5),
                    double_sided: true,
                    blend: Blend::Opaque,
                    soft: 0.0,
                },
            }],
            ..Model3d::default()
        })
    }

    /// Reads a model file, glTF or `.obj`, told apart by how it starts. `open` is asked for the
    /// files it names beside itself.
    pub fn read(
        bytes: &[u8],
        open: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Result<Model3d, String> {
        if is_picture(bytes) {
            return Model3d::picture(bytes);
        }
        let gltf = bytes.starts_with(b"glTF")
            || bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{');
        let model = if gltf {
            orbe_gltf::load(bytes, open)
        } else {
            orbe_gltf::load_obj(bytes, open)
        }
        .map_err(|e| e.to_string())?;
        let mut warnings = model.warnings;
        let textures: Vec<Option<Arc<Texture>>> = model
            .images
            .iter()
            .map(|bytes| match Texture::from_image(bytes) {
                Ok(texture) => Some(Arc::new(texture)),
                Err(e) => {
                    warnings.push(format!(
                        "a picture was left out (only PNG and JPEG are read): {e}"
                    ));
                    None
                }
            })
            .collect();
        let mut data: BTreeMap<usize, Option<Arc<Texture>>> = BTreeMap::new();
        let mut numbers = |i: usize| {
            let map = data.entry(i).or_insert_with(|| {
                let bytes = model.images.get(i)?;
                Texture::from_image_data(bytes).ok().map(Arc::new)
            });
            map.clone()
        };
        let mut parts = Vec::with_capacity(model.parts.len());
        for part in model.parts {
            let s = part.surface;
            let [r, g, b, a] = s.base_color;
            let mesh = Mesh::new(part.positions, part.normals, part.indices)
                .and_then(|m| m.with_uvs(part.uvs))
                .map_err(|e| e.to_string())?;
            parts.push(ModelPart {
                node: part.node,
                bones: part.skin.map(Arc::new),
                shapes: part.shapes.map(Arc::new),
                mesh: Arc::new(mesh),
                material: Material {
                    albedo: Color::new(r, g, b, a),
                    metallic: s.metallic,
                    roughness: s.roughness,
                    unlit: false,
                    emission: {
                        let [r, g, b] = s.emissive;
                        Color::new(r, g, b, 1.0)
                    },
                },
                skin: Skin {
                    texture: s.image.and_then(|i| textures.get(i).cloned().flatten()),
                    cutoff: s.cutoff,
                    double_sided: s.double_sided,
                    blend: if s.blend { Blend::Mix } else { Blend::Opaque },
                    soft: 0.0,
                    glow: s
                        .emissive_image
                        .and_then(|i| textures.get(i).cloned().flatten()),
                    metal_rough: s.metal_rough_image.and_then(&mut numbers),
                    normal: s
                        .normal_image
                        .and_then(|i| numbers(i).map(|m| (m, s.normal_scale))),
                },
            });
        }
        Ok(Model3d {
            parts,
            rig: model.rig,
            warnings,
            data: OnceLock::new(),
            slide: OnceLock::new(),
        })
    }
}

/// The models of a scene, by the value its `mesh` properties give.
#[derive(Clone, Debug, Default)]
pub struct Models(BTreeMap<String, Arc<Model3d>>);

impl Models {
    /// Keeps `model` under `value`.
    pub fn insert(&mut self, value: &str, model: Model3d) {
        self.0.insert(value.to_string(), Arc::new(model));
    }

    /// How long every animation of every model lasts, in seconds, by model and then by name.
    pub fn clip_lengths(&self) -> BTreeMap<String, BTreeMap<String, f32>> {
        self.0
            .iter()
            .map(|(value, model)| {
                let clips = model.rig.clips.iter();
                let lengths = clips.map(|c| (c.name.clone(), c.duration)).collect();
                (value.clone(), lengths)
            })
            .collect()
    }

    /// What tells how the animations of these models carry them along: the value of the model, the
    /// animation, the bone that carries, whether its turning counts and the moment, as
    /// [`orbe_gltf::Rig::carried`] works it out.
    pub fn carrier(&self) -> impl Fn(&str, &str, &str, bool, f32) -> Option<Mat4> {
        let models = self.0.clone();
        move |value, clip, name, turns, time| {
            let model = models.get(value)?;
            model.rig.carried(clip, &Root { name, turns }, time)
        }
    }

    /// The model `value` names, once it has been read.
    pub fn get(&self, value: &str) -> Option<&Model3d> {
        self.0.get(value).map(Arc::as_ref)
    }
}
