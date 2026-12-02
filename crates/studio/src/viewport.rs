// SPDX-License-Identifier: MIT
//! The game view: the scene drawn by Orbe's own renderer into a texture.

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use orbe_math::Color;
use orbe_render::{build_draw_list, render, MAX_DIMENSION};
use orbe_scene::SceneTree;

/// Largest side of the picture, in pixels; a bigger view is drawn smaller and stretched.
const MAX_SIDE: u32 = 2048;

/// A cached picture of the scene.
#[derive(Default)]
pub struct Viewport {
    texture: Option<TextureHandle>,
    drawn: Option<(u64, u32, u32, [u32; 4])>,
}

impl Viewport {
    /// The picture of `tree` at `width` x `height` pixels, redrawn only when `revision` or the
    /// size changed. `None` when the scene cannot be drawn at that size.
    pub fn picture(
        &mut self,
        ctx: &Context,
        tree: &SceneTree,
        revision: u64,
        width: u32,
        height: u32,
        clear: Color,
    ) -> Option<&TextureHandle> {
        let width = width.clamp(1, MAX_SIDE.min(MAX_DIMENSION));
        let height = height.clamp(1, MAX_SIDE.min(MAX_DIMENSION));
        let key = (
            revision,
            width,
            height,
            [
                clear.r.to_bits(),
                clear.g.to_bits(),
                clear.b.to_bits(),
                clear.a.to_bits(),
            ],
        );
        if self.drawn != Some(key) {
            let image = render(&build_draw_list(tree), width, height, clear).ok()?;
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
    pub fn key(&self) -> Option<(u64, u32, u32, [u32; 4])> {
        self.drawn
    }
}
