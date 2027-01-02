// SPDX-License-Identifier: MIT
//! Orbe's wgpu backend for the 2D and 3D renderers.
//!
//! [`Gpu::render3d`] draws an [`orbe_render3d::Scene3d`] as the CPU rasteriser of that crate does.
//!
//! [`Gpu`] draws the same [`orbe_render::DrawList`] the CPU rasteriser draws, offscreen, and gives
//! back an [`orbe_render::Image`]. The CPU rasteriser is the oracle: this backend is tested
//! against it. Blending happens in linear light on a 16-bit float target and the result is encoded
//! with the same function as the CPU path, so both agree except for the anti-aliasing of edges.
//! Sprites are drawn too: each texture is uploaded as float RGBA, kept while it is
//! in use and filtered in the shader. 2D lights and their shadows are drawn first, into a map of the
//! light at each pixel that the shapes are multiplied with.
//!
//! Creating a [`Gpu`] fails with [`GpuError::NoAdapter`] when the machine has no usable graphics
//! device; callers fall back to the CPU rasteriser.

mod coat;
mod flat;
mod flat_coat;
mod mist;
mod present;
mod three;

pub use present::{Picture, Subject};

use orbe_render::{srgb_byte, Image, RenderError, Texture};
use std::fmt;
use std::sync::{OnceLock, PoisonError};

/// Most vertices one frame may use, flat and textured together.
pub const MAX_VERTICES: usize = 4_000_000;

const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const SAMPLES: u32 = 4;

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
        // In a page the device is asked for before the game starts, and shared with it.
        if self == Renderer::Cpu || cfg!(target_arch = "wasm32") {
            return None;
        }
        std::panic::catch_unwind(|| Gpu::new_native().ok())
            .ok()
            .flatten()
            .filter(|g| self == Renderer::Gpu || !g.is_software())
    }

    /// Whether this choice has an adapter to draw with, without opening it.
    pub fn has_card(self) -> bool {
        if self == Renderer::Cpu {
            return false;
        }
        let kind = std::panic::catch_unwind(|| {
            let found = pollster::block_on(find_adapter(native_backends()));
            found.ok().map(|a| a.get_info().device_type)
        });
        match kind.ok().flatten() {
            Some(wgpu::DeviceType::Cpu) => self == Renderer::Gpu,
            found => found.is_some(),
        }
    }
}

/// Waits for what the device says about a finished piece of work.
#[cfg(not(target_arch = "wasm32"))]
fn verdict(told: impl std::future::Future<Output = Option<wgpu::Error>>) -> Option<wgpu::Error> {
    pollster::block_on(told)
}

/// A page cannot wait. WebGL answers at once; WebGPU answers after the frame, too late to draw it
/// another way, so its complaint goes to the browser's console and the frame counts as drawn.
#[cfg(target_arch = "wasm32")]
fn verdict(
    told: impl std::future::Future<Output = Option<wgpu::Error>> + 'static,
) -> Option<wgpu::Error> {
    let mut told = Box::pin(told);
    let mut nobody = std::task::Context::from_waker(std::task::Waker::noop());
    match told.as_mut().poll(&mut nobody) {
        std::task::Poll::Ready(error) => error,
        std::task::Poll::Pending => {
            wasm_bindgen_futures::spawn_local(async move {
                if let Some(error) = told.await {
                    web_sys::console::error_1(&error.to_string().into());
                }
            });
            None
        }
    }
}

/// The native graphics APIs: Vulkan, Metal and Direct3D 12, leaving OpenGL out.
pub fn native_backends() -> wgpu::Backends {
    wgpu::Backends::PRIMARY
}

/// The best adapter among `backends`: the powerful one where a machine has two.
async fn find_adapter(backends: wgpu::Backends) -> Result<wgpu::Adapter, GpuError> {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backends;
    wgpu::Instance::new(descriptor)
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })
        .await
        .map_err(|_| GpuError::NoAdapter)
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
    /// A shape that only the CPU rasteriser can draw, such as one that crosses itself.
    Shape,
    /// Reading the result back failed.
    Readback(String),
}

impl fmt::Display for GpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GpuError::NoAdapter => f.write_str("no graphics adapter is available"),
            GpuError::Device(e) => write!(f, "could not create a graphics device: {e}"),
            GpuError::Image(e) => write!(f, "{e}"),
            GpuError::TooManyVertices => f.write_str("the frame has too many vertices"),
            GpuError::Shape => f.write_str("a shape is too intricate for the graphics card"),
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

/// A graphics device ready to draw 2D draw lists offscreen.
pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_name: String,
    software: bool,
    /// Scenes are drawn at twice the size when they are not too large.
    smooth: bool,
    space: three::Pipelines,
    flat: flat::Pipelines,
    present: present::Pipelines,
    pictures: std::sync::Mutex<flat::Pictures>,
    cache: std::sync::Mutex<three::Cache>,
}

/// A picture whose drawing is written down but not handed to the card yet.
struct Drawn {
    encoder: wgpu::CommandEncoder,
    /// Premultiplied linear light, in [`COLOR_FORMAT`].
    texture: wgpu::Texture,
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
        pollster::block_on(Self::open(native_backends()))
    }

    async fn open(backends: wgpu::Backends) -> Result<Gpu, GpuError> {
        let adapter = find_adapter(backends).await?;
        let info = adapter.get_info();
        let adapter_name = info.name;
        let software = info.device_type == wgpu::DeviceType::Cpu;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .map_err(|e| GpuError::Device(e.to_string()))?;
        Self::on(device, queue, adapter_name, software)
    }

    /// Draws with the device a window already has, so that its pictures can be shown in it
    /// without leaving the card (see [`Gpu::draw_onto`]).
    pub fn sharing(
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Gpu, GpuError> {
        let info = adapter.get_info();
        let software = info.device_type == wgpu::DeviceType::Cpu;
        Self::on(device.clone(), queue.clone(), info.name, software)
    }

    fn on(
        device: wgpu::Device,
        queue: wgpu::Queue,
        adapter_name: String,
        software: bool,
    ) -> Result<Gpu, GpuError> {
        let invalid = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let gpu = Gpu {
            space: three::Pipelines::new(&device, software),
            flat: flat::Pipelines::new(&device),
            present: present::Pipelines::new(&device),
            pictures: Default::default(),
            cache: Default::default(),
            device,
            queue,
            adapter_name,
            software,
            smooth: true,
        };
        match verdict(invalid.pop()) {
            Some(error) => Err(GpuError::Device(error.to_string())),
            None => Ok(gpu),
        }
    }

    /// Runs `work` so that a device that refuses something gives an error, instead of taking the
    /// program with it.
    fn guarded<T>(&self, work: impl FnOnce() -> Result<T, GpuError>) -> Result<T, GpuError> {
        let invalid = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let memory = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let done = work();
        let failed = [verdict(memory.pop()), verdict(invalid.pop())];
        if let Some(error) = failed.into_iter().flatten().next() {
            *self.cache.lock().unwrap_or_else(PoisonError::into_inner) = Default::default();
            *self.pictures.lock().unwrap_or_else(PoisonError::into_inner) = Default::default();
            return Err(GpuError::Device(error.to_string()));
        }
        done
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

    /// Uploads `texture` with all its halves, in numbers of 16 bits that the card mixes by itself.
    fn upload_fine(&self, texture: &Texture, max_side: u32) -> Result<wgpu::TextureView, GpuError> {
        let (w, h) = (texture.width(), texture.height());
        if w > max_side || h > max_side {
            return Err(GpuError::Image(RenderError::TooLarge));
        }
        let on_card = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("orbe 3d picture"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: w.max(h).max(1).ilog2() + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let write = |level: u32, picture: &Texture| {
            let all = picture.texels().as_flattened().iter();
            let data: Vec<u8> = all.flat_map(|f| half(*f).to_le_bytes()).collect();
            let (width, height) = (picture.width(), picture.height());
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    mip_level: level,
                    ..on_card.as_image_copy()
                },
                &data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 8),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        };
        write(0, texture);
        let mut last = texture.halved();
        for level in 1.. {
            let Some(picture) = last else { break };
            write(level, &picture);
            last = picture.halved();
        }
        Ok(on_card.create_view(&wgpu::TextureViewDescriptor::default()))
    }

    /// Whether a scene is drawn at twice the size for smooth edges, when it is not too large. It
    /// is until told otherwise; without it a picture takes a fourth of the work.
    pub fn set_smooth(&mut self, smooth: bool) {
        self.smooth = smooth;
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

    /// Hands `drawn` to the card and reads the float picture back.
    fn read_back(&self, drawn: Drawn) -> Result<Image, GpuError> {
        let Drawn { encoder, texture } = drawn;
        let (width, height) = (texture.width(), texture.height());
        let mut bytes: Vec<u8> = Vec::with_capacity(width as usize * height as usize * 4);
        let table = opaque_bytes();
        self.rows(encoder, &texture, width as usize * 8, |row| {
            for texel in row.as_chunks::<8>().0 {
                let [r0, r1, g0, g1, b0, b1, a0, a1] = *texel;
                let halves = [[r0, r1], [g0, g1], [b0, b1], [a0, a1]].map(u16::from_le_bytes);
                bytes.extend(to_bytes(halves, table));
            }
        })?;
        Ok(Image::from_rgba(width, height, bytes)?)
    }

    /// Submits `encoder` and gives each row of `texture`, `row_bytes` long, to `each`.
    fn rows(
        &self,
        mut encoder: wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        row_bytes: usize,
        mut each: impl FnMut(&[u8]),
    ) -> Result<(), GpuError> {
        let device = &self.device;
        let height = texture.height();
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
            texture.size(),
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
        for row in data.chunks(padded).take(height as usize) {
            each(row.get(..row_bytes).unwrap_or(&[]));
        }
        drop(data);
        readback.unmap();
        Ok(())
    }
}

/// `v` in 16 bits, to the nearest; what does not fit is as large as can be, and what is not a
/// number is nothing.
fn half(v: f32) -> u16 {
    let bits = v.abs().min(65504.0).to_bits();
    let sign = if v.is_sign_negative() { 0x8000 } else { 0 };
    if v.is_nan() || bits < 0x3300_0000 {
        return 0;
    }
    let exponent = bits >> 23;
    let (from, places) = if exponent < 113 {
        // Too small for an exponent of its own.
        ((bits & 0x7f_ffff) | 0x80_0000, 126 - exponent)
    } else {
        (bits - (112 << 23), 13)
    };
    let (kept, rest, middle) = (
        from >> places,
        from & ((1 << places) - 1),
        1 << (places - 1),
    );
    let up = rest > middle || (rest == middle && kept & 1 == 1);
    sign | (kept + u32::from(up)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    // WebGL refuses any other size, and a game in a web page would then be drawn without the
    // card, a frame every few seconds.
    #[test]
    fn sixteen_bits_keep_a_number() {
        for (v, bits) in [
            (0.0, 0),
            (1.0, 0x3c00),
            (-2.0, 0xc000),
            (0.5, 0x3800),
            (65504.0, 0x7bff),
            (1.0e9, 0x7bff),
            (f32::INFINITY, 0x7bff),
            (f32::NAN, 0),
            (5.960_464_5e-8, 1),
            (6.103_515_6e-5, 0x0400),
            (0.333_251_95, 0x3555),
            (1.0e-30, 0),
        ] {
            assert_eq!(super::half(v), bits, "{v}");
        }
    }

    #[test]
    fn every_shader_suits_webgl() {
        for source in [
            flat::shaders(),
            three::shaders(),
            coat::shaders(),
            mist::shaders(),
        ]
        .concat()
        {
            let module = naga::front::wgsl::parse_str(&source).expect("a shader that parses");
            for (_, global) in module.global_variables.iter() {
                let name = global.name.as_deref().unwrap_or("?");
                match global.space {
                    naga::AddressSpace::Uniform => {
                        let size = module.types[global.ty].inner.size(module.to_ctx());
                        assert_eq!(size % 16, 0, "{name} takes {size} bytes");
                    }
                    naga::AddressSpace::Storage { .. } => panic!("{name}: WebGL has no storage"),
                    _ => {}
                }
            }
            for depths in ["seen", "shadow_maps"] {
                let raw = format!("textureLoad({depths}");
                assert!(!source.contains(&raw), "{depths} is read without a sampler");
            }
        }
    }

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
