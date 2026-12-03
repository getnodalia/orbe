// SPDX-License-Identifier: MIT
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]
//! Orbe's 3D renderer.
//!
//! [`build_scene3d`] reads a scene tree (`Node3D`, `MeshInstance3D`, `Camera3D`,
//! `DirectionalLight3D`) into a [`Scene3d`]; [`render3d`] draws it with a CPU rasteriser: a depth
//! buffer, near-plane clipping, perspective-correct interpolation and metallic/roughness shading
//! (GGX specular, Lambert diffuse). Coordinates are right-handed with Y up, and a camera or light
//! looks down its own -Z axis.
//!
//! This is the reference renderer, the oracle a GPU backend will be tested against. It is correct
//! rather than fast, and it supports only directional lights, no shadows and no textures yet.

mod mesh;
mod orbit;
mod pick;
mod raster;
mod scene;

pub use mesh::{Mesh, MeshError, MAX_MESH_VERTICES};
pub use orbit::{is_space, prepare, Orbit};
pub use pick::{pick, Hit, Ray};
pub use raster::render3d;
pub use scene::{
    build_scene3d, parent_world, world_transform, Camera3d, DirectionalLight, Material, Object,
    Scene3d, MAX_OBJECTS,
};
