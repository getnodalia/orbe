// SPDX-License-Identifier: MIT
//! The game view: the scene drawn by Orbe's own renderer into a texture.

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use orbe_gpu::Gpu;
use orbe_math::Color;
use orbe_render::{build_draw_list_with, render, Image, Textures, MAX_DIMENSION};
use orbe_render3d::{render3d, Models};
use orbe_scene::SceneTree;

use crate::view3d::{self, Orbit};

/// Largest side of the picture, in pixels; a bigger view is drawn smaller and stretched.
const MAX_SIDE: u32 = 2048;

/// What a picture was drawn for: the scene's revision, the images' generation, the size and the
/// clear colour.
pub type Key = (u64, u64, u32, u32, [u32; 4], Option<(u64, bool)>);

/// How a scene is looked at.
#[derive(Clone, Copy)]
pub enum View<'a> {
    /// On a plane, through the scene's own 2D camera.
    Flat,
    /// In space, through the scene's 3D camera, or through `orbit` when `free` is set or the scene
    /// has none.
    Space {
        /// The editor's camera.
        orbit: &'a Orbit,
        /// Whether the editor's camera is used even when the scene has one.
        free: bool,
    },
}

/// What is drawn: a scene, the images it names, and how often each of them changed.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub tree: &'a SceneTree,
    pub revision: u64,
    pub textures: &'a Textures,
    pub models: &'a Models,
    pub generation: u64,
    pub view: View<'a>,
}

/// Which renderer draws the flat view.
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
}

/// A cached picture of the scene.
pub struct Viewport {
    texture: Option<TextureHandle>,
    drawn: Option<Key>,
    renderer: Renderer,
    /// The graphics device, opened the first time it is wanted; `Some(None)` when there is none.
    gpu: Option<Option<Gpu>>,
}

impl Default for Viewport {
    fn default() -> Self {
        Viewport::new(Renderer::from_env())
    }
}

impl Viewport {
    /// A viewport that draws with `renderer`.
    pub fn new(renderer: Renderer) -> Viewport {
        Viewport {
            texture: None,
            drawn: None,
            renderer,
            gpu: None,
        }
    }

    /// The graphics device for the flat view, opened on first use; `None` when the processor draws.
    fn device(&mut self) -> Option<&Gpu> {
        if self.renderer == Renderer::Cpu {
            return None;
        }
        let keep_software = self.renderer == Renderer::Gpu;
        self.gpu
            .get_or_insert_with(|| {
                // Never OpenGL: the window already owns a context, and a second one can abort the
                // process. A panic while probing the adapters is the same as having none.
                std::panic::catch_unwind(|| Gpu::new_native().ok())
                    .ok()
                    .flatten()
                    .filter(|g| keep_software || !g.is_software())
            })
            .as_ref()
    }

    /// The flat view as an image. A graphics error falls back to the processor, which draws the
    /// same draw list.
    fn flat(
        &mut self,
        tree: &SceneTree,
        textures: &Textures,
        width: u32,
        height: u32,
        clear: Color,
    ) -> Option<Image> {
        let list = build_draw_list_with(tree, textures);
        let on_gpu = self
            .device()
            .and_then(|g| g.render(&list, width, height, clear).ok());
        match on_gpu {
            Some(image) => Some(image),
            None => render(&list, width, height, clear).ok(),
        }
    }

    /// The picture of `tree` at `width` x `height` pixels, redrawn only when `revision`, the
    /// `generation` of `textures` or the size changed. `None` when the scene cannot be drawn at that size.
    pub fn picture(
        &mut self,
        ctx: &Context,
        scene: Scene,
        width: u32,
        height: u32,
        clear: Color,
    ) -> Option<&TextureHandle> {
        let Scene {
            tree,
            revision,
            textures,
            models,
            generation,
            view,
        } = scene;
        let width = width.clamp(1, MAX_SIDE.min(MAX_DIMENSION));
        let height = height.clamp(1, MAX_SIDE.min(MAX_DIMENSION));
        let key = (
            revision,
            generation,
            width,
            height,
            [
                clear.r.to_bits(),
                clear.g.to_bits(),
                clear.b.to_bits(),
                clear.a.to_bits(),
            ],
            match view {
                View::Flat => None,
                View::Space { orbit, free } => Some((orbit.stamp(), free)),
            },
        );
        if self.drawn != Some(key) {
            let image = match view {
                View::Flat => self.flat(tree, textures, width, height, clear)?,
                View::Space { orbit, free } => {
                    let scene = view3d::prepare_with(tree, models, orbit, free);
                    render3d(&scene, width, height, clear).ok()?
                }
            };
            let pixels = ColorImage::from_rgba_unmultiplied(
                [image.width() as usize, image.height() as usize],
                image.pixels(),
            );
            match &mut self.texture {
                Some(t) => t.set(pixels, TextureOptions::LINEAR),
                None => {
                    self.texture =
                        Some(ctx.load_texture("game-view", pixels, TextureOptions::LINEAR));
                }
            }
            self.drawn = Some(key);
        }
        self.texture.as_ref()
    }

    /// Forgets the picture, so the next one is drawn whatever the revision.
    pub fn forget(&mut self) {
        self.drawn = None;
    }

    /// What the picture was last drawn for.
    #[cfg(test)]
    pub fn key(&self) -> Option<Key> {
        self.drawn
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_core::Variant;
    use orbe_math::Vec2;

    fn scene() -> SceneTree {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let r = t.add_child(root, "Box", "ColorRect").unwrap();
        t.set_property(r, "position", Variant::Vec2(Vec2::new(8.0, 4.0)))
            .unwrap();
        t.set_property(r, "size", Variant::Vec2(Vec2::new(16.0, 12.0)))
            .unwrap();
        t.set_property(r, "color", Variant::Color(Color::new(1.0, 0.25, 0.0, 1.0)))
            .unwrap();
        t
    }

    #[test]
    fn the_processor_is_used_when_asked_for_and_the_graphics_card_draws_the_same_picture() {
        let tree = scene();
        let textures = Textures::default();
        let clear = Color::new(0.0, 0.0, 0.0, 1.0);
        let mut cpu = Viewport::new(Renderer::Cpu);
        assert!(cpu.device().is_none());
        let reference = cpu.flat(&tree, &textures, 32, 24, clear).unwrap();
        let mut gpu = Viewport::new(Renderer::Gpu);
        if gpu.device().is_none() {
            eprintln!("skipped: no graphics adapter");
            return;
        }
        let drawn = gpu.flat(&tree, &textures, 32, 24, clear).unwrap();
        assert_eq!((drawn.width(), drawn.height()), (32, 24));
        // A rectangle on whole pixels has no antialiased edge, so the pictures agree to rounding.
        let worst = reference
            .pixels()
            .iter()
            .zip(drawn.pixels())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(worst <= 2, "the pictures differ by {worst}");
    }

    #[test]
    fn a_software_adapter_is_left_to_the_processor_unless_forced() {
        let mut auto = Viewport::new(Renderer::Auto);
        let mut forced = Viewport::new(Renderer::Gpu);
        if let Some(g) = forced.device() {
            assert_eq!(auto.device().is_some(), !g.is_software());
        }
    }
}
