// SPDX-License-Identifier: MIT
//! Model files (`.glb`, `.gltf`) ready to draw, and the store a scene's meshes look them up in.

use crate::lens::Lens;
use crate::projector::Slide;
use crate::scene::Material;
use crate::spring::Memory;
use crate::words::Words;
use crate::{mesh::Mesh, MeshError};
use orbe_core::{Handle, Variant};
use orbe_gltf::{Borrowed, Root};
use orbe_math::{Color, Mat4, Vec3};
use orbe_paint::{Paint, MAX_PICTURES};
use orbe_render::{Coat, Texture, Textures};
use orbe_scene::{Node, SceneTree};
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

/// The property that lists the model files whose animations a mesh does too.
pub const LENDERS: &str = "model_clips";
/// Most models one takes animations from.
const MAX_LENDERS: usize = 64;

/// The model the mesh `h` shows and those it takes animations from.
pub(crate) fn lenders(tree: &SceneTree, h: Handle<Node>) -> Option<(&str, Vec<&str>)> {
    if tree.node(h)?.kind() != "MeshInstance3D" {
        return None;
    }
    let value = match tree.property(h, "mesh")? {
        Variant::Str(s) if is_model_path(s) => s,
        _ => return None,
    };
    let Some(Variant::Array(list)) = tree.property(h, LENDERS) else {
        return None;
    };
    let list = list.iter().filter_map(|v| match v {
        Variant::Str(s) if is_model_path(s) => Some(s.as_str()),
        _ => None,
    });
    Some((value, list.collect()))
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
    /// The paint over all that.
    pub coat: Option<Arc<Coat>>,
    /// It is seen over everything, even what is in front of it.
    pub over: bool,
    /// Among see-through things, those with a higher one are drawn later, wherever they are.
    pub turn: i16,
    /// It comes and goes with the camera, so what probes keep of the scene does not wait for it.
    pub passing: bool,
}

impl Skin {
    /// Whether what is behind it shows through.
    pub fn see_through(&self) -> bool {
        self.blend != Blend::Opaque
    }

    /// The part of a see-through surface at `depth` that is left so near the solid thing behind
    /// it, whose depth is `solid`, for a camera that sees from `near` to `far`.
    pub(crate) fn softened(&self, depth: f32, solid: f32, lens: &Lens) -> f32 {
        if self.over || !(self.soft > 0.0 && self.see_through() && solid < 1.0) {
            return 1.0;
        }
        ((lens.away(solid) - lens.away(depth)) / self.soft).clamp(0.0, 1.0)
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
    /// What it does to a surface, when its file is a paint and not a model.
    pub coat: Option<Arc<Coat>>,
    /// The picture of a picture model read as numbers, once something asks for it.
    data: OnceLock<Arc<Texture>>,
    /// That picture as a light throws it, once one does.
    slide: OnceLock<Arc<Slide>>,
    numbers: OnceLock<Arc<Slide>>,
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

    /// Those numbers as a decal lays them.
    pub(crate) fn picture_numbers(&self) -> Option<Arc<Slide>> {
        let picture = self.picture_data()?;
        let made = self
            .numbers
            .get_or_init(|| Arc::new(Slide::numbers(&picture)));
        Some(Arc::clone(made))
    }

    /// That picture as a light throws it.
    pub(crate) fn picture_slide(&self) -> Option<Arc<Slide>> {
        let picture = self.picture_texture()?;
        let made = self.slide.get_or_init(|| Arc::new(Slide::new(picture)));
        Some(Arc::clone(made))
    }

    /// Gives what flat nodes may wear of it, a paint or a picture for one, to those that draw
    /// them. `file` is how the scene names it. Says whether there was anything to give.
    pub fn lend_flat(&self, file: &str, textures: &mut Textures) -> bool {
        match (&self.coat, self.picture_texture()) {
            (Some(coat), _) => textures.insert_coat(file, Arc::clone(coat)),
            (None, Some(picture)) => textures.insert_coat_picture(file, Arc::clone(picture)),
            (None, None) => false,
        }
    }

    /// The file of a paint, with the pictures it names.
    fn painted(
        bytes: &[u8],
        open: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Result<Model3d, String> {
        let source = std::str::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_string())?;
        let paint = Paint::parse(source).map_err(|e| e.to_string())?;
        let mut warnings = Vec::new();
        let mut pictures: [Option<Arc<Texture>>; MAX_PICTURES] = Default::default();
        for (picture, to) in paint.pictures().iter().zip(&mut pictures) {
            if picture.file.is_empty() {
                continue;
            }
            let read = open(&picture.file).and_then(|bytes| {
                let texture = if picture.numbers {
                    Texture::from_image_data(&bytes)
                } else {
                    Texture::from_image(&bytes)
                };
                texture.map_err(|e| e.to_string())
            });
            match read {
                Ok(texture) => *to = Some(Arc::new(texture)),
                Err(e) => warnings.push(format!("{}: {e}", picture.file)),
            }
        }
        Ok(Model3d {
            warnings,
            coat: Some(Arc::new(Coat::new(paint, pictures))),
            ..Model3d::default()
        })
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
                    ..Skin::default()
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
        if Paint::is_paint(bytes) {
            return Model3d::painted(bytes, open);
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
                    coat: None,
                    ..Skin::default()
                },
            });
        }
        Ok(Model3d {
            parts,
            rig: model.rig,
            warnings,
            coat: None,
            data: OnceLock::new(),
            slide: OnceLock::new(),
            numbers: OnceLock::new(),
        })
    }
}

/// The models of a scene, by the value its `mesh` properties give.
///
/// A model may do the animations of others too, once [`Models::lend`] has fitted them to its bones.
#[derive(Clone, Debug, Default)]
pub struct Models {
    /// As their files have them.
    own: BTreeMap<String, Arc<Model3d>>,
    /// Those that have taken animations from others.
    taught: BTreeMap<String, Taught>,
    /// How the bones that swing go.
    pub(crate) swings: Memory,
    /// What writes the words in space.
    pub(crate) words: Words,
}

/// A model with the animations of others.
#[derive(Clone, Debug)]
struct Taught {
    model: Arc<Model3d>,
    /// The models they are from, in order, and what came of each.
    from: Vec<(String, Borrowed)>,
}

impl Models {
    /// Gives the words in space their letters: those of [`orbe_render::Textures::fonts`]. Without
    /// them they are drawn with the letters made of square pixels.
    pub fn set_fonts(&mut self, fonts: &orbe_render::Fonts) {
        self.words.set_fonts(fonts);
    }

    /// Keeps `model` under `value`.
    pub fn insert(&mut self, value: &str, model: Model3d) {
        // What was fitted to it or taken from it no longer holds.
        self.taught
            .retain(|name, t| name != value && t.from.iter().all(|(from, _)| from != value));
        self.own.insert(value.to_string(), Arc::new(model));
    }

    /// Gives every model the animations of those its meshes in `trees` name in `model_clips`, as
    /// far as all have been read. Whether anything changed.
    pub fn lend<'a>(&mut self, trees: impl IntoIterator<Item = &'a SceneTree>) -> bool {
        let mut wanted: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for tree in trees {
            for h in tree.subtree(tree.root()) {
                let Some((value, lent)) = lenders(tree, h) else {
                    continue;
                };
                let all = wanted.entry(value).or_default();
                for from in lent {
                    let known = self.own.contains_key(from) && from != value;
                    if known && all.len() < MAX_LENDERS && !all.contains(&from) {
                        all.push(from);
                    }
                }
            }
        }
        wanted.retain(|value, from| self.own.contains_key(*value) && !from.is_empty());
        let before = self.taught.len();
        self.taught
            .retain(|value, _| wanted.contains_key(value.as_str()));
        let mut changed = before != self.taught.len();
        for (value, from) in wanted {
            let has = self.taught.get(value);
            if has.is_some_and(|t| t.from.iter().map(|(from, _)| from).eq(from.iter())) {
                continue;
            }
            let Some(model) = self.own.get(value) else {
                continue;
            };
            let mut model = Model3d::clone(model);
            let from = from.into_iter().filter_map(|value| {
                let file = value.rsplit(['/', '\\']).next().unwrap_or(value);
                let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
                let did = model.rig.borrow(&self.own.get(value)?.rig, stem);
                Some((value.to_string(), did))
            });
            let from = from.collect();
            let model = Arc::new(model);
            self.taught
                .insert(value.to_string(), Taught { model, from });
            changed = true;
        }
        changed
    }

    /// The models that `value` takes animations from, and what came of each.
    pub fn lent(&self, value: &str) -> &[(String, Borrowed)] {
        self.taught.get(value).map_or(&[], |t| &t.from)
    }

    /// Every model, with all the animations it can do.
    fn all(&self) -> impl Iterator<Item = (&String, &Arc<Model3d>)> {
        self.own.iter().map(|(value, model)| {
            let taught = self.taught.get(value);
            (value, taught.map_or(model, |t| &t.model))
        })
    }

    /// How long every animation of every model lasts, in seconds, by model and then by name.
    pub fn clip_lengths(&self) -> BTreeMap<String, BTreeMap<String, f32>> {
        self.all()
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
        let models: BTreeMap<String, Arc<Model3d>> = self
            .all()
            .map(|(value, model)| (value.clone(), Arc::clone(model)))
            .collect();
        move |value, clip, name, turns, time| {
            let model = models.get(value)?;
            model.rig.carried(clip, &Root { name, turns }, time)
        }
    }

    /// The model `value` names, once it has been read.
    pub fn get(&self, value: &str) -> Option<&Model3d> {
        let taught = self.taught.get(value).map(|t| &t.model);
        taught.or_else(|| self.own.get(value)).map(Arc::as_ref)
    }
}
