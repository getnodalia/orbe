// SPDX-License-Identifier: MIT
//! Turns a scene tree into a painting-ordered list of shapes.

use crate::clip::Clip;
use crate::coat::{self, Worn};
use crate::faces::Faces;
use crate::lights::{self, Lighting, MAX_LIGHTS};
use crate::texture::{Filter, Texture, Textures};
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Transform2D, Vec2};
use orbe_scene::{Node, SceneTree};
use orbe_tiles::rules::Rules;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

/// Most points a polygon may have; longer ones are skipped.
pub const MAX_POLYGON_POINTS: usize = 65_536;

/// Most points a `Line2D` may have; longer ones are skipped (each segment becomes shapes).
pub const MAX_LINE_POINTS: usize = 4096;

/// What to draw.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// A rectangle from the local origin to `size`.
    Rect(Vec2),
    /// A filled polygon in local coordinates.
    Polygon(Vec<Vec2>),
    /// A rectangle from the local origin to `size`, painted with a texture (multiplied by the
    /// item's colour).
    Sprite {
        /// Size in local units.
        size: Vec2,
        /// The image.
        texture: Arc<Texture>,
        /// How texels are sampled.
        filter: Filter,
        /// The part of the image that is shown, as `[u0, v0, u1, v1]` in `0..=1`: the whole image
        /// is `FULL_UV`, a frame of a sheet is a smaller rectangle, and a flipped sprite swaps the
        /// ends.
        uv: [f32; 4],
    },
    /// Triangles with a colour at each corner, and a picture or none.
    Faces(Arc<Faces>),
}

impl Shape {
    /// Its corners, in local coordinates; those of the box around it when it is in triangles.
    pub(crate) fn corners(&self) -> Cow<'_, [Vec2]> {
        match self {
            Shape::Rect(s) | Shape::Sprite { size: s, .. } => Cow::Owned(vec![
                Vec2::ZERO,
                Vec2::new(s.x, 0.0),
                *s,
                Vec2::new(0.0, s.y),
            ]),
            Shape::Polygon(p) => Cow::Borrowed(p),
            Shape::Faces(f) => Cow::Owned(f.frame()),
        }
    }
}

/// A circle as the polygon that draws it.
fn disc(middle: Vec2, radius: f32) -> Vec<Vec2> {
    const SIDES: u16 = 32;
    (0..SIDES)
        .map(|i| {
            let turn = f32::from(i) / f32::from(SIDES) * std::f32::consts::TAU;
            Vec2::new(
                middle.x + radius * turn.cos(),
                middle.y + radius * turn.sin(),
            )
        })
        .collect()
}

/// Most columns or rows a sprite sheet may be cut into.
const MAX_CELLS: i64 = 4096;

/// How a `Sprite2D` shows its texture: the number of columns and rows the image is cut into
/// (`hframes`, `vframes`), and the rectangle of the one picked by `frame`, counted along the rows
/// and clamped to the sheet. `flip_h` and `flip_v` mirror what is shown.
fn sheet(tree: &SceneTree, node: Handle<Node>) -> ((i64, i64), [f32; 4]) {
    let cells = |name: &str| match tree.property(node, name) {
        Some(Variant::Int(n)) => (*n).clamp(1, MAX_CELLS),
        _ => 1,
    };
    let (h, v) = (cells("hframes"), cells("vframes"));
    let frame = match tree.property(node, "frame") {
        Some(Variant::Int(n)) => (*n).clamp(0, h * v - 1),
        _ => 0,
    };
    let (col, row) = (frame % h, frame / h);
    let mut uv = [
        col as f32 / h as f32,
        row as f32 / v as f32,
        (col + 1) as f32 / h as f32,
        (row + 1) as f32 / v as f32,
    ];
    let flag = |name: &str| matches!(tree.property(node, name), Some(Variant::Bool(true)));
    if flag("flip_h") {
        uv.swap(0, 2);
    }
    if flag("flip_v") {
        uv.swap(1, 3);
    }
    ((h, v), uv)
}

/// The part of the image a sprite with `region_enabled` shows: its size in pixels and `uv` (the
/// frame within it) moved into it. The whole image when it is off or the rectangle is empty.
fn region(tree: &SceneTree, node: Handle<Node>, whole: Vec2, uv: [f32; 4]) -> (Vec2, [f32; 4]) {
    let on = matches!(
        tree.property(node, "region_enabled"),
        Some(Variant::Bool(true))
    );
    let rect = tree
        .property(node, "region_rect")
        .and_then(Variant::as_rect);
    match rect {
        Some([x, y, w, h]) if on && w > 0.0 && h > 0.0 && whole.x > 0.0 && whole.y > 0.0 => {
            let across = |u: f32| ((x + u * w) / whole.x).clamp(0.0, 1.0);
            let down = |v: f32| ((y + v * h) / whole.y).clamp(0.0, 1.0);
            let [u0, v0, u1, v1] = uv;
            (
                Vec2::new(w, h),
                [across(u0), down(v0), across(u1), down(v1)],
            )
        }
        _ => (whole, uv),
    }
}

/// The picture a sprite shows, from its `corner` in the sprite's own space.
pub(crate) struct Sprite {
    pub(crate) texture: Arc<Texture>,
    pub(crate) uv: [f32; 4],
    pub(crate) corner: Vec2,
    pub(crate) size: Vec2,
}

/// The picture the sprite `h` shows, when it has one.
pub(crate) fn sprite(tree: &SceneTree, h: Handle<Node>, textures: &Textures) -> Option<Sprite> {
    let texture = match tree.property(h, "texture") {
        Some(Variant::Str(path)) => textures.get(path)?,
        _ => return None,
    };
    let (cells, uv) = sheet(tree, h);
    let whole = Vec2::new(texture.width() as f32, texture.height() as f32);
    let (part, uv) = region(tree, h, whole, uv);
    let natural = Vec2::new(part.x / cells.0 as f32, part.y / cells.1 as f32);
    let size = vec2(tree, h, "size")
        .filter(|s| s.x > 0.0 && s.y > 0.0)
        .unwrap_or(natural);
    let centered = !matches!(tree.property(h, "centered"), Some(Variant::Bool(false)));
    Some(Sprite {
        texture,
        uv,
        corner: if centered { size * -0.5 } else { Vec2::ZERO },
        size,
    })
}

/// The whole of a texture.
pub const FULL_UV: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// One shape with everything needed to paint it.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawItem {
    /// Local to world transform.
    pub world: Transform2D,
    /// Painting order; higher is on top.
    pub z: i64,
    /// The shape.
    pub shape: Shape,
    /// Colour with the inherited `modulate` already applied.
    pub color: Color,
    /// Whether `world` is in pixels of the picture, which the camera does not move: an item of a
    /// `CanvasLayer`.
    pub fixed: bool,
    /// The paint its node wears.
    pub coat: Option<Arc<Worn>>,
}

impl DrawItem {
    /// Keeps its paint as it was once `world` has been put through `step`.
    fn wear_on(&mut self, step: Transform2D) {
        if let Some(worn) = &self.coat {
            self.coat = worn.after(step).map(Arc::new);
        }
    }
}

/// The view onto the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// World point shown at the centre of the image, or at its top left `corner`.
    pub center: Vec2,
    /// Magnification.
    pub zoom: Vec2,
    /// The top left corner the view may not go past.
    pub low: Vec2,
    /// The bottom right corner the view may not go past.
    pub high: Vec2,
    /// How far the view is turned, in radians: the world is seen turned the other way.
    pub turn: f32,
    /// Whether `center` is where the top left corner looks rather than the middle.
    pub corner: bool,
}

/// How an image shows the world: what [`Camera::view`] says for one size of image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The world point in the middle.
    pub eye: Vec2,
    /// Magnification, along the sides of the image.
    pub zoom: Vec2,
    /// The cosine and the sine of how far the view is turned.
    pub turn: (f32, f32),
    /// The middle of the image, in pixels.
    pub half: Vec2,
}

impl View {
    /// Where a point of the world is in the image.
    pub fn show(&self, world: Vec2) -> Vec2 {
        let d = world - self.eye;
        let (c, s) = self.turn;
        Vec2::new(
            (d.x * c + d.y * s) * self.zoom.x + self.half.x,
            (d.y * c - d.x * s) * self.zoom.y + self.half.y,
        )
    }

    /// The point of the world shown at a place of the image.
    pub fn under(&self, place: Vec2) -> Vec2 {
        self.eye + self.step(place - self.half)
    }

    /// How far in the world a distance in the image goes.
    pub fn step(&self, by: Vec2) -> Vec2 {
        turned(Vec2::new(by.x / self.zoom.x, by.y / self.zoom.y), self.turn)
    }

    /// The same as a transform from the world to the image.
    pub fn transform(&self) -> Transform2D {
        let (c, s) = self.turn;
        let way = Transform2D {
            x: Vec2::new(c * self.zoom.x, -s * self.zoom.y),
            y: Vec2::new(s * self.zoom.x, c * self.zoom.y),
            origin: Vec2::ZERO,
        };
        Transform2D {
            origin: self.half - way.apply_vector(self.eye),
            ..way
        }
    }
}

fn turned(v: Vec2, (c, s): (f32, f32)) -> Vec2 {
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

impl Camera {
    /// A camera that may look anywhere.
    pub fn new(center: Vec2, zoom: Vec2) -> Camera {
        Camera {
            center,
            zoom,
            low: Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY),
            high: Vec2::new(f32::INFINITY, f32::INFINITY),
            turn: 0.0,
            corner: false,
        }
    }

    /// The cosine and the sine of its turn; a turn that is no number is none.
    fn way(&self) -> (f32, f32) {
        let (s, c) = if self.turn.is_finite() {
            self.turn.sin_cos()
        } else {
            (0.0, 1.0)
        };
        (c, s)
    }

    /// The world point shown at the centre of a `width` by `height` image: the centre, moved so
    /// the view stays within the limits. A view wider than its limits sits between them.
    pub fn eye(&self, width: u32, height: u32) -> Vec2 {
        let way = self.way();
        let half = Vec2::new(
            width as f32 / 2.0 / self.zoom.x,
            height as f32 / 2.0 / self.zoom.y,
        );
        let mut at = self.center;
        if self.corner && half.is_finite() {
            at = at + turned(half, way);
        }
        // How far a turned view goes sideways and up.
        let (c, s) = (way.0.abs(), way.1.abs());
        let reach = if s == 0.0 {
            half
        } else {
            Vec2::new(c * half.x + s * half.y, s * half.x + c * half.y)
        };
        let hold = |at: f32, low: f32, high: f32, half: f32| {
            if !half.is_finite() {
                return at;
            }
            let (min, max) = (low + half, high - half);
            if min <= max {
                at.clamp(min, max)
            } else {
                (min + max) / 2.0
            }
        };
        Vec2::new(
            hold(at.x, self.low.x, self.high.x, reach.x),
            hold(at.y, self.low.y, self.high.y, reach.y),
        )
    }

    /// How a `width` by `height` image shows the world.
    pub fn view(&self, width: u32, height: u32) -> View {
        View {
            eye: self.eye(width, height),
            zoom: self.zoom,
            turn: self.way(),
            half: Vec2::new(width as f32 / 2.0, height as f32 / 2.0),
        }
    }
}

impl Default for Camera {
    fn default() -> Self {
        Camera::new(Vec2::ZERO, Vec2::ONE)
    }
}

/// A scene ready to paint.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawList {
    /// Shapes from back to front.
    pub items: Vec<DrawItem>,
    /// The active camera, or `None` to look at the origin from the top-left corner of the image.
    pub camera: Option<Camera>,
    /// How the world is lit, or `None` while no 2D light is on.
    pub lighting: Option<Lighting>,
    /// Seconds, for the paints that go on by themselves.
    pub time: f32,
}

impl DrawList {
    /// Whether anything in it wears a paint that sees what is behind.
    pub fn sees_behind(&self) -> bool {
        let coats = self.items.iter().filter_map(|i| i.coat.as_ref());
        coats.into_iter().any(|worn| worn.coat.sees_behind())
    }

    /// The same picture with `density` pixels for each of the scene's: what a `width` by `height`
    /// image shows is then shown by one that many times larger.
    pub fn magnified(mut self, width: u32, height: u32, density: f32) -> DrawList {
        if !(density.is_finite() && density > 0.0) || density == 1.0 {
            return self;
        }
        let larger =
            Transform2D::from_rotation_scale_origin(0.0, Vec2::new(density, density), Vec2::ZERO);
        for item in self.items.iter_mut().filter(|i| i.fixed) {
            item.world = larger.then(item.world);
            item.wear_on(larger);
        }
        let mut camera = self.camera.unwrap_or_else(|| {
            let middle = Vec2::new(width as f32 / 2.0, height as f32 / 2.0);
            Camera::new(middle, Vec2::ONE)
        });
        camera.zoom = Vec2::new(camera.zoom.x * density, camera.zoom.y * density);
        self.camera = Some(camera);
        self
    }

    /// The picture as part of another of `to` pixels: what an image of `size` shows is there
    /// `scale` times larger with its corner at `corner`, and around it the rest of the world.
    pub fn placed(
        mut self,
        size: (u32, u32),
        scale: f32,
        corner: Vec2,
        to: (u32, u32),
    ) -> DrawList {
        if !(scale.is_finite() && scale > 0.0 && corner.is_finite()) {
            return self;
        }
        let step = Transform2D::from_rotation_scale_origin(0.0, Vec2::new(scale, scale), corner);
        for item in self.items.iter_mut().filter(|i| i.fixed) {
            item.world = step.then(item.world);
            item.wear_on(step);
        }
        let (w, h) = (size.0 as f32, size.1 as f32);
        let from = self
            .camera
            .unwrap_or_else(|| Camera::new(Vec2::new(w / 2.0, h / 2.0), Vec2::ONE));
        let eye = from.eye(size.0, size.1);
        let zoom = Vec2::new(from.zoom.x * scale, from.zoom.y * scale);
        // Where the middle of the image went, away from the middle of the picture.
        let along = |middle: f32, corner: f32, whole: u32, zoom: f32| {
            let off = (middle * scale + corner - whole as f32 / 2.0) / zoom;
            if off.is_finite() {
                off
            } else {
                0.0
            }
        };
        let off = Vec2::new(
            along(w / 2.0, corner.x, to.0, zoom.x),
            along(h / 2.0, corner.y, to.1, zoom.y),
        );
        self.camera = Some(Camera {
            turn: from.turn,
            ..Camera::new(eye - turned(off, from.way()), zoom)
        });
        self
    }
}

fn finite(v: Vec2) -> bool {
    v.is_finite()
}

pub(crate) fn number(v: &Variant) -> Option<f32> {
    let f = match v {
        Variant::Float(f) => *f as f32,
        Variant::Int(i) => *i as f32,
        _ => return None,
    };
    f.is_finite().then_some(f)
}

pub(crate) fn vec2(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<Vec2> {
    match tree.property(h, key)? {
        Variant::Vec2(v) if finite(*v) => Some(*v),
        other => number(other).map(|n| Vec2::new(n, n)),
    }
}

pub(crate) fn polygon(tree: &SceneTree, h: Handle<Node>) -> Option<Vec<Vec2>> {
    point_list(tree, h, "polygon", 3)
}

/// Where a `MultiMeshInstance2D` repeats its picture (`instances`, a list of places), no more
/// than [`MAX_LINE_POINTS`].
fn instances(tree: &SceneTree, h: Handle<Node>) -> Vec<Vec2> {
    let mut places = point_list(tree, h, "instances", 0).unwrap_or_default();
    places.truncate(MAX_LINE_POINTS);
    places
}

/// The points of an array property (pairs of numbers or vectors), at least `min` of them.
pub(crate) fn point_list(
    tree: &SceneTree,
    h: Handle<Node>,
    key: &str,
    min: usize,
) -> Option<Vec<Vec2>> {
    let Variant::Array(items) = tree.property(h, key)? else {
        return None;
    };
    if items.len() > MAX_POLYGON_POINTS * 2 {
        return None;
    }
    let points: Option<Vec<Vec2>> = if items.iter().all(|v| matches!(v, Variant::Vec2(_))) {
        items
            .iter()
            .map(|v| {
                if let Variant::Vec2(p) = v {
                    Some(*p)
                } else {
                    None
                }
            })
            .collect()
    } else {
        let nums: Option<Vec<f32>> = items.iter().map(number).collect();
        nums.map(|n| {
            n.as_chunks::<2>()
                .0
                .iter()
                .map(|&[x, y]| Vec2::new(x, y))
                .collect()
        })
    };
    let points = points?;
    (points.len() >= min && points.len() <= MAX_POLYGON_POINTS && points.iter().all(|p| finite(*p)))
        .then_some(points)
}

pub(crate) fn color(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<Color> {
    match tree.property(h, key)? {
        Variant::Color(c) if [c.r, c.g, c.b, c.a].iter().all(|x| x.is_finite()) => Some(*c),
        _ => None,
    }
}

/// The items that paint `text` for `node`: one anti-aliased sprite when its `font` is loaded, else
/// runs of pixels of the built-in face. Sized by `font_size` (16 when unset).
#[allow(clippy::too_many_arguments)]
pub(crate) fn text_items(
    tree: &SceneTree,
    textures: &Textures,
    node: Handle<Node>,
    world: Transform2D,
    z: i64,
    c: Color,
    text: &str,
    list: &mut DrawList,
    nodes: &mut Vec<Handle<Node>>,
) {
    // A size of its own that makes no sense draws nothing.
    let sized = tree.property(node, "font_size").and_then(number);
    let size = match sized {
        Some(own) if own <= 0.0 => own,
        _ => orbe_ui::font_size(tree, node),
    };
    // Letters are drawn as fine as the picture shows them.
    let fine = textures.density_for(size);
    let path = orbe_ui::font(tree, node).unwrap_or_default();
    let real = textures.text_texture(path, text, size * fine);
    if let Some(texture) = real {
        list.items.push(DrawItem {
            world,
            z,
            shape: Shape::Sprite {
                size: Vec2::new(
                    texture.width() as f32 / fine,
                    texture.height() as f32 / fine,
                ),
                texture,
                filter: Filter::Linear,
                uv: FULL_UV,
            },
            color: c,
            fixed: false,
            coat: None,
        });
        nodes.push(node);
    } else if size.is_finite() && size > 0.0 {
        let px = size.min(10_000.0) / 8.0;
        for (x, y, n) in crate::text::runs(text) {
            list.items.push(DrawItem {
                world: world.then(Transform2D::from_rotation_scale_origin(
                    0.0,
                    Vec2::ONE,
                    Vec2::new(x as f32 * px, y as f32 * px),
                )),
                z,
                shape: Shape::Rect(Vec2::new(n as f32 * px, px)),
                color: c,
                fixed: false,
                coat: None,
            });
            nodes.push(node);
        }
    }
}

/// What a label draws: each piece of text and where, inside its box of `size`. A label that
/// neither wraps nor aligns is one piece at its origin, as before.
fn label_lines(
    tree: &SceneTree,
    textures: &Textures,
    node: Handle<Node>,
    size: Option<Vec2>,
    text: &str,
) -> Vec<(Vec2, String)> {
    let mode = orbe_ui::Wrap::from_value(tree.property(node, "autowrap_mode"));
    let align = |key: &str| match tree.property(node, key) {
        Some(Variant::Int(1)) => 0.5,
        Some(Variant::Int(2)) => 1.0,
        _ => 0.0,
    };
    let (across, down) = (align("horizontal_alignment"), align("vertical_alignment"));
    let int = |key: &str, default| match tree.property(node, key) {
        Some(Variant::Int(i)) => *i,
        _ => default,
    };
    let clip = matches!(tree.property(node, "clip_text"), Some(Variant::Bool(true)));
    let overrun = int("text_overrun_behavior", 0);
    let skipped = usize::try_from(int("lines_skipped", 0)).unwrap_or(0);
    let most = usize::try_from(int("max_lines_visible", -1)).ok();
    let text = match tree.property(node, "uppercase") {
        Some(Variant::Bool(true)) => text.to_uppercase(),
        _ => text.to_string(),
    };
    // How much of the text shows yet, as when it is typed out.
    let shown = usize::try_from(int("visible_characters", -1))
        .ok()
        .or_else(|| match tree.property(node, "visible_ratio") {
            Some(Variant::Float(r)) if *r < 1.0 => {
                Some((r.max(0.0) * text.chars().count() as f64) as usize)
            }
            _ => None,
        });
    let cut = clip || overrun > 0 || skipped > 0 || most.is_some() || shown.is_some();
    let whole = || vec![(Vec2::ZERO, text.clone())];
    let Some(size) = size else {
        return match shown {
            Some(n) => vec![(Vec2::ZERO, text.chars().take(n).collect())],
            None => whole(),
        };
    };
    if mode == orbe_ui::Wrap::Off && across == 0.0 && down == 0.0 && !cut {
        return whole();
    }
    let fs = orbe_ui::font_size(tree, node);
    let path = orbe_ui::font(tree, node).unwrap_or_default();
    let font = textures.text_metrics(path, &text, fs);
    // The built-in face is monospaced: six font pixels a character, ten a line. It has no
    // ellipsis of its own.
    let mut mark = match tree.property(node, "ellipsis_char") {
        Some(Variant::Str(s)) if !s.is_empty() => s.chars().take(4).collect(),
        _ if font.is_some() => "\u{2026}".to_string(),
        _ => "...".to_string(),
    };
    if font.is_none() && mark == "\u{2026}" {
        mark = "...".to_string();
    }
    let (advances, line_height): (HashMap<char, f32>, f32) = match font {
        Some((advances, line)) => (advances.into_iter().collect(), line),
        None => (HashMap::new(), fs * 1.25),
    };
    let advance = |c: char| advances.get(&c).copied().unwrap_or(fs * 0.75);
    let mut lines: Vec<String> = orbe_ui::wrap(&text, size.x, mode, &advance)
        .into_iter()
        .skip(skipped)
        .collect();
    let mut room = most.unwrap_or(usize::MAX);
    if clip || overrun > 0 {
        // Only the lines the box has height for, and at least one.
        room = room.min(((size.y / line_height).floor() as usize).max(1));
    }
    let more = lines.len() > room;
    lines.truncate(room);
    let count = lines.len();
    for (i, line) in lines.iter_mut().enumerate() {
        let after = more && i + 1 == count;
        if overrun > 0 {
            *line = orbe_ui::shorten(line, size.x, overrun, &mark, after, &advance);
        } else if clip {
            *line = orbe_ui::shorten(line, size.x, 1, &mark, false, &advance);
        }
    }
    // Where the lines go is settled by the whole text, so typing it out does not move it.
    let top = (size.y - lines.len() as f32 * line_height).max(0.0) * down;
    let mut left_to_show = shown.unwrap_or(usize::MAX);
    lines
        .into_iter()
        .enumerate()
        .map(|(i, line)| {
            let width: f32 = line.chars().map(&advance).sum();
            let left = (size.x - width).max(0.0) * across;
            let part: String = line.chars().take(left_to_show).collect();
            left_to_show = left_to_show.saturating_sub(line.chars().count());
            (Vec2::new(left, top + i as f32 * line_height), part)
        })
        .filter(|(_, line)| !line.is_empty())
        .collect()
}

/// The tiles of a layer: sprites cut from its `texture`, or, without one, squares of its `color`
/// (nothing when it has neither). Tiles outside the sheet are not drawn.
#[allow(clippy::too_many_arguments)]
fn tile_items(
    tree: &SceneTree,
    textures: &Textures,
    node: Handle<Node>,
    world: Transform2D,
    z: i64,
    modulate: Color,
    list: &mut DrawList,
    nodes: &mut Vec<Handle<Node>>,
) {
    let size = orbe_tiles::tile_size(tree, node);
    let texture = match tree.property(node, "texture") {
        Some(Variant::Str(path)) => textures.get(path),
        _ => None,
    };
    let tint = color(tree, node, "color");
    if texture.is_none() && tint.is_none() {
        return;
    }
    let tint = multiply(tint.unwrap_or(Color::new(1.0, 1.0, 1.0, 1.0)), modulate);
    let rules = Rules::of(tree, node);
    for ((x, y), (ax, ay)) in orbe_tiles::cells(tree, node) {
        let transposed = ax & orbe_tiles::TRANSPOSE != 0;
        let shape = match &texture {
            Some(t) => {
                let (w, h) = (t.width() as f32, t.height() as f32);
                let column = f32::from(rules.column((ax, ay), list.time));
                let (u, v) = (column * size.x, f32::from(ay) * size.y);
                if u + size.x > w || v + size.y > h {
                    continue;
                }
                let mut uv = [u / w, v / h, (u + size.x) / w, (v + size.y) / h];
                // The mirrors are of what shows; on a swapped tile they run along the other side.
                let (mut across, mut down) =
                    (ax & orbe_tiles::FLIP_H != 0, ax & orbe_tiles::FLIP_V != 0);
                if transposed {
                    std::mem::swap(&mut across, &mut down);
                }
                if across {
                    uv.swap(0, 2);
                }
                if down {
                    uv.swap(1, 3);
                }
                Shape::Sprite {
                    size: if transposed {
                        Vec2::new(size.y, size.x)
                    } else {
                        size
                    },
                    texture: Arc::clone(t),
                    filter: Filter::Nearest,
                    uv,
                }
            }
            None => Shape::Rect(size),
        };
        let mut place = Transform2D::from_rotation_scale_origin(
            0.0,
            Vec2::ONE,
            Vec2::new(x as f32 * size.x, y as f32 * size.y),
        );
        if transposed && matches!(shape, Shape::Sprite { .. }) {
            place.x = Vec2::new(0.0, 1.0);
            place.y = Vec2::new(1.0, 0.0);
        }
        list.items.push(DrawItem {
            world: world.then(place),
            z,
            shape,
            color: tint,
            fixed: false,
            coat: None,
        });
        nodes.push(node);
    }
}

pub(crate) fn multiply(a: Color, b: Color) -> Color {
    Color::new(a.r * b.r, a.g * b.g, a.b * b.b, a.a * b.a)
}

struct Frame {
    node: Handle<Node>,
    world: Transform2D,
    /// Where what is free of its parent is measured from.
    base: Transform2D,
    z: i64,
    /// The height that `z_as_relative` off counts from.
    ground: i64,
    modulate: Color,
    clip: Option<Clip>,
    fixed: bool,
    /// Inside a `SubViewport`: where its picture starts and what it shows.
    view: Option<(Transform2D, Clip)>,
}

/// Builds the draw list for a scene: shapes in painting order (by `z`, ties in tree order) and the
/// first enabled camera.
pub fn build_draw_list(tree: &SceneTree) -> DrawList {
    build_draw_list_with(tree, &Textures::new())
}

/// Like [`build_draw_list`], and `Sprite2D` nodes whose `texture` property names an entry of
/// `textures` are drawn too.
pub fn build_draw_list_with(tree: &SceneTree, textures: &Textures) -> DrawList {
    build_draw_list_at(tree, textures, 0.0)
}

/// Like [`build_draw_list_with`], `time` seconds after what moves by itself began.
pub fn build_draw_list_at(tree: &SceneTree, textures: &Textures, time: f32) -> DrawList {
    build_at(tree, textures, time).0
}

/// What a `Camera2D` at `world` looks at: where smoothing has got it to while a game runs, moved
/// by its offset and held by its limits. It turns with the node when `ignore_rotation` is off.
pub(crate) fn camera(tree: &SceneTree, node: Handle<Node>, world: Transform2D) -> Camera {
    let zoom = vec2(tree, node, "zoom")
        .filter(|z| z.x > 0.0 && z.y > 0.0)
        .unwrap_or(Vec2::ONE);
    let at = vec2(tree, node, "screen_center").unwrap_or(world.origin);
    let offset = vec2(tree, node, "offset").unwrap_or(Vec2::ZERO);
    let mut camera = Camera::new(at + offset, zoom);
    camera.corner = tree.property(node, "anchor_mode").and_then(number) == Some(0.0);
    if matches!(
        tree.property(node, "ignore_rotation"),
        Some(Variant::Bool(false))
    ) {
        let eased = tree.property(node, "screen_rotation").and_then(number);
        camera.turn = eased.unwrap_or_else(|| world.angle());
    }
    if !matches!(
        tree.property(node, "limit_enabled"),
        Some(Variant::Bool(false))
    ) {
        let limit = |name, none| tree.property(node, name).and_then(number).unwrap_or(none);
        camera.low.x = limit("limit_left", camera.low.x);
        camera.low.y = limit("limit_top", camera.low.y);
        camera.high.x = limit("limit_right", camera.high.x);
        camera.high.y = limit("limit_bottom", camera.high.y);
    }
    camera
}

/// The draw list and, for each of its items, the node it came from.
pub(crate) fn build_with_nodes(
    tree: &SceneTree,
    textures: &Textures,
) -> (DrawList, Vec<Handle<Node>>) {
    build_at(tree, textures, 0.0)
}

fn build_at(tree: &SceneTree, textures: &Textures, time: f32) -> (DrawList, Vec<Handle<Node>>) {
    let mut list = DrawList {
        time,
        ..DrawList::default()
    };
    let mut nodes: Vec<Handle<Node>> = Vec::new();
    let layout = orbe_ui::layout(tree);
    let mut popups = Vec::new();
    let mut hints = Vec::new();
    let mut lights = Vec::new();
    let mut walls = Vec::new();
    let mut sun: Option<[f32; 3]> = None;
    let mut around: Option<orbe_particles::Surroundings> = None;
    let mut order = crate::order::Order::default();
    let mut stack = vec![Frame {
        node: tree.root(),
        world: Transform2D::IDENTITY,
        base: Transform2D::IDENTITY,
        z: 0,
        ground: 0,
        modulate: Color::new(1.0, 1.0, 1.0, 1.0),
        clip: None,
        fixed: false,
        view: None,
    }];
    while let Some(f) = stack.pop() {
        let Some(node) = tree.node(f.node) else {
            continue;
        };
        if orbe_ui::is_shown(tree, f.node) {
            let first = list.items.len();
            // A canvas layer starts afresh over the screen, its `layer` above all the world.
            let layer = orbe_ui::is_canvas_layer(node.kind());
            let f = if layer {
                let above = match tree.property(f.node, "layer") {
                    Some(Variant::Int(i)) => (*i).clamp(-128, 128),
                    // A parallax background sits behind the world.
                    _ if node.kind() == "ParallaxBackground" => -100,
                    _ => 1,
                };
                match f.view {
                    // Inside a viewport the screen is its picture.
                    Some((screen, clip)) => Frame {
                        node: f.node,
                        world: screen,
                        base: screen,
                        z: f.z.saturating_add(above),
                        ground: f.z.saturating_add(above),
                        modulate: Color::new(1.0, 1.0, 1.0, 1.0),
                        clip: Some(clip.clone()),
                        fixed: f.fixed,
                        view: Some((screen, clip)),
                    },
                    None => Frame {
                        node: f.node,
                        world: Transform2D::IDENTITY,
                        base: Transform2D::IDENTITY,
                        z: above << 32,
                        ground: above << 32,
                        modulate: Color::new(1.0, 1.0, 1.0, 1.0),
                        clip: None,
                        fixed: true,
                        view: None,
                    },
                }
            } else if tree.is_top_level(f.node) {
                // Free of its parent: of its place, and of what cuts it.
                Frame {
                    world: f.base,
                    clip: f.view.as_ref().map(|(_, clip)| clip.clone()),
                    ..f
                }
            } else {
                f
            };
            let world = f
                .world
                .then(orbe_ui::local_transform(tree, Some(&layout), f.node));
            order.note(tree, f.node, world.origin.y);
            let alone = matches!(
                tree.property(f.node, "z_as_relative"),
                Some(Variant::Bool(false))
            );
            let base = if alone { f.ground } else { f.z };
            let z = base.saturating_add(match tree.property(f.node, "z_index") {
                Some(Variant::Int(i)) => (*i).clamp(-4096, 4096),
                _ => 0,
            });
            let modulate = match color(tree, f.node, "modulate") {
                Some(m) => multiply(f.modulate, m),
                None => f.modulate,
            };
            // What it holds takes `modulate` and not its own tint.
            let passed = modulate;
            let modulate = match color(tree, f.node, "self_modulate") {
                Some(own) => multiply(modulate, own),
                None => modulate,
            };
            if let Some(tip) = orbe_ui::tip(tree, f.node) {
                let place = crate::widgets::Place {
                    node: f.node,
                    size: tip.size,
                    world,
                    z: i64::MAX,
                    modulate: Color::new(1.0, 1.0, 1.0, 1.0),
                };
                hints.push((place, tip));
            }
            let lit = (lights.len(), walls.len(), sun);
            match node.kind() {
                "ColorRect" => {
                    let size = layout
                        .get(f.node)
                        .map(|p| p.size)
                        .or_else(|| vec2(tree, f.node, "size"));
                    if let Some(size) = size {
                        let c =
                            color(tree, f.node, "color").unwrap_or(Color::new(1.0, 1.0, 1.0, 1.0));
                        list.items.push(DrawItem {
                            world,
                            z,
                            shape: Shape::Rect(size),
                            color: multiply(c, modulate),
                            fixed: false,
                            coat: None,
                        });
                        nodes.push(f.node);
                    }
                }
                "Polygon2D" => {
                    if let Some(points) = polygon(tree, f.node) {
                        let bent = crate::skin::deform(tree, f.node, points.clone());
                        let shape = crate::faces::polygon(tree, f.node, textures, &points, bent);
                        let c =
                            color(tree, f.node, "color").unwrap_or(Color::new(1.0, 1.0, 1.0, 1.0));
                        list.items.push(DrawItem {
                            world,
                            z,
                            shape,
                            color: multiply(c, modulate),
                            fixed: false,
                            coat: None,
                        });
                        nodes.push(f.node);
                    }
                }
                "Line2D" => {
                    if let Some(points) =
                        point_list(tree, f.node, "points", 2).filter(|p| p.len() <= MAX_LINE_POINTS)
                    {
                        let points = orbe_collision::route::bent(tree, f.node, &points);
                        // A gradient takes the place of the colour.
                        let white = Color::new(1.0, 1.0, 1.0, 1.0);
                        let c = match orbe_core::Ramp::read(tree.property(f.node, "gradient")) {
                            ramp if ramp.is_empty() => {
                                color(tree, f.node, "color").unwrap_or(white)
                            }
                            _ => white,
                        };
                        if let Some(faces) = crate::stripe::of(tree, f.node, textures, &points) {
                            list.items.push(DrawItem {
                                world,
                                z,
                                shape: Shape::Faces(Arc::new(faces)),
                                color: multiply(c, modulate),
                                fixed: false,
                                coat: None,
                            });
                            nodes.push(f.node);
                        }
                    }
                }
                "Label" => {
                    if let Some(Variant::Str(text)) = tree.property(f.node, "text") {
                        let c = color(tree, f.node, "theme_override_colors/font_color")
                            .or_else(|| color(tree, f.node, "color"))
                            .or_else(|| orbe_ui::theme_color(tree, f.node, None, "font_color"))
                            .unwrap_or(Color::new(1.0, 1.0, 1.0, 1.0));
                        let size = layout.get(f.node).map(|p| p.size);
                        for (offset, line) in
                            label_lines(tree, textures, f.node, size, tree.said(f.node, text))
                        {
                            text_items(
                                tree,
                                textures,
                                f.node,
                                world.then(Transform2D::from_rotation_scale_origin(
                                    0.0,
                                    Vec2::ONE,
                                    offset,
                                )),
                                z,
                                multiply(c, modulate),
                                &line,
                                &mut list,
                                &mut nodes,
                            );
                        }
                    }
                }
                kind if crate::widgets::is_widget(kind) => {
                    if let Some(size) = layout.get(f.node).map(|p| p.size) {
                        let place = crate::widgets::Place {
                            node: f.node,
                            size,
                            world,
                            z,
                            modulate,
                        };
                        crate::widgets::draw(
                            tree, &layout, textures, kind, &place, &mut list, &mut nodes,
                        );
                        if !orbe_ui::menus(tree, f.node, size).is_empty()
                            || orbe_ui::picker(tree, f.node, size).is_some()
                        {
                            popups.push(place);
                        }
                    }
                }
                orbe_particles::KIND | orbe_particles::GPU_KIND => {
                    let around =
                        around.get_or_insert_with(|| crate::particles::around(tree, textures));
                    for (world, shape, c) in
                        crate::particles::shapes(tree, f.node, textures, world, around)
                    {
                        list.items.push(DrawItem {
                            world,
                            z,
                            shape,
                            color: multiply(c, modulate),
                            fixed: false,
                            coat: None,
                        });
                        nodes.push(f.node);
                    }
                }
                // A button on the screen: its picture from the top left corner, or a faint
                // square while it has none.
                "TouchScreenButton" => {
                    let pressed =
                        matches!(tree.property(f.node, "pressed"), Some(Variant::Bool(true)));
                    let picture = |key: &str| match tree.property(f.node, key) {
                        Some(Variant::Str(path)) => textures.get(path),
                        _ => None,
                    };
                    let normal = picture("texture_normal");
                    let shown = picture("texture_pressed")
                        .filter(|_| pressed)
                        .or_else(|| normal.clone());
                    let size = vec2(tree, f.node, "size")
                        .filter(|s| s.x > 0.0 && s.y > 0.0)
                        .or_else(|| {
                            normal
                                .as_ref()
                                .map(|t| Vec2::new(t.width() as f32, t.height() as f32))
                        })
                        .unwrap_or(Vec2::new(64.0, 64.0));
                    let fade = if pressed { 0.3 } else { 0.12 };
                    let (shape, color) = match shown {
                        Some(texture) => (
                            Shape::Sprite {
                                texture,
                                size,
                                uv: FULL_UV,
                                filter: Filter::Linear,
                            },
                            modulate,
                        ),
                        None => (
                            Shape::Rect(size),
                            multiply(modulate, Color::new(1.0, 1.0, 1.0, fade)),
                        ),
                    };
                    list.items.push(DrawItem {
                        world,
                        color,
                        z,
                        shape,
                        fixed: false,
                        coat: None,
                    });
                    nodes.push(f.node);
                }
                // A stick: its ring, and the knob where it is pushed to.
                "VirtualJoystick" => {
                    let number = |key: &str, or: f32| match tree.property(f.node, key) {
                        Some(Variant::Float(v)) => *v as f32,
                        Some(Variant::Int(v)) => *v as f32,
                        _ => or,
                    };
                    let held =
                        matches!(tree.property(f.node, "pressed"), Some(Variant::Bool(true)));
                    if number("visibility_mode", 0.0) as i32 == 1 && !held {
                        continue;
                    }
                    let size = vec2(tree, f.node, "size")
                        .filter(|s| s.x > 0.0 && s.y > 0.0)
                        .unwrap_or(Vec2::new(64.0, 64.0));
                    let ratio =
                        vec2(tree, f.node, "initial_offset_ratio").unwrap_or(Vec2::new(0.5, 0.5));
                    let middle = vec2(tree, f.node, "stick_middle")
                        .unwrap_or(Vec2::new(size.x * ratio.x, size.y * ratio.y));
                    let push = vec2(tree, f.node, "stick").unwrap_or(Vec2::ZERO);
                    let radius = number("joystick_size", 100.0).max(2.0) / 2.0;
                    let knob = number("tip_size", 50.0).max(2.0) / 2.0;
                    let at = Vec2::new(middle.x + push.x * radius, middle.y + push.y * radius);
                    for (middle, radius, fade) in [
                        (middle, radius, 0.15),
                        (at, knob, if held { 0.6 } else { 0.35 }),
                    ] {
                        list.items.push(DrawItem {
                            world,
                            color: multiply(modulate, Color::new(1.0, 1.0, 1.0, fade)),
                            z,
                            shape: Shape::Polygon(disc(middle, radius)),
                            fixed: false,
                            coat: None,
                        });
                        nodes.push(f.node);
                    }
                }
                "Sprite2D" | "AnimatedSprite2D" | "MultiMeshInstance2D" => {
                    if let Some(sprite) = sprite(tree, f.node, textures) {
                        let world = world.then(Transform2D::from_rotation_scale_origin(
                            0.0,
                            Vec2::ONE,
                            sprite.corner,
                        ));
                        let filter = match tree.property(f.node, "texture_filter") {
                            Some(Variant::Str(s)) if s == "linear" => Filter::Linear,
                            _ => Filter::Nearest,
                        };
                        let c =
                            color(tree, f.node, "color").unwrap_or(Color::new(1.0, 1.0, 1.0, 1.0));
                        let places = match node.kind() {
                            "MultiMeshInstance2D" => instances(tree, f.node),
                            _ => vec![Vec2::ZERO],
                        };
                        for at in places {
                            list.items.push(DrawItem {
                                world: world.then(Transform2D::from_rotation_scale_origin(
                                    0.0,
                                    Vec2::ONE,
                                    at,
                                )),
                                z,
                                shape: Shape::Sprite {
                                    size: sprite.size,
                                    texture: sprite.texture.clone(),
                                    filter,
                                    uv: sprite.uv,
                                },
                                color: multiply(c, modulate),
                                fixed: false,
                                coat: None,
                            });
                            nodes.push(f.node);
                        }
                    }
                }
                kind if orbe_tiles::is_layer(kind) => {
                    tile_items(
                        tree, textures, f.node, world, z, modulate, &mut list, &mut nodes,
                    );
                }
                "PointLight2D" if !f.fixed && lights.len() < MAX_LIGHTS => {
                    lights.extend(lights::point(tree, textures, f.node, world));
                }
                "LightOccluder2D" if !f.fixed => {
                    if let Some(points) = point_list(tree, f.node, "polygon", 2) {
                        lights::wall(&points, world, &mut walls);
                    }
                }
                "DirectionalLight2D" if !f.fixed => {
                    if let Some(added) = lights::sun(tree, f.node) {
                        let sum = sun.get_or_insert([0.0; 3]);
                        for (s, a) in sum.iter_mut().zip(added) {
                            *s += a;
                        }
                    }
                }
                "Camera2D"
                    if f.view.is_none()
                        && list.camera.is_none()
                        && !matches!(
                            tree.property(f.node, "enabled"),
                            Some(Variant::Bool(false))
                        ) =>
                {
                    list.camera = Some(camera(tree, f.node, world));
                }
                _ => {}
            }
            // What lights a viewport does not light the screen.
            if f.view.is_some() {
                lights.truncate(lit.0);
                walls.truncate(lit.1);
                sun = lit.2;
            }
            if f.fixed {
                for item in list.items.iter_mut().skip(first) {
                    item.fixed = true;
                }
            }
            if let Some(drawn) = list.items.get_mut(first..) {
                coat::wear(tree, f.node, textures, world, drawn);
            }
            let masks = match tree.property(f.node, "clip_children") {
                Some(Variant::Int(i @ (1 | 2))) => Some(*i),
                _ => None,
            };
            let mask = masks.map(|_| {
                let drawn = list.items.get(first..).unwrap_or_default();
                match crate::widgets::outline(tree, &layout, f.node) {
                    Some(outline) => crate::mask::moved(vec![outline], world),
                    None => crate::mask::of(drawn),
                }
            });
            if masks == Some(1) {
                list.items.truncate(first);
                nodes.truncate(first);
            }
            let mut clip = f.clip;
            if let Some(clip) = &clip {
                let drawn = list.items.split_off(first);
                nodes.truncate(first);
                for item in drawn.into_iter().flat_map(|i| clip.apply(i)) {
                    list.items.push(item);
                    nodes.push(f.node);
                }
            }
            if let Some(mask) = mask {
                clip = Some(Clip::of(mask, clip.as_ref()));
            }
            if node.kind() == "ScrollContainer" {
                if let Some(s) = orbe_ui::scroll(tree, &layout, f.node, &|_, _, _| Vec::new()) {
                    clip = Some(Clip::new(world, s.view, clip.as_ref()));
                }
            }
            if matches!(
                tree.property(f.node, "clip_contents"),
                Some(Variant::Bool(true))
            ) {
                if let Some(size) = layout.get(f.node).map(|p| p.size) {
                    clip = Some(Clip::new(world, size, clip.as_ref()));
                }
            }
            let mut view = f.view.clone();
            let mut inner = world;
            let mut base = if layer { world } else { f.base };
            if node.kind() == "SubViewport" {
                // Only a container shows what a viewport holds.
                let Some(shown) = crate::viewport::shown(tree, &layout, f.node) else {
                    continue;
                };
                let screen = world.then(shown.scale);
                let picture = Clip::new(screen, shown.size, clip.as_ref());
                if !shown.transparent {
                    let back = DrawItem {
                        world: screen,
                        z,
                        shape: Shape::Rect(shown.size),
                        color: multiply(crate::viewport::BACKGROUND, modulate),
                        fixed: f.fixed,
                        coat: None,
                    };
                    for back in picture.apply(back) {
                        list.items.push(back);
                        nodes.push(f.node);
                    }
                }
                inner = screen.then(shown.camera);
                base = inner;
                clip = Some(picture.clone());
                view = Some((screen, picture));
            }
            // Children are pushed in reverse so the first child is painted first.
            for &child in node.children().iter().rev() {
                stack.push(Frame {
                    node: child,
                    world: inner,
                    base,
                    z,
                    ground: f.ground,
                    modulate: passed,
                    clip: clip.clone(),
                    fixed: f.fixed,
                    view: view.clone(),
                });
            }
        }
    }
    // An open drop-down is over everything and nothing cuts it.
    for mut place in popups {
        place.z = i64::MAX;
        let first = list.items.len();
        let fixed = orbe_ui::canvas_layer(tree, place.node).is_some();
        crate::widgets::draw_popup(tree, &layout, textures, &place, &mut list, &mut nodes);
        for item in list.items.iter_mut().skip(first) {
            item.fixed = fixed;
        }
    }
    for (place, tip) in &hints {
        let first = list.items.len();
        let fixed = orbe_ui::canvas_layer(tree, place.node).is_some();
        crate::widgets::draw_hint(tree, &layout, textures, (place, tip), &mut list, &mut nodes);
        for item in list.items.iter_mut().skip(first) {
            item.fixed = fixed;
        }
    }
    // A `CanvasModulate` tints the world; what a canvas layer holds is left as it is.
    let tint = tree
        .subtree(tree.root())
        .into_iter()
        .filter(|h| tree.node(*h).is_some_and(|n| n.kind() == "CanvasModulate"))
        .find(|h| orbe_ui::is_shown(tree, *h))
        .and_then(|h| match tree.property(h, "color") {
            Some(Variant::Color(c)) => Some(*c),
            _ => None,
        });
    // Nor can the tint be left to the colour of an item whose paint may give it another.
    let painted = list.items.iter().any(|i| i.coat.is_some() && !i.fixed);
    if !lights.is_empty() || sun.is_some() || (tint.is_some() && painted) {
        // Lights add to the darkness, so the tint is applied with them rather than to the items.
        let dark = tint.unwrap_or(Color::new(1.0, 1.0, 1.0, 1.0));
        let mut ambient = [dark.r, dark.g, dark.b];
        for (a, s) in ambient.iter_mut().zip(sun.unwrap_or_default()) {
            *a += s;
        }
        list.lighting = Some(Lighting {
            ambient,
            lights,
            walls,
        });
    } else if let Some(tint) = tint {
        for item in list.items.iter_mut().filter(|i| !i.fixed) {
            item.color = multiply(item.color, tint);
        }
    }
    let pairs = list.items.drain(..).zip(nodes).collect();
    let mut pairs = order.sorted(tree, pairs);
    repeated(tree, &mut pairs);
    pairs.sort_by_key(|(item, _)| item.z);
    let (items, nodes) = pairs.into_iter().unzip();
    list.items = items;
    (list, nodes)
}

/// Most items a list reaches by repeating layers.
const MAX_REPEATED: usize = 100_000;

/// Draws again what each repeating `Parallax2D` holds, as many times as its `repeat_copies`
/// say, a `repeat_size` apart.
fn repeated(tree: &SceneTree, pairs: &mut Vec<(DrawItem, Handle<Node>)>) {
    for layer in tree.subtree(tree.root()) {
        let every = match tree.node(layer).map(|n| n.kind()) {
            Some("Parallax2D") => "repeat_size",
            Some("ParallaxLayer") => "motion_mirroring",
            _ => continue,
        };
        let (Some(size), Some(copies)) =
            (vec2(tree, layer, every), vec2(tree, layer, "repeat_copies"))
        else {
            continue;
        };
        let held = tree.subtree(layer);
        let originals: Vec<(DrawItem, Handle<Node>)> = pairs
            .iter()
            .filter(|(_, node)| held.contains(node))
            .cloned()
            .collect();
        // The counts are bounded where they are worked out, and again here.
        let count = |v: f32| v.clamp(0.0, 32.0) as u8;
        for row in 0..=count(copies.y) {
            for column in 0..=count(copies.x) {
                if (row, column) == (0, 0) || pairs.len() + originals.len() > MAX_REPEATED {
                    continue;
                }
                let step = Vec2::new(size.x * f32::from(column), size.y * f32::from(row));
                pairs.extend(originals.iter().map(|(item, node)| {
                    let mut item = item.clone();
                    item.world.origin = item.world.origin + step;
                    item.wear_on(Transform2D::from_rotation_scale_origin(
                        0.0,
                        Vec2::ONE,
                        step,
                    ));
                    (item, *node)
                }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is drawn at `(x, 1)` of a picture 60 wide.
    fn reds(t: &SceneTree, store: &Textures, xs: &[usize]) -> Vec<u8> {
        let black = Color::new(0.0, 0.0, 0.0, 1.0);
        let image = crate::render(&build_draw_list_with(t, store), 60, 3, black).unwrap();
        xs.iter().map(|x| image.pixels()[(60 + x) * 4]).collect()
    }

    #[test]
    fn a_node_free_of_its_parent_stays_put_and_uncut() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let holder = rect(&mut t, root, "Holder", 5.0);
        t.set_property(holder, "position", Variant::Vec2(Vec2::new(20.0, 0.0)))
            .unwrap();
        t.set_property(holder, "clip_contents", Variant::Bool(true))
            .unwrap();
        let child = rect(&mut t, holder, "Child", 8.0);
        let none = Textures::new();
        assert_eq!(reds(&t, &none, &[2, 22, 26]), [0, 255, 0]);
        t.set_property(child, "top_level", Variant::Bool(true))
            .unwrap();
        assert_eq!(reds(&t, &none, &[2, 7, 10, 22]), [255, 255, 0, 255]);
        assert_eq!(crate::world_transform(&t, child).origin, Vec2::ZERO);
    }

    #[test]
    fn a_node_masks_what_it_holds_with_its_own_shape() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let mask = t.add_child(root, "Mask", "Sprite2D").unwrap();
        t.set_property(mask, "texture", Variant::Str("res://m.png".into()))
            .unwrap();
        t.set_property(mask, "centered", Variant::Bool(false))
            .unwrap();
        t.set_property(
            mask,
            "color",
            Variant::Color(Color::new(0.0, 1.0, 0.0, 1.0)),
        )
        .unwrap();
        // Solid in columns 10 to 19 and 30 to 39.
        let texels: Vec<u8> = (0..60 * 3)
            .flat_map(|i| [255, 255, 255, if i % 60 / 10 % 2 == 1 { 255 } else { 0 }])
            .collect();
        let mut store = Textures::new();
        store.insert("res://m.png", Texture::from_rgba8(60, 3, &texels).unwrap());
        rect(&mut t, mask, "Child", 35.0);
        let xs = [5, 15, 25, 32, 37];
        assert_eq!(reds(&t, &store, &xs), [255, 255, 255, 255, 0]);
        let parts = |t: &SceneTree| build_draw_list_with(t, &store).items.len();
        for (mode, count) in [(1, 1), (2, 2)] {
            t.set_property(mask, "clip_children", Variant::Int(mode))
                .unwrap();
            assert_eq!(reds(&t, &store, &xs), [0, 255, 0, 255, 0]);
            assert_eq!(parts(&t), count);
        }
    }

    #[test]
    fn a_light_that_takes_away_darkens_what_others_light() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let floor = t.add_child(root, "Floor", "ColorRect").unwrap();
        t.set_property(floor, "size", Variant::Vec2(Vec2::new(300.0, 1.0)))
            .unwrap();
        let hole = t.add_child(root, "Hole", "PointLight2D").unwrap();
        t.set_property(hole, "blend_mode", Variant::Int(1)).unwrap();
        t.set_property(hole, "energy", Variant::Float(3.0)).unwrap();
        let black = Color::new(0.0, 0.0, 0.0, 1.0);
        let image = crate::render(&build_draw_list(&t), 300, 1, black).unwrap();
        let red = |x: usize| image.pixels()[x * 4];
        assert_eq!((red(0), red(200)), (0, 255));
        assert!(red(0) < red(100) && red(100) < 255, "{}", red(100));
    }

    fn rect(tree: &mut SceneTree, parent: Handle<Node>, name: &str, size: f32) -> Handle<Node> {
        let h = tree.add_child(parent, name, "ColorRect").unwrap();
        tree.set_property(h, "size", Variant::Vec2(Vec2::new(size, size)))
            .unwrap();
        h
    }

    #[test]
    fn transforms_compose_down_the_tree() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        t.set_property(root, "position", Variant::Vec2(Vec2::new(10.0, 0.0)))
            .unwrap();
        let a = t.add_child(root, "A", "Node2D").unwrap();
        t.set_property(a, "position", Variant::Vec2(Vec2::new(0.0, 5.0)))
            .unwrap();
        t.set_property(a, "scale", Variant::Vec2(Vec2::new(2.0, 2.0)))
            .unwrap();
        rect(&mut t, a, "R", 4.0);
        let list = build_draw_list(&t);
        assert_eq!(list.items.len(), 1);
        let w = list.items[0].world;
        assert_eq!(w.apply(Vec2::new(1.0, 1.0)), Vec2::new(12.0, 7.0));
    }

    #[test]
    fn a_point_light_brightens_what_is_near_it_in_a_dark_scene() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let dark = t.add_child(root, "Night", "CanvasModulate").unwrap();
        t.set_property(
            dark,
            "color",
            Variant::Color(Color::new(0.0, 0.0, 0.0, 1.0)),
        )
        .unwrap();
        let floor = t.add_child(root, "Floor", "ColorRect").unwrap();
        t.set_property(floor, "size", Variant::Vec2(Vec2::new(300.0, 1.0)))
            .unwrap();
        let lamp = t.add_child(root, "Lamp", "PointLight2D").unwrap();
        let list = build_draw_list(&t);
        let black = Color::new(0.0, 0.0, 0.0, 1.0);
        let image = crate::render(&list, 300, 1, black).unwrap();
        let red = |x: usize| image.pixels()[x * 4];
        assert!(red(0) > 240, "{}", red(0));
        assert!(red(0) > red(64) && red(64) > red(100));
        assert_eq!(red(200), 0);
        t.set_property(lamp, "enabled", Variant::Bool(false))
            .unwrap();
        let off = build_draw_list(&t);
        assert!(off.lighting.is_none());
        let sun = t.add_child(root, "Sun", "DirectionalLight2D").unwrap();
        t.set_property(sun, "energy", Variant::Float(0.5)).unwrap();
        assert_eq!(build_draw_list(&t).lighting.unwrap().ambient, [0.5; 3]);
    }

    #[test]
    fn an_occluder_casts_a_shadow_from_a_light_that_wants_them() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let dark = t.add_child(root, "Night", "CanvasModulate").unwrap();
        t.set_property(
            dark,
            "color",
            Variant::Color(Color::new(0.0, 0.0, 0.0, 1.0)),
        )
        .unwrap();
        let floor = t.add_child(root, "Floor", "ColorRect").unwrap();
        t.set_property(floor, "size", Variant::Vec2(Vec2::new(100.0, 40.0)))
            .unwrap();
        let lamp = t.add_child(root, "Lamp", "PointLight2D").unwrap();
        t.set_property(lamp, "position", Variant::Vec2(Vec2::new(10.0, 20.0)))
            .unwrap();
        let wall = t.add_child(root, "Wall", "LightOccluder2D").unwrap();
        let points = [(40.0, 10.0), (44.0, 10.0), (44.0, 30.0), (40.0, 30.0)]
            .map(|(x, y)| Variant::Vec2(Vec2::new(x, y)));
        t.set_property(wall, "polygon", Variant::Array(points.to_vec()))
            .unwrap();
        let behind = |t: &SceneTree| {
            let black = Color::new(0.0, 0.0, 0.0, 1.0);
            let image = crate::render(&build_draw_list(t), 100, 40, black).unwrap();
            image.pixels()[(20 * 100 + 60) * 4]
        };
        assert!(behind(&t) > 100);
        t.set_property(lamp, "shadow_enabled", Variant::Bool(true))
            .unwrap();
        assert_eq!(behind(&t), 0);
    }

    #[test]
    fn a_canvas_modulate_tints_the_world_but_not_a_canvas_layer() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let dark = t.add_child(root, "Night", "CanvasModulate").unwrap();
        t.set_property(
            dark,
            "color",
            Variant::Color(Color::new(0.5, 0.5, 1.0, 1.0)),
        )
        .unwrap();
        t.add_child(root, "World", "ColorRect").unwrap();
        let over = t.add_child(root, "Over", "CanvasLayer").unwrap();
        t.add_child(over, "Hud", "ColorRect").unwrap();
        let list = build_draw_list(&t);
        let colour = |fixed| list.items.iter().find(|i| i.fixed == fixed).unwrap().color;
        assert_eq!(colour(false).r, colour(true).r * 0.5);
        assert_eq!(colour(false).b, colour(true).b);
    }

    #[test]
    fn a_repeating_layer_draws_what_it_holds_again() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let far = t.add_child(root, "Far", "Parallax2D").unwrap();
        rect(&mut t, far, "Hill", 1.0);
        rect(&mut t, root, "Near", 1.0);
        for (key, value) in [("repeat_size", 10.0), ("repeat_copies", 2.0)] {
            t.set_property(far, key, Variant::Vec2(Vec2::new(value, 0.0)))
                .unwrap();
        }
        let list = build_draw_list(&t);
        let mut at: Vec<f32> = list.items.iter().map(|i| i.world.origin.x).collect();
        at.sort_by(f32::total_cmp);
        assert_eq!(list.items.len(), 4, "{at:?}");
        assert_eq!(at[3] - at[1], 20.0, "{at:?}");
    }

    #[test]
    fn z_order_visibility_and_modulate() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        t.set_property(
            root,
            "modulate",
            Variant::Color(Color::new(1.0, 1.0, 1.0, 0.5)),
        )
        .unwrap();
        let front = rect(&mut t, root, "Front", 1.0);
        t.set_property(front, "z_index", Variant::Int(5)).unwrap();
        let _back = rect(&mut t, root, "Back", 2.0);
        let hidden = rect(&mut t, root, "Hidden", 3.0);
        t.set_property(hidden, "visible", Variant::Bool(false))
            .unwrap();
        let list = build_draw_list(&t);
        assert_eq!(list.items.len(), 2);
        assert_eq!(list.items[0].shape, Shape::Rect(Vec2::new(2.0, 2.0)));
        assert_eq!(list.items[1].z, 5);
        assert_eq!(list.items[1].color.a, 0.5);
    }

    #[test]
    fn a_wrapping_label_draws_its_lines_centred_in_its_box() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let l = t.add_child(root, "Text", "Label").unwrap();
        t.set_property(l, "size", Variant::Vec2(Vec2::new(42.0, 100.0)))
            .unwrap();
        t.set_property(l, "text", Variant::Str("ab cdefgh".into()))
            .unwrap();
        t.set_property(l, "font_size", Variant::Int(8)).unwrap();
        t.set_property(l, "autowrap_mode", Variant::Int(2)).unwrap();
        t.set_property(l, "horizontal_alignment", Variant::Int(1))
            .unwrap();
        t.set_property(l, "vertical_alignment", Variant::Int(2))
            .unwrap();
        let textures = Textures::new();
        // Six units a character, ten a line: both words fit, one per line, at the bottom.
        let lines = label_lines(&t, &textures, l, Some(Vec2::new(42.0, 100.0)), "ab cdefgh");
        assert_eq!(
            lines,
            [
                (Vec2::new(15.0, 80.0), "ab".to_string()),
                (Vec2::new(3.0, 90.0), "cdefgh".to_string()),
            ]
        );
    }

    #[test]
    fn a_label_is_typed_out_and_cut_short() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let l = t.add_child(t.root(), "Text", "Label").unwrap();
        t.set_property(l, "font_size", Variant::Int(8)).unwrap();
        let textures = Textures::new();
        let size = Some(Vec2::new(42.0, 10.0));
        let lines = |t: &SceneTree, text: &str| -> Vec<String> {
            let lines = label_lines(t, &textures, l, size, text);
            lines.into_iter().map(|(_, line)| line).collect()
        };
        t.set_property(l, "uppercase", Variant::Bool(true)).unwrap();
        t.set_property(l, "visible_characters", Variant::Int(3))
            .unwrap();
        assert_eq!(lines(&t, "hello"), ["HEL"]);
        t.set_property(l, "visible_characters", Variant::Int(-1))
            .unwrap();
        t.set_property(l, "visible_ratio", Variant::Float(0.5))
            .unwrap();
        assert_eq!(lines(&t, "hello!"), ["HEL"]);
        t.set_property(l, "visible_ratio", Variant::Float(1.0))
            .unwrap();
        t.set_property(l, "uppercase", Variant::Bool(false))
            .unwrap();
        t.set_property(l, "text_overrun_behavior", Variant::Int(5))
            .unwrap();
        assert_eq!(lines(&t, "a long name"), ["a lo..."]);
        t.set_property(l, "text_overrun_behavior", Variant::Int(0))
            .unwrap();
        t.set_property(l, "clip_text", Variant::Bool(true)).unwrap();
        assert_eq!(lines(&t, "abcdefghij\nsecond"), ["abcdefg"]);
        t.set_property(l, "lines_skipped", Variant::Int(1)).unwrap();
        assert_eq!(lines(&t, "one\ntwo"), ["two"]);
    }

    #[test]
    fn a_tile_layer_draws_a_square_per_cell() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let map = t.add_child(root, "Map", "TileMapLayer").unwrap();
        let cells: Vec<Variant> = [0, 0, 0, 0, 2, -1, 0, 0]
            .into_iter()
            .map(Variant::Int)
            .collect();
        t.set_property(map, "cells", Variant::Array(cells)).unwrap();
        // Neither a sheet nor a colour: nothing to draw.
        assert!(build_draw_list(&t).items.is_empty());
        t.set_property(map, "color", Variant::Color(Color::new(1.0, 0.0, 0.0, 1.0)))
            .unwrap();
        let list = build_draw_list(&t);
        let places: Vec<Vec2> = list.items.iter().map(|i| i.world.origin).collect();
        assert_eq!(places, [Vec2::new(0.0, 0.0), Vec2::new(32.0, -16.0)]);
        assert_eq!(list.items[0].shape, Shape::Rect(Vec2::new(16.0, 16.0)));
    }

    #[test]
    fn a_turned_tile_is_mirrored_and_swapped() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let map = t.add_child(root, "Map", "TileMapLayer").unwrap();
        t.set_property(map, "texture", Variant::from("sheet.png"))
            .unwrap();
        let mut textures = Textures::new();
        textures.insert(
            "sheet.png",
            Texture::from_rgba8(32, 16, &[255; 32 * 16 * 4]).unwrap(),
        );
        let mut shown = |column: u16| {
            let cells = [0, 0, i64::from(column), 0].map(Variant::Int).to_vec();
            t.set_property(map, "cells", Variant::Array(cells)).unwrap();
            let list = build_draw_list_with(&t, &textures);
            let item = &list.items[0];
            let Shape::Sprite { uv, .. } = &item.shape else {
                panic!("a sprite");
            };
            (*uv, item.world.x)
        };
        let straight = Vec2::new(1.0, 0.0);
        assert_eq!(shown(1), ([0.5, 0.0, 1.0, 1.0], straight));
        assert_eq!(shown(1 | orbe_tiles::FLIP_H).0, [1.0, 0.0, 0.5, 1.0]);
        // Swapped, then mirrored left to right: that runs down the sheet.
        let turned = shown(1 | orbe_tiles::TRANSPOSE | orbe_tiles::FLIP_H);
        assert_eq!(turned, ([0.5, 1.0, 1.0, 0.0], Vec2::new(0.0, 1.0)));
    }

    #[test]
    fn a_tile_with_frames_goes_along_the_sheet() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let map = t.add_child(t.root(), "Map", "TileMapLayer").unwrap();
        let mut rules = Rules::default();
        rules.change((0, 0), |r| (r.frames, r.rate) = (2, 4.0));
        for (key, v) in [
            ("texture", Variant::from("sheet.png")),
            ("cells", Variant::Array([0; 4].map(Variant::Int).to_vec())),
            (orbe_tiles::rules::RULES, rules.encode().unwrap()),
        ] {
            t.set_property(map, key, v).unwrap();
        }
        let mut textures = Textures::new();
        textures.insert(
            "sheet.png",
            Texture::from_rgba8(32, 16, &[255; 32 * 16 * 4]).unwrap(),
        );
        let left = |time| {
            let list = build_draw_list_at(&t, &textures, time);
            match &list.items[0].shape {
                Shape::Sprite { uv, .. } => uv[0],
                other => panic!("{other:?}"),
            }
        };
        assert_eq!([0.0, 0.3, 0.6].map(left), [0.0, 0.5, 0.0]);
    }

    #[test]
    fn camera_and_polygons() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let cam = t.add_child(root, "Cam", "Camera2D").unwrap();
        t.set_property(cam, "position", Variant::Vec2(Vec2::new(3.0, 4.0)))
            .unwrap();
        t.set_property(cam, "zoom", Variant::Float(2.0)).unwrap();
        let p = t.add_child(root, "P", "Polygon2D").unwrap();
        let flat: Vec<Variant> = [0.0, 0.0, 4.0, 0.0, 0.0, 4.0]
            .iter()
            .map(|f| Variant::Float(*f))
            .collect();
        t.set_property(p, "polygon", Variant::Array(flat)).unwrap();
        let bad = t.add_child(root, "Bad", "Polygon2D").unwrap();
        t.set_property(
            bad,
            "polygon",
            Variant::Array(vec![Variant::Float(f64::NAN); 6]),
        )
        .unwrap();
        let list = build_draw_list(&t);
        assert_eq!(
            list.camera,
            Some(Camera::new(Vec2::new(3.0, 4.0), Vec2::new(2.0, 2.0)))
        );
        assert_eq!(list.items.len(), 1);
        assert!(matches!(&list.items[0].shape, Shape::Polygon(pts) if pts.len() == 3));
    }

    #[test]
    fn hostile_values_are_ignored() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let r = rect(&mut t, root, "R", 1.0);
        t.set_property(r, "position", Variant::Vec2(Vec2::new(f32::NAN, 0.0)))
            .unwrap();
        t.set_property(r, "rotation", Variant::Float(f64::INFINITY))
            .unwrap();
        t.set_property(r, "z_index", Variant::Int(i64::MAX))
            .unwrap();
        t.set_property(r, "color", Variant::Str("red".into()))
            .unwrap();
        let list = build_draw_list(&t);
        assert_eq!(list.items.len(), 1);
        assert_eq!(list.items[0].z, 4096);
        assert_eq!(list.items[0].world, Transform2D::IDENTITY);
    }

    #[test]
    fn a_multimesh_repeats_its_picture_at_each_place() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let s = t.add_child(root, "S", "MultiMeshInstance2D").unwrap();
        t.set_property(s, "texture", Variant::Str("res://a.png".into()))
            .unwrap();
        let places = vec![
            Variant::Vec2(Vec2::new(10.0, 0.0)),
            Variant::Vec2(Vec2::new(30.0, 5.0)),
        ];
        t.set_property(s, "instances", Variant::Array(places))
            .unwrap();
        let mut store = Textures::new();
        store.insert(
            "res://a.png",
            Texture::from_rgba8(4, 4, &[255; 64]).unwrap(),
        );
        let list = build_draw_list_with(&t, &store);
        let origins: Vec<Vec2> = list.items.iter().map(|i| i.world.origin).collect();
        assert_eq!(origins, [Vec2::new(8.0, -2.0), Vec2::new(28.0, 3.0)]);
    }

    #[test]
    fn sprites_need_a_known_texture_and_centre_by_default() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let s = t.add_child(root, "S", "Sprite2D").unwrap();
        t.set_property(s, "texture", Variant::Str("res://a.png".into()))
            .unwrap();
        assert!(build_draw_list(&t).items.is_empty());
        let mut store = Textures::new();
        store.insert(
            "res://a.png",
            Texture::from_rgba8(2, 2, &[255; 16]).unwrap(),
        );
        let list = build_draw_list_with(&t, &store);
        assert_eq!(list.items.len(), 1);
        assert_eq!(list.items[0].world.apply(Vec2::new(1.0, 1.0)), Vec2::ZERO);
        t.set_property(s, "centered", Variant::Bool(false)).unwrap();
        let list = build_draw_list_with(&t, &store);
        assert_eq!(list.items[0].world.apply(Vec2::ZERO), Vec2::ZERO);
    }

    #[test]
    fn a_sprite_sheet_shows_one_frame_and_flips_it() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let s = t.add_child(root, "S", "Sprite2D").unwrap();
        t.set_property(s, "texture", Variant::Str("res://a.png".into()))
            .unwrap();
        let mut store = Textures::new();
        store.insert(
            "res://a.png",
            Texture::from_rgba8(6, 4, &[255; 96]).unwrap(),
        );
        let shown = |t: &SceneTree| match &build_draw_list_with(t, &store).items[0].shape {
            Shape::Sprite { size, uv, .. } => (*size, *uv),
            other => panic!("{other:?}"),
        };
        assert_eq!(shown(&t), (Vec2::new(6.0, 4.0), FULL_UV));
        t.set_property(s, "hframes", Variant::Int(3)).unwrap();
        t.set_property(s, "vframes", Variant::Int(2)).unwrap();
        // The frames count along the rows: frame 4 is the middle one of the second row.
        t.set_property(s, "frame", Variant::Int(4)).unwrap();
        let (size, uv) = shown(&t);
        assert_eq!(size, Vec2::new(2.0, 2.0));
        assert_eq!(uv, [1.0 / 3.0, 0.5, 2.0 / 3.0, 1.0]);
        t.set_property(s, "flip_h", Variant::Bool(true)).unwrap();
        t.set_property(s, "flip_v", Variant::Bool(true)).unwrap();
        assert_eq!(shown(&t).1, [2.0 / 3.0, 1.0, 1.0 / 3.0, 0.5]);
        // A frame past the sheet or before it shows the nearest one; nonsense cuts show the image.
        t.set_property(s, "flip_h", Variant::Bool(false)).unwrap();
        t.set_property(s, "flip_v", Variant::Bool(false)).unwrap();
        for frame in [-5, 99, i64::MAX, i64::MIN] {
            t.set_property(s, "frame", Variant::Int(frame)).unwrap();
            let (_, uv) = shown(&t);
            assert!(
                uv.iter().all(|v| (0.0..=1.0).contains(v)),
                "{frame}: {uv:?}"
            );
        }
        for cells in [0, -3, i64::MAX] {
            t.set_property(s, "hframes", Variant::Int(cells)).unwrap();
            t.set_property(s, "vframes", Variant::Int(cells)).unwrap();
            let (size, uv) = shown(&t);
            assert!(size.is_finite() && size.x > 0.0, "{cells}: {size:?}");
            assert!(
                uv.iter().all(|v| (0.0..=1.0).contains(v)),
                "{cells}: {uv:?}"
            );
        }
        t.set_property(s, "hframes", Variant::Int(2)).unwrap();
        t.set_property(s, "vframes", Variant::Int(1)).unwrap();
        t.set_property(s, "frame", Variant::Int(1)).unwrap();
        t.set_property(s, "region_enabled", Variant::Bool(true))
            .unwrap();
        let (whole, _) = shown(&t);
        let part = [0.0, 0.0, whole.x, whole.y];
        t.set_property(s, "region_rect", Variant::rect(part))
            .unwrap();
        let (size, uv) = shown(&t);
        assert_eq!(size.x, whole.x / 2.0);
        assert!(uv.iter().all(|v| (0.0..=1.0).contains(v)), "{uv:?}");
        t.set_property(s, "region_enabled", Variant::Bool(false))
            .unwrap();
        t.set_property(s, "hframes", Variant::Str("x".into()))
            .unwrap();
        t.set_property(s, "vframes", Variant::Float(f64::NAN))
            .unwrap();
        assert_eq!(shown(&t), (Vec2::new(6.0, 4.0), FULL_UV));
    }

    #[test]
    fn a_label_is_drawn_as_runs_of_pixels() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let l = t.add_child(root, "L", "Label").unwrap();
        // Nothing to draw until there is text.
        assert!(build_draw_list(&t).items.is_empty());
        t.set_property(l, "text", Variant::Str("T".into())).unwrap();
        t.set_property(l, "font_size", Variant::Float(16.0))
            .unwrap();
        let items = build_draw_list(&t).items;
        // The top bar of a T is one run five pixels wide; two units per pixel.
        assert!(items
            .iter()
            .any(|i| i.shape == Shape::Rect(Vec2::new(10.0, 2.0))));
        t.set_property(l, "font_size", Variant::Float(-1.0))
            .unwrap();
        assert!(build_draw_list(&t).items.is_empty());
        t.set_property(l, "font_size", Variant::Float(f64::NAN))
            .unwrap();
        assert!(!build_draw_list(&t).items.is_empty());
    }

    #[test]
    fn a_font_that_is_not_loaded_leaves_the_pixel_font() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let l = t.add_child(root, "L", "Label").unwrap();
        t.set_property(l, "text", Variant::Str("T".into())).unwrap();
        t.set_property(l, "font", Variant::Str("res://missing.ttf".into()))
            .unwrap();
        let items = build_draw_list(&t).items;
        assert!(!items.is_empty());
        assert!(items.iter().all(|i| matches!(i.shape, Shape::Rect(_))));
    }

    #[test]
    fn text_without_a_font_takes_the_plain_one_unless_it_asks_for_pixels() {
        let font = crate::Font::from_bytes(nodalia_arco::UI[1].to_vec()).unwrap();
        let mut textures = Textures::default();
        textures.set_plain_font(font);
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let l = t.add_child(root, "L", "Label").unwrap();
        t.set_property(l, "text", Variant::Str("¡Señal!".into()))
            .unwrap();
        let smooth = |t: &SceneTree| {
            let items = build_draw_list_with(t, &textures).items;
            assert!(!items.is_empty());
            items
                .iter()
                .all(|i| matches!(i.shape, Shape::Sprite { .. }))
        };
        assert!(smooth(&t));
        assert_eq!(crate::font(&t, l), None);
        t.set_property(l, "font", Variant::Str("res://missing.ttf".into()))
            .unwrap();
        assert!(smooth(&t), "a font that is not here");
        t.set_property(l, "font", Variant::Str(crate::PIXEL_FONT.into()))
            .unwrap();
        assert!(!smooth(&t));
        assert_eq!(crate::font(&t, l), None, "no file to load");
    }

    #[test]
    fn a_control_is_as_big_as_its_text_in_its_own_font() {
        let font = crate::Font::from_bytes(nodalia_arco::UI[1].to_vec()).unwrap();
        let mut textures = Textures::default();
        assert!(textures.letters().is_none());
        textures.set_plain_font(font);
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let l = t.add_child(root, "L", "Label").unwrap();
        let mut set = |k: &str, v: Variant| t.set_property(l, k, v).unwrap();
        set("text", Variant::Str("Centro\nil".into()));
        set("font_size", Variant::Float(40.0));
        assert_eq!(
            orbe_ui::min_size(&t, l, 0),
            Vec2::new(180.0, 100.0),
            "nobody says"
        );

        t.set_letters(textures.letters());
        let size = orbe_ui::min_size(&t, l, 0);
        let drawn: f32 = crate::letter_widths(&t, &textures, l, "Centro")
            .iter()
            .sum();
        assert!(
            size.x >= drawn - 0.01 && size.x < drawn + 1.01,
            "{size:?}, {drawn}"
        );
        assert!(size.x < 170.0, "{size:?}");
        let line = textures.text_metrics("", "C", 40.0).unwrap().1;
        assert!((size.y - line * 2.0).abs() < 0.01, "{size:?}, {line}");
        // The letters made of squares are as wide as they were.
        t.set_property(l, "font", Variant::Str(crate::PIXEL_FONT.into()))
            .unwrap();
        assert_eq!(orbe_ui::min_size(&t, l, 0), Vec2::new(180.0, 100.0));
    }

    /// With `ORBE_TEST_FONT` set to a font file, a label with that font is one smooth sprite.
    #[test]
    fn a_loaded_font_draws_the_label_as_one_sprite() {
        let Ok(path) = std::env::var("ORBE_TEST_FONT") else {
            return;
        };
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let Ok(font) = crate::Font::from_bytes(bytes) else {
            return;
        };
        let mut textures = Textures::new();
        textures.insert_font("res://f.ttf", font);
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let l = t.add_child(root, "L", "Label").unwrap();
        t.set_property(l, "text", Variant::Str("Hola".into()))
            .unwrap();
        t.set_property(l, "font", Variant::Str("res://f.ttf".into()))
            .unwrap();
        t.set_property(l, "font_size", Variant::Float(32.0))
            .unwrap();
        let items = build_draw_list_with(&t, &textures).items;
        assert_eq!(items.len(), 1);
        assert!(matches!(items[0].shape, Shape::Sprite { .. }));
    }

    #[test]
    fn a_container_places_its_buttons_and_a_panel_draws_behind_them() {
        let mut t = SceneTree::new("Menu", "VBoxContainer").unwrap();
        let root = t.root();
        t.set_property(root, "size", Variant::Vec2(Vec2::new(200.0, 100.0)))
            .unwrap();
        let panel = t.add_child(root, "Back", "Panel").unwrap();
        t.set_property(
            panel,
            "custom_minimum_size",
            Variant::Vec2(Vec2::new(10.0, 30.0)),
        )
        .unwrap();
        let play = t.add_child(root, "Play", "Button").unwrap();
        t.set_property(play, "text", Variant::Str("Go".into()))
            .unwrap();
        let list = build_draw_list(&t);
        let rects: Vec<_> = list
            .items
            .iter()
            .filter_map(|i| match i.shape {
                Shape::Rect(size) if size.x > 20.0 => Some((i.world.origin, size)),
                _ => None,
            })
            .collect();
        // The panel fills the width at the top, the button sits under it after the separation.
        assert_eq!(rects[0], (Vec2::new(0.0, 0.0), Vec2::new(200.0, 30.0)));
        assert_eq!(rects[1].0, Vec2::new(0.0, 34.0));
        assert_eq!(rects[1].1.x, 200.0);
        // Its two letters are drawn on top, inside the button.
        assert!(list.items.len() > 2);
    }

    #[test]
    fn an_emitter_draws_its_live_particles_as_squares() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let r = t.root();
        let p = t.add_child(r, "Sparks", "CPUParticles2D").unwrap();
        t.set_property(p, "amount", Variant::Int(5)).unwrap();
        t.set_property(p, "explosiveness", Variant::Float(1.0))
            .unwrap();
        // Nothing has run yet: one whole cycle shows, as in the editor.
        assert_eq!(build_draw_list(&t).items.len(), 5);
        t.set_property(p, "emitter_time", Variant::Float(0.2))
            .unwrap();
        let list = build_draw_list(&t);
        assert_eq!(list.items.len(), 5);
        assert!(list
            .items
            .iter()
            .all(|i| i.shape == Shape::Rect(Vec2::new(4.0, 4.0))));
        t.set_property(p, "emitting", Variant::Bool(false)).unwrap();
        t.set_property(p, "visible", Variant::Bool(false)).unwrap();
        assert!(build_draw_list(&t).items.is_empty());
    }

    #[test]
    fn flat_particles_land_on_still_bodies_and_not_on_moving_ones() {
        for (kind, lands) in [("StaticBody2D", true), ("RigidBody2D", false)] {
            let mut t = SceneTree::new("Root", "Node2D").unwrap();
            let r = t.root();
            let body = t.add_child(r, "Floor", kind).unwrap();
            let low = Variant::Vec2(Vec2::new(0.0, 100.0));
            t.set_property(body, "position", low).unwrap();
            let shape = t.add_child(body, "Shape", "CollisionShape2D").unwrap();
            t.set_property(shape, "size", Variant::Vec2(Vec2::new(400.0, 20.0)))
                .unwrap();
            let p = t.add_child(r, "Rain", "CPUParticles2D").unwrap();
            for (key, value) in [
                ("amount", Variant::Int(1)),
                ("lifetime", Variant::Float(5.0)),
                ("spread", Variant::Float(0.0)),
                ("gravity", Variant::Vec2(Vec2::new(0.0, 200.0))),
                ("collision_mode", Variant::Int(1)),
                ("collision_bounce", Variant::Float(0.0)),
                ("emitter_time", Variant::Float(3.0)),
            ] {
                t.set_property(p, key, value).unwrap();
            }
            let list = build_draw_list(&t);
            let y = list.items.first().unwrap().world.apply(Vec2::ZERO).y;
            assert_eq!(y < 91.0, lands, "{kind}: {y}");
        }
    }

    #[test]
    fn particles_are_born_over_a_picture_where_it_can_be_seen_and_over_shapes() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let r = t.root();
        let sprite = t.add_child(r, "Logo", "Sprite2D").unwrap();
        t.set_property(sprite, "texture", Variant::from("half.svg"))
            .unwrap();
        // Only its right half is painted, in red.
        let svg = br##"<svg width="40" height="20"><rect x="20" width="20" height="20" fill="#f00"/></svg>"##;
        let mut textures = Textures::default();
        textures.insert("half.svg", crate::Texture::from_image(svg).unwrap());
        let area = t.add_child(r, "Zone", "Area2D").unwrap();
        t.set_property(area, "position", Variant::Vec2(Vec2::new(500.0, 0.0)))
            .unwrap();
        let shape = t.add_child(area, "Shape", "CollisionShape2D").unwrap();
        t.set_property(shape, "size", Variant::Vec2(Vec2::new(100.0, 50.0)))
            .unwrap();
        let p = t.add_child(r, "Dust", "CPUParticles2D").unwrap();
        for (key, value) in [
            ("amount", Variant::Int(100)),
            ("explosiveness", Variant::Float(1.0)),
            ("gravity", Variant::Vec2(Vec2::ZERO)),
            ("emission_shape", Variant::Int(7)),
            ("emission_from", Variant::from("../Logo")),
            ("emitter_time", Variant::Float(0.1)),
        ] {
            t.set_property(p, key, value).unwrap();
        }
        let born = |t: &SceneTree| -> Vec<(Vec2, Color)> {
            let list = build_draw_list_with(t, &textures);
            let dots = list
                .items
                .into_iter()
                .filter(|i| i.shape == Shape::Rect(Vec2::new(4.0, 4.0)));
            dots.map(|i| (i.world.apply(Vec2::ZERO), i.color)).collect()
        };
        let all = born(&t);
        assert_eq!(all.len(), 100);
        for (at, color) in &all {
            assert!(at.x > -3.0 && at.x < 21.0 && at.y.abs() < 13.0, "{at:?}");
            assert!(color.r > 0.9 && color.g < 0.1, "{color:?}");
        }
        t.set_property(p, "emission_from", Variant::from("../Zone"))
            .unwrap();
        let all = born(&t);
        assert_eq!(all.len(), 100);
        assert!(all
            .iter()
            .all(|(at, _)| (at.x - 500.0).abs() < 53.0 && at.y.abs() < 28.0));
        assert!(all.iter().any(|(at, _)| at.x < 480.0) && all.iter().any(|(at, _)| at.x > 520.0));
    }

    #[test]
    fn an_emitter_draws_where_it_was_and_on_its_layer() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let r = t.root();
        let layer = t.add_child(r, "Hud", "CanvasLayer").unwrap();
        let offset = Variant::Vec2(Vec2::new(0.0, 50.0));
        t.set_property(layer, "offset", offset).unwrap();
        let p = t.add_child(layer, "Sparks", "CPUParticles2D").unwrap();
        for (key, value) in [
            ("amount", Variant::Int(1)),
            ("gravity", Variant::Vec2(Vec2::ZERO)),
            ("position", Variant::Vec2(Vec2::new(30.0, 0.0))),
            ("rotation", Variant::Float(std::f64::consts::FRAC_PI_2)),
            ("emitter_time", Variant::Float(0.5)),
        ] {
            t.set_property(p, key, value).unwrap();
        }
        let list = build_draw_list(&t);
        let at = list.items[0].world.apply(Vec2::new(2.0, 2.0));
        assert!((at - Vec2::new(30.0, 50.0)).length() < 1.0e-3, "{at:?}");
        // A trail is drawn instead of the square.
        t.set_property(p, "trail_enabled", Variant::Bool(true))
            .unwrap();
        t.set_property(p, "initial_velocity_min", Variant::Float(80.0))
            .unwrap();
        t.set_property(p, "initial_velocity_max", Variant::Float(80.0))
            .unwrap();
        let list = build_draw_list(&t);
        assert!(!list.items.is_empty());
        assert!(list
            .items
            .iter()
            .all(|i| matches!(i.shape, Shape::Polygon(_))));
    }

    #[test]
    fn an_emitter_with_a_texture_draws_it_at_its_size() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let r = t.root();
        let p = t.add_child(r, "Sparks", "CPUParticles2D").unwrap();
        t.set_property(p, "amount", Variant::Int(3)).unwrap();
        t.set_property(p, "explosiveness", Variant::Float(1.0))
            .unwrap();
        t.set_property(p, "texture", Variant::Str("res://dot.png".into()))
            .unwrap();
        let mut textures = Textures::new();
        textures.insert(
            "res://dot.png",
            Texture::from_rgba8(6, 2, &[255; 48]).unwrap(),
        );
        let list = build_draw_list_with(&t, &textures);
        assert_eq!(list.items.len(), 3);
        assert!(list.items.iter().all(|i| matches!(
            &i.shape,
            Shape::Sprite { size, .. } if *size == Vec2::new(6.0, 2.0)
        )));
    }

    #[test]
    fn hostile_lines_draw_nothing() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let l = t.add_child(root, "L", "Line2D").unwrap();
        let nan: Vec<Variant> = vec![Variant::Float(f64::NAN); 4];
        t.set_property(l, "points", Variant::Array(nan)).unwrap();
        assert!(build_draw_list(&t).items.is_empty());
        let ok: Vec<Variant> = [0.0, 0.0, 5.0, 0.0]
            .iter()
            .map(|f| Variant::Float(*f))
            .collect();
        t.set_property(l, "points", Variant::Array(ok)).unwrap();
        for w in [-3.0, 0.0] {
            t.set_property(l, "width", Variant::Float(w)).unwrap();
            assert!(build_draw_list(&t).items.is_empty(), "width {w}");
        }
        // A width that is not a number is not drawn wildly: the default applies.
        t.set_property(l, "width", Variant::Float(f64::NAN))
            .unwrap();
        assert_eq!(build_draw_list(&t).items.len(), 1);
        // One point is not a line.
        t.set_property(l, "width", Variant::Float(2.0)).unwrap();
        t.set_property(
            l,
            "points",
            Variant::Array(vec![Variant::Float(1.0), Variant::Float(1.0)]),
        )
        .unwrap();
        assert!(build_draw_list(&t).items.is_empty());
    }

    #[test]
    fn a_canvas_layer_stays_on_the_screen_over_the_world() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let cam = t.add_child(root, "Cam", "Camera2D").unwrap();
        t.set_property(cam, "position", Variant::Vec2(Vec2::new(500.0, 0.0)))
            .unwrap();
        let hud = t.add_child(root, "Hud", "CanvasLayer").unwrap();
        t.set_property(hud, "offset", Variant::Vec2(Vec2::new(2.0, 3.0)))
            .unwrap();
        let score = t.add_child(hud, "Score", "ColorRect").unwrap();
        let ground = t.add_child(root, "Ground", "ColorRect").unwrap();
        for h in [score, ground] {
            t.set_property(h, "size", Variant::Vec2(Vec2::new(8.0, 8.0)))
                .unwrap();
        }
        let list = build_draw_list(&t);
        // Drawn last although it comes first in the tree, and where the screen has it.
        let top = list.items.last().unwrap();
        assert!(top.fixed);
        assert_eq!(top.world.origin, Vec2::new(2.0, 3.0));
        assert!(!list.items.first().unwrap().fixed);
        let textures = Textures::new();
        let at = |world, pixel| crate::pick(&t, &textures, world, pixel);
        assert_eq!(at(Vec2::new(505.0, 5.0), Vec2::new(5.0, 5.0)), Some(score));
    }
}
