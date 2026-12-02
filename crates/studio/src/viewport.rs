// SPDX-License-Identifier: MIT
//! The game view: the scene drawn by Orbe's own renderer into a texture.

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use orbe_math::Color;
use orbe_render::{build_draw_list_with, render, Textures, MAX_DIMENSION};
use orbe_render3d::render3d;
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
    pub generation: u64,
    pub view: View<'a>,
}

/// A cached picture of the scene.
#[derive(Default)]
pub struct Viewport {
    texture: Option<TextureHandle>,
    drawn: Option<Key>,
}

impl Viewport {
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
                View::Flat => {
                    render(&build_draw_list_with(tree, textures), width, height, clear).ok()?
                }
                View::Space { orbit, free } => {
                    render3d(&view3d::prepare(tree, orbit, free), width, height, clear).ok()?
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
