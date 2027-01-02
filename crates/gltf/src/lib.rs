// SPDX-License-Identifier: MIT
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]
//! Reads Wavefront `.obj` models ([`load_obj`]) and glTF 2.0 models, both the binary `.glb` form and the `.gltf` text form with its buffers,
//! into triangles in model space with their materials.
//!
//! Every byte is untrusted: sizes, indices and offsets are checked, the node tree may not loop and
//! the model is limited in size. What the reader cannot use (cameras, animations, skins, other
//! image formats) is named in [`Model::warnings`] instead of being silently lost.

mod access;
mod morph;
mod obj;
mod read;
mod rig;
mod skin;

pub use morph::{Morph, MAX_SHAPES};
pub use obj::load_obj;
pub use read::load;
pub use rig::{Aim, Borrowed, Clip, End, Look, Over, Play, Reach, Rig, Root, Since};
pub use skin::{Skinning, MAX_JOINTS};

use orbe_math::Vec3;
use std::fmt;

/// Largest model file or buffer that is read, in bytes.
pub const MAX_BYTES: usize = 256 * 1024 * 1024;
/// Most vertices one part may have.
pub const MAX_PART_VERTICES: usize = 1 << 20;
/// Most vertices a whole model may have, counting every copy a node places.
pub const MAX_VERTICES: usize = 1 << 22;
/// Most parts a model may have.
pub const MAX_PARTS: usize = 4096;

/// Why a model could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GltfError(pub String);

impl fmt::Display for GltfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GltfError {}

/// How a part's surface looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    /// Base colour in linear light, with alpha.
    pub base_color: [f32; 4],
    /// `0.0` for a dielectric, `1.0` for a metal.
    pub metallic: f32,
    /// `0.0` mirror-like to `1.0` fully rough.
    pub roughness: f32,
    /// The colour picture, an index into [`Model::images`].
    pub image: Option<usize>,
    /// Texels with less alpha than this are left out (`alphaMode` `MASK`).
    pub cutoff: Option<f32>,
    /// What is behind it shows through, as much as its alpha leaves (`alphaMode` `BLEND`).
    pub blend: bool,
    /// Both sides of each triangle are seen.
    pub double_sided: bool,
    /// Light the surface gives off, in linear light.
    pub emissive: [f32; 3],
    /// The picture that varies the roughness (in green) and the metal (in blue) point by point,
    /// an index into [`Model::images`].
    pub metal_rough_image: Option<usize>,
    /// The picture that colours that light, an index into [`Model::images`].
    pub emissive_image: Option<usize>,
    /// The picture that tilts the surface point by point (a tangent-space normal map, `+Y` up),
    /// an index into [`Model::images`].
    pub normal_image: Option<usize>,
    /// How strongly the normal picture tilts it.
    pub normal_scale: f32,
}

impl Default for Surface {
    fn default() -> Self {
        Surface {
            base_color: [1.0; 4],
            metallic: 1.0,
            roughness: 1.0,
            image: None,
            cutoff: None,
            blend: false,
            double_sided: false,
            emissive: [0.0; 3],
            metal_rough_image: None,
            emissive_image: None,
            normal_image: None,
            normal_scale: 1.0,
        }
    }
}

/// Triangles that share one material, already placed by the model's node tree. The coordinates are
/// glTF's: right-handed, Y up, in metres. Triangles wind counter-clockwise seen from outside.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// The node that places it, when an animation can move it.
    pub node: Option<usize>,
    /// The joints that carry its vertices, when it has a skeleton; its positions and normals are
    /// then those of the skeleton at rest.
    pub skin: Option<Skinning>,
    /// Its shape keys. The vertices here already have the file's weights applied.
    pub shapes: Option<Morph>,
    /// Vertex positions.
    pub positions: Vec<Vec3>,
    /// Unit vertex normals, one per position.
    pub normals: Vec<Vec3>,
    /// Picture coordinates, one per position, or empty when the part has none.
    pub uvs: Vec<[f32; 2]>,
    /// Triangle corners, three indices per triangle.
    pub indices: Vec<u32>,
    /// The material.
    pub surface: Surface,
}

/// A model read from a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    /// Everything with geometry.
    pub parts: Vec<Part>,
    /// The picture files the materials name, still encoded.
    pub images: Vec<Vec<u8>>,
    /// The node tree and the animations.
    pub rig: Rig,
    /// What was left out, in plain words.
    pub warnings: Vec<String>,
}
