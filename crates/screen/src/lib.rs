// SPDX-License-Identifier: MIT
//! Shows the pictures Orbe draws in a window, for the editor and for exported games alike.
//!
//! With a graphics card, the window and the engine use the same device (Vulkan, Metal or Direct3D
//! 12) and each picture goes from one to the other without leaving the card. Without one, the
//! window uses OpenGL and the processor draws. Whatever the card refuses, the processor draws. In a
//! web page the device is WebGL.

mod mouse;

pub use mouse::Mouse;

use eframe::egui_wgpu::RenderState;
use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use orbe_gpu::{Gpu, Picture, Renderer, Subject};
use orbe_math::Color;
use orbe_render::{Font, Image, Textures};
#[cfg(not(target_arch = "wasm32"))]
use std::cell::Cell;
#[cfg(not(target_arch = "wasm32"))]
use std::rc::Rc;
use std::sync::OnceLock;

/// Opens a window titled `title` with the graphics `choice` asks for, and OpenGL when they cannot
/// be used. `create` is called once.
#[cfg(not(target_arch = "wasm32"))]
pub fn run(
    title: &str,
    choice: Renderer,
    viewport: egui::ViewportBuilder,
    create: impl FnOnce(
            &eframe::CreationContext<'_>,
        ) -> Result<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>>
        + 'static,
) -> eframe::Result {
    // Taken by the window that opens, so what is left tells whether one did.
    let create = Rc::new(Cell::new(Some(create)));
    let open = |renderer: eframe::Renderer| {
        let mine = Rc::clone(&create);
        let mut options = eframe::NativeOptions {
            viewport: viewport.clone(),
            renderer,
            ..Default::default()
        };
        if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup
        {
            setup.instance_descriptor.backends = orbe_gpu::native_backends();
        }
        eframe::run_native(
            title,
            options,
            Box::new(move |cc| match mine.take() {
                Some(create) => create(cc),
                None => Err("the window was made twice".into()),
            }),
        )
    };
    if choice.has_card() {
        let result = open(eframe::Renderer::Wgpu);
        let unused = create.take();
        match (result, unused) {
            (Err(e), Some(unused)) => {
                eprintln!("orbe: the graphics card cannot draw the window, OpenGL will: {e}");
                create.set(Some(unused));
            }
            (result, _) => return result,
        }
    }
    open(eframe::Renderer::Glow)
}

/// Where the last picture is.
#[derive(Clone, Copy, PartialEq)]
enum Latest {
    None,
    Shared,
    Copied,
}

/// The picture a window shows, and what draws it.
pub struct Screen {
    choice: Renderer,
    /// The window's own device, when it draws with one.
    window: Option<RenderState>,
    /// The engine's device, opened for the first picture; `Some(None)` when there is none.
    gpu: Option<Option<Gpu>>,
    /// The picture on the card and the name the window knows it by.
    shared: Option<Picture>,
    name: Option<TextureId>,
    /// The picture copied from the processor.
    copied: Option<TextureHandle>,
    latest: Latest,
    /// What the card refused last, so that it is told once.
    refused: Option<String>,
}

impl Screen {
    /// Draws as `choice` says into the window that `window` draws, if it draws with a card.
    pub fn new(choice: Renderer, window: Option<RenderState>) -> Screen {
        Screen {
            choice,
            window: window.filter(|_| choice != Renderer::Cpu),
            gpu: None,
            shared: None,
            name: None,
            copied: None,
            latest: Latest::None,
            refused: None,
        }
    }

    /// The graphics device, opened on first use; `None` when the processor draws.
    pub fn device(&mut self) -> Option<&Gpu> {
        if self.gpu.is_none() {
            let shared = self
                .window
                .as_ref()
                .map(|w| Gpu::sharing(&w.adapter, &w.device, &w.queue));
            let shared = match shared {
                Some(Err(e)) => {
                    self.refuse(&e.to_string());
                    None
                }
                Some(Ok(gpu)) => Some(gpu),
                None => None,
            };
            self.gpu = Some(shared.or_else(|| self.choice.open()));
        }
        self.gpu.as_ref().and_then(Option::as_ref)
    }

    /// Whether a card draws a scene at twice the size for smooth edges, when it is not too large.
    pub fn set_smooth(&mut self, smooth: bool) {
        if let Some(Some(gpu)) = &mut self.gpu {
            gpu.set_smooth(smooth);
        }
    }

    /// Tells why the card did not draw, once for each reason: the processor draws the same picture,
    /// only much slower, so nothing else would show it.
    fn refuse(&mut self, why: &str) {
        if self.refused.as_deref() == Some(why) {
            return;
        }
        let told = format!("orbe: the graphics card cannot draw this, the processor will: {why}");
        #[cfg(target_arch = "wasm32")]
        web_sys::console::warn_1(&told.into());
        #[cfg(not(target_arch = "wasm32"))]
        eprintln!("{told}");
        self.refused = Some(why.to_string());
    }

    /// Draws `subject` and keeps it as the picture to show. Whether there is one now.
    pub fn draw(
        &mut self,
        ctx: &Context,
        subject: Subject,
        width: u32,
        height: u32,
        clear: Color,
    ) -> bool {
        if self.window.is_some() && self.share(subject, width, height, clear) {
            self.latest = Latest::Shared;
            return true;
        }
        let Some(image) = self.image(subject, width, height, clear) else {
            return false;
        };
        let pixels = ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize],
            image.pixels(),
        );
        match &mut self.copied {
            Some(t) => t.set(pixels, TextureOptions::LINEAR),
            None => {
                self.copied = Some(ctx.load_texture("orbe", pixels, TextureOptions::LINEAR));
            }
        }
        self.latest = Latest::Copied;
        true
    }

    /// Draws `subject` on the window's own device. Whether it could.
    fn share(&mut self, subject: Subject, width: u32, height: u32, clear: Color) -> bool {
        self.device();
        let (Some(window), Some(Some(gpu))) = (&self.window, &self.gpu) else {
            return false;
        };
        let fresh = match gpu.draw_onto(subject, width, height, clear, &mut self.shared) {
            Ok(fresh) => fresh,
            Err(e) => {
                self.refuse(&e.to_string());
                return false;
            }
        };
        let Some(picture) = &self.shared else {
            return false;
        };
        if fresh || self.name.is_none() {
            let filter = eframe::wgpu::FilterMode::Linear;
            let mut renderer = window.renderer.write();
            match self.name {
                Some(name) => renderer.update_egui_texture_from_wgpu_texture(
                    &window.device,
                    picture.view(),
                    filter,
                    name,
                ),
                None => {
                    let name =
                        renderer.register_native_texture(&window.device, picture.view(), filter);
                    self.name = Some(name);
                }
            }
        }
        true
    }

    /// `subject` as an image in memory. A graphics error falls back to the processor, which draws
    /// the same things. `None` when it cannot be drawn at that size.
    pub fn image(
        &mut self,
        subject: Subject,
        width: u32,
        height: u32,
        clear: Color,
    ) -> Option<Image> {
        if let Subject::Both(scene, list) = subject {
            // What lies over the scene sees it.
            if list.sees_behind() {
                let on_card = self.device().and_then(|gpu| {
                    let mut onto = None;
                    gpu.draw_onto(subject, width, height, clear, &mut onto)
                        .ok()?;
                    gpu.read(onto.as_ref()?).ok()
                });
                return on_card.or_else(|| {
                    let under = self.image(Subject::Space(scene), width, height, clear)?;
                    orbe_render::render_on(list, &under).ok()
                });
            }
            let mut image = self.image(Subject::Space(scene), width, height, clear)?;
            let nothing = Color::new(0.0, 0.0, 0.0, 0.0);
            if let Some(over) = self.image(Subject::Flat(list), width, height, nothing) {
                image.lay(&over);
            }
            return Some(image);
        }
        let on_card = self.device().and_then(|gpu| {
            match subject {
                Subject::Flat(list) => gpu.render(list, width, height, clear),
                Subject::Space(scene) | Subject::Both(scene, _) => {
                    gpu.render3d(scene, width, height, clear)
                }
            }
            .ok()
        });
        on_card.or_else(|| {
            match subject {
                Subject::Flat(list) => orbe_render::render(list, width, height, clear),
                Subject::Space(scene) | Subject::Both(scene, _) => {
                    orbe_render3d::render3d(scene, width, height, clear)
                }
            }
            .ok()
        })
    }

    /// The picture drawn last, for an [`egui::Image`].
    pub fn picture(&self) -> Option<egui::load::SizedTexture> {
        match self.latest {
            Latest::None => None,
            Latest::Shared => {
                let (w, h) = self.shared.as_ref()?.size();
                Some((self.name?, egui::vec2(w as f32, h as f32)).into())
            }
            Latest::Copied => self.copied.as_ref().map(Into::into),
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        if let (Some(window), Some(name)) = (&self.window, &self.name) {
            window.renderer.write().free_texture(name);
        }
    }
}

/// An empty store of images and fonts whose plain letters are Nodalia Arco.
pub fn textures() -> Textures {
    static PLAIN: OnceLock<Option<Font>> = OnceLock::new();
    let [_, medium, ..] = nodalia_arco::UI;
    let plain = PLAIN.get_or_init(|| Font::from_bytes(medium.to_vec()).ok());
    let mut textures = Textures::new();
    if let Some(font) = plain {
        textures.set_plain_font(font.clone());
    }
    textures
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_render::DrawList;

    const CLEAR: Color = Color::new(0.2, 0.4, 0.6, 1.0);

    fn list() -> DrawList {
        DrawList {
            items: Vec::new(),
            camera: None,
            lighting: None,
            time: 0.0,
        }
    }

    #[test]
    fn the_processor_is_used_when_asked_for() {
        let mut screen = Screen::new(Renderer::Cpu, None);
        assert!(screen.device().is_none());
        assert!(screen.picture().is_none());
        let ctx = Context::default();
        assert!(screen.draw(&ctx, Subject::Flat(&list()), 32, 24, CLEAR));
        assert_eq!(screen.picture().unwrap().size, egui::vec2(32.0, 24.0));
        assert!(!screen.draw(&ctx, Subject::Flat(&list()), 0, 24, CLEAR));
        assert!(screen.picture().is_some(), "the last picture stays");
    }

    #[test]
    fn menus_are_laid_over_a_scene_in_space() {
        let mut screen = Screen::new(Renderer::Cpu, None);
        let mut menus = list();
        menus.items.push(orbe_render::DrawItem {
            world: orbe_math::Transform2D::default(),
            z: 0,
            shape: orbe_render::Shape::Rect(orbe_math::Vec2::new(8.0, 24.0)),
            color: Color::new(1.0, 0.0, 0.0, 1.0),
            fixed: true,
            coat: None,
        });
        let scene = orbe_render3d::Scene3d::default();
        let bare = screen.image(Subject::Space(&scene), 32, 24, CLEAR).unwrap();
        let both = Subject::Both(&scene, &menus);
        let shown = screen.image(both, 32, 24, CLEAR).unwrap();
        assert_eq!(shown.pixel(4, 12), Some([255, 0, 0, 255]));
        assert_eq!(shown.pixel(20, 12), bare.pixel(20, 12));
    }

    #[test]
    fn a_filter_over_a_scene_in_space_sees_it() {
        let mut tree = orbe_scene::SceneTree::new("Menu", "ColorRect").unwrap();
        let size = orbe_core::Variant::Vec2(orbe_math::Vec2::new(16.0, 24.0));
        let root = tree.root();
        tree.set_property(root, "size", size).unwrap();
        let file = orbe_core::Variant::from("a.paint");
        tree.set_property(root, "paint", file).unwrap();
        let source = "orbe_paint 1\ncolor = behind(screen).zyx";
        let paint = orbe_paint::Paint::parse(source).unwrap();
        let coat = orbe_render::Coat::new(paint, Default::default());
        let mut textures = Textures::new();
        textures.insert_coat("a.paint", std::sync::Arc::new(coat));
        let menus = orbe_render::build_draw_list_with(&tree, &textures);
        let scene = orbe_render3d::Scene3d::default();
        for renderer in [Renderer::Cpu, Renderer::Gpu] {
            let mut screen = Screen::new(renderer, None);
            let bare = screen.image(Subject::Space(&scene), 32, 24, CLEAR).unwrap();
            let both = Subject::Both(&scene, &menus);
            let shown = screen.image(both, 32, 24, CLEAR).unwrap();
            let [r, g, b, _] = bare.pixel(4, 12).unwrap();
            let seen = shown.pixel(4, 12).unwrap();
            let near = |(a, b): (u8, &u8)| a.abs_diff(*b) < 3;
            assert!([b, g, r].into_iter().zip(&seen).all(near), "{seen:?}");
            assert!(r.abs_diff(b) > 20);
            assert_eq!(shown.pixel(20, 12), bare.pixel(20, 12));
        }
    }

    #[test]
    fn a_software_adapter_is_left_to_the_processor_unless_forced() {
        let mut auto = Screen::new(Renderer::Auto, None);
        let mut forced = Screen::new(Renderer::Gpu, None);
        if let Some(gpu) = forced.device() {
            assert_eq!(auto.device().is_some(), !gpu.is_software());
            assert_eq!(Renderer::Auto.has_card(), !gpu.is_software());
            assert!(Renderer::Gpu.has_card());
        }
        assert!(!Renderer::Cpu.has_card());
    }
}
