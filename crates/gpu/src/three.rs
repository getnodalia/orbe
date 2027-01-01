// SPDX-License-Identifier: MIT
//! The 3D pass: the scene [`orbe_render3d::render3d`] draws, on the graphics card.
//!
//! The shader is a port of the CPU rasteriser's shading and picture sampling. The scene is drawn
//! at twice the size and averaged, as the CPU does, so both agree to rounding except where a
//! triangle's edge falls exactly on a sample. Meshes and pictures stay on the card between
//! frames.

use crate::coat::{coat_floats, slope_floats, Paints};
use crate::mist::{mist_floats, MistPipelines, MIST_FLOATS};
use crate::{Drawn, Gpu, GpuError, COLOR_FORMAT};
use orbe_math::{Color, Mat4, Vec3};
use orbe_render::{check_size, srgb_byte, Image, RenderError, Texture, MAX_PIXELS};
use orbe_render3d::{
    drawing_order, finish, rig, Blend, Coat, Mesh, Object, Rig, RigLight, Scene3d, Showing, Slide,
    ALL_LAYERS,
};
use orbe_render3d::{
    out_of_sight, placed, Placed, ProbeLight, MAX_PROBES, PROBE_COLUMNS, PROBE_ROWS,
};
use orbe_render3d::{view_projection, Sky, SkyLight, SKY_COLUMNS, SKY_LEVELS, SKY_ROWS};
use orbe_render3d::{MAX_DECALS, MAX_LAID};
use orbe_render3d::{MAX_LIGHTS, MAX_PROJECTORS, MAX_SHADOW_VIEWS, SHADOW_SIZE};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock, PoisonError};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Bytes of one vertex: position, normal and picture coordinates.
const STRIDE: u64 = 32;
/// Floats one light takes in the frame's uniform.
const LIGHT_FLOATS: usize = 20;
/// Floats one probe takes in the frame's uniform.
const PROBE_FLOATS: usize = 20;
/// Floats one thrown picture takes in the frame's uniform.
const PROJECTOR_FLOATS: usize = 12;
/// Probes one under the other on their picture; the rest go beside them.
const PROBES_DOWN: usize = 8;
/// Thrown pictures one under the other on the picture of them all; the rest go beside them.
const SLIDES_DOWN: usize = 4;
/// Floats in the frame's uniform: view matrix, projection, eye, ambient, count, fog, sky, the
/// camera's axes, the shadow views, the lights, the probes, the pictures the lights throw and
/// the fog.
const FRAME_FLOATS: usize = 16
    + 4 * 11
    + MAX_SHADOW_VIEWS * 16
    + MAX_LIGHTS * LIGHT_FLOATS
    + MAX_PROBES * PROBE_FLOATS
    + MAX_PROJECTORS * PROJECTOR_FLOATS
    + MIST_FLOATS;
/// Floats one decal takes in their uniform.
const DECAL_FLOATS: usize = 28;
/// Floats in the decals' uniform: how many there are, the decals and where their pictures are.
const DECALS_FLOATS: usize = 4 + MAX_DECALS * DECAL_FLOATS + MAX_LAID * 4;
/// Floats that say where an object is and what it looks like: two matrices, colour and settings.
const OBJECT_FLOATS: usize = 16 + 12 + 4 + 4 + 4;

/// What the scene's and the shadows' shaders know of one object.
pub(crate) const OBJECT_SHADER: &str = r#"
struct Object {
    albedo: vec4<f32>,
    // metallic, roughness, cutoff (negative for none), flags: 1 textured, 2 double sided, 4 unlit,
    // 8 has a normal map, 16 has a glow picture,
    // 32 has a roughness and metal map, 64 see-through, 128 adds its light, 256 over everything
    surface: vec4<f32>,
    // The light the surface gives off; w: how strongly the normal map tilts.
    emission: vec4<f32>,
};
@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var normals: texture_2d<f32>;
@group(1) @binding(2) var glow: texture_2d<f32>;
@group(1) @binding(3) var metal_rough: texture_2d<f32>;
@group(1) @binding(4) var fine: sampler;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    // The rest is the object's, the same for all its vertices.
    @location(3) model_x: vec4<f32>,
    @location(4) model_y: vec4<f32>,
    @location(5) model_z: vec4<f32>,
    @location(6) model_w: vec4<f32>,
    // w: how far from what is solid it begins to fade.
    @location(7) normal_x: vec4<f32>,
    // w: the layers it is on.
    @location(8) normal_y: vec4<f32>,
    @location(9) normal_z: vec4<f32>,
    @location(10) albedo: vec4<f32>,
    @location(11) surface: vec4<f32>,
    @location(12) emission: vec4<f32>,
    // How the picture coordinates change across the surface.
    //+ @location(13) along_u: vec3<f32>,
    //+ @location(14) along_v: vec3<f32>,
};
// Whether a paint of the game is over the surface.
const PAINTED: bool = false;

fn placed(v: VertexIn) -> vec4<f32> {
    let model = mat4x4<f32>(v.model_x, v.model_y, v.model_z, v.model_w);
    return model * vec4<f32>(v.position, 1.0);
}

fn texel(map: texture_2d<f32>, p: vec2<i32>, dims: vec2<i32>) -> vec4<f32> {
    return textureLoad(map, clamp(p, vec2<i32>(0, 0), dims - vec2<i32>(1, 1)), 0);
}

// How a place of a picture changes from a pixel to the next one, when that is known.
var<private> near_x: vec2<f32> = vec2<f32>(0.0, 0.0);
var<private> near_y: vec2<f32> = vec2<f32>(0.0, 0.0);

// A picture that repeats, as fine as it is seen.
fn sample(map: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    return textureSampleGrad(map, fine, fract(uv), near_x, near_y);
}

// The same where only the place itself can tell how fine: in what paints a surface.
fn sample_seen(map: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    return textureSampleGrad(map, fine, fract(uv), dpdx(uv), dpdy(uv));
}
"#;

/// Writes the depth a light sees.
pub(crate) const SHADOW_SHADER: &str = r#"
@group(0) @binding(0) var<uniform> light: mat4x4<f32>;

struct ShadowOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) albedo: vec4<f32>,
    @location(2) @interpolate(flat) surface: vec4<f32>,
    //+ @location(3) place: vec3<f32>,
    //+ @location(4) still: vec3<f32>,
    //+ @location(5) normal: vec3<f32>,
    //+ @location(6) @interpolate(flat) origin: vec3<f32>,
};

@vertex
fn vs_main(v: VertexIn) -> ShadowOut {
    var out: ShadowOut;
    var at = placed(v);
    //+ let own = put(v);
    //+ at = vec4<f32>(own.world, 1.0);
    //+ out.place = v.position;
    //+ out.still = own.still;
    //+ out.normal = own.normal;
    //+ out.origin = v.model_w.xyz;
    out.clip = light * at;
    out.uv = v.uv;
    out.albedo = v.albedo;
    out.surface = v.surface;
    return out;
}

// What the camera sees: the back of a one-sided surface is not there.
@fragment
fn fs_seen(v: ShadowOut, @builtin(front_facing) front: bool) {
    if (!front && (u32(v.surface.w) & 2u) == 0u) { discard; }
    cut(v);
}

@fragment
fn fs_main(v: ShadowOut) { cut(v); }

// A light sees nothing behind.
//+ fn coat_behind(at: vec2<f32>) -> vec3<f32> { return vec3<f32>(0.0); }
//+ fn coat_gap(at: vec2<f32>) -> f32 { return 10000.0; }

// Holes cut out of a picture let the light through.
fn cut(v: ShadowOut) {
    var least = v.surface.z;
    // See-through surfaces stop the light where at least half of them is there.
    if ((u32(v.surface.w) & 64u) != 0u) { least = max(least, 0.5); }
    if (least < 0.0) { return; }
    var alpha = v.albedo.a;
    if ((u32(v.surface.w) & 1u) != 0u) { alpha = alpha * sample(picture, v.uv).a; }
    //+ let n = coat_unit(v.normal);
    //+ coat_lay(v.albedo, u32(v.surface.w));
    //+ alpha = coat.clock.y * coat_alpha(CoatIn(v.uv, v.place, v.still, v.origin, n, n,
    //+     vec3<f32>(1.0), alpha, 0.0, 1.0, vec3<f32>(0.0), 0.0));
    if (alpha < least) { discard; }
}
"#;

pub(crate) const SHADER: &str = r#"
struct Light {
    // The way to a sun or the light's place, and its kind: 0 sun, 1 bulb, 2 spotlight,
    // 3 rectangle, with 4 times the layers it lights.
    vector: vec4<f32>,
    // Colour times energy, and one over the range.
    radiance: vec4<f32>,
    // A spotlight's axis and the cosine of its half angle. A rectangle's half to its right side,
    // and x of its half to its top, whose y is in `fade.y` and z in `texel.w`.
    axis: vec4<f32>,
    // Fade with distance, fade to the rim, first shadow view (negative for none), how many
    // views it has with 16 times the thousandths of its shine that are seen.
    fade: vec4<f32>,
    // The width of a shadow texel for each unit of distance, the blur of its edge with 16 times
    // the thousandths of light it keeps away, and one more than the picture it throws (0 for
    // none) with 32 times the thousandths of it that show in fog.
    texel: vec4<f32>,
};
// A box whose surfaces show what is seen from its middle.
struct Probe {
    // Rows that bring a place to the box, whose sides are at -1 and 1.
    x: vec4<f32>,
    y: vec4<f32>,
    z: vec4<f32>,
    // Where it looks from; w: what it sees is on the sides of the box.
    origin: vec4<f32>,
    // Half its sides; w: how far inside it takes to count in full.
    half_size: vec4<f32>,
};
// The picture a light throws.
struct Projector {
    // Its right side; w: how far its edges are from the middle, none when it goes all around.
    right: vec4<f32>,
    up: vec4<f32>,
    // Its corner and its size on the picture of them all.
    place: vec4<f32>,
};
// As `orbe_render3d::RigCloud`.
struct Cloud {
    // The rows of the matrix from the world to its box.
    x: vec4<f32>,
    y: vec4<f32>,
    z: vec4<f32>,
    // w: its density.
    tint: vec4<f32>,
    // w: its shape and 8 times the thousandths of its fade.
    glow: vec4<f32>,
    // Its sides in parts of the shortest; w: how quickly it thins out upwards.
    more: vec4<f32>,
    // x: how high that is measured from.
    base: vec4<f32>,
};
struct Frame {
    view: mat4x4<f32>,
    projection: vec4<f32>,
    // w: the share of the soft light that is the sky's.
    eye: vec4<f32>,
    // w: 1 when there is a sky.
    ambient: vec4<f32>,
    // Lights, exposure, tone curve.
    count: vec4<f32>,
    // Colour and density; no density is no fog.
    fog: vec4<f32>,
    // w: how thick things are taken to be when reflected.
    sky_top: vec4<f32>,
    // w: how many probes there are.
    sky_horizon: vec4<f32>,
    // w: 1 for a camera that shows things as large wherever they stand, and how far it was
    // drawn back on top; 0 for the others.
    sky_ground: vec4<f32>,
    // The camera's right, up and forward, each scaled to reach the edge of the picture. w of
    // the first two: how far contact shadows reach (nothing for none) and how dark they are.
    // forward.w: how far reflections of the scene reach (nothing for none).
    right: vec4<f32>,
    up: vec4<f32>,
    forward: vec4<f32>,
    shadows: array<mat4x4<f32>, 32>,
    lights: array<Light, 128>,
    probes: array<Probe, 16>,
    projectors: array<Projector, 16>,
    // Fog with a body, as `orbe_render3d::RigMist`: its colour and density, its own light and
    // lean, and how far it reaches, how many clouds there are, how much of the soft light it
    // throws and how many dots each of its own covers.
    mist: vec4<f32>,
    mist_glow: vec4<f32>,
    mist_more: vec4<f32>,
    clouds: array<Cloud, 12>,
};
@group(0) @binding(0) var<uniform> frame: Frame;
// Depths are read as plain numbers: WebGL cannot fetch from a depth texture that is typed so.
@group(0) @binding(1) var shadow_maps: texture_2d_array<f32>;
@group(0) @binding(2) var panorama: texture_2d<f32>;
@group(0) @binding(3) var sky_light: texture_2d<f32>;
@group(0) @binding(4) var seen: texture_2d<f32>;
@group(0) @binding(5) var plain: texture_2d<f32>;
@group(0) @binding(6) var probe_light: texture_2d<f32>;
@group(0) @binding(7) var slides: texture_2d<f32>;
// Depths are read through it: WebGL takes a depth texture that is read without a sampler for an
// unfinished one, and every depth would come out the same.
@group(0) @binding(8) var exact: sampler;
// What is drawn before the see-through things, for the paints that see it.
@group(0) @binding(9) var behind_map: texture_2d<f32>;

// As `orbe_render3d::RigDecal`.
struct Decal {
    // The rows of the matrix from the world to its box.
    x: vec4<f32>,
    y: vec4<f32>,
    z: vec4<f32>,
    tint: vec4<f32>,
    // How it fades to the top and to the bottom, how much it has to be faced, how much is left.
    fade: vec4<f32>,
    // Its colour, normal, surface and glow among the pictures, negative for none.
    pictures: vec4<f32>,
    // How much of its colour it gives, its glow and its layers.
    more: vec4<f32>,
};
struct Decals {
    count: vec4<f32>,
    all: array<Decal, 128>,
    places: array<vec4<f32>, 32>,
};
@group(0) @binding(10) var<uniform> decals: Decals;

// As `orbe_render3d::Lens`: how the camera lays the world on the picture.
fn is_flat() -> bool {
    return frame.sky_ground.w > 0.5;
}
// What is taken off the distances of a flat camera that was drawn back.
fn drawn_back() -> f32 {
    return max(frame.sky_ground.w - 1.0, 0.0);
}
fn away_of(depth: f32) -> f32 {
    let p = frame.projection;
    if (is_flat()) { return (p.w - depth) / p.z; }
    return p.w / (depth + p.z);
}
fn over(away: f32) -> f32 {
    return select(away, 1.0, is_flat());
}
fn measure(away: f32) -> f32 {
    return select(away, 1.0 / frame.projection.y, is_flat());
}
fn eye_of(at: vec3<f32>) -> vec3<f32> {
    if (!is_flat()) { return frame.eye.xyz; }
    let ahead = normalize(frame.forward.xyz);
    return at - ahead * dot(at - frame.eye.xyz, ahead);
}

// The depth the camera saw at a dot of the picture.
fn depth_seen(at: vec2<f32>) -> f32 {
    let uv = (floor(at) + 0.5) / vec2<f32>(textureDimensions(seen));
    return textureSampleLevel(seen, exact, uv, 0.0).r;
}

fn kind_of(i: u32) -> u32 {
    return u32(frame.lights[i].vector.w) & 3u;
}

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) @interpolate(flat) albedo: vec4<f32>,
    @location(4) @interpolate(flat) surface: vec4<f32>,
    @location(5) @interpolate(flat) emission: vec4<f32>,
    @location(6) @interpolate(flat) soft: f32,
    @location(7) @interpolate(flat) layers: f32,
    //+ @location(8) place: vec3<f32>,
    //+ @location(9) still: vec3<f32>,
    //+ @location(10) @interpolate(flat) origin: vec3<f32>,
};

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    var world = placed(v);
    let n = v.normal;
    out.normal = (v.normal_x * n.x + v.normal_y * n.y + v.normal_z * n.z).xyz;
    //+ let own = put(v);
    //+ world = vec4<f32>(own.world, 1.0);
    //+ out.normal = own.normal;
    //+ out.place = v.position;
    //+ out.still = own.still;
    //+ out.origin = v.model_w.xyz;
    let view = frame.view * world;
    let p = frame.projection;
    out.clip = vec4<f32>(p.x * view.x, p.y * view.y, p.z * view.z + p.w, over(-view.z));
    // What is seen over everything is put in front of it all.
    if ((u32(v.surface.w) & 256u) != 0u) { out.clip.z = out.clip.z * 0.0005; }
    out.world = world.xyz;
    out.uv = v.uv;
    out.albedo = v.albedo;
    out.surface = v.surface;
    out.emission = v.emission;
    out.soft = v.normal_x.w;
    out.layers = v.normal_y.w;
    return out;
}

// The sums of `orbe_render3d`'s light from a rectangle.
const SHADOW_TAPS: i32 = 32;
const SEARCH_TAPS: i32 = 16;
const FIRST_TAPS: i32 = 8;
const WIDEST_SHADOW: f32 = 2.0;
fn upward(i: u32) -> vec3<f32> {
    return vec3<f32>(frame.lights[i].axis.w, frame.lights[i].fade.y, frame.lights[i].texel.w);
}
fn aside(way: vec3<f32>, side: vec3<f32>) -> f32 {
    return clamp(dot(way, side) / max(dot(side, side), 1e-12), -1.0, 1.0);
}
// The share of its range left at a place, 0 behind it.
fn area_part(i: u32, at: vec3<f32>) -> f32 {
    let right = frame.lights[i].axis.xyz;
    let up = upward(i);
    let off = at - frame.lights[i].vector.xyz;
    if (dot(cross(up, right), off) <= 0.0) { return 0.0; }
    let gap = length(off - right * aside(off, right) - up * aside(off, up));
    let near = gap * frame.lights[i].radiance.w;
    let window = max(1.0 - near * near * near * near, 0.0);
    if (window <= 0.0) { return 0.0; }
    return pow(window * window, frame.lights[i].fade.x);
}
fn edge(a: vec3<f32>, b: vec3<f32>, normal: vec3<f32>) -> f32 {
    let size = length(a) * length(b);
    if (!(size > 1e-12)) { return 0.0; }
    let turn = cross(a, b) / size;
    let sine = length(turn);
    var angle = 1.0;
    if (sine > 1e-6) { angle = atan2(sine, dot(a, b) / size) / sine; }
    return dot(turn, normal) * angle;
}
// The light it throws on a surface, for a brightness of 1.
fn area_irradiance(i: u32, at: vec3<f32>, normal: vec3<f32>) -> f32 {
    let right = frame.lights[i].axis.xyz;
    let up = upward(i);
    let middle = frame.lights[i].vector.xyz - at;
    var a = middle - right - up;
    var sum = 0.0;
    var leaves = vec3<f32>(0.0);
    var enters = vec3<f32>(0.0);
    for (var k = 0; k < 4; k = k + 1) {
        let x = select(-1.0, 1.0, k < 2);
        let y = select(-1.0, 1.0, k == 1 || k == 2);
        let b = middle + right * x + up * y;
        let above_a = dot(a, normal);
        let above_b = dot(b, normal);
        if (above_a > 0.0 || above_b > 0.0) {
            var from_here = a;
            var to_there = b;
            if (above_a <= 0.0) {
                from_here = a + (b - a) * (above_a / (above_a - above_b));
                enters = from_here;
            }
            if (above_b <= 0.0) {
                to_there = a + (b - a) * (above_a / (above_a - above_b));
                leaves = to_there;
            }
            sum = sum + edge(from_here, to_there, normal);
        }
        a = b;
    }
    return max((sum + edge(leaves, enters, normal)) * 0.5, 0.0);
}
fn covered(hit: vec3<f32>, side: vec3<f32>, near: f32, peak: f32) -> f32 {
    let size = max(dot(side, side), 1e-12);
    let at = dot(hit, side) / size;
    let wide = near / sqrt(peak * size);
    return (clamp(at - wide, -1.0, 1.0) + clamp(at + wide, -1.0, 1.0)) * 0.5;
}
fn gathered(side: vec3<f32>, towards: vec3<f32>, distance: f32, peak: f32) -> f32 {
    let angle = 2.0 * atan(length(side - towards * dot(side, towards)) / distance);
    return angle / sqrt(1.0 + angle * angle * peak);
}
// The way to the part of it that a surface shows, and w: the solid angle its shine gathers.
fn area_shine(i: u32, at: vec3<f32>, way: vec3<f32>, peak: f32) -> vec4<f32> {
    let right = frame.lights[i].axis.xyz;
    let up = upward(i);
    let middle = frame.lights[i].vector.xyz - at;
    let ahead = normalize(cross(up, right));
    let hit = way * (-dot(middle, ahead) / max(-dot(way, ahead), 1e-3)) - middle;
    let near = length(middle + right * aside(hit, right) + up * aside(hit, up));
    let to_it = middle + right * covered(hit, right, near, peak) + up * covered(hit, up, near, peak);
    let distance = length(to_it);
    if (!(distance > 1e-6)) { return vec4<f32>(0.0); }
    let l = to_it / distance;
    return vec4<f32>(l, gathered(right, l, distance, peak) * gathered(up, l, distance, peak));
}

// What the looks for a rectangle's shadow have in common, worked out once a dot: there are dozens.
struct Look {
    // From the light's middle to the place, and how far from its plane that middle is.
    off: vec4<f32>,
    normal: vec3<f32>,
    // Its halves, and w: the least part of each that counts.
    right: vec4<f32>,
    up: vec4<f32>,
    // One over the width of a texel at a distance of 1, the texels across, the first layer.
    map: vec3<f32>,
    // Where its views begin and end, and what brings a depth back to a distance.
    depths: vec3<f32>,
};
// How far what shades a place `d` from a rectangle's middle is from it, in distances to the
// place; 2 for nothing. Its six views look along the axes, so the longest part of `d` is the depth.
fn in_the_way(look: Look, d: vec3<f32>) -> f32 {
    let a = abs(d);
    var to = vec4<f32>(-d.x * sign(d.z), d.y, a.z, select(4.0, 5.0, d.z < 0.0));
    if (a.x >= a.y && a.x >= a.z) {
        to = vec4<f32>(d.z * sign(d.x), d.y, a.x, select(0.0, 1.0, d.x < 0.0));
    } else if (a.y >= a.z) {
        to = vec4<f32>(-d.z * sign(d.y), d.x, a.y, select(2.0, 3.0, d.y < 0.0));
    }
    if (!(to.z >= look.depths.x && to.z <= look.depths.y)) { return 2.0; }
    let size = look.map.y;
    let at = vec2<f32>(to.x, -to.y) * (look.map.x / to.z) + size * 0.5;
    let texel = clamp(floor(at), vec2<f32>(0.0), vec2<f32>(size - 1.0));
    let stored = textureSampleLevel(shadow_maps, exact, (texel + 0.5) / size, i32(look.map.z + to.w), 0.0).r;
    let near = look.depths.x * look.depths.z / (look.depths.z - stored);
    return select(2.0, near / to.z, near < to.z);
}
fn moved(look: Look, k: i32, wide: f32) -> vec3<f32> {
    let at = fract(0.5 + f32(k) * vec2<f32>(0.7548777, 0.5698403)) * 2.0 - 1.0;
    let way = look.off.xyz + look.right.xyz * (at.x * max(wide, look.right.w))
        + look.up.xyz * (at.y * max(wide, look.up.w));
    let along = look.off.w / dot(look.normal, way);
    return way * select(1.0, along, along > 0.0 && along < 4.0 && look.off.w < 0.0);
}
fn blur_of(i: u32) -> f32 { return f32(u32(frame.lights[i].texel.y) & 15u); }
fn views_of(i: u32) -> i32 { return i32(u32(frame.lights[i].fade.w) & 15u); }
fn slide_of(i: u32) -> i32 { return i32(u32(frame.lights[i].texel.z) & 31u) - 1; }
fn mist_of(i: u32) -> f32 { return f32(u32(frame.lights[i].texel.z) >> 5u) * 0.001; }
fn shine_of(i: u32) -> f32 { return f32(u32(frame.lights[i].fade.w) >> 4u) * 0.001; }

// What a shadow leaves of a light that is `seen` this much.
fn left_of(i: u32, seen: f32) -> f32 {
    return 1.0 - f32(u32(frame.lights[i].texel.y) >> 4u) * 0.001 * (1.0 - seen);
}

// What is known of a rectangle's views before a place is looked at.
fn depths_of(i: u32) -> Look {
    let range = 1.0 / frame.lights[i].radiance.w;
    let first = clamp(range * 0.002, 0.001, 0.1);
    let last = max(range, first * 2.0);
    var look: Look;
    look.map = vec3<f32>(1.0 / frame.lights[i].texel.x, f32(textureDimensions(shadow_maps).x), frame.lights[i].fade.z);
    look.depths = vec3<f32>(first, last, last / (last - first));
    return look;
}

// How much of a rectangle is seen past what is in its way.
fn visible_area(i: u32, position: vec3<f32>, normal: vec3<f32>) -> f32 {
    if (frame.lights[i].fade.z < 0.0) { return 1.0; }
    let to_it = frame.lights[i].vector.xyz - position;
    let distance = length(to_it);
    let wide_texel = frame.lights[i].texel.x;
    let texel = wide_texel * distance;
    let off = normal * (texel * 1.5) + to_it / max(distance, 1e-6) * texel - to_it;
    let least = texel * blur_of(i);
    let right = frame.lights[i].axis.xyz;
    let up = upward(i);
    var look = depths_of(i);
    look.off = vec4<f32>(off, dot(normal, off));
    look.normal = normal;
    look.right = vec4<f32>(right, least / max(length(right), 1e-6));
    look.up = vec4<f32>(up, least / max(length(up), 1e-6));
    var found = 0.0;
    var sum = 0.0;
    for (var k = 0; k < SEARCH_TAPS; k = k + 1) {
        let near = in_the_way(look, moved(look, k, WIDEST_SHADOW));
        if (near < 1.5) {
            found = found + 1.0;
            sum = sum + near;
        }
    }
    if (found < 1.0) { return 1.0; }
    let near = clamp(sum / found, 1e-3, 1.0);
    let wide = min((1.0 - near) / near, WIDEST_SHADOW);
    var lit = 0.0;
    for (var k = 0; k < SHADOW_TAPS; k = k + 1) {
        // Where the first few agree the rest would too: only the edge of a shadow needs them all.
        if (k == FIRST_TAPS && (lit < 0.5 || lit > f32(FIRST_TAPS) - 0.5)) {
            return lit / f32(FIRST_TAPS);
        }
        if (in_the_way(look, moved(look, k, wide)) > 1.5) { lit = lit + 1.0; }
    }
    return lit / f32(SHADOW_TAPS);
}

// How much of a light gets past what is in its way, from the depth it saw.
fn visible(i: u32, position: vec3<f32>, normal: vec3<f32>, towards: vec3<f32>, distance: f32) -> f32 {
    return visible_by(i, position, normal, towards, distance, blur_of(i));
}
fn visible_by(i: u32, position: vec3<f32>, normal: vec3<f32>, towards: vec3<f32>, distance: f32, blur: f32) -> f32 {
    let first = frame.lights[i].fade.z;
    if (first < 0.0) { return 1.0; }
    let dims = vec2<i32>(textureDimensions(shadow_maps));
    let size = f32(dims.x);
    let width = frame.lights[i].texel.x * distance;
    var p = position + normal * (width * (blur + 0.5)) + towards * width;
    var side = 0;
    let views = views_of(i);
    if (kind_of(i) == 0u) {
        // The first of a sun's views that holds the point with room for the smoothing.
        let room = 1.0 - 2.0 * (blur + 2.0) / size;
        for (var k = 0; k < views; k = k + 1) {
            side = k;
            let m = frame.shadows[i32(first) + k];
            let texel = 2.0 / (length(vec3<f32>(m[0][0], m[1][0], m[2][0])) * size);
            p = position + normal * (texel * (blur + 0.5)) + towards * texel;
            let at = m * vec4<f32>(p, 1.0);
            if (abs(at.x) <= room && abs(at.y) <= room) { break; }
        }
    } else if (views == 6) {
        let d = p - frame.lights[i].vector.xyz;
        let a = abs(d);
        if (a.x >= a.y && a.x >= a.z) {
            side = select(0, 1, d.x < 0.0);
        } else if (a.y >= a.z) {
            side = select(2, 3, d.y < 0.0);
        } else {
            side = select(4, 5, d.z < 0.0);
        }
    }
    let layer = i32(first) + side;
    let c = frame.shadows[layer] * vec4<f32>(p, 1.0);
    if (!(c.w > 0.0)) { return 1.0; }
    let ndc = c.xyz / c.w;
    if (!(ndc.z >= 0.0 && ndc.z <= 1.0)) { return 1.0; }
    let s = (ndc.x * 0.5 + 0.5) * size - 0.5;
    let t = (0.5 - ndc.y * 0.5) * size - 0.5;
    let end = size - 1.0 + blur;
    if (!(s >= -blur && s <= end && t >= -blur && t <= end)) { return 1.0; }
    let base = vec2<f32>(floor(s), floor(t));
    let f = vec2<f32>(s, t) - base;
    let reach = i32(blur);
    let last = 2 * reach + 1;
    var lit = 0.0;
    for (var y = 0; y <= last; y = y + 1) {
        let wy = select(select(1.0, f.y, y == last), 1.0 - f.y, y == 0);
        for (var x = 0; x <= last; x = x + 1) {
            let wx = select(select(1.0, f.x, x == last), 1.0 - f.x, x == 0);
            let at = clamp(vec2<i32>(base) + vec2<i32>(x - reach, y - reach), vec2<i32>(0, 0), dims - vec2<i32>(1, 1));
            let uv = (vec2<f32>(at) + 0.5) / size;
            if (ndc.z <= textureSampleLevel(shadow_maps, exact, uv, layer, 0.0).r) {
                lit = lit + wx * wy;
            }
        }
    }
    return lit / f32(last * last);
}

const PI: f32 = 3.14159265358979;

// Where a picture of the whole sky, or a table of its light, is looked at towards `way`.
fn sky_uv(way: vec3<f32>) -> vec2<f32> {
    var d = vec3<f32>(0.0, 0.0, -1.0);
    if (dot(way, way) > 0.0) { d = normalize(way); }
    // Straight up and down have no side; the quotient of two zeros is not to be trusted.
    var turn = 0.0;
    if (abs(d.x) + abs(d.z) > 1e-7) { turn = atan2(d.x, -d.z); }
    return vec2<f32>(0.5 + turn / (2.0 * PI), acos(clamp(d.y, -1.0, 1.0)) / PI);
}

// The sky is drawn without the sampler of the surfaces, so its dots are mixed here.
fn panorama_at(uv: vec2<f32>) -> vec4<f32> {
    let dims = vec2<i32>(textureDimensions(panorama));
    let g = fract(uv) * vec2<f32>(dims) - vec2<f32>(0.5, 0.5);
    let base = floor(g);
    let w = g - base;
    let p = vec2<i32>(base);
    let one = vec2<i32>(1, 0);
    let top = mix(texel(panorama, p, dims), texel(panorama, p + one, dims), w.x);
    let low = mix(texel(panorama, p + one.yx, dims), texel(panorama, p + one.xx, dims), w.x);
    return mix(top, low, w.y);
}

fn sky_seen(way: vec3<f32>) -> vec3<f32> {
    // count.w: there is a picture of the sky.
    if (frame.count.w > 0.5) {
        let uv = clamp(sky_uv(way), vec2<f32>(0.0), vec2<f32>(0.99999));
        return clamp(panorama_at(uv).rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    var up = 0.0;
    if (dot(way, way) > 0.0) { up = normalize(way).y; }
    var other = frame.sky_top.rgb;
    if (up < 0.0) { other = frame.sky_ground.rgb; }
    let rgb = mix(frame.sky_horizon.rgb, other, sqrt(clamp(abs(up), 0.0, 1.0)));
    return clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
}

// The tables of `orbe_render3d::SkyLight`, one under the other.
const SKY_COLUMNS: i32 = 32;
const SKY_ROWS: i32 = 16;
const SKY_LEVELS: i32 = 5;
fn sky_place(level: i32, x: i32, y: i32) -> vec3<f32> {
    let column = (x + SKY_COLUMNS) % SKY_COLUMNS;
    let row = clamp(y, 0, SKY_ROWS - 1);
    return textureLoad(sky_light, vec2<i32>(column, level * SKY_ROWS + row), 0).rgb;
}
fn sky_table(level: i32, way: vec3<f32>) -> vec3<f32> {
    let at = sky_uv(way) * vec2<f32>(f32(SKY_COLUMNS), f32(SKY_ROWS)) - vec2<f32>(0.5);
    let base = floor(at);
    let f = at - base;
    let x = i32(base.x);
    let y = i32(base.y);
    let top = mix(sky_place(level, x, y), sky_place(level, x + 1, y), f.x);
    let low = mix(sky_place(level, x, y + 1), sky_place(level, x + 1, y + 1), f.x);
    return mix(top, low, f.y);
}

// What a surface of `roughness` shows of its surroundings.
fn reflected(way: vec3<f32>, roughness: f32) -> vec3<f32> {
    if (frame.ambient.w < 0.5) { return frame.ambient.rgb; }
    let level = clamp(roughness, 0.0, 1.0) * f32(SKY_LEVELS - 1);
    let low = min(i32(level), SKY_LEVELS - 2);
    var sharp: vec3<f32>;
    if (low == 0) { sharp = sky_seen(way); } else { sharp = sky_table(low, way); }
    return mix(sharp, sky_table(low + 1, way), level - f32(low));
}

// The part of each colour a light sends along `way` through the picture it throws.
fn slide_place(place: vec4<f32>, x: i32, y: i32, round: bool) -> vec4<f32> {
    let size = vec2<i32>(place.zw);
    var column = clamp(x, 0, size.x - 1);
    if (round) { column = (x + size.x) % size.x; }
    let at = vec2<i32>(place.xy) + vec2<i32>(column, clamp(y, 0, size.y - 1));
    return textureLoad(slides, at, 0);
}
fn thrown(i: i32, way: vec3<f32>) -> vec3<f32> {
    let right = frame.projectors[i].right;
    let up = frame.projectors[i].up.xyz;
    let place = frame.projectors[i].place;
    let to = vec3<f32>(dot(right.xyz, way), dot(up, way), dot(cross(up, right.xyz), way));
    let round = right.w <= 0.0;
    var uv: vec2<f32>;
    if (round) {
        uv = sky_uv(vec3<f32>(to.xy, -to.z));
    } else {
        let reach = 0.5 / (max(to.z, 1e-4) * right.w);
        uv = clamp(vec2<f32>(0.5) + vec2<f32>(to.x, -to.y) * reach, vec2<f32>(0.0), vec2<f32>(1.0));
    }
    return slide_seen(place, uv, round).rgb;
}
fn slide_seen(place: vec4<f32>, uv: vec2<f32>, round: bool) -> vec4<f32> {
    let at = uv * place.zw - vec2<f32>(0.5);
    let base = floor(at);
    let f = at - base;
    let x = i32(base.x);
    let y = i32(base.y);
    let top = mix(slide_place(place, x, y, round), slide_place(place, x + 1, y, round), f.x);
    let low = mix(slide_place(place, x, y + 1, round), slide_place(place, x + 1, y + 1, round), f.x);
    return mix(top, low, f.y);
}

// As `orbe_render3d::RigDecal::lay`: what a surface is once every decal is laid on it.
struct Ground {
    color: vec3<f32>,
    roughness: f32,
    glow: vec3<f32>,
    metallic: f32,
    normal: vec3<f32>,
    open: f32,
};
fn bent(n: vec3<f32>, along_u: vec3<f32>, against_v: vec3<f32>, m: vec3<f32>) -> vec3<f32> {
    var t = along_u - n * dot(n, along_u);
    if (!(dot(t, t) > 0.0)) { return n; }
    t = normalize(t);
    var up = cross(n, t);
    if (dot(up, against_v) < 0.0) { up = -up; }
    let out = t * m.x + up * m.y + n * m.z;
    if (!(dot(out, out) > 0.0)) { return n; }
    return normalize(out);
}
fn decal_seen(picture: f32, uv: vec2<f32>) -> vec4<f32> {
    return slide_seen(decals.places[i32(picture)], uv, false);
}
fn decorated(was: Ground, at: vec3<f32>, face: vec3<f32>, layers: u32) -> Ground {
    var to = was;
    let count = u32(decals.count.x);
    let here = vec4<f32>(at, 1.0);
    for (var i = 0u; i < count; i = i + 1u) {
        let p = vec3<f32>(
            dot(decals.all[i].x, here), dot(decals.all[i].y, here), dot(decals.all[i].z, here));
        if (any(abs(p) > vec3<f32>(1.0))) { continue; }
        let d = decals.all[i];
        if ((u32(d.more.z) & layers) == 0u) { continue; }
        var left = d.fade.w * pow(max(1.0 - abs(p.y), 1e-5), select(d.fade.y, d.fade.x, p.y > 0.0));
        if (d.fade.z > 0.0) {
            let looks = dot(face, normalize(d.y.xyz)) * 0.5 + 0.5;
            let part = max((looks - d.fade.z) / (1.0 - d.fade.z), 0.0);
            left = left * part * part * (3.0 - 2.0 * part);
        }
        let uv = p.xz * 0.5 + vec2<f32>(0.5);
        if (d.pictures.w >= 0.0) {
            to.glow = to.glow + decal_seen(d.pictures.w, uv).rgb * (d.more.y * left);
        }
        left = left * d.tint.a;
        if (d.pictures.x >= 0.0) {
            let own = decal_seen(d.pictures.x, uv);
            let share = left * d.more.x;
            to.color = to.color * (1.0 - own.a * share) + own.rgb * d.tint.rgb * share;
            left = left * own.a;
        }
        if (d.pictures.y >= 0.0) {
            let m = decal_seen(d.pictures.y, uv).xyz * 2.0 - vec3<f32>(1.0);
            let n = mix(to.normal, bent(to.normal, d.x.xyz, -d.z.xyz, m), left);
            if (dot(n, n) > 0.0) { to.normal = normalize(n); }
        }
        if (d.pictures.z >= 0.0) {
            let s = decal_seen(d.pictures.z, uv);
            to.open = to.open * mix(1.0, s.r, left);
            to.roughness = mix(to.roughness, max(s.g, 0.04), left);
            to.metallic = mix(to.metallic, s.b, left);
        }
    }
    return to;
}

// What the probes saw: for each a sharp table, and beside it those of its `SkyLight`.
const PROBE_COLUMNS: i32 = 512;
const PROBE_ROWS: i32 = 256;
const PROBES_DOWN: i32 = 8;
fn probe_place(corner: vec2<i32>, size: vec2<i32>, x: i32, y: i32) -> vec3<f32> {
    let at = vec2<i32>((x + size.x) % size.x, clamp(y, 0, size.y - 1));
    return textureLoad(probe_light, corner + at, 0).rgb;
}
fn probe_table(corner: vec2<i32>, size: vec2<i32>, way: vec3<f32>) -> vec3<f32> {
    let at = sky_uv(way) * vec2<f32>(size) - vec2<f32>(0.5);
    let base = floor(at);
    let f = at - base;
    let x = i32(base.x);
    let y = i32(base.y);
    let top = mix(probe_place(corner, size, x, y), probe_place(corner, size, x + 1, y), f.x);
    let low = mix(probe_place(corner, size, x, y + 1), probe_place(corner, size, x + 1, y + 1), f.x);
    return mix(top, low, f.y);
}
fn probe_level(i: i32, level: i32, way: vec3<f32>) -> vec3<f32> {
    let corner = vec2<i32>(i / PROBES_DOWN * (PROBE_COLUMNS + SKY_COLUMNS), i % PROBES_DOWN * PROBE_ROWS);
    // Below the first there is the sharp one.
    if (level < 0) { return probe_table(corner, vec2<i32>(PROBE_COLUMNS, PROBE_ROWS), way); }
    let beside = corner + vec2<i32>(PROBE_COLUMNS, level * SKY_ROWS);
    return probe_table(beside, vec2<i32>(SKY_COLUMNS, SKY_ROWS), way);
}
fn in_box(i: i32, v: vec4<f32>) -> vec3<f32> {
    return vec3<f32>(dot(frame.probes[i].x, v), dot(frame.probes[i].y, v), dot(frame.probes[i].z, v));
}
fn until_side(p: f32, d: f32) -> f32 {
    if (abs(d) > 1e-6) { return (sign(d) - p) / d; }
    return 1e30;
}

// The soft light and what is reflected, where probes reach: `orbe_render3d`'s `blended`.
struct Around {
    soft: vec3<f32>,
    shown: vec3<f32>,
};
fn probed(wide: Around, position: vec3<f32>, n: vec3<f32>, way: vec3<f32>, roughness: f32) -> Around {
    var soft = vec3<f32>(0.0);
    var shown = vec3<f32>(0.0);
    var total = 0.0;
    let level = clamp(roughness, 0.0, 1.0) * f32(SKY_LEVELS - 1);
    let low = min(i32(level), SKY_LEVELS - 2);
    let count = i32(frame.sky_horizon.w);
    for (var i = 0; i < count; i = i + 1) {
        let p = in_box(i, vec4<f32>(position, 1.0));
        let gap = (vec3<f32>(1.0) - abs(p)) * frame.probes[i].half_size.xyz;
        let inside = min(gap.x, min(gap.y, gap.z));
        if (!(inside > 0.0)) { continue; }
        var share = 1.0;
        if (frame.probes[i].half_size.w > 0.0) { share = min(inside / frame.probes[i].half_size.w, 1.0); }
        var to = way;
        if (frame.probes[i].origin.w > 0.5) {
            let d = in_box(i, vec4<f32>(way, 0.0));
            let far = min(until_side(p.x, d.x), min(until_side(p.y, d.y), until_side(p.z, d.z)));
            if (far < 1e29) { to = position + way * max(far, 0.0) - frame.probes[i].origin.xyz; }
        }
        let sharp = probe_level(i, select(low, -1, low == 0), to);
        shown = shown + mix(sharp, probe_level(i, low + 1, to), level - f32(low)) * share;
        soft = soft + probe_level(i, SKY_LEVELS, n) * share;
        total = total + share;
    }
    let left = max(1.0 - total, 0.0);
    let all = max(total, 1.0);
    return Around(wide.soft * left + soft / all, wide.shown * left + shown / all);
}

// The fit of `orbe_render3d`'s `thrown_back`: a part its colour tints and a white one.
fn thrown_back(roughness: f32, n_dot_v: f32) -> vec2<f32> {
    let r = roughness * vec4<f32>(-1.0, -0.0275, -0.572, 0.022) + vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let a = min(r.x * r.x, exp2(-9.28 * n_dot_v)) * r.x + r.y;
    return clamp(vec2<f32>(-1.04, 1.04) * a + r.zw, vec2<f32>(0.0), vec2<f32>(1.0));
}

// How much of the light from all around reaches a point, as `orbe_render3d`'s `Contact::open`.
const GOLDEN: f32 = 0.618034;
fn scattered(x: i32, y: i32) -> i32 {
    var all = 0;
    for (var bit = 0u; bit < 3u; bit = bit + 1u) {
        let a = (x >> bit) & 1;
        let b = (y >> bit) & 1;
        all = all * 4 + (a ^ b) * 2 + b;
    }
    return all;
}
fn open_to_light(position: vec3<f32>, n: vec3<f32>, pixel: vec2<i32>) -> f32 {
    let reach = frame.right.w;
    if (!(reach > 0.0)) { return 1.0; }
    var helper = vec3<f32>(0.0, 1.0, 0.0);
    if (abs(n.y) >= 0.99) { helper = vec3<f32>(1.0, 0.0, 0.0); }
    let right = normalize(cross(n, helper));
    let up = cross(right, n);
    let turn = f32(scattered(pixel.x, pixel.y));
    let lift = fract(turn * 0.754878);
    let away = fract(turn * 0.56984);
    let dims = vec2<f32>(textureDimensions(seen));
    let p = frame.projection;
    let near = p.w / p.z;
    var dark = 0.0;
    for (var k = 0; k < 16; k = k + 1) {
        let i = f32(k);
        let high = 1.0 - (i + lift) / 16.0 * 0.95;
        let flat_part = sqrt(1.0 - high * high);
        let angle = (i * GOLDEN + turn / 64.0) * (PI * 2.0);
        let spread = fract(i * GOLDEN * GOLDEN + away);
        let way = right * (cos(angle) * flat_part) + up * (sin(angle) * flat_part) + n * high;
        let q = position + way * (reach * (0.1 + 0.9 * spread * spread));
        let view = frame.view * vec4<f32>(q, 1.0);
        let far_off = -view.z;
        if (!(far_off > near)) { continue; }
        let at = vec2<f32>(p.x * view.x / over(far_off) * 0.5 + 0.5, 0.5 - p.y * view.y / over(far_off) * 0.5) * dims;
        if (!(at.x >= 0.0 && at.x < dims.x && at.y >= 0.0 && at.y < dims.y)) { continue; }
        let depth = depth_seen(at);
        if (depth >= 1.0) { continue; }
        let behind = far_off - away_of(depth);
        if (behind > reach * 0.02 + measure(far_off) * 0.001) {
            let close = min(reach / behind, 1.0);
            dark = dark + close * close;
        }
    }
    return pow(clamp(1.0 - dark / 16.0, 0.0, 1.0), frame.up.w);
}

fn place_on(p: vec2<f32>, dims: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5) * dims;
}
// The depth the picture shows at a place, 1 where there is nothing.
fn solid_at(at: vec2<f32>, dims: vec2<f32>) -> f32 {
    if (!(at.x >= 0.0 && at.x < dims.x && at.y >= 0.0 && at.y < dims.y)) { return 1.0; }
    return depth_seen(at);
}
fn behind_at(place: vec3<f32>, dims: vec2<f32>) -> f32 {
    let depth = solid_at(place_on(place.xy, dims), dims);
    if (depth >= 1.0) { return -1e30; }
    return off(place.z) - away_of(depth);
}
// What changes evenly along a way over the picture, and back: one over the distance, or the
// distance itself when the picture is flat.
fn off(kept: f32) -> f32 {
    return select(1.0 / kept, kept, is_flat());
}
fn clip_of(position: vec3<f32>) -> vec3<f32> {
    let view = frame.view * vec4<f32>(position, 1.0);
    return vec3<f32>(frame.projection.x * view.x, frame.projection.y * view.y, -view.z);
}

// What of the scene is seen from a surface along `way`, and how much of it: `orbe_render3d`'s
// `Mirror::look`.
fn mirrored(position: vec3<f32>, n: vec3<f32>, ahead: vec3<f32>, way: vec3<f32>, roughness: f32, pixel: vec2<i32>) -> vec4<f32> {
    let reach = frame.forward.w;
    if (!(reach > 0.0)) { return vec4<f32>(0.0); }
    let thickness = frame.sky_top.w;
    var part = clamp((0.7 - roughness) / 0.4, 0.0, 1.0) * clamp(dot(way, ahead) * 4.0 + 1.0, 0.0, 1.0);
    let start = position + n * (measure(clip_of(position).z) * 0.002);
    let a = clip_of(start);
    var b = clip_of(start + way * reach);
    let nearest = frame.projection.w / frame.projection.z * 1.01;
    if (!(part > 0.0 && a.z > nearest)) { return vec4<f32>(0.0); }
    var whole = 1.0;
    if (b.z < nearest) {
        whole = (a.z - nearest) / (a.z - b.z);
        b = a + (b - a) * whole;
    }
    let first = vec3<f32>(a.xy / over(a.z), off(a.z));
    let last = vec3<f32>(b.xy / over(b.z), off(b.z));
    var end = 1.0;
    if (abs(last.x) > 1.0 && abs(last.x - first.x) > 1e-6) {
        end = min(end, (sign(last.x) - first.x) / (last.x - first.x));
    }
    if (abs(last.y) > 1.0 && abs(last.y - first.y) > 1e-6) {
        end = min(end, (sign(last.y) - first.y) / (last.y - first.y));
    }
    if (!(end > 0.0)) { return vec4<f32>(0.0); }
    let dims = vec2<f32>(textureDimensions(seen));
    let turn = f32((pixel.x & 1) + (pixel.y & 1) * 2);
    var before = 0.0;
    var before_off = off(first.z);
    var met = -1.0;
    for (var i = 0; i < 48; i = i + 1) {
        let now = end * (f32(i) + (turn + 1.0) / 4.0) / 48.0;
        let place = first + (last - first) * now;
        let far_off = off(place.z);
        let behind = behind_at(place, dims);
        if (behind > measure(far_off) * 0.001 && behind < thickness + abs(far_off - before_off)) {
            var low = before;
            var high = now;
            for (var k = 0; k < 5; k = k + 1) {
                let middle = (low + high) * 0.5;
                if (behind_at(first + (last - first) * middle, dims) > 0.0) { high = middle; } else { low = middle; }
            }
            if (behind_at(first + (last - first) * high, dims) < thickness) {
                met = high;
                break;
            }
        }
        before = now;
        before_off = far_off;
    }
    if (met < 0.0) { return vec4<f32>(0.0); }
    let place = first + (last - first) * met;
    let gone = met * select(last.z / place.z, 1.0, is_flat()) * whole;
    part = part * clamp((1.0 - max(abs(place.x), abs(place.y))) * 10.0, 0.0, 1.0);
    part = part * clamp((1.0 - gone) * 4.0, 0.0, 1.0);
    let focal = frame.projection.y * dims.y * 0.5;
    let wide = min(roughness * roughness * gone * reach / over(off(place.z)) * focal * 0.5, dims.y * 0.05);
    let at = place_on(place.xy, dims);
    let taps = select(1, 8, wide > 0.5);
    var light = vec3<f32>(0.0);
    var found = 0.0;
    for (var i = 0; i < taps; i = i + 1) {
        let angle = (f32(i) + turn * 0.25) * GOLDEN * 2.0 * PI;
        let out = select(0.0, sqrt((f32(i) + 0.5) / 8.0) * wide, taps > 1);
        let q = at + vec2<f32>(cos(angle), sin(angle)) * out;
        if (solid_at(q, dims) < 1.0) {
            light = light + textureLoad(plain, vec2<i32>(q), 0).rgb;
            found = found + 1.0;
        }
    }
    if (found < 1.0) { return vec4<f32>(0.0); }
    return vec4<f32>(light / found, part * found / f32(taps));
}

// The colour thickened by the fog between it and the eye.
fn fogged(rgb: vec3<f32>, position: vec3<f32>) -> vec3<f32> {
    let away = max(length(position - eye_of(position)) - drawn_back(), 0.0);
    let part = 1.0 - exp(-frame.fog.w * away);
    return mix(rgb, frame.fog.rgb, clamp(part, 0.0, 1.0));
}

// The curves of `orbe_render3d::Tonemap::apply`.
fn filmic(x: vec3<f32>) -> vec3<f32> {
    return (x * (0.15 * x + 0.05) + 0.004) / (x * (0.15 * x + 0.5) + 0.06) - vec3<f32>(0.02 / 0.3);
}
fn tonemap(x: vec3<f32>) -> vec3<f32> {
    let mode = u32(frame.count.z);
    if (mode == 1u) { return x / (vec3<f32>(1.0) + x); }
    if (mode == 2u) { return filmic(x * 2.0) / filmic(vec3<f32>(11.2)).x; }
    if (mode == 3u) { return (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14); }
    return x;
}

// The root above zero of `a x² + b x - c`.
fn root(a: vec3<f32>, b: vec3<f32>, c: vec3<f32>) -> vec3<f32> {
    return max((sqrt(max(b * b + 4.0 * a * c, vec3<f32>(0.0))) - b) / (2.0 * a), vec3<f32>(0.0));
}
// As `orbe_render3d::Tonemap::invert`.
fn tonemap_undone(shown: vec3<f32>) -> vec3<f32> {
    let mode = u32(frame.count.z);
    let y = clamp(shown, vec3<f32>(0.0), vec3<f32>(1.0));
    if (mode == 1u) {
        let less = min(y, vec3<f32>(0.999));
        return less / (vec3<f32>(1.0) - less);
    }
    if (mode == 2u) {
        let v = y * filmic(vec3<f32>(11.2)).x + 0.02 / 0.3;
        return root(0.15 - 0.15 * v, 0.05 - 0.5 * v, 0.06 * v - 0.004) * 0.5;
    }
    if (mode == 3u) { return root(2.51 - 2.43 * y, 0.03 - 0.59 * y, 0.14 * y); }
    return y;
}
// The light behind a place of the screen, as it has to be for the surface to show it as it was.
//+ fn coat_behind(at: vec2<f32>) -> vec3<f32> {
//+     let dims = vec2<i32>(textureDimensions(behind_map));
//+     let g = clamp(at, vec2<f32>(0.0), vec2<f32>(1.0)) * vec2<f32>(dims) - 0.5;
//+     let base = floor(g);
//+     let w = g - base;
//+     let p = vec2<i32>(base);
//+     let one = vec2<i32>(1, 0);
//+     let top = mix(texel(behind_map, p, dims), texel(behind_map, p + one.xy, dims), w.x);
//+     let low = mix(texel(behind_map, p + one.yx, dims), texel(behind_map, p + one.xx, dims), w.x);
//+     let light = mix(top, low, w.y).rgb;
//+     if (coat_unlit) { return light; }
//+     if (!(frame.count.y > 0.0)) { return vec3<f32>(0.0); }
//+     return tonemap_undone(light) / frame.count.y;
//+ }
// How far ahead of the camera the painted point is, and how far behind it what is solid is.
//+ var<private> behind_from: f32 = 0.0;
//+ fn coat_gap(at: vec2<f32>) -> f32 {
//+     let dims = vec2<f32>(textureDimensions(seen));
//+     let depth = depth_seen(min(clamp(at, vec2<f32>(0.0), vec2<f32>(1.0)) * dims, dims - 1.0));
//+     if (depth >= 1.0) { return 10000.0; }
//+     return min(away_of(depth) - behind_from, 10000.0);
//+ }

// A surface's light in the fog, times its alpha when it is see-through.
fn laid(rgb: vec3<f32>, position: vec3<f32>, alpha: f32, flags: u32) -> vec4<f32> {
    if ((flags & 64u) == 0u) { return vec4<f32>(fogged(rgb, position), 1.0); }
    let a = clamp(alpha, 0.0, 1.0);
    //~ let haze = mist_before(position);
    if ((flags & 128u) == 0u) {
        var own = fogged(rgb, position);
        //~ own = own * (1.0 - haze.a) + haze.rgb;
        return vec4<f32>(own * a, a);
    }
    // Light that is added sinks into the fog, which what is behind already wears.
    var sunk = fogged(rgb, position) - fogged(vec3<f32>(0.0), position);
    //~ sunk = sunk * (1.0 - haze.a);
    return vec4<f32>(sunk * a, a);
}

@fragment
fn fs_main(v: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    return surface(v, front, false);
}

// The light itself, for what is reflected: no fog, no exposure and no reflections of its own.
@fragment
fn fs_bare(v: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    return surface(v, front, true);
}

// Whether nothing is left of a surface with this alpha.
fn cut(alpha: f32, surface: vec4<f32>) -> bool {
    return (surface.z >= 0.0 && alpha < surface.z) || ((u32(surface.w) & 64u) != 0u && alpha <= 0.0);
}

// How many times the picture of a surface has been halved to be seen here.
fn coarse() -> f32 {
    let size = vec2<f32>(textureDimensions(picture));
    let dots = min(length(near_x * size), length(near_y * size));
    return clamp(log2(max(dots, 1.0)), 0.0, 8.0);
}

// As `orbe_render3d`'s `Skin::softened`.
fn softened(v: VertexOut) -> f32 {
    if ((u32(v.surface.w) & 64u) == 0u || v.soft <= 0.0) { return 1.0; }
    let solid = depth_seen(v.clip.xy);
    if (solid >= 1.0) { return 1.0; }
    let gap = away_of(solid) - away_of(v.clip.z);
    return clamp(gap / v.soft, 0.0, 1.0);
}

fn surface(v: VertexOut, front: bool, bare: bool) -> vec4<f32> {
    // Read before anything can be discarded, as they compare neighbouring pixels.
    let dp1 = dpdx(v.world);
    let dp2 = dpdy(v.world);
    let duv1 = dpdx(v.uv);
    let duv2 = dpdy(v.uv);
    near_x = duv1;
    near_y = duv2;
    //~ mist_at = v.clip.xy;
    let object = Object(v.albedo, v.surface, v.emission);
    let flags = u32(object.surface.w);
    if (!front && (flags & 2u) == 0u) { discard; }
    var albedo = object.albedo.rgb;
    var alpha = object.albedo.a;
    if ((flags & 1u) != 0u) {
        let t = sample(picture, v.uv);
        albedo = albedo * t.rgb;
        alpha = alpha * t.a;
        // What is cut out of a picture gets thinner as its dots are mixed with the holes.
        if (v.surface.z >= 0.0 && (flags & 64u) == 0u) { alpha = alpha * (1.0 + 0.25 * coarse()); }
    }
    // A paint has its say first.
    if (!PAINTED) {
        if (cut(alpha, object.surface)) { discard; }
        alpha = alpha * softened(v);
    }
    if (!PAINTED && (flags & 4u) != 0u) {
        let flat_color = clamp(albedo, vec3<f32>(0.0), vec3<f32>(1.0));
        if (bare) { return vec4<f32>(flat_color, 1.0); }
        return laid(flat_color, v.world, alpha, flags);
    }
    var n = v.normal;
    if (!front) { n = -n; }
    if (PAINTED && !(dot(n, n) > 0.0)) { n = vec3<f32>(0.0, 1.0, 0.0); }
    let length_squared = dot(n, n);
    if (!(length_squared > 0.0)) { return laid(vec3<f32>(0.0), v.world, alpha, flags); }
    n = n / sqrt(length_squared);
    var open = open_to_light(v.world, n, vec2<i32>(v.clip.xy));
    let face = n;
    let det = duv1.x * duv2.y - duv2.x * duv1.y;
    if ((flags & 8u) != 0u && det != 0.0) {
        let along_u = (dp1 * duv2.y - dp2 * duv1.y) * sign(det);
        let against_v = (dp1 * duv2.x - dp2 * duv1.x) * sign(det);
        var t = along_u - n * dot(n, along_u);
        if (dot(t, t) > 0.0) {
            t = normalize(t);
            var up = cross(n, t);
            if (dot(up, against_v) < 0.0) { up = -up; }
            let m = sample(normals, v.uv).xyz * 2.0 - vec3<f32>(1.0);
            let bent = (t * m.x + up * m.y) * object.emission.w + n * m.z;
            if (dot(bent, bent) > 0.0) { n = normalize(bent); }
        }
    }
    let to_eye = eye_of(v.world) - v.world;
    var view = n;
    if (dot(to_eye, to_eye) > 0.0) { view = normalize(to_eye); }
    var metallic = object.surface.x;
    var roughness = object.surface.y;
    if ((flags & 32u) != 0u) {
        let t = sample(metal_rough, v.uv);
        metallic = metallic * t.b;
        roughness = max(roughness * t.g, 0.04);
    }
    var light = object.emission.rgb;
    if ((flags & 16u) != 0u) { light = light * sample(glow, v.uv).rgb; }
    //+ coat_lay(object.albedo, flags);
    //+ let p = frame.projection;
    //+ coat_screen_size = vec2<f32>(coat.clock.z, round(coat.clock.z * p.x / p.y));
    //+ coat_screen = v.clip.xy / (coat_screen_size * coat.clock.w);
    //+ behind_from = away_of(v.clip.z);
    //+ let look = coat_look(CoatIn(v.uv, v.place, v.still, v.origin, n, view, albedo, alpha,
    //+     metallic, roughness, light, length(to_eye)));
    //+ albedo = look.color;
    //+ metallic = look.metallic;
    //+ roughness = look.roughness;
    //+ light = look.glow;
    //+ n = look.normal;
    //+ alpha = look.alpha * coat.clock.y;
    //+ if (cut(alpha, object.surface)) { discard; }
    //+ alpha = alpha * softened(v);
    //+ if ((flags & 4u) != 0u) {
    //+     if (bare) { return vec4<f32>(albedo, 1.0); }
    //+     return laid(albedo, v.world, alpha, flags);
    //+ }
    if (decals.count.x > 0.5) {
        let own = Ground(clamp(albedo, vec3<f32>(0.0), vec3<f32>(1.0)), roughness, light, metallic, n, open);
        let done = decorated(own, v.world, face, u32(v.layers));
        albedo = done.color;
        roughness = done.roughness;
        light = done.glow;
        metallic = done.metallic;
        n = done.normal;
        open = done.open;
    }
    let a = roughness * roughness;
    let a2 = a * a;
    let k = (roughness + 1.0) * (roughness + 1.0) / 8.0;
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let diffuse_color = albedo * (1.0 - metallic);
    let n_dot_v = max(dot(n, view), 1e-4);
    var soft = frame.ambient.rgb;
    if (frame.ambient.w > 0.5 && frame.eye.w > 0.0) {
        soft = mix(soft, sky_table(SKY_LEVELS, n), frame.eye.w);
    }
    let back = thrown_back(roughness, n_dot_v);
    let mirror_way = n * (2.0 * dot(n, view)) - view;
    var shown = reflected(mirror_way, roughness);
    if (frame.sky_horizon.w > 0.5) {
        let near = probed(Around(soft, shown), v.world, n, mirror_way, roughness);
        soft = near.soft;
        shown = near.shown;
    }
    if (!bare) {
        let own = mirrored(v.world, n, -view, mirror_way, roughness, vec2<i32>(v.clip.xy));
        shown = mix(shown, own.rgb, own.a);
    }
    var out = (diffuse_color * soft + (f0 * back.x + vec3<f32>(back.y)) * shown) * open;
    let count = u32(frame.count.x);
    for (var i = 0u; i < count; i = i + 1u) {
        if (((u32(frame.lights[i].vector.w) >> 2u) & u32(v.layers)) == 0u) { continue; }
        let kind = kind_of(i);
        if (kind == 3u) {
            let part = area_part(i, v.world);
            if (!(part > 0.0)) { continue; }
            let peak = a2 / max(PI * a2 * a2, 1e-6) / (4.0 * n_dot_v);
            let to_it = area_shine(i, v.world, mirror_way, peak);
            var f = f0;
            var shine = vec3<f32>(0.0);
            if (to_it.w > 0.0) {
                var h = n;
                if (dot(to_it.xyz + view, to_it.xyz + view) > 0.0) { h = normalize(to_it.xyz + view); }
                f = f0 + (vec3<f32>(1.0) - f0) * pow(max(1.0 - max(dot(view, h), 0.0), 0.0), 5.0);
                let n_dot_l = dot(n, to_it.xyz);
                if (n_dot_l > 0.0) {
                    let n_dot_h = max(dot(n, h), 0.0);
                    let denom = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
                    let g = (n_dot_l / (n_dot_l * (1.0 - k) + k)) * (n_dot_v / (n_dot_v * (1.0 - k) + k));
                    shine = f * (a2 / max(PI * denom * denom, 1e-6) * g / (4.0 * n_dot_v) * to_it.w);
                }
            }
            let dull = (vec3<f32>(1.0) - f) * (1.0 / PI) * diffuse_color * area_irradiance(i, v.world, n);
            // Nothing to shade where none of it arrives.
            if (!(max(dull.r + dull.g + dull.b, shine.r + shine.g + shine.b) > 0.0)) { continue; }
            out = out + (dull + shine * shine_of(i)) * frame.lights[i].radiance.rgb * (part * left_of(i, visible_area(i, v.world, n)));
            continue;
        }
        var l = frame.lights[i].vector.xyz;
        var part = 1.0;
        var distance = 0.0;
        if (kind > 0u) {
            let offset = l - v.world;
            distance = length(offset);
            if (!(distance > 1e-6)) { continue; }
            l = offset / distance;
            let near = distance * frame.lights[i].radiance.w;
            let window = max(1.0 - near * near * near * near, 0.0);
            part = window * window * pow(max(distance, 1e-4), -frame.lights[i].fade.x);
            if (kind == 2u) {
                let edge = frame.lights[i].axis.w;
                let cosine = max(dot(-l, frame.lights[i].axis.xyz), edge);
                let rim = max((1.0 - cosine) / (1.0 - edge), 1e-4);
                part = part * max(1.0 - pow(rim, frame.lights[i].fade.y), 0.0);
            }
            if (!(part > 0.0)) { continue; }
        }
        let n_dot_l = dot(n, l);
        if (n_dot_l <= 0.0) { continue; }
        var h = n;
        if (dot(l + view, l + view) > 0.0) { h = normalize(l + view); }
        let n_dot_h = max(dot(n, h), 0.0);
        let v_dot_h = max(dot(view, h), 0.0);
        let denom = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
        let d = a2 / max(PI * denom * denom, 1e-6);
        let g = (n_dot_l / (n_dot_l * (1.0 - k) + k)) * (n_dot_v / (n_dot_v * (1.0 - k) + k));
        let fresnel = pow(max(1.0 - v_dot_h, 0.0), 5.0);
        let f = f0 + (vec3<f32>(1.0) - f0) * fresnel;
        let specular = f * (d * g / max(4.0 * n_dot_l * n_dot_v, 1e-4));
        let diffuse = (vec3<f32>(1.0) - f) * (1.0 / PI) * diffuse_color;
        let seen = left_of(i, visible(i, v.world, n, l, distance));
        var radiance = frame.lights[i].radiance.rgb * (part * seen * n_dot_l);
        let slide = slide_of(i);
        if (slide >= 0) { radiance = radiance * thrown(slide, -l); }
        out = out + (diffuse + specular * shine_of(i)) * radiance;
    }
    if (bare) { return vec4<f32>(clamp(out + light, vec3<f32>(0.0), vec3<f32>(100.0)), 1.0); }
    out = tonemap(max((out + light) * frame.count.y, vec3<f32>(0.0)));
    return laid(clamp(out, vec3<f32>(0.0), vec3<f32>(1.0)), v.world, alpha, flags);
}

struct SkyOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) at: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) i: u32) -> SkyOut {
    var out: SkyOut;
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - vec2<f32>(1.0, 1.0);
    out.clip = vec4<f32>(p, 0.0, 1.0);
    out.at = p;
    return out;
}

@fragment
fn fs_sky(v: SkyOut) -> @location(0) vec4<f32> {
    let towards = frame.right.xyz * v.at.x + frame.up.xyz * v.at.y + frame.forward.xyz;
    return vec4<f32>(sky_seen(towards), 1.0);
}
"#;

/// Averages blocks of 2x2 samples into the picture.
const RESOLVE_SHADER: &str = r#"
@group(0) @binding(0) var samples: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - vec2<f32>(1.0, 1.0), 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(at.xy) * 2;
    return (textureLoad(samples, p, 0)
        + textureLoad(samples, p + vec2<i32>(1, 0), 0)
        + textureLoad(samples, p + vec2<i32>(0, 1), 0)
        + textureLoad(samples, p + vec2<i32>(1, 1), 0)) * 0.25;
}
"#;

/// A mesh on the card. The source is held so its address keeps naming it.
struct MeshBuffers {
    _source: Arc<Mesh>,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    /// How its picture coordinates change, once a paint has asked.
    slopes: Option<wgpu::Buffer>,
    frame: u64,
}

struct Picture {
    _source: Option<Arc<Texture>>,
    view: wgpu::TextureView,
    frame: u64,
}

/// What stays on the card between pictures.
#[derive(Default)]
pub(crate) struct Cache {
    meshes: HashMap<usize, MeshBuffers>,
    pictures: HashMap<usize, Picture>,
    shadows: Option<ShadowMaps>,
    sky: Option<SkyTables>,
    probes: Option<ProbePicture>,
    slides: Option<SlidePicture>,
    paints: Paints,
    frame: u64,
}

/// The light of the last sky drawn, and which sky that was.
struct SkyTables {
    sky: Sky,
    energy: f32,
    panorama: Option<Arc<Texture>>,
    view: wgpu::TextureView,
}

/// What the probes of the last picture saw, all on one picture.
struct ProbePicture {
    lights: Vec<Arc<ProbeLight>>,
    view: wgpu::TextureView,
}

/// The pictures the lights of the last picture threw, all on one.
struct SlidePicture {
    slides: Vec<Arc<Slide>>,
    view: wgpu::TextureView,
}

/// The depth maps the lights draw into: one layer for each view.
#[derive(Clone)]
struct ShadowMaps {
    size: u32,
    layers: Vec<wgpu::TextureView>,
    all: wgpu::TextureView,
}

/// The parts of a picture that things are drawn in, each with a pipeline of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Part {
    /// Solid things.
    Scene,
    /// What lets what is behind it through.
    Mix,
    /// What adds its light.
    Add,
    /// [`Part::Mix`] in a picture with fog that has a body.
    MixInFog,
    /// [`Part::Add`] in a picture with fog that has a body.
    AddInFog,
    /// The light of what is reflected.
    Bare,
    /// The depth a light sees.
    Shadow,
    /// The depth of what the camera sees.
    Own,
}

impl Part {
    /// Whether it only writes how far things are.
    pub(crate) fn is_depth(self) -> bool {
        matches!(self, Part::Shadow | Part::Own)
    }

    /// Whether it looks through fog that has a body.
    pub(crate) fn in_fog(self) -> bool {
        matches!(self, Part::MixInFog | Part::AddInFog)
    }

    fn of(blend: Blend, foggy: bool) -> Part {
        match (blend, foggy) {
            (Blend::Opaque, _) => Part::Scene,
            (Blend::Mix, false) => Part::Mix,
            (Blend::Add, false) => Part::Add,
            (Blend::Mix, true) => Part::MixInFog,
            (Blend::Add, true) => Part::AddInFog,
        }
    }
}

/// What the shaders of the scene are given.
pub(crate) struct Layouts {
    pub(crate) frame: wgpu::BindGroupLayout,
    object: wgpu::BindGroupLayout,
    view: wgpu::BindGroupLayout,
    coat: wgpu::BindGroupLayout,
    /// What a paint of a 2D picture is told: its pictures are read dot by dot.
    pub(crate) flat_coat: wgpu::BindGroupLayout,
}

pub(crate) struct Pipelines {
    scene: wgpu::RenderPipeline,
    mix: wgpu::RenderPipeline,
    add: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    own: wgpu::RenderPipeline,
    bare: wgpu::RenderPipeline,
    resolve: wgpu::RenderPipeline,
    /// Made for the first picture with fog that has a body.
    mist: OnceLock<MistPipelines>,
    pub(crate) layouts: Layouts,
    /// Reads a dot of a picture as it is, blended with nothing.
    exact: wgpu::Sampler,
    fine: wgpu::Sampler,
}

impl Pipelines {
    fn mist(&self, device: &wgpu::Device) -> &MistPipelines {
        self.mist
            .get_or_init(|| MistPipelines::new(device, &self.layouts))
    }

    fn of(&self, part: Part) -> &wgpu::RenderPipeline {
        match part {
            Part::MixInFog => self.mist.get().map_or(&self.mix, |m| &m.mix),
            Part::AddInFog => self.mist.get().map_or(&self.add, |m| &m.add),
            Part::Scene => &self.scene,
            Part::Mix => &self.mix,
            Part::Add => &self.add,
            Part::Bare => &self.bare,
            Part::Shadow => &self.shadow,
            Part::Own => &self.own,
        }
    }
}

/// A pipeline that draws one part of the scene, with a paint or without.
pub(crate) fn pipeline(
    device: &wgpu::Device,
    layouts: &Layouts,
    module: &wgpu::ShaderModule,
    part: Part,
    painted: bool,
) -> wgpu::RenderPipeline {
    let first = if part.is_depth() {
        &layouts.view
    } else {
        &layouts.frame
    };
    let groups = [Some(first), Some(&layouts.object), Some(&layouts.coat)];
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("orbe 3d"),
        bind_group_layouts: groups.get(..if painted { 3 } else { 2 }).unwrap_or(&groups),
        immediate_size: 0,
    });
    let attr = |format, offset, shader_location| wgpu::VertexAttribute {
        format,
        offset,
        shader_location,
    };
    use wgpu::VertexFormat::{Float32x2, Float32x3, Float32x4};
    let attributes = [
        attr(Float32x3, 0, 0),
        attr(Float32x3, 12, 1),
        attr(Float32x2, 24, 2),
    ];
    let each: Vec<_> = (0..OBJECT_FLOATS as u32 / 4)
        .map(|i| attr(Float32x4, u64::from(i) * 16, 3 + i))
        .collect();
    let slopes = [attr(Float32x3, 0, 13), attr(Float32x3, 12, 14)];
    let laid = |array_stride, step_mode, attributes| {
        Some(wgpu::VertexBufferLayout {
            array_stride,
            step_mode,
            attributes,
        })
    };
    let vertex = wgpu::VertexStepMode::Vertex;
    let buffers = [
        laid(STRIDE, vertex, &attributes),
        laid(
            OBJECT_FLOATS as u64 * 4,
            wgpu::VertexStepMode::Instance,
            &each,
        ),
        laid(24, vertex, &slopes),
    ];
    // The shader has multiplied the colour by its alpha.
    let mix = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
    let add = wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: mix.alpha,
    };
    let (label, entry_point, blend) = match part {
        Part::Scene => ("orbe 3d", "fs_main", None),
        Part::Mix | Part::MixInFog => ("orbe 3d mix", "fs_main", Some(mix)),
        Part::Add | Part::AddInFog => ("orbe 3d add", "fs_main", Some(add)),
        Part::Bare => ("orbe 3d bare", "fs_bare", None),
        Part::Shadow => ("orbe 3d shadow", "fs_main", None),
        Part::Own => ("orbe 3d depth", "fs_seen", None),
    };
    let target = [Some(wgpu::ColorTargetState {
        format: COLOR_FORMAT,
        blend,
        write_mask: wgpu::ColorWrites::ALL,
    })];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: buffers
                .get(..if painted { 3 } else { 2 })
                .unwrap_or(&buffers),
        },
        // Back faces are dropped in the shader, so one pipeline serves both kinds.
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(!(part.in_fog() || matches!(part, Part::Mix | Part::Add))),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(entry_point),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: if part.is_depth() { &[] } else { &target },
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Every shader here, for the tests.
#[cfg(test)]
pub(crate) fn shaders() -> Vec<String> {
    vec![
        [OBJECT_SHADER, SHADER].concat(),
        [OBJECT_SHADER, SHADOW_SHADER].concat(),
        RESOLVE_SHADER.to_owned(),
    ]
}

fn entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    ty: wgpu::BindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    }
}

impl Pipelines {
    pub(crate) fn new(device: &wgpu::Device, software: bool) -> Pipelines {
        let shader = |label, source: String| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        let module = shader("orbe 3d", [OBJECT_SHADER, SHADER].concat());
        let shadow_module = shader("orbe 3d shadow", [OBJECT_SHADER, SHADOW_SHADER].concat());
        let resolve_module = shader("orbe 3d resolve", RESOLVE_SHADER.into());
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let texture = |sample_type, view_dimension| wgpu::BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        };
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let group = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let frame_layout = group(
            "orbe 3d frame",
            &[
                entry(0, both, uniform),
                entry(
                    1,
                    wgpu::ShaderStages::FRAGMENT,
                    texture(
                        wgpu::TextureSampleType::Float { filterable: false },
                        wgpu::TextureViewDimension::D2Array,
                    ),
                ),
                entry(
                    2,
                    wgpu::ShaderStages::FRAGMENT,
                    texture(
                        wgpu::TextureSampleType::Float { filterable: false },
                        wgpu::TextureViewDimension::D2,
                    ),
                ),
                entry(
                    3,
                    wgpu::ShaderStages::FRAGMENT,
                    texture(
                        wgpu::TextureSampleType::Float { filterable: false },
                        wgpu::TextureViewDimension::D2,
                    ),
                ),
                entry(
                    4,
                    wgpu::ShaderStages::FRAGMENT,
                    texture(
                        wgpu::TextureSampleType::Float { filterable: false },
                        wgpu::TextureViewDimension::D2,
                    ),
                ),
                entry(
                    5,
                    wgpu::ShaderStages::FRAGMENT,
                    texture(
                        wgpu::TextureSampleType::Float { filterable: false },
                        wgpu::TextureViewDimension::D2,
                    ),
                ),
                entry(
                    6,
                    wgpu::ShaderStages::FRAGMENT,
                    texture(
                        wgpu::TextureSampleType::Float { filterable: false },
                        wgpu::TextureViewDimension::D2,
                    ),
                ),
                entry(
                    7,
                    wgpu::ShaderStages::FRAGMENT,
                    texture(
                        wgpu::TextureSampleType::Float { filterable: false },
                        wgpu::TextureViewDimension::D2,
                    ),
                ),
                entry(
                    8,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                ),
                entry(
                    9,
                    wgpu::ShaderStages::FRAGMENT,
                    texture(
                        wgpu::TextureSampleType::Float { filterable: false },
                        wgpu::TextureViewDimension::D2,
                    ),
                ),
                entry(10, wgpu::ShaderStages::FRAGMENT, uniform),
            ],
        );
        let picture = |binding| {
            entry(
                binding,
                wgpu::ShaderStages::FRAGMENT,
                texture(
                    wgpu::TextureSampleType::Float { filterable: true },
                    wgpu::TextureViewDimension::D2,
                ),
            )
        };
        let [a, b, c, d] = [0, 1, 2, 3].map(picture);
        let fine = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let object_layout = group("orbe 3d object", &[a, b, c, d, entry(4, both, fine)]);
        let view_layout = group(
            "orbe 3d light view",
            &[entry(0, wgpu::ShaderStages::VERTEX, uniform)],
        );
        let coat = |binding| wgpu::BindGroupLayoutEntry {
            visibility: both,
            ..picture(binding)
        };
        let coat_layout = group(
            "orbe 3d paint",
            &[entry(0, both, uniform), coat(1), coat(2), coat(3), coat(4)],
        );
        let exact = |binding| {
            let kind = wgpu::TextureSampleType::Float { filterable: false };
            entry(binding, both, texture(kind, wgpu::TextureViewDimension::D2))
        };
        let flat_coat = group(
            "orbe 2d paint",
            &[
                entry(0, both, uniform),
                exact(1),
                exact(2),
                exact(3),
                exact(4),
            ],
        );
        let layouts = Layouts {
            frame: frame_layout,
            object: object_layout,
            view: view_layout,
            coat: coat_layout,
            flat_coat,
        };
        let target = [Some(wgpu::ColorTargetState {
            format: COLOR_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let drawing = |part: Part| {
            let module = if part.is_depth() {
                &shadow_module
            } else {
                &module
            };
            pipeline(device, &layouts, module, part, false)
        };
        let [scene, mix, add, bare, shadow, own] = [
            Part::Scene,
            Part::Mix,
            Part::Add,
            Part::Bare,
            Part::Shadow,
            Part::Own,
        ]
        .map(drawing);
        let resolve = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("orbe 3d resolve"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &resolve_module,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &resolve_module,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &target,
            }),
            multiview_mask: None,
            cache: None,
        });
        // A triangle over the whole picture, behind everything that is drawn after it.
        let sky = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("orbe 3d sky"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("orbe 3d sky"),
                    bind_group_layouts: &[Some(&layouts.frame)],
                    immediate_size: 0,
                }),
            ),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_sky"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_sky"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &target,
            }),
            multiview_mask: None,
            cache: None,
        });
        Pipelines {
            scene,
            mix,
            add,
            sky,
            shadow,
            own,
            bare,
            resolve,
            mist: OnceLock::new(),
            layouts,
            exact: device.create_sampler(&wgpu::SamplerDescriptor::default()),
            fine: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("orbe 3d pictures"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: if software { 1 } else { 8 },
                ..wgpu::SamplerDescriptor::default()
            }),
        }
    }
}

fn bytes(floats: &[f32]) -> Vec<u8> {
    floats.iter().flat_map(|f| f.to_le_bytes()).collect()
}

fn finite(v: f32, or: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        or
    }
}

fn unit(v: f32) -> f32 {
    finite(v, 0.0).clamp(0.0, 1.0)
}

/// The matrix as sixteen floats, column after column.
fn columns(m: &Mat4) -> impl Iterator<Item = f32> + '_ {
    m.cols.iter().flatten().copied()
}

/// The inverse transpose of the 3x3 part, which keeps normals perpendicular under uneven scale.
fn normal_matrix(model: &Mat4) -> Option<Mat4> {
    let mut linear = *model;
    linear.cols[3] = [0.0, 0.0, 0.0, 1.0];
    let inverse = linear.inverse()?;
    let mut out = Mat4::IDENTITY;
    for (c, col) in out.cols.iter_mut().enumerate() {
        for (r, v) in col.iter_mut().enumerate() {
            *v = inverse
                .cols
                .get(r)
                .and_then(|x| x.get(c))
                .copied()
                .unwrap_or(0.0);
        }
    }
    Some(out)
}

/// The frame's uniform, or `None` when the scene has no camera that can see.
fn frame_uniform(
    scene: &Scene3d,
    rig: &Rig,
    probes: &[Placed],
    (aspect, coarse): (f32, u32),
) -> Option<Vec<f32>> {
    let Some(camera) = &scene.camera else {
        return None;
    };
    let (Some(lens), Some(view)) = (camera.lens(aspect), camera.inside()) else {
        return None;
    };
    let eye = lens.eye;
    let mut out: Vec<f32> = columns(&view).collect();
    out.extend([lens.across, lens.up, lens.slope, lens.bend]);
    let env = &scene.environment;
    out.extend([eye.x, eye.y, eye.z, unit(env.sky_light)]);
    let a = scene.ambient;
    out.extend([
        finite(a.r, 0.0),
        finite(a.g, 0.0),
        finite(a.b, 0.0),
        f32::from(u8::from(env.sky.is_some())),
    ]);
    out.extend([
        rig.lights.len() as f32,
        finite(env.exposure, 0.0).max(0.0),
        f32::from(env.tonemap.number()),
        f32::from(u8::from(scene.panorama.is_some())),
    ]);
    let rgb = |c: Color| [unit(c.r), unit(c.g), unit(c.b)];
    let [r, g, b] = env.fog.map_or([0.0; 3], |f| rgb(f.color));
    let density = env.fog.map_or(0.0, |f| finite(f.density, 0.0).max(0.0));
    out.extend([r, g, b, density]);
    let sky = env.sky.map_or([[0.0; 3]; 3], |s| {
        [rgb(s.top), rgb(s.horizon), rgb(s.ground)]
    });
    let mirror = env.reflections.map_or([0.0; 2], |m| {
        [finite(m.reach, 0.0).max(0.0), finite(m.thickness, 0.0)]
    });
    let [far_reach, thickness] = mirror;
    let beside = [
        thickness,
        probes.len().min(MAX_PROBES) as f32,
        if lens.flat {
            1.0 + finite(lens.drawn_back, 0.0)
        } else {
            0.0
        },
    ];
    out.extend(
        sky.iter()
            .zip(beside)
            .flat_map(|([r, g, b], w)| [*r, *g, *b, w]),
    );
    let contact = env.contact.map_or([0.0; 2], |c| {
        [
            finite(c.radius, 0.0).max(0.0),
            finite(c.strength, 0.0).max(0.0),
        ]
    });
    let [reach, strength] = contact;
    let [right, up, middle] = camera.sky_axes(aspect);
    for (v, w) in [(right, reach), (up, strength), (middle, far_reach)] {
        out.extend([v.x, v.y, v.z, w]);
    }
    let start = out.len();
    out.extend(rig.views.iter().take(MAX_SHADOW_VIEWS).flat_map(columns));
    out.resize(start + MAX_SHADOW_VIEWS * 16, 0.0);
    out.extend(rig.lights.iter().take(MAX_LIGHTS).flat_map(light_floats));
    out.resize(
        start + MAX_SHADOW_VIEWS * 16 + MAX_LIGHTS * LIGHT_FLOATS,
        0.0,
    );
    out.extend(probes.iter().take(MAX_PROBES).flat_map(probe_floats));
    let thrown = FRAME_FLOATS - MIST_FLOATS;
    out.resize(thrown - MAX_PROJECTORS * PROJECTOR_FLOATS, 0.0);
    let cell = slide_cell(&rig.slides);
    out.extend(rig.projectors.iter().take(MAX_PROJECTORS).flat_map(|p| {
        let (left, top) = slide_corner(p.slide, cell);
        let (across, down) = rig.slides.get(p.slide).map_or((1, 1), |s| s.size());
        [
            p.right.x,
            p.right.y,
            p.right.z,
            p.spread,
            p.up.x,
            p.up.y,
            p.up.z,
            0.0,
            left as f32,
            top as f32,
            across as f32,
            down as f32,
        ]
    }));
    out.resize(thrown, 0.0);
    out.extend(mist_floats(rig, coarse));
    out.resize(FRAME_FLOATS, 0.0);
    Some(out)
}

/// Each thrown picture has a square as wide as the largest of them.
fn slide_cell(slides: &[Arc<Slide>]) -> usize {
    let side = |s: &Arc<Slide>| s.size().0.max(s.size().1);
    slides.iter().map(side).max().unwrap_or(1)
}

/// The left and top of the square of picture `i`.
fn slide_corner(i: usize, cell: usize) -> (usize, usize) {
    (i / SLIDES_DOWN * cell, i % SLIDES_DOWN * cell)
}

/// The decals and where their pictures are, as the shader's `Decals`.
fn decal_floats(rig: &Rig) -> Vec<f32> {
    let count = rig.decals.len().min(MAX_DECALS);
    let mut out = vec![count as f32, 0.0, 0.0, 0.0];
    for d in rig.decals.iter().take(MAX_DECALS) {
        let [a, b, c, t] = d.to_box.cols;
        for ((a, b), (c, t)) in a.iter().zip(b).zip(c.iter().zip(t)).take(3) {
            out.extend([*a, b, *c, t]);
        }
        out.extend(d.tint);
        let [upper, lower] = d.fade;
        out.extend([upper, lower, d.facing, d.left]);
        out.extend(d.pictures.map(|p| p.map_or(-1.0, |p| p as f32)));
        out.extend([d.mix, d.glow, d.layers as f32, 0.0]);
    }
    out.resize(4 + MAX_DECALS * DECAL_FLOATS, 0.0);
    let cell = slide_cell(&rig.slides);
    for (i, slide) in rig.slides.iter().take(MAX_LAID).enumerate() {
        let (left, top) = slide_corner(i, cell);
        let (across, down) = slide.size();
        out.extend([left, top, across, down].map(|v| v as f32));
    }
    out.resize(DECALS_FLOATS, 0.0);
    out
}

/// One probe as the shader's `Probe`.
fn probe_floats(p: &Placed) -> [f32; PROBE_FLOATS] {
    let [a, b, c, d] = p.to_box.cols;
    let (from, half) = (p.from, p.half);
    let boxed = f32::from(u8::from(p.boxed));
    [
        a[0], b[0], c[0], d[0], //
        a[1], b[1], c[1], d[1], //
        a[2], b[2], c[2], d[2], //
        from.x, from.y, from.z, boxed, //
        half.x, half.y, half.z, p.blend,
    ]
}

/// One light as the shader's `Light`.
fn light_floats(l: &RigLight) -> [f32; LIGHT_FLOATS] {
    let (v, c, a) = (l.vector, l.radiance, l.axis);
    let view = l.view.map_or(-1.0, |view| view as f32);
    let up = l.upward;
    let (edge, rim) = if l.kind == 3 {
        (up.x, up.y)
    } else {
        (l.cos_angle, l.angle_attenuation)
    };
    let views = match (l.kind, l.cube) {
        (0, _) => l.cascades as f32,
        (_, true) => 6.0,
        _ => 1.0,
    };
    [
        v.x,
        v.y,
        v.z,
        // Both fit a number of 24 bits.
        (l.kind + 4 * (l.layers & ALL_LAYERS)) as f32,
        c.x,
        c.y,
        c.z,
        l.inv_range,
        a.x,
        a.y,
        a.z,
        edge,
        l.attenuation,
        rim,
        view,
        views + 16.0 * (l.shine * 1000.0).round(),
        l.texel,
        l.blur as f32 + 16.0 * (l.darkness * 1000.0).round(),
        l.projector.map_or(0.0, |p| p as f32 + 1.0) + 32.0 * (l.mist.min(16.0) * 1000.0).round(),
        up.z,
    ]
}

/// Layers for the depth pictures of `views` shadow views. In a browser one layer makes a plain
/// picture and any number of sixes the sides of boxes, and neither can be read as a list of them.
fn layers_for(views: usize) -> usize {
    let count = views.max(2);
    count + usize::from(count.is_multiple_of(6))
}

#[cfg(test)]
#[test]
fn shadows_are_never_taken_for_a_plain_picture_or_the_sides_of_a_box() {
    for views in 0..=MAX_SHADOW_VIEWS {
        let layers = layers_for(views);
        assert!(
            layers >= views && layers > 1 && !layers.is_multiple_of(6),
            "{views}"
        );
    }
}

/// What the card is told of one object, or `None` when its transform flattens it or is not a number.
fn object_floats(object: &Object) -> Option<Vec<f32>> {
    let normal = normal_matrix(&object.world)?;
    let mut out: Vec<f32> = columns(&object.world)
        .chain(columns(&normal).take(12))
        .collect();
    if !out.iter().all(|v| v.is_finite()) {
        return None;
    }
    // The free place beside the normal's first column.
    if let Some(soft) = out.get_mut(19) {
        *soft = if object.skin.over {
            0.0
        } else {
            finite(object.skin.soft, 0.0).max(0.0)
        };
    }
    // And beside the second.
    if let Some(layers) = out.get_mut(23) {
        *layers = (object.showing.layers & ALL_LAYERS) as f32;
    }
    let m = &object.material;
    out.extend([
        unit(m.albedo.r),
        unit(m.albedo.g),
        unit(m.albedo.b),
        finite(m.albedo.a, 1.0),
    ]);
    let flags = u32::from(object.skin.texture.is_some())
        + 2 * u32::from(object.skin.double_sided)
        + 4 * u32::from(m.unlit)
        + 8 * u32::from(object.skin.normal.is_some())
        + 16 * u32::from(object.skin.glow.is_some())
        + 32 * u32::from(object.skin.metal_rough.is_some())
        + match object.skin.blend {
            Blend::Opaque => 0,
            Blend::Mix => 64,
            Blend::Add => 64 + 128,
        }
        + 256 * u32::from(object.skin.over);
    out.extend([
        finite(m.metallic, 0.0).clamp(0.0, 1.0),
        finite(m.roughness, 1.0).clamp(0.04, 1.0),
        object.skin.cutoff.map_or(-1.0, |c| finite(c, 0.5).max(0.0)),
        flags as f32,
    ]);
    out.extend([
        finite(m.emission.r, 0.0).max(0.0),
        finite(m.emission.g, 0.0).max(0.0),
        finite(m.emission.b, 0.0).max(0.0),
        object
            .skin
            .normal
            .as_ref()
            .map_or(0.0, |(_, s)| finite(*s, 1.0)),
    ]);
    Some(out)
}

/// What objects must share to be drawn in one go: their mesh, pictures and paint, by their
/// addresses, and how they go over what is behind them.
type BatchKey = ([usize; 6], Blend);

fn batch_key(object: &Object) -> BatchKey {
    let of = |map: Option<&Arc<Texture>>| map.map_or(0, |t| Arc::as_ptr(t) as usize);
    let skin = &object.skin;
    let key = [
        Arc::as_ptr(&object.mesh) as usize,
        of(skin.texture.as_ref()),
        of(skin.normal.as_ref().map(|(map, _)| map)),
        of(skin.glow.as_ref()),
        of(skin.metal_rough.as_ref()),
        skin.coat.as_ref().map_or(0, |c| Arc::as_ptr(c) as usize),
    ];
    (key, skin.blend)
}

/// What the card needs to lay a paint on a surface.
struct Laid {
    group: wgpu::BindGroup,
    slopes: wgpu::Buffer,
    /// A pipeline for each part of the picture it is in.
    parts: Vec<(Part, wgpu::RenderPipeline)>,
    /// Whether it takes things out of the boxes around them, nobody knows how far.
    moves: bool,
}

/// Objects the card draws in one go.
struct Batch {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    group: wgpu::BindGroup,
    coat: Option<Laid>,
    blend: Blend,
    /// Where its objects begin among those of the picture.
    first: u32,
    /// The box around each of its objects, and who takes them into account.
    objects: Vec<([Vec3; 8], Showing)>,
}

/// Draws one triangle over all of a picture, on top of what it has or instead of it.
fn lay(
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::RenderPipeline,
    group: &wgpu::BindGroup,
    (view, over): (&wgpu::TextureView, bool),
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("orbe 3d mist"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: if over {
                    wgpu::LoadOp::Load
                } else {
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                },
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.draw(0..3, 0..1);
}

/// A pass and the pipeline it has, which is slow to set again.
struct Pass<'p> {
    pass: wgpu::RenderPass<'p>,
    now: Option<wgpu::RenderPipeline>,
}

impl Batch {
    /// Its pipeline for one part of the picture.
    fn pipeline<'p>(&'p self, all: &'p Pipelines, part: Part) -> Option<&'p wgpu::RenderPipeline> {
        let Some(coat) = &self.coat else {
            return Some(all.of(part));
        };
        let own = coat.parts.iter().find(|(p, _)| *p == part);
        own.map(|(_, pipeline)| pipeline)
    }

    /// Draws the objects that `view` can see and `wanted` picks, each run of them at once.
    fn draw(
        &self,
        Pass { pass, now }: &mut Pass<'_>,
        pipeline: Option<&wgpu::RenderPipeline>,
        view: Option<&Mat4>,
        wanted: impl Fn(&Showing) -> bool,
    ) {
        let Some(pipeline) = pipeline else {
            return;
        };
        let view = view.filter(|_| !self.coat.as_ref().is_some_and(|c| c.moves));
        let mut ready = false;
        let mut at = self.first;
        let seen = |(corners, showing): &([Vec3; 8], Showing)| {
            wanted(showing) && !view.is_some_and(|view| out_of_sight(view, corners))
        };
        for run in self.objects.chunk_by(|a, b| seen(a) == seen(b)) {
            let from = at;
            at += run.len() as u32;
            if !run.first().is_some_and(seen) {
                continue;
            }
            if !ready {
                if now.as_ref() != Some(pipeline) {
                    pass.set_pipeline(pipeline);
                    *now = Some(pipeline.clone());
                }
                if let Some(coat) = &self.coat {
                    pass.set_bind_group(2, &coat.group, &[]);
                    pass.set_vertex_buffer(2, coat.slopes.slice(..));
                }
                pass.set_bind_group(1, &self.group, &[]);
                pass.set_vertex_buffer(0, self.vertices.slice(..));
                pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
                ready = true;
            }
            pass.draw_indexed(0..self.count, 0, from..at);
        }
    }
}

impl Gpu {
    fn buffer(&self, label: &str, usage: wgpu::BufferUsages, data: &[u8]) -> wgpu::Buffer {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: data.len() as u64,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&buffer, 0, data);
        buffer
    }

    /// The mesh's buffers, uploaded the first time it is drawn.
    fn mesh<'c>(&self, cache: &'c mut Cache, mesh: &Arc<Mesh>) -> &'c MeshBuffers {
        let frame = cache.frame;
        let entry = cache
            .meshes
            .entry(Arc::as_ptr(mesh) as usize)
            .or_insert_with(|| {
                let uvs = mesh.uvs();
                let data: Vec<f32> = mesh
                    .positions()
                    .iter()
                    .zip(mesh.normals())
                    .enumerate()
                    .flat_map(|(i, (p, n))| {
                        let uv = uvs.get(i).copied().unwrap_or([0.0, 0.0]);
                        [p.x, p.y, p.z, n.x, n.y, n.z, uv[0], uv[1]]
                    })
                    .collect();
                let indices: Vec<u8> = mesh
                    .indices()
                    .iter()
                    .flat_map(|i| i.to_le_bytes())
                    .collect();
                MeshBuffers {
                    _source: Arc::clone(mesh),
                    vertices: self.buffer(
                        "orbe 3d vertices",
                        wgpu::BufferUsages::VERTEX,
                        &bytes(&data),
                    ),
                    indices: self.buffer("orbe 3d indices", wgpu::BufferUsages::INDEX, &indices),
                    count: mesh.indices().len() as u32,
                    slopes: None,
                    frame,
                }
            });
        entry.frame = frame;
        entry
    }

    /// The buffer that says how the picture coordinates of a mesh change.
    fn slopes(&self, cache: &mut Cache, mesh: &Arc<Mesh>) -> wgpu::Buffer {
        let key = Arc::as_ptr(mesh) as usize;
        self.mesh(cache, mesh);
        let kept = cache.meshes.get_mut(&key).map(|m| &mut m.slopes);
        let make = || {
            let floats = bytes(&slope_floats(mesh));
            self.buffer("orbe 3d slopes", wgpu::BufferUsages::VERTEX, &floats)
        };
        match kept {
            Some(kept) => kept.get_or_insert_with(make).clone(),
            None => make(),
        }
    }

    /// All a painted surface needs, with a pipeline for each of `parts`.
    fn laid(
        &self,
        cache: &mut Cache,
        (coat, mesh): (&Coat, &Arc<Mesh>),
        clock: [f32; 3],
        parts: &[Part],
    ) -> Result<Laid, GpuError> {
        let uniform = self.buffer(
            "orbe 3d paint",
            wgpu::BufferUsages::UNIFORM,
            &bytes(&coat_floats(coat, clock)),
        );
        let mut views = Vec::with_capacity(coat.pictures.len());
        for picture in &coat.pictures {
            views.push(self.picture(cache, picture.as_ref())?);
        }
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }];
        entries.extend(
            (1..)
                .zip(&views)
                .map(|(binding, view)| wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(view),
                }),
        );
        let layouts = &self.space.layouts;
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("orbe 3d paint"),
            layout: &layouts.coat,
            entries: &entries,
        });
        let frame = cache.frame;
        let paints = &mut cache.paints;
        let ready = parts.iter().filter_map(|&part| {
            let made = paints.pipeline(&self.device, layouts, (&coat.paint, part), frame);
            Some((part, made?))
        });
        Ok(Laid {
            parts: ready.collect(),
            group,
            slopes: self.slopes(cache, mesh),
            moves: coat.moves() && !coat.reach.is_finite(),
        })
    }

    /// The picture on the card; a white one for surfaces without.
    fn picture(
        &self,
        cache: &mut Cache,
        texture: Option<&Arc<Texture>>,
    ) -> Result<wgpu::TextureView, GpuError> {
        let frame = cache.frame;
        let key = texture.map_or(0, |t| Arc::as_ptr(t) as usize);
        if let Some(found) = cache.pictures.get_mut(&key) {
            found.frame = frame;
            return Ok(found.view.clone());
        }
        let max_side = self.device.limits().max_texture_dimension_2d;
        let view = match texture {
            Some(t) => self.upload_fine(t, max_side)?,
            None => {
                let white = Texture::from_rgba8(1, 1, &[255; 4])?;
                self.upload_fine(&white, max_side)?
            }
        };
        cache.pictures.insert(
            key,
            Picture {
                _source: texture.cloned(),
                view: view.clone(),
                frame,
            },
        );
        Ok(view)
    }

    /// The layers the lights draw into, kept while the scene needs as many. A scene without
    /// shadows gets a single dot, which the shader never reads.
    fn shadow_maps(&self, cache: &mut Cache, views: usize) -> ShadowMaps {
        let size = if views == 0 { 1 } else { SHADOW_SIZE };
        let count = layers_for(views);
        if let Some(maps) = &cache.shadows {
            if maps.size == size && maps.layers.len() == count {
                return maps.clone();
            }
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("orbe 3d shadows"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: count as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let layers = (0..count as u32)
            .map(|layer| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..wgpu::TextureViewDescriptor::default()
                })
            })
            .collect();
        let all = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..wgpu::TextureViewDescriptor::default()
        });
        let maps = ShadowMaps { size, layers, all };
        cache.shadows = Some(maps.clone());
        maps
    }

    /// The tables of the sky's light, worked out again only when the sky changes. A scene without
    /// a sky gets the white dot, which the shader never reads.
    fn sky_light(&self, cache: &mut Cache, scene: &Scene3d) -> Result<wgpu::TextureView, GpuError> {
        let Some(sky) = scene.environment.sky else {
            return self.picture(cache, None);
        };
        let energy = finite(scene.environment.sky_energy, 0.0);
        let same = |a: &Option<Arc<Texture>>| match (a, &scene.panorama) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if let Some(tables) = &cache.sky {
            if tables.sky == sky && tables.energy == energy && same(&tables.panorama) {
                return Ok(tables.view.clone());
            }
        }
        let light = SkyLight::new(&sky, scene.panorama.as_deref(), energy);
        let floats: Vec<f32> = light
            .texels()
            .iter()
            .flat_map(|[r, g, b]| [*r, *g, *b, 1.0])
            .collect();
        let view = self.floats(
            "orbe 3d sky light",
            (SKY_COLUMNS, SKY_ROWS * (SKY_LEVELS + 1)),
            &floats,
        );
        cache.sky = Some(SkyTables {
            sky,
            energy,
            panorama: scene.panorama.clone(),
            view: view.clone(),
        });
        Ok(view)
    }

    /// A picture of four numbers a dot.
    fn floats(&self, label: &str, (across, down): (usize, usize), of: &[f32]) -> wgpu::TextureView {
        let size = wgpu::Extent3d {
            width: across as u32,
            height: down as u32,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            texture.as_image_copy(),
            &bytes(of),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.width * 16),
                rows_per_image: Some(size.height),
            },
            size,
        );
        texture.create_view(&wgpu::TextureViewDescriptor::default())
    }

    /// What the probes saw, put together again only when one of them has looked. A scene without
    /// probes gets the white dot, which the shader never reads.
    fn probe_light(
        &self,
        cache: &mut Cache,
        probes: &[Placed],
    ) -> Result<wgpu::TextureView, GpuError> {
        if probes.is_empty() {
            cache.probes = None;
            return self.picture(cache, None);
        }
        let probes = probes.get(..MAX_PROBES).unwrap_or(probes);
        if let Some(kept) = &cache.probes {
            let same = |(a, b): (&Arc<ProbeLight>, &Placed)| Arc::ptr_eq(a, &b.light);
            if kept.lights.len() == probes.len() && kept.lights.iter().zip(probes).all(same) {
                return Ok(kept.view.clone());
            }
        }
        let own = PROBE_COLUMNS + SKY_COLUMNS;
        let across = own * probes.len().div_ceil(PROBES_DOWN);
        let down = PROBE_ROWS * probes.len().min(PROBES_DOWN);
        let mut floats = vec![0.0; across * down * 4];
        let mut lay = |left: usize, top: usize, columns: usize, table: &[[f32; 3]]| {
            for (row, colours) in table.chunks(columns).enumerate() {
                let from = ((top + row) * across + left) * 4;
                let to = floats.get_mut(from..).unwrap_or(&mut []);
                for (to, colour) in to.as_chunks_mut::<4>().0.iter_mut().zip(colours) {
                    let [r, g, b] = *colour;
                    *to = [r, g, b, 1.0];
                }
            }
        };
        for (i, probe) in probes.iter().enumerate() {
            let (left, top) = (i / PROBES_DOWN * own, i % PROBES_DOWN * PROBE_ROWS);
            lay(left, top, PROBE_COLUMNS, probe.light.sharp());
            let blurred = probe.light.blurred().texels();
            lay(left + PROBE_COLUMNS, top, SKY_COLUMNS, blurred);
        }
        let view = self.floats("orbe 3d probes", (across, down), &floats);
        cache.probes = Some(ProbePicture {
            lights: probes.iter().map(|p| Arc::clone(&p.light)).collect(),
            view: view.clone(),
        });
        Ok(view)
    }

    /// The pictures the lights throw and the decals lay, put together again only when they are others.
    fn slides(
        &self,
        cache: &mut Cache,
        slides: &[Arc<Slide>],
    ) -> Result<wgpu::TextureView, GpuError> {
        if slides.is_empty() {
            cache.slides = None;
            return self.picture(cache, None);
        }
        if let Some(kept) = &cache.slides {
            let same = |(a, b): (&Arc<Slide>, &Arc<Slide>)| Arc::ptr_eq(a, b);
            if kept.slides.len() == slides.len() && kept.slides.iter().zip(slides).all(same) {
                return Ok(kept.view.clone());
            }
        }
        let cell = slide_cell(slides);
        let across = cell * slides.len().div_ceil(SLIDES_DOWN);
        let down = cell * slides.len().min(SLIDES_DOWN);
        let mut dots = vec![0u8; across * down * 4];
        for (i, slide) in slides.iter().enumerate() {
            let (left, top) = slide_corner(i, cell);
            for (y, row) in slide.colours().chunks(slide.size().0.max(1)).enumerate() {
                let from = ((top + y) * across + left) * 4;
                let to = dots.get_mut(from..).unwrap_or(&mut []);
                for (to, [r, g, b, a]) in to.as_chunks_mut::<4>().0.iter_mut().zip(row) {
                    let clear = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
                    *to = [srgb_byte(*r), srgb_byte(*g), srgb_byte(*b), clear];
                }
            }
        }
        let size = wgpu::Extent3d {
            width: across as u32,
            height: down as u32,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("orbe 3d thrown pictures"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            texture.as_image_copy(),
            &dots,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.width * 4),
                rows_per_image: Some(size.height),
            },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        cache.slides = Some(SlidePicture {
            slides: slides.to_vec(),
            view: view.clone(),
        });
        Ok(view)
    }

    /// Draws `scene` into a new `width` x `height` image on a background of `clear`, as
    /// [`orbe_render3d::render3d`] does.
    pub fn render3d(
        &self,
        scene: &Scene3d,
        width: u32,
        height: u32,
        clear: Color,
    ) -> Result<Image, GpuError> {
        let drawn = self.guarded(|| self.draw3d(scene, width, height, clear))?;
        let image = self.read_back(drawn)?;
        Ok(finish(image, &scene.environment, clear))
    }

    pub(crate) fn draw3d(
        &self,
        scene: &Scene3d,
        width: u32,
        height: u32,
        clear: Color,
    ) -> Result<Drawn, GpuError> {
        check_size(width, height)?;
        let device = &self.device;
        let max_side = device.limits().max_texture_dimension_2d;
        if width > max_side || height > max_side {
            return Err(GpuError::Image(RenderError::TooLarge));
        }
        // The same rule as the processor's renderer for when to draw at twice the size.
        let twice = self.smooth
            && u64::from(width) * u64::from(height) * 4 <= MAX_PIXELS / 4
            && width.max(height) * 2 <= max_side;
        let samples = if twice { 2 } else { 1 };
        let target = |w: u32, h: u32, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("orbe 3d target"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let drawn_usage = wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC;
        let color = target(width * samples, height * samples, COLOR_FORMAT, drawn_usage);
        let depth = target(
            width * samples,
            height * samples,
            DEPTH_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());

        let aspect = width as f32 / height as f32;
        let rig = rig(scene, aspect);
        let probes = placed(scene);
        // The fog is looked through in a smaller picture.
        let coarse = 2 * samples;
        let frame = frame_uniform(scene, &rig, &probes, (aspect, coarse));
        let mist = (rig.mist.is_some() && frame.is_some()).then(|| self.space.mist(device));
        let foggy = mist.is_some();
        let rig_views = if frame.is_some() {
            rig.views.as_slice()
        } else {
            &[]
        };
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.frame = cache.frame.wrapping_add(1);
        let mut draws: Vec<Batch> = Vec::new();
        let maps = self.shadow_maps(&mut cache, rig_views.len());
        let panorama = self.picture(&mut cache, scene.panorama.as_ref())?;
        let sky_light = self.sky_light(&mut cache, scene)?;
        let probe_light = self.probe_light(&mut cache, &probes)?;
        let slides = self.slides(&mut cache, &rig.slides)?;
        // The depth of the picture itself, which contact shadows are found from and soft surfaces
        // fade by.
        let to_clip = scene
            .camera
            .as_ref()
            .and_then(|c| view_projection(c, aspect));
        let soft = |o: &Object| o.skin.soft > 0.0 && o.skin.see_through();
        let mirrors = frame.is_some() && scene.environment.reflections.is_some();
        let measured = |o: &Object| {
            let coat = o.skin.coat.as_ref();
            coat.is_some_and(|coat| coat.measures_behind())
        };
        let wanted = mirrors
            || foggy
            || scene.environment.contact.is_some()
            || scene.objects.iter().any(|o| soft(o) || measured(o));
        let contact = to_clip.filter(|_| frame.is_some() && wanted);
        let (w, h) = contact.map_or((1, 1), |_| (width * samples, height * samples));
        let seen = target(
            w,
            h,
            DEPTH_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let seen = seen.create_view(&wgpu::TextureViewDescriptor::default());
        // The light of what is reflected, drawn before the picture itself.
        let (w, h) = if mirrors { (w, h) } else { (1, 1) };
        let plain = target(w, h, COLOR_FORMAT, drawn_usage);
        let nothing = target(1, 1, COLOR_FORMAT, drawn_usage);
        let [plain, nothing] =
            [plain, nothing].map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()));
        // What is behind the see-through things, when a paint looks at it.
        let looks = frame.is_some()
            && (scene.objects.iter())
                .any(|o| o.skin.coat.as_ref().is_some_and(|coat| coat.sees_behind()));
        let behind = looks.then(|| {
            let usage = drawn_usage | wgpu::TextureUsages::COPY_DST;
            target(width, height, COLOR_FORMAT, usage)
        });
        let behind_view = behind.as_ref().map_or_else(
            || nothing.clone(),
            |t| t.create_view(&wgpu::TextureViewDescriptor::default()),
        );
        // The fog as it is looked through, and evened out.
        let [hazy, even] = [(); 2].map(|()| {
            let (w, h) = (width * samples, height * samples);
            let small = |v: u32| if foggy { v.div_ceil(coarse) } else { 1 };
            target(small(w), small(h), COLOR_FORMAT, drawn_usage)
                .create_view(&wgpu::TextureViewDescriptor::default())
        });
        let frame_groups = frame.map(|floats| {
            let uniform = self.buffer(
                "orbe 3d frame",
                wgpu::BufferUsages::UNIFORM,
                &bytes(&floats),
            );
            let laid = self.buffer(
                "orbe 3d decals",
                wgpu::BufferUsages::UNIFORM,
                &bytes(&decal_floats(&rig)),
            );
            let seen_by = [
                (&plain, &nothing),
                (&nothing, &nothing),
                (&plain, &behind_view),
                (&nothing, &hazy),
                (&nothing, &even),
            ];
            seen_by.map(|(plain, behind)| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("orbe 3d frame"),
                    layout: &self.space.layouts.frame,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: uniform.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&maps.all),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&panorama),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(&sky_light),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::TextureView(&seen),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: wgpu::BindingResource::TextureView(plain),
                        },
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: wgpu::BindingResource::TextureView(&probe_light),
                        },
                        wgpu::BindGroupEntry {
                            binding: 7,
                            resource: wgpu::BindingResource::TextureView(&slides),
                        },
                        wgpu::BindGroupEntry {
                            binding: 8,
                            resource: wgpu::BindingResource::Sampler(&self.space.exact),
                        },
                        wgpu::BindGroupEntry {
                            binding: 9,
                            resource: wgpu::BindingResource::TextureView(behind),
                        },
                        wgpu::BindGroupEntry {
                            binding: 10,
                            resource: laid.as_entire_binding(),
                        },
                    ],
                })
            })
        });
        let mut each: Vec<Vec<f32>> = Vec::new();
        if frame_groups.is_some() {
            let mut known: HashMap<BatchKey, usize> = HashMap::new();
            let order = drawing_order(scene);
            for object in order.iter().filter_map(|&i| scene.objects.get(i)) {
                let Some(floats) = object_floats(object) else {
                    continue;
                };
                debug_assert_eq!(floats.len(), OBJECT_FLOATS);
                let (key, skin) = (batch_key(object), &object.skin);
                // See-through things keep their order, so only neighbours go together.
                let last = draws.len().wrapping_sub(1);
                let found = known
                    .get(&key)
                    .copied()
                    .filter(|&i| skin.blend == Blend::Opaque || i == last);
                let batch = match found.and_then(|i| draws.get_mut(i)) {
                    Some(batch) => batch,
                    None => {
                        let normal = skin.normal.as_ref().map(|(map, _)| map);
                        let maps = [
                            skin.texture.as_ref(),
                            normal,
                            skin.glow.as_ref(),
                            skin.metal_rough.as_ref(),
                        ];
                        let mut views = Vec::with_capacity(maps.len());
                        for map in maps {
                            views.push(self.picture(&mut cache, map)?);
                        }
                        let entries: Vec<_> = (0..)
                            .zip(&views)
                            .map(|(binding, view)| wgpu::BindGroupEntry {
                                binding,
                                resource: wgpu::BindingResource::TextureView(view),
                            })
                            .chain([wgpu::BindGroupEntry {
                                binding: 4,
                                resource: wgpu::BindingResource::Sampler(&self.space.fine),
                            }])
                            .collect();
                        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("orbe 3d object"),
                            layout: &self.space.layouts.object,
                            entries: &entries,
                        });
                        let coat = match &skin.coat {
                            Some(coat) => {
                                let mut parts = vec![Part::of(skin.blend, foggy)];
                                let solid = skin.blend == Blend::Opaque;
                                if !rig_views.is_empty() && skin.blend != Blend::Add {
                                    parts.push(Part::Shadow);
                                }
                                if contact.is_some() && solid {
                                    parts.push(Part::Own);
                                }
                                if mirrors && solid {
                                    parts.push(Part::Bare);
                                }
                                let of = (&**coat, &object.mesh);
                                let clock = [scene.time, width as f32, samples as f32];
                                Some(self.laid(&mut cache, of, clock, &parts)?)
                            }
                            None => None,
                        };
                        let mesh = self.mesh(&mut cache, &object.mesh);
                        known.insert(key, draws.len());
                        each.push(Vec::new());
                        draws.push(Batch {
                            vertices: mesh.vertices.clone(),
                            indices: mesh.indices.clone(),
                            count: mesh.count,
                            group,
                            coat,
                            blend: skin.blend,
                            first: 0,
                            objects: Vec::new(),
                        });
                        let Some(batch) = draws.last_mut() else {
                            continue;
                        };
                        batch
                    }
                };
                batch
                    .objects
                    .push((object.reached_corners(), object.showing));
                if let Some(all) = each.get_mut(found.unwrap_or(last.wrapping_add(1))) {
                    all.extend(floats);
                }
            }
        }
        // Every object of the picture, batch after batch.
        let mut first = 0;
        for batch in &mut draws {
            batch.first = first;
            first += batch.objects.len() as u32;
        }
        let each: Vec<f32> = each.into_iter().flatten().collect();
        let each = (!each.is_empty())
            .then(|| self.buffer("orbe 3d objects", wgpu::BufferUsages::VERTEX, &bytes(&each)));
        // What this picture did not use leaves the card.
        let now = cache.frame;
        cache.meshes.retain(|_, m| m.frame == now);
        cache.pictures.retain(|_, p| p.frame == now);
        cache.paints.tidy(now);
        drop(cache);

        let clear = scene
            .environment
            .background
            .map_or(clear, |c| Color::new(c.r, c.g, c.b, 1.0));
        let alpha = unit(clear.a);
        let premul = |v: f32| f64::from(unit(v) * alpha);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let sees = scene.camera.map_or(ALL_LAYERS, |c| c.layers);
        let own = contact.as_ref().map(|view| ((view, &sees), &seen));
        let lit = rig_views.iter().zip(&rig.casters).zip(&maps.layers);
        for ((view, &layers), layer) in lit.chain(own) {
            let floats: Vec<f32> = columns(view).collect();
            let uniform = self.buffer(
                "orbe 3d light view",
                wgpu::BufferUsages::UNIFORM,
                &bytes(&floats),
            );
            let light = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("orbe 3d light view"),
                layout: &self.space.layouts.view,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                }],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("orbe 3d shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: layer,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let own = std::ptr::eq(layer, &seen);
            let part = if own { Part::Own } else { Part::Shadow };
            pass.set_bind_group(0, &light, &[]);
            let Some(each) = &each else { continue };
            pass.set_vertex_buffer(1, each.slice(..));
            let mut pass = Pass { pass, now: None };
            for batch in &draws {
                // See-through things darken no corners, and what adds light throws no shadow.
                let blend = batch.blend;
                if blend != Blend::Add && (blend == Blend::Opaque || !own) {
                    batch.draw(
                        &mut pass,
                        batch.pipeline(&self.space, part),
                        Some(view),
                        |o| {
                            if own {
                                o.seen_by(layers)
                            } else {
                                o.shades(layers)
                            }
                        },
                    );
                }
            }
        }
        if let (true, Some([_, group, ..]), Some(each)) = (mirrors, &frame_groups, &each) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("orbe 3d bare"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &plain,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, group, &[]);
            pass.set_vertex_buffer(1, each.slice(..));
            let mut pass = Pass { pass, now: None };
            for batch in draws.iter().filter(|b| b.blend == Blend::Opaque) {
                let pipeline = batch.pipeline(&self.space, Part::Bare);
                batch.draw(&mut pass, pipeline, to_clip.as_ref(), |o| o.seen_by(sees));
            }
        }
        // What sees behind it, or wears the fog before it, is drawn once the solid things are, so
        // the work is cut there.
        let solid = draws.partition_point(|b| b.blend == Blend::Opaque);
        let halved = looks || foggy;
        let (first, last) = draws.split_at(if halved { solid } else { draws.len() });
        let background = wgpu::Color {
            r: premul(clear.r),
            g: premul(clear.g),
            b: premul(clear.b),
            a: f64::from(alpha),
        };
        for (batches, again) in [(first, false), (last, true)] {
            if again {
                if let (Some(mist), Some([bare, .., hazy_group, even_group])) =
                    (mist, &frame_groups)
                {
                    lay(&mut encoder, &mist.small, bare, (&hazy, false));
                    lay(&mut encoder, &mist.even, hazy_group, (&even, false));
                    lay(&mut encoder, &mist.laid, even_group, (&color_view, true));
                }
                if batches.is_empty() {
                    break;
                }
                match &behind {
                    Some(_) if twice => self.halve(&mut encoder, &color_view, &behind_view),
                    Some(behind) => {
                        let (from, to) = (color.as_image_copy(), behind.as_image_copy());
                        encoder.copy_texture_to_texture(from, to, color.size());
                    }
                    None => {}
                }
            }
            let (load, load_depth) = if again {
                (wgpu::LoadOp::Load, wgpu::LoadOp::Load)
            } else {
                (wgpu::LoadOp::Clear(background), wgpu::LoadOp::Clear(1.0))
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("orbe 3d"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: load_depth,
                        store: if halved && !again {
                            wgpu::StoreOp::Store
                        } else {
                            wgpu::StoreOp::Discard
                        },
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some([frame_group, _, seeing, ..]) = &frame_groups {
                let frame_group = if again { seeing } else { frame_group };
                if scene.environment.sky.is_some() && !again {
                    pass.set_pipeline(&self.space.sky);
                    pass.set_bind_group(0, frame_group, &[]);
                    pass.draw(0..3, 0..1);
                }
                if let Some(each) = &each {
                    pass.set_bind_group(0, frame_group, &[]);
                    pass.set_vertex_buffer(1, each.slice(..));
                }
                let mut pass = Pass { pass, now: None };
                for batch in batches {
                    let pipeline = batch.pipeline(&self.space, Part::of(batch.blend, foggy));
                    batch.draw(&mut pass, pipeline, to_clip.as_ref(), |o| o.seen_by(sees));
                }
            }
        }
        if !twice {
            return Ok(Drawn {
                encoder,
                texture: color,
            });
        }
        let resolved = target(width, height, COLOR_FORMAT, drawn_usage);
        let resolved_view = resolved.create_view(&wgpu::TextureViewDescriptor::default());
        self.halve(&mut encoder, &color_view, &resolved_view);
        Ok(Drawn {
            encoder,
            texture: resolved,
        })
    }

    /// Draws a picture at half its size, each dot the mean of four.
    fn halve(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        from: &wgpu::TextureView,
        to: &wgpu::TextureView,
    ) {
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("orbe 3d resolve"),
            layout: &self.space.resolve.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(from),
            }],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("orbe 3d resolve"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: to,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.space.resolve);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}
