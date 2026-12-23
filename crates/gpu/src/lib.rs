// SPDX-License-Identifier: MIT
//! Orbe's wgpu backend for the 2D and 3D renderers.
//!
//! [`Gpu::render3d`] draws an [`orbe_render3d::Scene3d`] as the CPU rasteriser of that crate does.
//!
//! [`Gpu`] draws the same [`orbe_render::DrawList`] the CPU rasteriser draws, offscreen, and gives
//! back an [`orbe_render::Image`]. The CPU rasteriser is the oracle: this backend is tested
//! against it. Blending happens in linear light on a 16-bit float target and the result is encoded
//! with the same function as the CPU path, so both agree except for the anti-aliasing of edges.
//! Sprites are drawn too: each texture is uploaded as float RGBA and filtered in the shader.
//!
//! Creating a [`Gpu`] fails with [`GpuError::NoAdapter`] when the machine has no usable graphics
//! device; callers fall back to the CPU rasteriser.

mod three;

pub use three::MAX_LIGHTS;

use orbe_math::Color;
use orbe_render::{
    build_batches, check_size, srgb_byte, Batch, DrawList, Filter, Image, RenderError, TexVertex,
    Texture, Vertex,
};
use std::fmt;
use std::sync::{Arc, OnceLock};

/// Most vertices one frame may use, flat and textured together.
pub const MAX_VERTICES: usize = 4_000_000;

const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const SAMPLES: u32 = 4;

const SHADER: &str = r#"
struct Frame { size: vec2<f32> };
@group(0) @binding(0) var<uniform> frame: Frame;

struct VertexIn {
    @location(0) position: vec2<f32>,
    @location(1) color: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip = vec4<f32>(v.position.x / frame.size.x * 2.0 - 1.0, 1.0 - v.position.y / frame.size.y * 2.0, 0.0, 1.0);
    out.color = v.color;
    return out;
}

@fragment
fn fs_main(v: VertexOut) -> @location(0) vec4<f32> {
    return v.color;
}
"#;

/// Draws sprites: the texel is fetched with `textureLoad` and filtered here, so the result follows
/// the CPU rasteriser's sampling exactly and needs no float32 filtering support from the device.
const TEXTURED_SHADER: &str = r#"
struct Frame { size: vec2<f32> };
@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var<uniform> params: vec4<u32>;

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

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip = vec4<f32>(v.position.x / frame.size.x * 2.0 - 1.0, 1.0 - v.position.y / frame.size.y * 2.0, 0.0, 1.0);
    out.uv = v.uv;
    out.color = v.color;
    return out;
}

fn texel(p: vec2<i32>, dims: vec2<i32>) -> vec4<f32> {
    return textureLoad(tex, clamp(p, vec2<i32>(0, 0), dims - vec2<i32>(1, 1)), 0);
}

@fragment
fn fs_main(v: VertexOut) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(tex));
    let f = clamp(v.uv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0)) * vec2<f32>(dims);
    var t: vec4<f32>;
    if (params.x == 0u) {
        t = texel(vec2<i32>(floor(f)), dims);
    } else {
        let g = f - vec2<f32>(0.5, 0.5);
        let base = floor(g);
        let w = g - base;
        let p = vec2<i32>(base);
        let top = mix(texel(p, dims), texel(p + vec2<i32>(1, 0), dims), w.x);
        let bottom = mix(texel(p + vec2<i32>(0, 1), dims), texel(p + vec2<i32>(1, 1), dims), w.x);
        t = mix(top, bottom, w.y);
    }
    return vec4<f32>(t.rgb * v.color.rgb, t.a * v.color.a);
}
"#;

/// Which renderer draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renderer {
    /// The graphics card when there is a real one, the processor otherwise.
    Auto,
    /// Always the processor: the reference renderer.
    Cpu,
    /// The graphics adapter even when it is a software one.
    Gpu,
}

impl Renderer {
    /// What `ORBE_RENDERER` (`cpu`, `gpu` or anything else for automatic) asks for.
    pub fn from_env() -> Renderer {
        match std::env::var("ORBE_RENDERER")
            .map(|v| v.trim().to_ascii_lowercase())
            .as_deref()
        {
            Ok("cpu") => Renderer::Cpu,
            Ok("gpu") => Renderer::Gpu,
            _ => Renderer::Auto,
        }
    }

    /// The graphics device this choice draws with, or `None` when the processor should. Safe to
    /// call with a window open: it never touches OpenGL, where a second context can abort the
    /// process, and a panic while probing the adapters is the same as having none.
    pub fn open(self) -> Option<Gpu> {
        if self == Renderer::Cpu {
            return None;
        }
        std::panic::catch_unwind(|| Gpu::new_native().ok())
            .ok()
            .flatten()
            .filter(|g| self == Renderer::Gpu || !g.is_software())
    }
}

/// Why the GPU could not draw.
#[derive(Debug)]
pub enum GpuError {
    /// No graphics adapter is available.
    NoAdapter,
    /// The adapter refused to create a device.
    Device(String),
    /// The image size is invalid or beyond what the device supports.
    Image(RenderError),
    /// The frame has more than [`MAX_VERTICES`] vertices.
    TooManyVertices,
    /// Reading the result back failed.
    Readback(String),
    /// The 3D scene has more lights than [`MAX_LIGHTS`].
    TooManyLights,
}

impl fmt::Display for GpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GpuError::NoAdapter => f.write_str("no graphics adapter is available"),
            GpuError::Device(e) => write!(f, "could not create a graphics device: {e}"),
            GpuError::Image(e) => write!(f, "{e}"),
            GpuError::TooManyVertices => f.write_str("the frame has too many vertices"),
            GpuError::TooManyLights => f.write_str("the scene has too many lights"),
            GpuError::Readback(e) => write!(f, "could not read the image back: {e}"),
        }
    }
}

impl std::error::Error for GpuError {}

impl From<RenderError> for GpuError {
    fn from(e: RenderError) -> Self {
        GpuError::Image(e)
    }
}

/// One batch with its GPU resources.
enum Draw {
    Flat {
        buffer: wgpu::Buffer,
        count: u32,
    },
    Textured {
        buffer: wgpu::Buffer,
        count: u32,
        group: wgpu::BindGroup,
        _params: wgpu::Buffer,
    },
}

/// A graphics device ready to draw 2D draw lists offscreen.
pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    textured: wgpu::RenderPipeline,
    adapter_name: String,
    software: bool,
    space: three::Pipelines,
    cache: std::sync::Mutex<three::Cache>,
}

/// Converts an IEEE half float to `f32`.
fn half_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = i32::from((h >> 10) & 0x1f);
    let man = f32::from(h & 0x3ff);
    match exp {
        0 => sign * man * 2f32.powi(-24),
        31 => {
            if man == 0.0 {
                sign * f32::INFINITY
            } else {
                f32::NAN
            }
        }
        e => sign * (1.0 + man / 1024.0) * 2f32.powi(e - 15),
    }
}

/// The stored byte of every half float, for the opaque pixels that make up most pictures.
fn opaque_bytes() -> &'static [u8] {
    static TABLE: OnceLock<Vec<u8>> = OnceLock::new();
    TABLE.get_or_init(|| (0..=u16::MAX).map(|h| srgb_byte(half_to_f32(h))).collect())
}

/// One premultiplied linear pixel as straight sRGB bytes, as [`Image::from_premultiplied_linear`]
/// stores it.
fn to_bytes(halves: [u16; 4], table: &[u8]) -> [u8; 4] {
    const ONE: u16 = 0x3c00;
    let [r, g, b, a] = halves;
    if a == ONE {
        let byte = |h: u16| table.get(usize::from(h)).copied().unwrap_or(0);
        return [byte(r), byte(g), byte(b), 255];
    }
    let [r, g, b, a] = halves.map(half_to_f32);
    let straight = |v: f32| srgb_byte(if a > 0.0 { v / a } else { 0.0 });
    let alpha = if a.is_finite() {
        a.clamp(0.0, 1.0)
    } else {
        0.0
    };
    [
        straight(r),
        straight(g),
        straight(b),
        (alpha * 255.0 + 0.5) as u8,
    ]
}

impl Gpu {
    /// Opens the best available adapter.
    pub fn new() -> Result<Gpu, GpuError> {
        pollster::block_on(Self::open(wgpu::Backends::all()))
    }

    /// Opens the best adapter among the native graphics APIs (Vulkan, Metal, Direct3D 12),
    /// leaving OpenGL out. A program that already owns an OpenGL context, such as the editor's
    /// window, must use this one: asking OpenGL for a second context can abort the process.
    pub fn new_native() -> Result<Gpu, GpuError> {
        pollster::block_on(Self::open(wgpu::Backends::PRIMARY))
    }

    async fn open(backends: wgpu::Backends) -> Result<Gpu, GpuError> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = backends;
        let instance = wgpu::Instance::new(descriptor);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .map_err(|_| GpuError::NoAdapter)?;
        let info = adapter.get_info();
        let adapter_name = info.name;
        let software = info.device_type == wgpu::DeviceType::Cpu;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .map_err(|e| GpuError::Device(e.to_string()))?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("orbe 2d"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let blend = Some(wgpu::BlendState {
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
        });
        let make = |label: &str,
                    module: &wgpu::ShaderModule,
                    layout: Option<&wgpu::PipelineLayout>,
                    stride: usize,
                    attributes: &[wgpu::VertexAttribute]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout,
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: stride as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes,
                    })],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState {
                    count: SAMPLES,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: COLOR_FORMAT,
                        // Source over, producing premultiplied colour like the CPU rasteriser.
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let attr = |format, offset, shader_location| wgpu::VertexAttribute {
            format,
            offset,
            shader_location,
        };
        use wgpu::VertexFormat::{Float32x2, Float32x4};
        let pipeline = make(
            "orbe 2d",
            &module,
            None,
            std::mem::size_of::<Vertex>(),
            &[attr(Float32x2, 0, 0), attr(Float32x4, 8, 1)],
        );

        let textured_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("orbe 2d textured"),
            source: wgpu::ShaderSource::Wgsl(TEXTURED_SHADER.into()),
        });
        let uniform_entry = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("orbe 2d textured frame"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX)],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("orbe 2d texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                uniform_entry(1, wgpu::ShaderStages::FRAGMENT),
            ],
        });
        let textured_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("orbe 2d textured"),
            bind_group_layouts: &[Some(&frame_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let textured = make(
            "orbe 2d textured",
            &textured_module,
            Some(&textured_layout),
            std::mem::size_of::<TexVertex>(),
            &[
                attr(Float32x2, 0, 0),
                attr(Float32x2, 8, 1),
                attr(Float32x4, 16, 2),
            ],
        );
        let space = three::Pipelines::new(&device);
        Ok(Gpu {
            space,
            cache: Default::default(),
            device,
            queue,
            pipeline,
            textured,
            adapter_name,
            software,
        })
    }

    /// Uploads `texture` as 32-bit float RGBA.
    fn upload(&self, texture: &Texture, max_side: u32) -> Result<wgpu::TextureView, GpuError> {
        let (w, h) = (texture.width(), texture.height());
        if w > max_side || h > max_side {
            return Err(GpuError::Image(RenderError::TooLarge));
        }
        let gpu_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("orbe 2d sprite"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut data = Vec::with_capacity(texture.texels().len() * 16);
        for t in texture.texels() {
            for f in t {
                data.extend_from_slice(&f.to_le_bytes());
            }
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &gpu_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 16),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        Ok(gpu_texture.create_view(&wgpu::TextureViewDescriptor::default()))
    }

    /// Whether the adapter is a software implementation running on the processor, which is no
    /// faster than the CPU renderer.
    pub fn is_software(&self) -> bool {
        self.software
    }

    /// The name of the adapter in use.
    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    /// Draws `list` into a new `width` x `height` image on a background of `clear`.
    pub fn render(
        &self,
        list: &DrawList,
        width: u32,
        height: u32,
        clear: Color,
    ) -> Result<Image, GpuError> {
        check_size(width, height)?;
        let max_side = self.device.limits().max_texture_dimension_2d;
        if width > max_side || height > max_side {
            return Err(GpuError::Image(RenderError::TooLarge));
        }
        let batches = build_batches(list, width, height);
        let total: usize = batches
            .iter()
            .map(|b| match b {
                Batch::Colored(v) => v.len(),
                Batch::Textured { vertices, .. } => vertices.len(),
            })
            .sum();
        if total > MAX_VERTICES {
            return Err(GpuError::TooManyVertices);
        }
        let device = &self.device;
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let make_texture = |samples: u32, usage: wgpu::TextureUsages| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("orbe 2d target"),
                size,
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format: COLOR_FORMAT,
                usage,
                view_formats: &[],
            })
        };
        let msaa = make_texture(SAMPLES, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let resolved = make_texture(
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let msaa_view = msaa.create_view(&wgpu::TextureViewDescriptor::default());
        let resolved_view = resolved.create_view(&wgpu::TextureViewDescriptor::default());

        let frame: [f32; 4] = [width as f32, height as f32, 0.0, 0.0];
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("orbe 2d frame"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut bytes = Vec::with_capacity(16);
        for v in frame {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        self.queue.write_buffer(&uniform, 0, &bytes);
        let frame_group = |pipeline: &wgpu::RenderPipeline| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("orbe 2d frame"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                }],
            })
        };
        let flat_frame = frame_group(&self.pipeline);
        let textured_frame = frame_group(&self.textured);

        let vertex_buffer = |label: &str, data: &[u8]| {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: data.len() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.queue.write_buffer(&buffer, 0, data);
            buffer
        };
        let mut uploaded: Vec<(*const Texture, wgpu::TextureView)> = Vec::new();
        let mut draws: Vec<Draw> = Vec::with_capacity(batches.len());
        for batch in &batches {
            match batch {
                Batch::Colored(vertices) => {
                    let mut data = Vec::with_capacity(vertices.len() * 24);
                    for v in vertices {
                        for f in v.position.iter().chain(v.color.iter()) {
                            data.extend_from_slice(&f.to_le_bytes());
                        }
                    }
                    draws.push(Draw::Flat {
                        buffer: vertex_buffer("orbe 2d vertices", &data),
                        count: vertices.len() as u32,
                    });
                }
                Batch::Textured {
                    texture,
                    filter,
                    vertices,
                } => {
                    let view = match uploaded
                        .iter()
                        .find(|(p, _)| std::ptr::eq(*p, Arc::as_ptr(texture)))
                    {
                        Some((_, view)) => view.clone(),
                        None => {
                            let view = self.upload(texture, max_side)?;
                            uploaded.push((Arc::as_ptr(texture), view.clone()));
                            view
                        }
                    };
                    let params = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("orbe 2d texture parameters"),
                        size: 16,
                        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    let linear = u32::from(matches!(filter, Filter::Linear));
                    let mut p = Vec::with_capacity(16);
                    for v in [linear, 0, 0, 0] {
                        p.extend_from_slice(&v.to_le_bytes());
                    }
                    self.queue.write_buffer(&params, 0, &p);
                    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("orbe 2d texture"),
                        layout: &self.textured.get_bind_group_layout(1),
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(&view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: params.as_entire_binding(),
                            },
                        ],
                    });
                    let mut data = Vec::with_capacity(vertices.len() * 32);
                    for v in vertices {
                        for f in v.position.iter().chain(v.uv.iter()).chain(v.color.iter()) {
                            data.extend_from_slice(&f.to_le_bytes());
                        }
                    }
                    draws.push(Draw::Textured {
                        buffer: vertex_buffer("orbe 2d sprite vertices", &data),
                        count: vertices.len() as u32,
                        group,
                        _params: params,
                    });
                }
            }
        }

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
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("orbe 2d"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &msaa_view,
                    depth_slice: None,
                    resolve_target: Some(&resolved_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: premul(clear.r),
                            g: premul(clear.g),
                            b: premul(clear.b),
                            a: clear_a,
                        }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            for draw in &draws {
                match draw {
                    Draw::Flat { buffer, count } => {
                        pass.set_pipeline(&self.pipeline);
                        pass.set_bind_group(0, &flat_frame, &[]);
                        pass.set_vertex_buffer(0, buffer.slice(..));
                        pass.draw(0..*count, 0..1);
                    }
                    Draw::Textured {
                        buffer,
                        count,
                        group,
                        ..
                    } => {
                        pass.set_pipeline(&self.textured);
                        pass.set_bind_group(0, &textured_frame, &[]);
                        pass.set_bind_group(1, group, &[]);
                        pass.set_vertex_buffer(0, buffer.slice(..));
                        pass.draw(0..*count, 0..1);
                    }
                }
            }
        }
        self.read_back(encoder, &resolved, width, height)
    }

    /// Submits `encoder` and reads the float picture in `texture` back.
    fn read_back(
        &self,
        mut encoder: wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        width: u32,
        height: u32,
    ) -> Result<Image, GpuError> {
        let device = &self.device;
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let row_bytes = width as usize * 8;
        let padded = row_bytes.div_ceil(256) * 256;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("orbe readback"),
            size: (padded * height as usize) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded as u32),
                    rows_per_image: Some(height),
                },
            },
            size,
        );
        self.queue.submit(Some(encoder.finish()));

        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| GpuError::Readback(e.to_string()))?;
        rx.recv()
            .map_err(|e| GpuError::Readback(e.to_string()))?
            .map_err(|e| GpuError::Readback(e.to_string()))?;
        let data = slice
            .get_mapped_range()
            .map_err(|e| GpuError::Readback(e.to_string()))?;
        let mut bytes: Vec<u8> = Vec::with_capacity(width as usize * height as usize * 4);
        let table = opaque_bytes();
        for row in data.chunks(padded).take(height as usize) {
            for texel in row.get(..row_bytes).unwrap_or(&[]).chunks_exact(8) {
                if let [r0, r1, g0, g1, b0, b1, a0, a1] = *texel {
                    let halves = [[r0, r1], [g0, g1], [b0, b1], [a0, a1]].map(u16::from_le_bytes);
                    bytes.extend(to_bytes(halves, table));
                }
            }
        }
        drop(data);
        readback.unmap();
        Ok(Image::from_rgba(width, height, bytes)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_floats_decode() {
        assert_eq!(half_to_f32(0x0000), 0.0);
        assert_eq!(half_to_f32(0x3c00), 1.0);
        assert_eq!(half_to_f32(0x3800), 0.5);
        assert_eq!(half_to_f32(0xc000), -2.0);
        assert!(half_to_f32(0x7c00).is_infinite());
        assert!(half_to_f32(0x7e00).is_nan());
        assert!(half_to_f32(0x0001) > 0.0);
    }

    #[test]
    fn the_quick_conversion_stores_what_the_reference_one_does() {
        let table = opaque_bytes();
        for h in (0..=u16::MAX).step_by(97) {
            for a in [0x3c00, 0x3800, 0x0000, 0x7e00] {
                let halves = [h, h.wrapping_add(13), 0x3400, a];
                let linear = halves.map(half_to_f32);
                let reference = Image::from_premultiplied_linear(1, 1, &[linear]).unwrap();
                assert_eq!(to_bytes(halves, table).as_slice(), reference.pixels());
            }
        }
    }
}
