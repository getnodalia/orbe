// SPDX-License-Identifier: MIT
//! Paints of the game over what is drawn in the plane, as `orbe_render`'s `Worn` says they look.
//! The corners come already moved.

use crate::coat::coat_floats;
use crate::flat::{attribute, over, pipeline, Pictures, Recipe};
use crate::{Gpu, GpuError, SAMPLES};
use orbe_paint::{Paint, GROUP};
use orbe_render::{Coat, CoatVertex, Filter};
use std::sync::Arc;

const SHADER: &str = r#"
// WebGL takes uniforms in blocks of 16 bytes.
struct Frame { size: vec2<f32>, spare: vec2<f32> };
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var light_map: texture_2d<f32>;
@group(0) @binding(2) var behind_map: texture_2d<f32>;
@group(1) @binding(0) var tex: texture_2d<f32>;

struct VertexIn {
    @location(0) position: vec2<f32>,
    @location(1) own: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) place: vec2<f32>,
    @location(4) world: vec2<f32>,
    @location(5) origin: vec2<f32>,
    @location(6) uv: vec2<f32>,
    @location(7) slope: vec4<f32>,
    @location(8) shown: vec4<f32>,
    @location(9) pixel: vec2<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) own: vec2<f32>,
    @location(1) @interpolate(flat) color: vec4<f32>,
    // Where it is in its node, then in the world.
    @location(2) at: vec4<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) @interpolate(flat) slope: vec4<f32>,
    @location(5) @interpolate(flat) shown: vec4<f32>,
    // Where its node is, then how much of uv a pixel takes.
    @location(6) @interpolate(flat) node: vec4<f32>,
};

fn light_at(pixel: vec2<f32>) -> vec3<f32> {
    let last = vec2<i32>(textureDimensions(light_map)) - vec2<i32>(1, 1);
    return max(textureLoad(light_map, min(vec2<i32>(pixel), last), 0).rgb, vec3<f32>(0.0));
}

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip = vec4<f32>(v.position.x / frame.size.x * 2.0 - 1.0, 1.0 - v.position.y / frame.size.y * 2.0, 0.0, 1.0);
    out.own = v.own;
    out.color = v.color;
    out.at = vec4<f32>(v.place, v.world);
    out.uv = v.uv;
    out.slope = v.slope;
    out.shown = v.shown;
    out.node = vec4<f32>(v.origin, v.pixel);
    return out;
}

fn texel(map: texture_2d<f32>, p: vec2<i32>, dims: vec2<i32>) -> vec4<f32> {
    return textureLoad(map, clamp(p, vec2<i32>(0, 0), dims - vec2<i32>(1, 1)), 0);
}

// The colour at a place given in pixels.
fn smooth_at(map: texture_2d<f32>, f: vec2<f32>, dims: vec2<i32>) -> vec4<f32> {
    let g = f - vec2<f32>(0.5, 0.5);
    let base = floor(g);
    let w = g - base;
    let p = vec2<i32>(base);
    let top = mix(texel(map, p, dims), texel(map, p + vec2<i32>(1, 0), dims), w.x);
    let low = texel(map, p + vec2<i32>(0, 1), dims);
    let bottom = mix(low, texel(map, p + vec2<i32>(1, 1), dims), w.x);
    return mix(top, bottom, w.y);
}

// The pictures of a paint repeat.
fn sample(map: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    let dims = vec2<i32>(textureDimensions(map));
    return smooth_at(map, fract(uv) * vec2<f32>(dims), dims);
}

fn sample_seen(map: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> { return sample(map, uv); }

// What was drawn before, at a place of the screen.
fn coat_behind(at: vec2<f32>) -> vec3<f32> {
    let dims = vec2<i32>(textureDimensions(behind_map));
    let f = clamp(at, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0)) * vec2<f32>(dims);
    return smooth_at(behind_map, f, dims).rgb;
}

// Everything drawn flat is at one place.
fn coat_gap(at: vec2<f32>) -> f32 { return 10000.0; }

// What is under the paint, there.
var<private> coat_here: VertexOut;

fn under(at: vec2<f32>) -> vec4<f32> {
    let dims = vec2<i32>(textureDimensions(tex));
    let held = clamp(at, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    let f = select(held, fract(at), TILED) * vec2<f32>(dims);
    var t: vec4<f32>;
    if (SMOOTH) { t = smooth_at(tex, f, dims); } else { t = texel(tex, vec2<i32>(floor(f)), dims); }
    return vec4<f32>(t.rgb * coat_here.color.rgb, t.a);
}

fn coat_own(uv: vec2<f32>) -> vec4<f32> {
    let off = uv - coat_here.uv;
    let at = coat_here.own + coat_here.slope.xy * off.x + coat_here.slope.zw * off.y;
    let shown = coat_here.shown;
    if (any(at < shown.xy) || any(at > shown.zw)) { return vec4<f32>(0.0, 0.0, 0.0, 0.0); }
    return under(at);
}

@fragment
fn fs_main(v: VertexOut) -> @location(0) vec4<f32> {
    coat_here = v;
    coat_pixel = v.node.zw;
    coat_screen = v.clip.xy / frame.size;
    coat_screen_size = frame.size;
    let own = under(v.own);
    let up = vec3<f32>(0.0, 0.0, 1.0);
    let look = coat_look(CoatIn(v.uv, vec3<f32>(v.at.xy, 0.0), vec3<f32>(v.at.zw, 0.0),
        vec3<f32>(v.node.xy, 0.0), up, up, own.rgb, own.a, 0.0, 1.0, vec3<f32>(0.0, 0.0, 0.0), 0.0));
    let shone = max(look.color * light_at(v.clip.xy) + look.glow, vec3<f32>(0.0, 0.0, 0.0));
    return vec4<f32>(shone, clamp(look.alpha, 0.0, 1.0) * v.color.a);
}
"#;

fn source(paint: &Paint, filter: Filter) -> String {
    let (smooth, tiled) = (filter.is_smooth(), filter.is_tiled());
    let smooth = format!("\nconst SMOOTH: bool = {smooth};\nconst TILED: bool = {tiled};\n");
    [GROUP, &smooth, paint.wgsl(), SHADER].concat()
}

/// The shaders of `paint`, for the tests.
#[cfg(test)]
pub(crate) fn sources(paint: &Paint) -> [String; 2] {
    [Filter::Nearest, Filter::Linear].map(|filter| source(paint, filter))
}

/// The pipeline of one paint over pictures sampled one way.
struct Painted {
    paint: Arc<Paint>,
    filter: Filter,
    pipeline: wgpu::RenderPipeline,
    frame: u64,
}

/// Those that are ready.
#[derive(Default)]
pub(crate) struct Paints {
    all: Vec<Painted>,
}

/// Pictures for which a paint that is not seen keeps its pipelines, which are slow to make.
const KEEP: u64 = 900;

impl Paints {
    /// Lets go of those that have not been used for a while.
    pub(crate) fn tidy(&mut self, frame: u64) {
        self.all.retain(|p| frame.wrapping_sub(p.frame) < KEEP);
    }
}

/// The corners of a painted item as the shader takes them.
pub(crate) fn corner_floats(v: &CoatVertex) -> impl Iterator<Item = f32> {
    v.position
        .into_iter()
        .chain(v.own)
        .chain(v.color)
        .chain(v.place)
        .chain(v.world)
        .chain(v.origin)
        .chain(v.uv)
        .chain(v.slope)
        .chain(v.shown)
        .chain(v.pixel)
}

impl Gpu {
    /// The pipeline that draws with a paint, made the first time.
    pub(crate) fn flat_paint(
        &self,
        pictures: &mut Pictures,
        paint: &Arc<Paint>,
        filter: Filter,
    ) -> wgpu::RenderPipeline {
        let frame = pictures.frame;
        let all = &mut pictures.paints.all;
        let known = |p: &&mut Painted| {
            p.filter == filter && (Arc::ptr_eq(&p.paint, paint) || p.paint == *paint)
        };
        if let Some(ready) = all.iter_mut().find(known) {
            ready.frame = frame;
            return ready.pipeline.clone();
        }
        let module = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("orbe 2d paint"),
                source: wgpu::ShaderSource::Wgsl(source(paint, filter).into()),
            });
        use wgpu::VertexFormat::{Float32x2, Float32x4};
        let kinds = [
            Float32x2, Float32x2, Float32x4, Float32x2, Float32x2, Float32x2, Float32x2, Float32x4,
            Float32x4, Float32x2,
        ];
        let mut offset = 0;
        let attributes: Vec<_> = (0..)
            .zip(kinds)
            .map(|(place, kind)| {
                let made = attribute(kind, offset, place);
                offset += kind.size();
                made
            })
            .collect();
        let layouts = [
            Some(&self.flat.frame_layout),
            Some(&self.flat.texture_layout),
            Some(&self.space.layouts.flat_coat),
        ];
        let made = pipeline(
            &self.device,
            Recipe {
                label: "orbe 2d paint",
                module: &module,
                entry: "fs_main",
                groups: &layouts,
                vertices: Some((offset, &attributes)),
                blend: over(),
                count: SAMPLES,
            },
        );
        all.push(Painted {
            paint: Arc::clone(paint),
            filter,
            pipeline: made.clone(),
            frame,
        });
        made
    }

    /// What a paint is told and its pictures.
    pub(crate) fn flat_coat(
        &self,
        pictures: &mut Pictures,
        coat: &Coat,
        time: f32,
    ) -> Result<wgpu::BindGroup, GpuError> {
        let mut data = Vec::new();
        for v in coat_floats(coat, [time, 0.0, 0.0]) {
            data.extend_from_slice(&v.to_le_bytes());
        }
        let uniform = self.filled("orbe 2d paint", &data, wgpu::BufferUsages::UNIFORM);
        let mut views = Vec::with_capacity(coat.pictures.len());
        for picture in &coat.pictures {
            views.push(self.held(pictures, picture.as_ref())?.view.clone());
        }
        let pictured = (1..)
            .zip(&views)
            .map(|(binding, view)| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            });
        let told = wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        };
        let entries: Vec<_> = std::iter::once(told).chain(pictured).collect();
        Ok(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("orbe 2d paint"),
            layout: &self.space.layouts.flat_coat,
            entries: &entries,
        }))
    }
}
