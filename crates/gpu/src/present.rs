// SPDX-License-Identifier: MIT
//! Pictures that stay on the card: the finished frame, encoded for a screen, in a texture a window
//! that shares this device can show without copying it through the processor.

use crate::{Drawn, Gpu, GpuError};
use orbe_math::Color;
use orbe_render::{DrawList, Image};
use orbe_render3d::{glow_of, Scene3d};

/// Bytes a screen shows as they are, which is what windows expect of a picture.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The glow is found on a picture this many times smaller, as the processor's renderer does.
const SHRINK: u32 = 4;

/// The processor's version of this is `orbe_render3d`'s bloom and `orbe_render::srgb_byte`.
const SHADER: &str = r#"
struct Look {
    // The strength of the glow, what it starts at, whether the backdrop is left out of it and
    // whether something lies over the picture.
    glow: vec4<f32>,
    // The backdrop's stored bytes.
    backdrop: vec4<f32>,
}
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var light: texture_2d<f32>;
@group(0) @binding(2) var<uniform> look: Look;
@group(0) @binding(3) var over: texture_2d<f32>;

@vertex
fn corner(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

// The colour of a pixel, no longer multiplied by its opacity.
fn straight(at: vec2<i32>) -> vec4<f32> {
    let c = textureLoad(source, at, 0);
    let a = clamp(c.a, 0.0, 1.0);
    if (a <= 0.0) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(clamp(c.rgb / a, vec3<f32>(0.0), vec3<f32>(1.0)), a);
}

fn encoded(c: vec3<f32>) -> vec3<f32> {
    let low = c * 12.92;
    let high = 1.055 * pow(max(c, vec3<f32>(0.0031308)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, c <= vec3<f32>(0.0031308));
}

@fragment
fn bright(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(source));
    let first = vec2<i32>(p.xy) * 4;
    var sum = vec3<f32>(0.0);
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            let at = first + vec2<i32>(x, y);
            if (at.x >= size.x || at.y >= size.y) {
                continue;
            }
            let c = straight(at);
            let bytes = floor(vec4<f32>(encoded(c.rgb), c.a) * 255.0 + 0.5);
            if (look.glow.z > 0.5 && all(bytes == look.backdrop)) {
                continue;
            }
            let peak = max(c.r, max(c.g, c.b));
            if (peak > look.glow.y) {
                sum += c.rgb * (peak - look.glow.y) / peak;
            }
        }
    }
    return vec4<f32>(sum / 16.0 / max(1.0 - look.glow.y, 0.05), 1.0);
}

fn blurred(at: vec2<i32>, along: vec2<i32>) -> vec4<f32> {
    let last = vec2<i32>(textureDimensions(source)) - 1;
    var sum = vec3<f32>(0.0);
    var total = 0.0;
    for (var i = -4; i <= 4; i++) {
        let weight = exp(-f32(i * i) / 8.0);
        sum += textureLoad(source, clamp(at + along * i, vec2<i32>(0), last), 0).rgb * weight;
        total += weight;
    }
    return vec4<f32>(sum / total, 1.0);
}

@fragment
fn across(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return blurred(vec2<i32>(p.xy), vec2<i32>(1, 0));
}

@fragment
fn down(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return blurred(vec2<i32>(p.xy), vec2<i32>(0, 1));
}

fn lit(at: vec2<i32>) -> vec3<f32> {
    let last = vec2<i32>(textureDimensions(light)) - 1;
    return textureLoad(light, clamp(at, vec2<i32>(0), last), 0).rgb;
}

// The picture with its glow, as light.
fn glowing(p: vec4<f32>) -> vec4<f32> {
    let c = straight(vec2<i32>(p.xy));
    var color = c.rgb;
    var alpha = c.a;
    if (look.glow.x > 0.0) {
        let q = p.xy / 4.0 - 0.5;
        let base = floor(q);
        let t = q - base;
        let i = vec2<i32>(base);
        let top = mix(lit(i), lit(i + vec2<i32>(1, 0)), t.x);
        let low = mix(lit(i + vec2<i32>(0, 1)), lit(i + vec2<i32>(1, 1)), t.x);
        let add = mix(top, low, t.y) * look.glow.x;
        color = min(color + add, vec3<f32>(1.0));
        alpha = max(alpha, min(max(add.r, max(add.g, add.b)), 1.0));
    }
    return vec4<f32>(color, alpha);
}

@fragment
fn lighten(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return glowing(p);
}

@fragment
fn finish(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let c = glowing(p);
    var color = c.rgb;
    var alpha = c.a;
    if (look.glow.w > 0.5) {
        let top = textureLoad(over, vec2<i32>(p.xy), 0);
        if (top.a > 0.0) {
            let above = min(top.a, 1.0);
            let left = alpha * (1.0 - above);
            alpha = above + left;
            let sum = clamp(top.rgb, vec3<f32>(0.0), vec3<f32>(1.0)) + color * left;
            color = min(sum / alpha, vec3<f32>(1.0));
        }
    }
    // Windows blend stored bytes, already multiplied by how opaque they are.
    return vec4<f32>(encoded(color) * alpha, alpha);
}
"#;

pub(crate) struct Pipelines {
    bright: wgpu::RenderPipeline,
    across: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    lighten: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
}

impl Pipelines {
    pub(crate) fn new(device: &wgpu::Device) -> Pipelines {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("orbe present"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = |entry: &str, format| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("orbe present"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("corner"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Pipelines {
            bright: pipeline("bright", crate::COLOR_FORMAT),
            across: pipeline("across", crate::COLOR_FORMAT),
            down: pipeline("down", crate::COLOR_FORMAT),
            lighten: pipeline("lighten", crate::COLOR_FORMAT),
            finish: pipeline("finish", FORMAT),
        }
    }
}

/// What a picture is of.
#[derive(Clone, Copy)]
pub enum Subject<'a> {
    /// A 2D draw list.
    Flat(&'a DrawList),
    /// A scene in space.
    Space(&'a Scene3d),
    /// A scene in space with a 2D draw list over it: a game and its menus.
    Both(&'a Scene3d, &'a DrawList),
}

/// A finished picture on the card, as the bytes a screen shows.
pub struct Picture {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

impl Picture {
    /// The texture as a window's own renderer binds it: premultiplied bytes, `Rgba8Unorm`.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Its width and height, in pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.texture.width(), self.texture.height())
    }
}

impl Gpu {
    /// Draws `subject` as [`Gpu::render`] and [`Gpu::render3d`] do, but leaves it on the card, in
    /// `onto`: the same texture when it has that size already, and a new one otherwise. Gives back
    /// whether it is a new one.
    pub fn draw_onto(
        &self,
        subject: Subject,
        width: u32,
        height: u32,
        clear: Color,
        onto: &mut Option<Picture>,
    ) -> Result<bool, GpuError> {
        self.guarded(|| {
            let mut over = None;
            let nothing = Color::new(0.0, 0.0, 0.0, 0.0);
            let (drawn, glow) = match subject {
                // What sees behind it needs the scene in space finished, with its glow.
                Subject::Both(scene, list) if list.sees_behind() => {
                    let space = self.draw3d(scene, width, height, clear)?;
                    let glow = glow_of(&scene.environment, clear);
                    let under = self.lighten(space, glow, (width, height));
                    let drawn = self.draw2d(list, width, height, nothing, Some(&under))?;
                    (drawn, None)
                }
                Subject::Both(scene, list) => {
                    let menus = self.draw2d(list, width, height, nothing, None)?;
                    self.queue.submit(Some(menus.encoder.finish()));
                    over = Some(menus.texture);
                    (
                        self.draw3d(scene, width, height, clear)?,
                        glow_of(&scene.environment, clear),
                    )
                }
                Subject::Flat(list) => (self.draw2d(list, width, height, clear, None)?, None),
                Subject::Space(scene) => (
                    self.draw3d(scene, width, height, clear)?,
                    glow_of(&scene.environment, clear),
                ),
            };
            let fresh = onto.as_ref().is_none_or(|p| p.size() != (width, height));
            if fresh {
                *onto = Some(self.blank(width, height));
            }
            if let Some(picture) = onto {
                self.finish(drawn, glow, over, picture);
            }
            Ok(fresh)
        })
    }

    fn blank(&self, width: u32, height: u32) -> Picture {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("orbe picture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Picture { texture, view }
    }

    /// Runs `pipeline` over all of `onto`.
    fn pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        inputs: &[(u32, wgpu::BindingResource)],
        onto: &wgpu::TextureView,
    ) {
        let entries: Vec<_> = inputs
            .iter()
            .map(|(binding, resource)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: resource.clone(),
            })
            .collect();
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("orbe present"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("orbe present"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: onto,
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
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Finds the glow of `source`, a picture of `size`. Gives what the passes that add it are
    /// told and the glow, when there is any.
    fn glow(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        glow: Option<(orbe_render3d::Glow, Option<[u8; 4]>)>,
        covered: bool,
        (w, h): (u32, u32),
    ) -> (wgpu::Buffer, Option<wgpu::TextureView>) {
        use wgpu::BindingResource::TextureView;
        let mut look = [0.0f32; 8];
        if let Some((glow, backdrop)) = &glow {
            let known = if backdrop.is_some() { 1.0 } else { 0.0 };
            let bytes = backdrop.unwrap_or_default().map(f32::from);
            let head = [glow.intensity, glow.threshold, known, 0.0];
            for (slot, v) in look.iter_mut().zip(head.into_iter().chain(bytes)) {
                *slot = v;
            }
        }
        if let (true, Some(slot)) = (covered, look.get_mut(3)) {
            *slot = 1.0;
        }
        let data: Vec<u8> = look.iter().flat_map(|f| f.to_le_bytes()).collect();
        let look = self.filled("orbe present", &data, wgpu::BufferUsages::UNIFORM);
        let small = glow.is_some().then(|| {
            let size = (w.div_ceil(SHRINK), h.div_ceil(SHRINK));
            [(); 2].map(|()| {
                self.target("orbe glow", size, 1, wgpu::TextureUsages::TEXTURE_BINDING)
                    .create_view(&wgpu::TextureViewDescriptor::default())
            })
        });
        let steps = &self.present;
        if let Some([a, b]) = &small {
            let inputs = [(0, TextureView(source)), (2, look.as_entire_binding())];
            self.pass(encoder, &steps.bright, &inputs, a);
            for _ in 0..2 {
                self.pass(encoder, &steps.across, &[(0, TextureView(a))], b);
                self.pass(encoder, &steps.down, &[(0, TextureView(b))], a);
            }
        }
        (look, small.map(|[a, _]| a))
    }

    /// Adds the glow, leaves the picture as light, no longer multiplied by its opacity, and hands
    /// the work to the card.
    fn lighten(
        &self,
        drawn: Drawn,
        glow: Option<(orbe_render3d::Glow, Option<[u8; 4]>)>,
        size: (u32, u32),
    ) -> wgpu::TextureView {
        use wgpu::BindingResource::TextureView;
        let Drawn {
            mut encoder,
            texture,
        } = drawn;
        let whole = wgpu::TextureViewDescriptor::default();
        let source = texture.create_view(&whole);
        let (look, light) = self.glow(&mut encoder, &source, glow, false, size);
        let usage = wgpu::TextureUsages::TEXTURE_BINDING;
        let out = self.target("orbe light", size, 1, usage);
        let out = out.create_view(&whole);
        let inputs = [
            (0, TextureView(&source)),
            (1, TextureView(light.as_ref().unwrap_or(&source))),
            (2, look.as_entire_binding()),
        ];
        self.pass(&mut encoder, &self.present.lighten, &inputs, &out);
        self.queue.submit(Some(encoder.finish()));
        out
    }

    /// Adds the glow, encodes the picture and hands the work to the card.
    fn finish(
        &self,
        drawn: Drawn,
        glow: Option<(orbe_render3d::Glow, Option<[u8; 4]>)>,
        over: Option<wgpu::Texture>,
        picture: &Picture,
    ) {
        use wgpu::BindingResource::TextureView;
        let Drawn {
            mut encoder,
            texture,
        } = drawn;
        let source = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let over = over.map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()));
        let covered = over.is_some();
        let (look, light) = self.glow(&mut encoder, &source, glow, covered, picture.size());
        let inputs = [
            (0, TextureView(&source)),
            (1, TextureView(light.as_ref().unwrap_or(&source))),
            (2, look.as_entire_binding()),
            (3, TextureView(over.as_ref().unwrap_or(&source))),
        ];
        self.pass(&mut encoder, &self.present.finish, &inputs, &picture.view);
        self.queue.submit(Some(encoder.finish()));
    }

    /// Copies `picture` back from the card, for tests and screenshots.
    pub fn read(&self, picture: &Picture) -> Result<Image, GpuError> {
        let encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let (width, height) = picture.size();
        let row = width as usize * 4;
        let mut bytes = Vec::with_capacity(row * height as usize);
        self.rows(encoder, &picture.texture, row, |line| {
            bytes.extend_from_slice(line);
        })?;
        Ok(Image::from_rgba(width, height, bytes)?)
    }
}
