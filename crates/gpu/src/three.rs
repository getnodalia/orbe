// SPDX-License-Identifier: MIT
//! The 3D pass: the scene [`orbe_render3d::render3d`] draws, on the graphics card.
//!
//! The shader is a port of the CPU rasteriser's shading and picture sampling. The scene is drawn
//! at twice the size and averaged, as the CPU does, so both agree to rounding except where a
//! triangle's edge falls exactly on a sample. Meshes and pictures stay on the card between
//! frames.

use crate::{Gpu, GpuError, COLOR_FORMAT};
use orbe_math::{Color, Mat4, Vec3};
use orbe_render::{check_size, Image, RenderError, Texture, MAX_PIXELS};
use orbe_render3d::{finish, rig, Mesh, Object, RigLight, Scene3d};
use orbe_render3d::{MAX_LIGHTS, MAX_SHADOW_VIEWS, SHADOW_SIZE};
use std::collections::HashMap;
use std::sync::{Arc, PoisonError};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Bytes of one vertex: position, normal and picture coordinates.
const STRIDE: u64 = 32;
/// Floats one light takes in the frame's uniform.
const LIGHT_FLOATS: usize = 20;
/// Floats in the frame's uniform: view matrix, projection, eye, ambient, count, fog, sky, the
/// camera's axes, the shadow views and the lights.
const FRAME_FLOATS: usize = 16 + 4 * 11 + MAX_SHADOW_VIEWS * 16 + MAX_LIGHTS * LIGHT_FLOATS;
/// Floats in one object's uniform: two matrices, colour and settings.
const OBJECT_FLOATS: usize = 16 + 16 + 4 + 4 + 4;

/// What the scene's and the shadows' shaders know of one object.
const OBJECT_SHADER: &str = r#"
struct Object {
    model: mat4x4<f32>,
    normal: mat4x4<f32>,
    albedo: vec4<f32>,
    // metallic, roughness, cutoff (negative for none), flags: 1 textured, 2 double sided, 4 unlit,
    // 8 has a normal map, 16 has a glow picture,
    // 32 has a roughness and metal map
    surface: vec4<f32>,
    // The light the surface gives off; w: how strongly the normal map tilts.
    emission: vec4<f32>,
};
@group(1) @binding(0) var<uniform> object: Object;
@group(1) @binding(1) var picture: texture_2d<f32>;
@group(1) @binding(2) var normals: texture_2d<f32>;
@group(1) @binding(3) var glow: texture_2d<f32>;
@group(1) @binding(4) var metal_rough: texture_2d<f32>;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

fn texel(map: texture_2d<f32>, p: vec2<i32>, dims: vec2<i32>) -> vec4<f32> {
    return textureLoad(map, clamp(p, vec2<i32>(0, 0), dims - vec2<i32>(1, 1)), 0);
}

fn sample(map: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    let dims = vec2<i32>(textureDimensions(map));
    let g = fract(uv) * vec2<f32>(dims) - vec2<f32>(0.5, 0.5);
    let base = floor(g);
    let w = g - base;
    let p = vec2<i32>(base);
    let top = mix(texel(map, p, dims), texel(map, p + vec2<i32>(1, 0), dims), w.x);
    let low = texel(map, p + vec2<i32>(0, 1), dims);
    let bottom = mix(low, texel(map, p + vec2<i32>(1, 1), dims), w.x);
    return mix(top, bottom, w.y);
}
"#;

/// Writes the depth a light sees.
const SHADOW_SHADER: &str = r#"
@group(0) @binding(0) var<uniform> light: mat4x4<f32>;

struct ShadowOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(v: VertexIn) -> ShadowOut {
    var out: ShadowOut;
    out.clip = light * (object.model * vec4<f32>(v.position, 1.0));
    out.uv = v.uv;
    return out;
}

// Holes cut out of a picture let the light through.
@fragment
fn fs_main(v: ShadowOut) {
    if (object.surface.z < 0.0) { return; }
    var alpha = object.albedo.a;
    if ((u32(object.surface.w) & 1u) != 0u) { alpha = alpha * sample(picture, v.uv).a; }
    if (alpha < object.surface.z) { discard; }
}
"#;

const SHADER: &str = r#"
struct Light {
    // The way to a sun or the light's place, and its kind: 0 sun, 1 bulb, 2 spotlight.
    vector: vec4<f32>,
    // Colour times energy, and one over the range.
    radiance: vec4<f32>,
    // A spotlight's axis and the cosine of its half angle.
    axis: vec4<f32>,
    // Fade with distance, fade to the rim, first shadow view (negative for none), six views.
    fade: vec4<f32>,
    // The width of a shadow texel: x + y * distance.
    texel: vec4<f32>,
};
struct Frame {
    view: mat4x4<f32>,
    projection: vec4<f32>,
    eye: vec4<f32>,
    ambient: vec4<f32>,
    // Lights, exposure, tone curve.
    count: vec4<f32>,
    // Colour and density; no density is no fog.
    fog: vec4<f32>,
    sky_top: vec4<f32>,
    sky_horizon: vec4<f32>,
    sky_ground: vec4<f32>,
    // The camera's right, up and forward, each scaled to reach the edge of the picture.
    right: vec4<f32>,
    up: vec4<f32>,
    forward: vec4<f32>,
    shadows: array<mat4x4<f32>, 16>,
    lights: array<Light, 128>,
};
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var shadow_maps: texture_depth_2d_array;

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    let world = object.model * vec4<f32>(v.position, 1.0);
    let view = frame.view * world;
    let p = frame.projection;
    out.clip = vec4<f32>(p.x * view.x, p.y * view.y, p.z * view.z + p.w, -view.z);
    out.world = world.xyz;
    out.normal = (object.normal * vec4<f32>(v.normal, 0.0)).xyz;
    out.uv = v.uv;
    return out;
}

// How much of a light gets past what is in its way, from the depth it saw.
fn visible(i: u32, position: vec3<f32>, normal: vec3<f32>, towards: vec3<f32>, distance: f32) -> f32 {
    let first = frame.lights[i].fade.z;
    if (first < 0.0) { return 1.0; }
    let width = frame.lights[i].texel.x + frame.lights[i].texel.y * distance;
    let p = position + normal * (width * 1.5) + towards * width;
    var side = 0;
    if (frame.lights[i].fade.w > 0.0) {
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
    let dims = vec2<i32>(textureDimensions(shadow_maps));
    let size = f32(dims.x);
    let s = (ndc.x * 0.5 + 0.5) * size - 0.5;
    let t = (0.5 - ndc.y * 0.5) * size - 0.5;
    if (!(s >= -1.0 && s <= size && t >= -1.0 && t <= size)) { return 1.0; }
    let base = vec2<f32>(floor(s), floor(t));
    let f = vec2<f32>(s, t) - base;
    var wx = array<f32, 4>(1.0 - f.x, 1.0, 1.0, f.x);
    var wy = array<f32, 4>(1.0 - f.y, 1.0, 1.0, f.y);
    var lit = 0.0;
    for (var y = 0; y < 4; y = y + 1) {
        for (var x = 0; x < 4; x = x + 1) {
            let at = clamp(vec2<i32>(base) + vec2<i32>(x - 1, y - 1), vec2<i32>(0, 0), dims - vec2<i32>(1, 1));
            if (ndc.z <= textureLoad(shadow_maps, at, layer, 0)) {
                lit = lit + wx[x] * wy[y];
            }
        }
    }
    return lit / 9.0;
}

const PI: f32 = 3.14159265358979;

// The colour thickened by the fog between it and the eye.
fn fogged(rgb: vec3<f32>, position: vec3<f32>) -> vec3<f32> {
    let part = 1.0 - exp(-frame.fog.w * length(position - frame.eye.xyz));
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

@fragment
fn fs_main(v: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // Read before anything can be discarded, as they compare neighbouring pixels.
    let dp1 = dpdx(v.world);
    let dp2 = dpdy(v.world);
    let duv1 = dpdx(v.uv);
    let duv2 = dpdy(v.uv);
    let flags = u32(object.surface.w);
    if (!front && (flags & 2u) == 0u) { discard; }
    var albedo = object.albedo.rgb;
    var alpha = object.albedo.a;
    if ((flags & 1u) != 0u) {
        let t = sample(picture, v.uv);
        albedo = albedo * t.rgb;
        alpha = alpha * t.a;
    }
    if (object.surface.z >= 0.0 && alpha < object.surface.z) { discard; }
    if ((flags & 4u) != 0u) {
        let plain = clamp(albedo, vec3<f32>(0.0), vec3<f32>(1.0));
        return vec4<f32>(fogged(plain, v.world), 1.0);
    }
    var n = v.normal;
    if (!front) { n = -n; }
    let length_squared = dot(n, n);
    if (!(length_squared > 0.0)) { return vec4<f32>(0.0, 0.0, 0.0, 1.0); }
    n = n / sqrt(length_squared);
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
    let to_eye = frame.eye.xyz - v.world;
    var view = n;
    if (dot(to_eye, to_eye) > 0.0) { view = normalize(to_eye); }
    var metallic = object.surface.x;
    var roughness = object.surface.y;
    if ((flags & 32u) != 0u) {
        let t = sample(metal_rough, v.uv);
        metallic = metallic * t.b;
        roughness = max(roughness * t.g, 0.04);
    }
    let a = roughness * roughness;
    let a2 = a * a;
    let k = (roughness + 1.0) * (roughness + 1.0) / 8.0;
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let diffuse_color = albedo * (1.0 - metallic);
    let n_dot_v = max(dot(n, view), 1e-4);
    var out = diffuse_color * frame.ambient.rgb;
    let count = u32(frame.count.x);
    for (var i = 0u; i < count; i = i + 1u) {
        let kind = frame.lights[i].vector.w;
        var l = frame.lights[i].vector.xyz;
        var part = 1.0;
        var distance = 0.0;
        if (kind > 0.0) {
            let offset = l - v.world;
            distance = length(offset);
            if (!(distance > 1e-6)) { continue; }
            l = offset / distance;
            let near = distance * frame.lights[i].radiance.w;
            let window = max(1.0 - near * near * near * near, 0.0);
            part = window * window * pow(max(distance, 1e-4), -frame.lights[i].fade.x);
            if (kind > 1.5) {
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
        let seen = visible(i, v.world, n, l, distance);
        out = out + (diffuse + specular) * frame.lights[i].radiance.rgb * (part * seen * n_dot_l);
    }
    var light = object.emission.rgb;
    if ((flags & 16u) != 0u) { light = light * sample(glow, v.uv).rgb; }
    out = tonemap(max((out + light) * frame.count.y, vec3<f32>(0.0)));
    return vec4<f32>(fogged(clamp(out, vec3<f32>(0.0), vec3<f32>(1.0)), v.world), 1.0);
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
    // count.w: a picture of the sky is bound.
    if (frame.count.w > 0.5 && dot(towards, towards) > 0.0) {
        let d = normalize(towards);
        let u = 0.5 + atan2(d.x, -d.z) / (2.0 * PI);
        let down = acos(clamp(d.y, -1.0, 1.0)) / PI;
        let seen = sample(picture, vec2<f32>(u, clamp(down, 0.0, 0.99999)));
        return vec4<f32>(clamp(seen.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }
    var up = 0.0;
    if (dot(towards, towards) > 0.0) { up = normalize(towards).y; }
    var other = frame.sky_top.rgb;
    if (up < 0.0) { other = frame.sky_ground.rgb; }
    let rgb = mix(frame.sky_horizon.rgb, other, sqrt(clamp(abs(up), 0.0, 1.0)));
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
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
    frame: u64,
}

/// The depth maps the lights draw into: one layer for each view.
#[derive(Clone)]
struct ShadowMaps {
    size: u32,
    layers: Vec<wgpu::TextureView>,
    all: wgpu::TextureView,
}

pub(crate) struct Pipelines {
    scene: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    resolve: wgpu::RenderPipeline,
    frame_layout: wgpu::BindGroupLayout,
    object_layout: wgpu::BindGroupLayout,
    view_layout: wgpu::BindGroupLayout,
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
    pub(crate) fn new(device: &wgpu::Device) -> Pipelines {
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
                        wgpu::TextureSampleType::Depth,
                        wgpu::TextureViewDimension::D2Array,
                    ),
                ),
            ],
        );
        let object_layout = group(
            "orbe 3d object",
            &[
                entry(0, both, uniform),
                entry(
                    1,
                    wgpu::ShaderStages::FRAGMENT,
                    texture(
                        wgpu::TextureSampleType::Float { filterable: false },
                        wgpu::TextureViewDimension::D2,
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
            ],
        );
        let view_layout = group(
            "orbe 3d light view",
            &[entry(0, wgpu::ShaderStages::VERTEX, uniform)],
        );
        let layout = |first: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("orbe 3d"),
                bind_group_layouts: &[Some(first), Some(&object_layout)],
                immediate_size: 0,
            })
        };
        let attr = |format, offset, shader_location| wgpu::VertexAttribute {
            format,
            offset,
            shader_location,
        };
        use wgpu::VertexFormat::{Float32x2, Float32x3};
        let attributes = [
            attr(Float32x3, 0, 0),
            attr(Float32x3, 12, 1),
            attr(Float32x2, 24, 2),
        ];
        let target = [Some(wgpu::ColorTargetState {
            format: COLOR_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let drawing = |label, first, module: &wgpu::ShaderModule, targets| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout(first)),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: STRIDE,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &attributes,
                    })],
                },
                // Back faces are dropped in the shader, so one pipeline serves both kinds.
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let scene = drawing("orbe 3d", &frame_layout, &module, &target);
        let shadow = drawing("orbe 3d shadow", &view_layout, &shadow_module, &[]);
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
            layout: Some(&layout(&frame_layout)),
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
            sky,
            shadow,
            resolve,
            frame_layout,
            object_layout,
            view_layout,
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
    lights: &[RigLight],
    views: &[Mat4],
    aspect: f32,
) -> Option<Vec<f32>> {
    let Some(camera) = &scene.camera else {
        return None;
    };
    let ok = camera.fov_y.is_finite()
        && camera.fov_y > 0.0
        && camera.fov_y < std::f32::consts::PI
        && camera.near.is_finite()
        && camera.near > 0.0
        && camera.far.is_finite()
        && camera.far > camera.near;
    let (true, Some(view)) = (ok, camera.world.inverse()) else {
        return None;
    };
    let focal = 1.0 / (camera.fov_y / 2.0).tan();
    let (near, far) = (camera.near, camera.far);
    let eye = camera.world.transform_point(Vec3::ZERO);
    let mut out: Vec<f32> = columns(&view).collect();
    out.extend([
        focal / aspect,
        focal,
        far / (near - far),
        near * far / (near - far),
    ]);
    out.extend([eye.x, eye.y, eye.z, 0.0]);
    let a = scene.ambient;
    out.extend([finite(a.r, 0.0), finite(a.g, 0.0), finite(a.b, 0.0), 0.0]);
    let env = &scene.environment;
    out.extend([
        lights.len() as f32,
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
    out.extend(sky.iter().flat_map(|[r, g, b]| [*r, *g, *b, 0.0]));
    let axis = |v: Vec3| camera.world.transform_point(v) - eye;
    for v in [
        axis(Vec3::X) * (aspect / focal),
        axis(Vec3::Y) * (1.0 / focal),
        axis(-Vec3::Z),
    ] {
        out.extend([v.x, v.y, v.z, 0.0]);
    }
    let start = out.len();
    out.extend(views.iter().take(MAX_SHADOW_VIEWS).flat_map(columns));
    out.resize(start + MAX_SHADOW_VIEWS * 16, 0.0);
    out.extend(lights.iter().take(MAX_LIGHTS).flat_map(light_floats));
    out.resize(FRAME_FLOATS, 0.0);
    Some(out)
}

/// One light as the shader's `Light`.
fn light_floats(l: &RigLight) -> [f32; LIGHT_FLOATS] {
    let (v, c, a) = (l.vector, l.radiance, l.axis);
    let view = l.view.map_or(-1.0, |view| view as f32);
    let cube = if l.cube { 1.0 } else { 0.0 };
    [
        v.x,
        v.y,
        v.z,
        l.kind as f32,
        c.x,
        c.y,
        c.z,
        l.inv_range,
        a.x,
        a.y,
        a.z,
        l.cos_angle,
        l.attenuation,
        l.angle_attenuation,
        view,
        cube,
        l.texel[0],
        l.texel[1],
        0.0,
        0.0,
    ]
}

/// One object's uniform, or `None` when its transform flattens it or is not a number.
fn object_uniform(object: &Object) -> Option<Vec<f32>> {
    let normal = normal_matrix(&object.world)?;
    let mut out: Vec<f32> = columns(&object.world).chain(columns(&normal)).collect();
    if !out.iter().all(|v| v.is_finite()) {
        return None;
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
        + 32 * u32::from(object.skin.metal_rough.is_some());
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
                    frame,
                }
            });
        entry.frame = frame;
        entry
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
            Some(t) => self.upload(t, max_side)?,
            None => {
                let white = Texture::from_rgba8(1, 1, &[255; 4])?;
                self.upload(&white, max_side)?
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
        let count = views.max(1);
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

    /// Draws `scene` into a new `width` x `height` image on a background of `clear`, as
    /// [`orbe_render3d::render3d`] does.
    pub fn render3d(
        &self,
        scene: &Scene3d,
        width: u32,
        height: u32,
        clear: Color,
    ) -> Result<Image, GpuError> {
        check_size(width, height)?;
        // A device that refuses something must not take the program with it.
        let invalid = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let memory = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let drawn = self.draw3d(scene, width, height, clear);
        let failed = [
            pollster::block_on(memory.pop()),
            pollster::block_on(invalid.pop()),
        ];
        if let Some(error) = failed.into_iter().flatten().next() {
            *self.cache.lock().unwrap_or_else(PoisonError::into_inner) = Cache::default();
            return Err(GpuError::Device(error.to_string()));
        }
        drawn.map(|image| finish(image, &scene.environment, clear))
    }

    fn draw3d(
        &self,
        scene: &Scene3d,
        width: u32,
        height: u32,
        clear: Color,
    ) -> Result<Image, GpuError> {
        let device = &self.device;
        let max_side = device.limits().max_texture_dimension_2d;
        if width > max_side || height > max_side {
            return Err(GpuError::Image(RenderError::TooLarge));
        }
        // The same rule as the processor's renderer for when to draw at twice the size.
        let twice = u64::from(width) * u64::from(height) * 4 <= MAX_PIXELS / 4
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
            | if twice {
                wgpu::TextureUsages::TEXTURE_BINDING
            } else {
                wgpu::TextureUsages::COPY_SRC
            };
        let color = target(width * samples, height * samples, COLOR_FORMAT, drawn_usage);
        let depth = target(
            width * samples,
            height * samples,
            DEPTH_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());

        let rig = rig(scene);
        let frame = frame_uniform(scene, &rig.lights, &rig.views, width as f32 / height as f32);
        let views = if frame.is_some() {
            rig.views.as_slice()
        } else {
            &[]
        };
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.frame = cache.frame.wrapping_add(1);
        let mut draws = Vec::new();
        let maps = self.shadow_maps(&mut cache, views.len());
        let frame_group = frame.map(|floats| {
            let uniform = self.buffer(
                "orbe 3d frame",
                wgpu::BufferUsages::UNIFORM,
                &bytes(&floats),
            );
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("orbe 3d frame"),
                layout: &self.space.frame_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&maps.all),
                    },
                ],
            })
        });
        if frame_group.is_some() {
            for object in &scene.objects {
                let Some(floats) = object_uniform(object) else {
                    continue;
                };
                debug_assert_eq!(floats.len(), OBJECT_FLOATS);
                let view = self.picture(&mut cache, object.skin.texture.as_ref())?;
                let normal = object.skin.normal.as_ref().map(|(map, _)| map);
                let normal = self.picture(&mut cache, normal)?;
                let glow = self.picture(&mut cache, object.skin.glow.as_ref())?;
                let metal_rough = self.picture(&mut cache, object.skin.metal_rough.as_ref())?;
                let uniform = self.buffer(
                    "orbe 3d object",
                    wgpu::BufferUsages::UNIFORM,
                    &bytes(&floats),
                );
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("orbe 3d object"),
                    layout: &self.space.object_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: uniform.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&normal),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(&glow),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::TextureView(&metal_rough),
                        },
                    ],
                });
                let mesh = self.mesh(&mut cache, &object.mesh);
                draws.push((
                    mesh.vertices.clone(),
                    mesh.indices.clone(),
                    mesh.count,
                    group,
                ));
            }
        }
        let sky_group = if frame_group.is_some() && scene.environment.sky.is_some() {
            let panorama = self.picture(&mut cache, scene.panorama.as_ref())?;
            let white = self.picture(&mut cache, None)?;
            let uniform = self.buffer(
                "orbe 3d sky",
                wgpu::BufferUsages::UNIFORM,
                &bytes(&[0.0; OBJECT_FLOATS]),
            );
            let view = |binding, view| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            };
            Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("orbe 3d sky"),
                layout: &self.space.object_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    view(1, &panorama),
                    view(2, &white),
                    view(3, &white),
                    view(4, &white),
                ],
            }))
        } else {
            None
        };
        // What this picture did not use leaves the card.
        let now = cache.frame;
        cache.meshes.retain(|_, m| m.frame == now);
        cache.pictures.retain(|_, p| p.frame == now);
        drop(cache);

        let clear = scene
            .environment
            .background
            .map_or(clear, |c| Color::new(c.r, c.g, c.b, 1.0));
        let alpha = unit(clear.a);
        let premul = |v: f32| f64::from(unit(v) * alpha);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        for (view, layer) in views.iter().zip(&maps.layers) {
            let floats: Vec<f32> = columns(view).collect();
            let uniform = self.buffer(
                "orbe 3d light view",
                wgpu::BufferUsages::UNIFORM,
                &bytes(&floats),
            );
            let light = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("orbe 3d light view"),
                layout: &self.space.view_layout,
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
            pass.set_pipeline(&self.space.shadow);
            pass.set_bind_group(0, &light, &[]);
            for (vertices, indices, count, group) in &draws {
                pass.set_bind_group(1, group, &[]);
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..*count, 0, 0..1);
            }
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("orbe 3d"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: premul(clear.r),
                            g: premul(clear.g),
                            b: premul(clear.b),
                            a: f64::from(alpha),
                        }),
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
            if let Some(frame_group) = &frame_group {
                if let Some(sky_group) = &sky_group {
                    pass.set_pipeline(&self.space.sky);
                    pass.set_bind_group(0, frame_group, &[]);
                    pass.set_bind_group(1, sky_group, &[]);
                    pass.draw(0..3, 0..1);
                }
                pass.set_pipeline(&self.space.scene);
                pass.set_bind_group(0, frame_group, &[]);
                for (vertices, indices, count, group) in &draws {
                    pass.set_bind_group(1, group, &[]);
                    pass.set_vertex_buffer(0, vertices.slice(..));
                    pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..*count, 0, 0..1);
                }
            }
        }
        if !twice {
            return self.read_back(encoder, &color, width, height);
        }
        let resolved = target(
            width,
            height,
            COLOR_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let resolved_view = resolved.create_view(&wgpu::TextureViewDescriptor::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("orbe 3d resolve"),
            layout: &self.space.resolve.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&color_view),
            }],
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("orbe 3d resolve"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &resolved_view,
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
        self.read_back(encoder, &resolved, width, height)
    }
}
