// SPDX-License-Identifier: MIT
//! Flat scenes on the graphics card: shapes, sprites and the lights that shine on them.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, PoisonError};

use orbe_math::{Color, Vec2};
use orbe_render::{
    build_batches, check_size, Batch, Camera, DrawList, Filter, Image, Light, Lighting,
    RenderError, TexVertex, Texture, Vertex, View, MAX_LOOKS, MAX_WALLS,
};

use crate::flat_coat::{corner_floats, Paints};
use crate::{Drawn, Gpu, GpuError, COLOR_FORMAT, MAX_VERTICES, SAMPLES};

/// Pictures drawn without a texture before it leaves the card. A label that changes often makes a
/// new texture each time, and a sprite that blinks should not be sent again.
const KEEP: u64 = 120;

/// Draws flat shapes, multiplied with the light that reaches each pixel. A scene without lights
/// has a map of one white dot.
const SHADER: &str = r#"
// WebGL takes uniforms in blocks of 16 bytes.
struct Frame { size: vec2<f32>, spare: vec2<f32> };
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var light_map: texture_2d<f32>;

struct VertexIn {
    @location(0) position: vec2<f32>,
    @location(1) color: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

fn light_at(pixel: vec2<f32>) -> vec3<f32> {
    let last = vec2<i32>(textureDimensions(light_map)) - vec2<i32>(1, 1);
    return max(textureLoad(light_map, min(vec2<i32>(pixel), last), 0).rgb, vec3<f32>(0.0));
}

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip = vec4<f32>(v.position.x / frame.size.x * 2.0 - 1.0, 1.0 - v.position.y / frame.size.y * 2.0, 0.0, 1.0);
    out.color = v.color;
    return out;
}

@fragment
fn fs_main(v: VertexOut) -> @location(0) vec4<f32> {
    return vec4<f32>(v.color.rgb * light_at(v.clip.xy), v.color.a);
}
"#;

/// Draws sprites: the texel is fetched with `textureLoad` and filtered here, so the result follows
/// the CPU rasteriser's sampling exactly and needs no float32 filtering support from the device.
const TEXTURED_SHADER: &str = r#"
// WebGL takes uniforms in blocks of 16 bytes.
struct Frame { size: vec2<f32>, spare: vec2<f32> };
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var light_map: texture_2d<f32>;
@group(1) @binding(0) var tex: texture_2d<f32>;

struct VertexIn {
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

fn light_at(pixel: vec2<f32>) -> vec3<f32> {
    let last = vec2<i32>(textureDimensions(light_map)) - vec2<i32>(1, 1);
    return max(textureLoad(light_map, min(vec2<i32>(pixel), last), 0).rgb, vec3<f32>(0.0));
}

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip = vec4<f32>(v.position.x / frame.size.x * 2.0 - 1.0, 1.0 - v.position.y / frame.size.y * 2.0, 0.0, 1.0);
    out.uv = v.uv;
    out.color = v.color;
    return out;
}

fn texel(p: vec2<i32>, dims: vec2<i32>, tiled: bool) -> vec4<f32> {
    let held = clamp(p, vec2<i32>(0, 0), dims - vec2<i32>(1, 1));
    return textureLoad(tex, select(held, ((p % dims) + dims) % dims, tiled), 0);
}

// Where in the texture, in its texels.
fn place(uv: vec2<f32>, dims: vec2<i32>, tiled: bool) -> vec2<f32> {
    let held = clamp(uv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    return select(held, fract(uv), tiled) * vec2<f32>(dims);
}

fn crisp(v: VertexOut, tiled: bool) -> vec4<f32> {
    let dims = vec2<i32>(textureDimensions(tex));
    let t = texel(vec2<i32>(floor(place(v.uv, dims, tiled))), dims, tiled);
    return vec4<f32>(t.rgb * v.color.rgb * light_at(v.clip.xy), t.a * v.color.a);
}

fn blended(v: VertexOut, tiled: bool) -> vec4<f32> {
    let dims = vec2<i32>(textureDimensions(tex));
    let g = place(v.uv, dims, tiled) - vec2<f32>(0.5, 0.5);
    let base = floor(g);
    let w = g - base;
    let p = vec2<i32>(base);
    let top = mix(texel(p, dims, tiled), texel(p + vec2<i32>(1, 0), dims, tiled), w.x);
    let low = texel(p + vec2<i32>(0, 1), dims, tiled);
    let bottom = mix(low, texel(p + vec2<i32>(1, 1), dims, tiled), w.x);
    let t = mix(top, bottom, w.y);
    return vec4<f32>(t.rgb * v.color.rgb * light_at(v.clip.xy), t.a * v.color.a);
}

@fragment
fn fs_nearest(v: VertexOut) -> @location(0) vec4<f32> { return crisp(v, false); }

@fragment
fn fs_linear(v: VertexOut) -> @location(0) vec4<f32> { return blended(v, false); }

@fragment
fn fs_tiled_nearest(v: VertexOut) -> @location(0) vec4<f32> { return crisp(v, true); }

@fragment
fn fs_tiled_linear(v: VertexOut) -> @location(0) vec4<f32> { return blended(v, true); }
"#;

/// Adds one light to the light map, as `Lighting::map` does: one triangle over the whole picture,
/// cut to where the light reaches.
const LIGHT_SHADER: &str = r#"
struct Lamp {
    // Half the picture, then the zoom of the camera.
    view: vec4<f32>,
    // The middle of the view in the world, then half of what the light covers.
    centre: vec4<f32>,
    // From world points to the light's own.
    axes: vec4<f32>,
    // Where the world's origin is, then the cosine and the sine of the camera's turn.
    origin: vec4<f32>,
    // Colour, then 1 when a picture shapes it.
    color: vec4<f32>,
    // Where shadows are cast from, then how many edges there are.
    from_and_walls: vec4<f32>,
};
struct Walls { edges: array<vec4<f32>, WALLS> };
@group(0) @binding(0) var<uniform> lamp: Lamp;
@group(0) @binding(1) var<uniform> walls: Walls;
@group(0) @binding(2) var tex: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

fn texel(p: vec2<i32>, dims: vec2<i32>) -> vec4<f32> {
    return textureLoad(tex, clamp(p, vec2<i32>(0, 0), dims - vec2<i32>(1, 1)), 0);
}

fn side(o: vec2<f32>, p: vec2<f32>, q: vec2<f32>) -> f32 {
    return (p.x - o.x) * (q.y - o.y) - (p.y - o.y) * (q.x - o.x);
}

@fragment
fn fs_main(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let d = (at.xy - lamp.view.xy) / lamp.view.zw;
    let turn = lamp.origin.zw;
    let world = vec2<f32>(d.x * turn.x - d.y * turn.y, d.x * turn.y + d.y * turn.x) + lamp.centre.xy;
    let p = (lamp.axes.xy * world.x + lamp.axes.zw * world.y + lamp.origin.xy) / lamp.centre.zw;
    if (!(abs(p.x) <= 1.0 && abs(p.y) <= 1.0)) {
        discard;
    }
    let source = lamp.from_and_walls.xy;
    let count = u32(lamp.from_and_walls.z);
    for (var i = 0u; i < count; i++) {
        let c = walls.edges[i].xy;
        let d = walls.edges[i].zw;
        if (side(source, world, c) * side(source, world, d) < 0.0
            && side(c, d, source) * side(c, d, world) < 0.0) {
            discard;
        }
    }
    if (lamp.color.w == 0.0) {
        let reach = max(1.0 - dot(p, p), 0.0);
        return vec4<f32>(lamp.color.rgb * reach * reach, 0.0);
    }
    let dims = vec2<i32>(textureDimensions(tex));
    let g = (p + vec2<f32>(1.0, 1.0)) / 2.0 * vec2<f32>(dims) - vec2<f32>(0.5, 0.5);
    let base = floor(g);
    let w = g - base;
    let q = vec2<i32>(base);
    let top = mix(texel(q, dims), texel(q + vec2<i32>(1, 0), dims), w.x);
    let bottom = mix(texel(q + vec2<i32>(0, 1), dims), texel(q + vec2<i32>(1, 1), dims), w.x);
    let t = mix(top, bottom, w.y);
    return vec4<f32>(lamp.color.rgb * t.rgb * t.a, 0.0);
}
"#;

/// A texture on the card, and the last picture that used it.
pub(crate) struct Picture {
    /// Held so that no other texture takes its address while it is a key.
    _source: Option<Arc<Texture>>,
    group: wgpu::BindGroup,
    pub(crate) view: wgpu::TextureView,
    frame: u64,
}

/// The textures that stay on the card between pictures.
#[derive(Default)]
pub(crate) struct Pictures {
    held: HashMap<usize, Picture>,
    pub(crate) paints: Paints,
    pub(crate) frame: u64,
}

pub(crate) struct Pipelines {
    flat: wgpu::RenderPipeline,
    nearest: wgpu::RenderPipeline,
    linear: wgpu::RenderPipeline,
    tiled_nearest: wgpu::RenderPipeline,
    tiled_linear: wgpu::RenderPipeline,
    light: wgpu::RenderPipeline,
    pub(crate) frame_layout: wgpu::BindGroupLayout,
    pub(crate) texture_layout: wgpu::BindGroupLayout,
    light_layout: wgpu::BindGroupLayout,
}

fn light_shader() -> String {
    LIGHT_SHADER.replace("WALLS", &MAX_WALLS.to_string())
}

/// Every shader here, for the tests.
#[cfg(test)]
pub(crate) fn shaders() -> Vec<String> {
    vec![
        SHADER.to_owned(),
        TEXTURED_SHADER.to_owned(),
        light_shader(),
    ]
}

fn uniform(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn picture(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

/// Source over, producing premultiplied colour like the CPU rasteriser.
pub(crate) fn over() -> wgpu::BlendState {
    wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::SrcAlpha,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
    }
}

/// One number or several of a vertex.
pub(crate) fn attribute(
    format: wgpu::VertexFormat,
    offset: u64,
    shader_location: u32,
) -> wgpu::VertexAttribute {
    wgpu::VertexAttribute {
        format,
        offset,
        shader_location,
    }
}

/// What a pipeline of the plane is made of.
pub(crate) struct Recipe<'a> {
    pub(crate) label: &'a str,
    pub(crate) module: &'a wgpu::ShaderModule,
    /// What paints the pixels.
    pub(crate) entry: &'a str,
    pub(crate) groups: &'a [Option<&'a wgpu::BindGroupLayout>],
    /// How many bytes a vertex takes, and what is in them.
    pub(crate) vertices: Option<(u64, &'a [wgpu::VertexAttribute])>,
    pub(crate) blend: wgpu::BlendState,
    /// Samples for each pixel.
    pub(crate) count: u32,
}

/// Makes a pipeline that draws triangles.
pub(crate) fn pipeline(device: &wgpu::Device, recipe: Recipe) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(recipe.label),
        bind_group_layouts: recipe.groups,
        immediate_size: 0,
    });
    let buffers: Vec<_> = recipe
        .vertices
        .into_iter()
        .map(|(array_stride, attributes)| {
            Some(wgpu::VertexBufferLayout {
                array_stride,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes,
            })
        })
        .collect();
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(recipe.label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: recipe.module,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &buffers,
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState {
            count: recipe.count,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        fragment: Some(wgpu::FragmentState {
            module: recipe.module,
            entry_point: Some(recipe.entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: COLOR_FORMAT,
                blend: Some(recipe.blend),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

impl Pipelines {
    pub(crate) fn new(device: &wgpu::Device) -> Pipelines {
        let module = |label: &str, source: String| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        let layout = |label: &str, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let frame_layout = layout(
            "orbe 2d frame",
            &[
                uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                picture(1),
                picture(2),
            ],
        );
        let texture_layout = layout("orbe 2d texture", &[picture(0)]);
        let light_layout = layout(
            "orbe 2d light",
            &[
                uniform(0, wgpu::ShaderStages::FRAGMENT),
                uniform(1, wgpu::ShaderStages::FRAGMENT),
                picture(2),
            ],
        );
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        use wgpu::VertexFormat::{Float32x2, Float32x4};
        let shape = module("orbe 2d", SHADER.to_owned());
        let shape_attributes = [attribute(Float32x2, 0, 0), attribute(Float32x4, 8, 1)];
        let flat = pipeline(
            device,
            Recipe {
                label: "orbe 2d",
                module: &shape,
                entry: "fs_main",
                groups: &[Some(&frame_layout)],
                vertices: Some((std::mem::size_of::<Vertex>() as u64, &shape_attributes)),
                blend: over(),
                count: SAMPLES,
            },
        );
        let sprite = module("orbe 2d textured", TEXTURED_SHADER.to_owned());
        let sprite_attributes = [
            attribute(Float32x2, 0, 0),
            attribute(Float32x2, 8, 1),
            attribute(Float32x4, 16, 2),
        ];
        let textured = |entry: &str| {
            pipeline(
                device,
                Recipe {
                    label: "orbe 2d textured",
                    module: &sprite,
                    entry,
                    groups: &[Some(&frame_layout), Some(&texture_layout)],
                    vertices: Some((std::mem::size_of::<TexVertex>() as u64, &sprite_attributes)),
                    blend: over(),
                    count: SAMPLES,
                },
            )
        };
        let (nearest, linear) = (textured("fs_nearest"), textured("fs_linear"));
        let tiled_nearest = textured("fs_tiled_nearest");
        let tiled_linear = textured("fs_tiled_linear");
        let light = pipeline(
            device,
            Recipe {
                label: "orbe 2d light",
                module: &module("orbe 2d light", light_shader()),
                entry: "fs_main",
                groups: &[Some(&light_layout)],
                vertices: None,
                blend: wgpu::BlendState {
                    color: add,
                    alpha: add,
                },
                count: 1,
            },
        );
        Pipelines {
            flat,
            nearest,
            linear,
            tiled_nearest,
            tiled_linear,
            light,
            frame_layout,
            texture_layout,
            light_layout,
        }
    }
}

/// What one batch draws with.
enum Paint {
    Flat,
    Sprite(wgpu::BindGroup, Filter),
    /// The picture under it, the paint, and what it is told.
    Coat(wgpu::BindGroup, wgpu::RenderPipeline, wgpu::BindGroup),
}

struct Draw {
    paint: Paint,
    lit: bool,
    /// Whether it needs all that is before it drawn already.
    sees: bool,
    range: Range<u32>,
}

fn floats(out: &mut Vec<u8>, values: impl IntoIterator<Item = f32>) {
    for v in values {
        out.extend_from_slice(&v.to_le_bytes());
    }
}

/// How the picture looks on the world.
fn seen(camera: Option<Camera>, width: u32, height: u32) -> View {
    let middle = Vec2::new(width as f32 / 2.0, height as f32 / 2.0);
    camera
        .unwrap_or_else(|| Camera::new(middle, Vec2::ONE))
        .view(width, height)
}

/// The part of the picture `light` can reach, as `[x, y, width, height]`; `None` when it is all
/// out of sight.
fn reach(light: &Light, camera: Option<Camera>, width: u32, height: u32) -> Option<[u32; 4]> {
    let whole = Some([0, 0, width, height]);
    let Some(placed) = light.to_local.inverse() else {
        return whole;
    };
    let view = seen(camera, width, height);
    let (mut least, mut most) = (
        Vec2::new(f32::INFINITY, f32::INFINITY),
        Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY),
    );
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        let world = placed.apply(Vec2::new(x * light.half.x, y * light.half.y));
        let p = view.show(world);
        if !p.is_finite() {
            return whole;
        }
        least = Vec2::new(least.x.min(p.x), least.y.min(p.y));
        most = Vec2::new(most.x.max(p.x), most.y.max(p.y));
    }
    let cut = |v: f32, side: u32| v.clamp(0.0, side as f32) as u32;
    // A pixel of room on each side for rounding.
    let (x0, y0) = (cut(least.x - 1.0, width), cut(least.y - 1.0, height));
    let (x1, y1) = (cut(most.x + 2.0, width), cut(most.y + 2.0, height));
    (x1 > x0 && y1 > y0).then(|| [x0, y0, x1 - x0, y1 - y0])
}

impl Gpu {
    /// What a sprite that shows `view` is drawn with.
    fn sprite_group(&self, view: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("orbe 2d texture"),
            layout: &self.flat.texture_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            }],
        })
    }

    /// The texture on the card, sent the first time it is used; a white dot for `None`.
    pub(crate) fn held<'p>(
        &self,
        pictures: &'p mut Pictures,
        texture: Option<&Arc<Texture>>,
    ) -> Result<&'p Picture, GpuError> {
        let key = texture.map_or(0, |t| Arc::as_ptr(t) as usize);
        let frame = pictures.frame;
        let entry = match pictures.held.entry(key) {
            std::collections::hash_map::Entry::Occupied(found) => found.into_mut(),
            std::collections::hash_map::Entry::Vacant(place) => {
                let max_side = self.device.limits().max_texture_dimension_2d;
                let view = match texture {
                    Some(t) => self.upload(t, max_side)?,
                    None => self.upload(&Texture::from_rgba8(1, 1, &[255; 4])?, max_side)?,
                };
                let group = self.sprite_group(&view);
                place.insert(Picture {
                    _source: texture.cloned(),
                    group,
                    view,
                    frame,
                })
            }
        };
        entry.frame = frame;
        Ok(entry)
    }

    /// A buffer that holds `data`.
    pub(crate) fn filled(
        &self,
        label: &str,
        data: &[u8],
        usage: wgpu::BufferUsages,
    ) -> wgpu::Buffer {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: data.len() as u64,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&buffer, 0, data);
        buffer
    }

    pub(crate) fn target(
        &self,
        label: &str,
        (width, height): (u32, u32),
        samples: u32,
        usage: wgpu::TextureUsages,
    ) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR_FORMAT,
            usage: usage | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
    }

    /// Draws the light that reaches each pixel into a map, and gives it back.
    fn light_map(
        &self,
        pictures: &mut Pictures,
        encoder: &mut wgpu::CommandEncoder,
        lighting: &Lighting,
        camera: Option<Camera>,
        (width, height): (u32, u32),
    ) -> Result<wgpu::TextureView, GpuError> {
        let map = self
            .target(
                "orbe 2d light map",
                (width, height),
                1,
                wgpu::TextureUsages::TEXTURE_BINDING,
            )
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut edges = Vec::with_capacity(MAX_WALLS * 16);
        let walls = lighting.walls.iter().take(MAX_WALLS);
        let count = walls.len();
        for (a, b) in walls {
            floats(&mut edges, [a.x, a.y, b.x, b.y]);
        }
        edges.resize(MAX_WALLS * 16, 0);
        let edges = self.filled("orbe 2d walls", &edges, wgpu::BufferUsages::UNIFORM);
        let View {
            eye, zoom, turn, ..
        } = seen(camera, width, height);
        let mut lamps = Vec::with_capacity(lighting.lights.len());
        for light in &lighting.lights {
            let Some(area) = reach(light, camera, width, height) else {
                continue;
            };
            let l = light.to_local;
            let [r, g, b] = light.color;
            let from = light.shadows_from.unwrap_or(Vec2::ZERO);
            let casts = if light.shadows_from.is_some() {
                count as f32
            } else {
                0.0
            };
            let mut data = Vec::with_capacity(96);
            floats(
                &mut data,
                [width as f32 / 2.0, height as f32 / 2.0, zoom.x, zoom.y],
            );
            floats(&mut data, [eye.x, eye.y, light.half.x, light.half.y]);
            floats(&mut data, [l.x.x, l.x.y, l.y.x, l.y.y]);
            floats(&mut data, [l.origin.x, l.origin.y, turn.0, turn.1]);
            let shaped = f32::from(u8::from(light.texture.is_some()));
            floats(&mut data, [r, g, b, shaped]);
            floats(&mut data, [from.x, from.y, casts, 0.0]);
            let lamp = self.filled("orbe 2d lamp", &data, wgpu::BufferUsages::UNIFORM);
            let picture = self.held(pictures, light.texture.as_ref())?;
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("orbe 2d light"),
                layout: &self.flat.light_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: lamp.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: edges.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&picture.view),
                    },
                ],
            });
            lamps.push((group, area));
        }
        let [r, g, b] = lighting.ambient.map(f64::from);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("orbe 2d lights"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &map,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.flat.light);
        for (group, [x, y, w, h]) in &lamps {
            pass.set_bind_group(0, group, &[]);
            pass.set_scissor_rect(*x, *y, *w, *h);
            pass.draw(0..3, 0..1);
        }
        drop(pass);
        Ok(map)
    }

    /// Draws `list` into a new `width` x `height` image on a background of `clear`, with its
    /// lights and shadows. [`GpuError::Shape`] when a polygon crosses itself or has too many
    /// corners, which only the CPU rasteriser draws.
    pub fn render(
        &self,
        list: &DrawList,
        width: u32,
        height: u32,
        clear: Color,
    ) -> Result<Image, GpuError> {
        let drawn = self.guarded(|| self.draw2d(list, width, height, clear, None))?;
        self.read_back(drawn)
    }

    /// Draws `list` on `clear`, or over a picture of the same size as light when there is one.
    pub(crate) fn draw2d(
        &self,
        list: &DrawList,
        width: u32,
        height: u32,
        clear: Color,
        under: Option<&wgpu::TextureView>,
    ) -> Result<Drawn, GpuError> {
        check_size(width, height)?;
        let max_side = self.device.limits().max_texture_dimension_2d;
        if width > max_side || height > max_side {
            return Err(GpuError::Image(RenderError::TooLarge));
        }
        let batches = build_batches(list, width, height).ok_or(GpuError::Shape)?;
        let total: usize = batches
            .iter()
            .map(|b| match b {
                Batch::Colored { vertices, .. } => vertices.len(),
                Batch::Textured { vertices, .. } => vertices.len(),
                Batch::Painted { vertices, .. } => vertices.len(),
            })
            .sum();
        if total > MAX_VERTICES {
            return Err(GpuError::TooManyVertices);
        }
        let mut pictures = self.pictures.lock().unwrap_or_else(PoisonError::into_inner);
        let pictures = &mut *pictures;
        pictures.frame = pictures.frame.wrapping_add(1);

        // Everything goes in three buffers, one for each kind of corner.
        let (mut flat, mut sprites, mut coated) = (Vec::new(), Vec::new(), Vec::new());
        let (mut flat_count, mut sprite_count, mut coated_count) = (0u32, 0u32, 0u32);
        let mut draws: Vec<Draw> = Vec::with_capacity(batches.len());
        if let Some(view) = under {
            let (w, h) = (width as f32, height as f32);
            for (u, v) in [(0., 0.), (1., 0.), (1., 1.), (0., 0.), (1., 1.), (0., 1.)] {
                floats(&mut sprites, [u * w, v * h, u, v, 1.0, 1.0, 1.0, 1.0]);
            }
            sprite_count = 6;
            draws.push(Draw {
                paint: Paint::Sprite(self.sprite_group(view), Filter::Nearest),
                lit: false,
                sees: false,
                range: 0..6,
            });
        }
        for batch in &batches {
            match batch {
                Batch::Colored { lit, vertices } => {
                    for v in vertices {
                        floats(&mut flat, v.position.into_iter().chain(v.color));
                    }
                    let first = flat_count;
                    flat_count += vertices.len() as u32;
                    draws.push(Draw {
                        paint: Paint::Flat,
                        lit: *lit,
                        sees: false,
                        range: first..flat_count,
                    });
                }
                Batch::Textured {
                    texture,
                    filter,
                    lit,
                    vertices,
                } => {
                    for v in vertices {
                        let corner = v.position.into_iter().chain(v.uv).chain(v.color);
                        floats(&mut sprites, corner);
                    }
                    let first = sprite_count;
                    sprite_count += vertices.len() as u32;
                    let group = self.held(pictures, Some(texture))?.group.clone();
                    draws.push(Draw {
                        paint: Paint::Sprite(group, *filter),
                        lit: *lit,
                        sees: false,
                        range: first..sprite_count,
                    });
                }
                Batch::Painted {
                    coat,
                    texture,
                    filter,
                    lit,
                    vertices,
                } => {
                    for v in vertices {
                        floats(&mut coated, corner_floats(v));
                    }
                    let first = coated_count;
                    coated_count += vertices.len() as u32;
                    let group = self.held(pictures, texture.as_ref())?.group.clone();
                    let pipeline = self.flat_paint(pictures, &coat.paint, *filter);
                    let told = self.flat_coat(pictures, coat, list.time)?;
                    draws.push(Draw {
                        paint: Paint::Coat(group, pipeline, told),
                        lit: *lit,
                        sees: coat.sees_behind(),
                        range: first..coated_count,
                    });
                }
            }
        }
        let vertex = wgpu::BufferUsages::VERTEX;
        let flat = (flat_count > 0).then(|| self.filled("orbe 2d vertices", &flat, vertex));
        let sprites =
            (sprite_count > 0).then(|| self.filled("orbe 2d sprite vertices", &sprites, vertex));
        let coated =
            (coated_count > 0).then(|| self.filled("orbe 2d painted vertices", &coated, vertex));

        let device = &self.device;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let mut data = Vec::with_capacity(16);
        floats(&mut data, [width as f32, height as f32, 0.0, 0.0]);
        let frame = self.filled("orbe 2d frame", &data, wgpu::BufferUsages::UNIFORM);
        let frame_group = |light: &wgpu::TextureView, behind: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("orbe 2d frame"),
                layout: &self.flat.frame_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: frame.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(light),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(behind),
                    },
                ],
            })
        };
        let white = self.held(pictures, None)?.view.clone();
        let shone = match &list.lighting {
            Some(lighting) => {
                let size = (width, height);
                self.light_map(pictures, &mut encoder, lighting, list.camera, size)?
            }
            None => white.clone(),
        };

        let clear_a = f64::from(if clear.a.is_finite() {
            clear.a.clamp(0.0, 1.0)
        } else {
            0.0
        });
        let premul = |v: f32| {
            if v.is_finite() {
                f64::from(v.clamp(0.0, 1.0)) * clear_a
            } else {
                0.0
            }
        };
        let none = wgpu::TextureUsages::empty();
        let whole = wgpu::TextureViewDescriptor::default();
        let many = self.target("orbe 2d samples", (width, height), SAMPLES, none);
        let many = many.create_view(&whole);
        // What sees behind it is drawn once the rest is, so the work is cut there.
        let sees = draws.iter().enumerate().filter(|(_, d)| d.sees);
        let cuts = sees.map(|(i, _)| i).take(MAX_LOOKS);
        let starts: Vec<usize> = std::iter::once(0).chain(cuts).collect();
        // Each part is left in one picture while the next, which reads it, goes to the other.
        let usage = wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING;
        let one = || self.target("orbe 2d target", (width, height), 1, usage);
        let resolved = one();
        let resolved_view = resolved.create_view(&whole);
        let other = (starts.len() > 1).then(|| one().create_view(&whole));
        let other = other.unwrap_or_else(|| resolved_view.clone());
        for (part, first) in starts.iter().enumerate() {
            let end = starts.get(part + 1).copied();
            let mine = draws.get(*first..end.unwrap_or(draws.len()));
            let odd = (starts.len() - part).is_multiple_of(2);
            let (onto, before) = if odd {
                (&other, &resolved_view)
            } else {
                (&resolved_view, &other)
            };
            let behind = if part == 0 { &white } else { before };
            let groups = [&white, &shone].map(|light| frame_group(light, behind));
            let [plain, shone] = &groups;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("orbe 2d"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &many,
                    depth_slice: None,
                    resolve_target: Some(onto),
                    ops: wgpu::Operations {
                        load: if part == 0 {
                            wgpu::LoadOp::Clear(wgpu::Color {
                                r: premul(clear.r),
                                g: premul(clear.g),
                                b: premul(clear.b),
                                a: clear_a,
                            })
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: match end {
                            Some(_) => wgpu::StoreOp::Store,
                            None => wgpu::StoreOp::Discard,
                        },
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            for draw in mine.unwrap_or_default() {
                let (pipeline, buffer) = match &draw.paint {
                    Paint::Flat => (&self.flat.flat, &flat),
                    Paint::Sprite(group, filter) => {
                        pass.set_bind_group(1, group, &[]);
                        let pipeline = match filter {
                            Filter::Linear => &self.flat.linear,
                            Filter::Nearest => &self.flat.nearest,
                            Filter::TiledLinear => &self.flat.tiled_linear,
                            Filter::TiledNearest => &self.flat.tiled_nearest,
                        };
                        (pipeline, &sprites)
                    }
                    Paint::Coat(group, pipeline, told) => {
                        pass.set_bind_group(1, group, &[]);
                        pass.set_bind_group(2, told, &[]);
                        (pipeline, &coated)
                    }
                };
                let Some(buffer) = buffer else { continue };
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, if draw.lit { shone } else { plain }, &[]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(draw.range.clone(), 0..1);
            }
        }
        let now = pictures.frame;
        pictures
            .held
            .retain(|_, p| now.wrapping_sub(p.frame) < KEEP);
        pictures.paints.tidy(now);
        Ok(Drawn {
            encoder,
            texture: resolved,
        })
    }
}
