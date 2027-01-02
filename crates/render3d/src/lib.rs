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
//! [`build_scene3d`] reads a scene tree (`Node3D`, `MeshInstance3D`, `SoftBody3D`, `Camera3D`,
//! `DirectionalLight3D`, `OmniLight3D`, `SpotLight3D`, `AreaLight3D`, `WorldEnvironment`, `ReflectionProbe`, `Decal`) into a [`Scene3d`]; [`render3d`] draws it with a CPU rasteriser: a depth
//! buffer, near-plane clipping, perspective-correct interpolation and metallic/roughness shading
//! (GGX specular, Lambert diffuse). A mesh may also be a `.glb` or `.gltf` model file, drawn with
//! its own materials and colour pictures. A `paint` ([`Coat`]) makes any of them look and move as
//! it says. Coordinates are right-handed with Y up, and a camera or light
//! looks down its own -Z axis.
//!
//! This is the reference renderer, the oracle a GPU backend will be tested against. It is correct
//! rather than fast. A light whose node has `shadow_enabled` leaves shadows, from one depth map
//! for a narrow spotlight and six for a bulb. A sun has one that covers the whole scene and, when
//! the scene is large, up to three finer ones for what is near the camera.

mod area;
mod bloom;
mod coat;
mod contact;
mod csg;
mod csg_scene;
mod decal;
mod environment;
mod far;
mod foliage;
mod kept;
mod land;
mod lens;
mod light;
mod mesh;
mod mirror;
mod mist;
mod model;
mod orbit;
mod particles;
mod pick;
mod probe;
mod projector;
mod raster;
mod reach;
mod scatter;
mod scene;
mod shadow;
mod shape;
mod skid;
mod skylight;
mod soft;
mod spring;
mod terrain;
mod water;
mod words;

pub use coat::{flows, COAT_STEP};
pub use contact::view_projection;
pub use decal::{Decal, Laid, RigDecal, MAX_DECALS, MAX_LAID};
pub use environment::{
    panorama_uv, ContactShadow, Environment, Fog, Glow, Reflections, Sky, Tonemap,
};
pub use far::{by_distance, left_from};
pub use lens::Lens;
pub use light::{
    rig, FarLight, Light, LightKind, Rig, RigLight, MAX_LIGHTS, MAX_SHADOW_BLUR, MAX_SHADOW_VIEWS,
    MOST_SHINE, SHADOW_SIZE,
};
pub use mesh::{Mesh, MeshError, MAX_MESH_VERTICES};
pub use mist::{Cloud, CloudShape, Mist, RigCloud, RigMist, MAX_CLOUDS};
pub use model::{is_model_path, Blend, Model3d, ModelPart, Models, Skin, LENDERS};
pub use orbe_render::{paint_value, Coat, PAINT, PAINT_VALUES};
pub use orbit::{face_camera, is_space, prepare, prepare_with, Orbit, Side};
pub use pick::{pick, pick_of, Hit, Ray, View};
pub use probe::{
    placed, Placed, Probe, ProbeLight, Probes, Soft, When, MAX_PROBES, PROBE_COLUMNS, PROBE_ROWS,
};
pub use projector::{Projector, RigProjector, Slide, MAX_PROJECTORS, MAX_SLIDES, MAX_SLIDE_SIDE};
pub use raster::{finish, glow_of, out_of_sight, render3d};
pub use scatter::{portrait, LEAF, OTHER};
pub use scene::{
    build_scene3d, build_scene3d_with, camera_of, drawing_order, model_paths, node_triangles,
    piece_objects, Camera3d, Casts, Facing, Material, Object, Scene3d, Showing, ALL_LAYERS, LAYERS,
    MAX_OBJECTS, TALL,
};
pub use skylight::{SkyLight, SKY_COLUMNS, SKY_LEVELS, SKY_ROWS};
pub use spring::{guards, is_guard};
pub use terrain::{GROUNDS, ROCKY};
pub use water::dive;
