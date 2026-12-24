// SPDX-License-Identifier: MIT
//! Model files (`.glb`, `.gltf`) ready to draw, and the store a scene's meshes look them up in.

use crate::mesh::Mesh;
use crate::scene::Material;
use orbe_math::Color;
use orbe_render::Texture;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Whether a `mesh` value names a model file.
pub fn is_model_path(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    [".glb", ".gltf", ".obj"].iter().any(|e| lower.ends_with(e))
}

/// How a surface takes its colour picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skin {
    /// The picture that multiplies the base colour.
    pub texture: Option<Arc<Texture>>,
    /// Texels with less alpha than this are left out.
    pub cutoff: Option<f32>,
    /// Both sides of the triangles are drawn.
    pub double_sided: bool,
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

/// A model ready to draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model3d {
    /// Everything with geometry.
    pub parts: Vec<ModelPart>,
    /// The model's node tree and animations.
    pub rig: orbe_gltf::Rig,
    /// What was left out, in plain words.
    pub warnings: Vec<String>,
}

impl Model3d {
    /// Reads a model file, glTF or `.obj`, told apart by how it starts. `open` is asked for the
    /// files it names beside itself.
    pub fn read(
        bytes: &[u8],
        open: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Result<Model3d, String> {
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
                },
                skin: Skin {
                    texture: s.image.and_then(|i| textures.get(i).cloned().flatten()),
                    cutoff: s.cutoff,
                    double_sided: s.double_sided,
                },
            });
        }
        Ok(Model3d {
            parts,
            rig: model.rig,
            warnings,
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

    /// The model `value` names, once it has been read.
    pub fn get(&self, value: &str) -> Option<&Model3d> {
        self.0.get(value).map(Arc::as_ref)
    }
}
