// SPDX-License-Identifier: MIT
//! Shows the pictures Orbe draws in a window, for the editor and for exported games alike.
//!
//! With a graphics card, the window and the engine use the same device (Vulkan, Metal or Direct3D
//! 12) and each picture goes from one to the other without leaving the card. Without one, the
//! window uses OpenGL and the processor draws. Whatever the card refuses, the processor draws.

use eframe::egui_wgpu::RenderState;
use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use orbe_gpu::{Gpu, Picture, Renderer, Subject};
use orbe_math::Color;
use orbe_render::Image;
use std::cell::Cell;
use std::rc::Rc;

/// Opens a window titled `title` with the graphics `choice` asks for, and OpenGL when they cannot
/// be used. `create` is called once.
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
        }
    }

    /// The graphics device, opened on first use; `None` when the processor draws.
    pub fn device(&mut self) -> Option<&Gpu> {
        let (choice, window) = (self.choice, &self.window);
        self.gpu
            .get_or_insert_with(|| {
                let shared = window
                    .as_ref()
                    .and_then(|w| Gpu::sharing(&w.adapter, &w.device, &w.queue).ok());
                shared.or_else(|| choice.open())
            })
            .as_ref()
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
        let Ok(fresh) = gpu.draw_onto(subject, width, height, clear, &mut self.shared) else {
            return false;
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
        let on_card = self.device().and_then(|gpu| {
            match subject {
                Subject::Flat(list) => gpu.render(list, width, height, clear),
                Subject::Space(scene) => gpu.render3d(scene, width, height, clear),
            }
            .ok()
        });
        on_card.or_else(|| {
            match subject {
                Subject::Flat(list) => orbe_render::render(list, width, height, clear),
                Subject::Space(scene) => orbe_render3d::render3d(scene, width, height, clear),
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
