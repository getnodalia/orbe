// SPDX-License-Identifier: MIT
//! Orbe's 2D renderer.
//!
//! Rendering has two steps, so that every backend draws exactly the same thing:
//!
//! 1. [`build_draw_list`] walks a [`orbe_scene::SceneTree`] and produces a [`DrawList`]: shapes in
//!    painting order with their world transform, colour and camera already resolved.
//! 2. A backend draws the list. [`render`] is the CPU reference rasteriser; it is the oracle the
//!    GPU backend is tested against and it works without a window or a graphics card.
//!
//! Nothing here panics on hostile scenes: non-finite numbers, huge sizes and malformed property
//! values are skipped or refused with a [`RenderError`].
//!
//! Colours are linear; [`Image`] holds 8-bit sRGB-encoded RGBA, as a display wants it.
//!
//! Scene properties read: `position`, `rotation` (radians), `scale`, `z_index` (relative to the
//! parent), `visible` and `modulate` on every node (they inherit down the tree), with `self_modulate`, `z_as_relative`,
//! `y_sort_enabled`, `show_behind_parent` and, on controls, `clip_contents` and `pivot_offset`; `size` and
//! `color` on `ColorRect`; `polygon`, `color`, `vertex_colors`, `texture` and its `uv`,
//! `texture_offset`, `texture_rotation`, `texture_scale` and `texture_repeat` on `Polygon2D`; `points`, `handles`, `smooth`, `width`, `closed` and `color` on `Line2D`, with
//! `width_curve`, `gradient`, `joint_mode`, `sharp_limit`, `round_precision`, `begin_cap_mode`,
//! `end_cap_mode`, `texture` and `texture_mode`; `text`, `font_size` (the height of eight font pixels, default 16) and `color` on `Label`, drawn with the font named by `font` (a path in the [`Textures`] store) at `font_size` pixels per em, smoothed, or with the store's plain font when there is none, or with built-in pixel letters when that is not set either or `font` is `pixel`; `texture` (a path in the [`Textures`] store given to [`build_draw_list_with`]), `size`,
//! `centered`, `texture_filter` (`"nearest"` or `"linear"`) and `color` on `Sprite2D`; `position`
//! and `zoom` on `Camera2D`.

mod clip;
mod coat;
mod draw;
mod faces;
mod font;
mod lights;
mod mask;
mod mesh;
mod order;
mod particles;
mod pick;
mod pictures;
mod raster;
mod skin;
mod stripe;
mod text;
mod texture;
mod viewport;
mod widgets;
pub use widgets::letter_widths;

pub use coat::{
    paint_of, paint_settings, paint_value, Backdrop, Coat, Told, Worn, MAX_LOOKS, PAINT,
    PAINT_VALUES,
};
pub use draw::{
    build_draw_list, build_draw_list_at, build_draw_list_with, Camera, DrawItem, DrawList, Shape,
    View, FULL_UV, MAX_POLYGON_POINTS,
};
pub use faces::{Corner, Faces};
pub use font::{Block, Font, TextBitmap, MAX_FONT_BYTES, MAX_FONT_PIXELS};
pub use lights::{Light, Lighting, MAX_LIGHTS, MAX_WALLS, PLAIN_RADIUS};
pub use mesh::{
    build_batches, build_mesh, triangulate, Batch, CoatVertex, TexVertex, Vertex,
    MAX_TRIANGULATED_POINTS,
};

/// The font file a control's text is drawn with; `None` when it has none of its own.
pub fn font(tree: &orbe_scene::SceneTree, h: orbe_core::Handle<orbe_scene::Node>) -> Option<&str> {
    orbe_ui::font(tree, h).filter(|path| *path != PIXEL_FONT)
}
pub use orbe_core::{share, workers};
pub use pick::{
    bare_guides, guide, guides, image_delta_to_world, image_to_world, outline, parent_world, pick,
    scene_camera, world_to_image, world_transform, Guide, Shown,
};
pub use pictures::{picture_paths, PICTURE_KEYS};
pub use raster::{
    check_size, render, render_on, srgb_byte, Image, RenderError, MAX_DIMENSION, MAX_PIXELS,
};
pub use text::{measure as measure_text, runs as text_runs, MAX_LABEL_CHARS};
pub use texture::{Filter, Fonts, Texture, Textures, MAX_FONTS, MAX_TEXTURES, PIXEL_FONT};
