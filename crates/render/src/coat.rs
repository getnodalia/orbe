// SPDX-License-Identifier: MIT
//! Paints of the game on what a scene draws: what each node set of its own, and how a point of a
//! flat drawing looks with one.

use crate::draw::{DrawItem, Shape};
use crate::texture::{Filter, Texture, Textures};
use orbe_core::{Handle, Variant};
use orbe_math::{Transform2D, Vec2};
use orbe_paint::{
    Look, Output, Paint, Spot, Values, BEHIND, GAP, MAX_PICTURES, NOTHING_BEHIND, OWN,
};
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The property of a node that names its paint.
pub const PAINT: &str = "paint";
/// The property of a node with what it sets of its paint, by name.
pub const PAINT_VALUES: &str = "paint_values";

/// How many times one picture is copied for the paints that see what is behind them. Those that
/// come after see the last copy.
pub const MAX_LOOKS: usize = 16;

/// What was drawn before a paint that sees behind it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Backdrop {
    size: [usize; 2],
    pixels: Vec<[f32; 4]>,
}

impl Backdrop {
    /// From the light of each pixel, by rows from the top. One with the wrong number of them is
    /// dark.
    pub fn new(width: usize, height: usize, pixels: Vec<[f32; 4]>) -> Backdrop {
        if width.checked_mul(height) != Some(pixels.len()) {
            return Backdrop::default();
        }
        Backdrop {
            size: [width, height],
            pixels,
        }
    }

    /// The light at a place from 0 to 1, between the pixels it falls among. Past an edge it is
    /// that of the edge.
    pub fn light(&self, place: [f32; 2]) -> [f32; 4] {
        let along = |place: f32, size: usize| {
            let place = if place.is_nan() { 0.0 } else { place };
            let at = place.clamp(0.0, 1.0) * size as f32 - 0.5;
            let low = at.floor();
            let last = size.saturating_sub(1);
            let first = low.max(0.0) as usize;
            let next = (low + 1.0).max(0.0) as usize;
            (first.min(last), next.min(last), at - low)
        };
        let ([x, y], [width, height]) = (place, self.size);
        let ((x0, x1, right), (y0, y1, down)) = (along(x, width), along(y, height));
        let pixel = |x: usize, y: usize| self.pixels.get(y * width + x).copied();
        let mix = |a: Option<[f32; 4]>, b: Option<[f32; 4]>, part: f32| {
            let mut out = a.unwrap_or_default();
            for (a, b) in out.iter_mut().zip(b.unwrap_or_default()) {
                *a += (b - *a) * part;
            }
            Some(out)
        };
        let top = mix(pixel(x0, y0), pixel(x1, y0), right);
        let bottom = mix(pixel(x0, y1), pixel(x1, y1), right);
        mix(top, bottom, down).unwrap_or_default()
    }
}

/// Where on the screen a paint is asked how it looks, and what is behind.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Sight<'a> {
    /// From 0 to 1, from the top left.
    pub screen: [f32; 2],
    /// How many pixels the screen has.
    pub size: [f32; 2],
    /// What was drawn before, for the paints that see it.
    pub behind: Option<&'a Backdrop>,
}

/// A paint with everything it needs to be laid on a surface.
#[derive(Clone, Debug, PartialEq)]
pub struct Coat {
    /// What it does.
    pub paint: Arc<Paint>,
    /// What is set of it.
    pub values: Values,
    /// Its pictures; one that is not there is white.
    pub pictures: [Option<Arc<Texture>>; MAX_PICTURES],
    /// How much of the surface is left once its node has faded it.
    pub left: f32,
    /// The furthest it takes a point from its place, in metres, when that is known.
    pub reach: f32,
}

/// A colour or numbers of a node as a paint takes them.
pub fn paint_value(value: &Variant) -> Option<[f32; 4]> {
    let number = |v: &Variant| match v {
        Variant::Int(i) => Some(*i as f32),
        Variant::Float(f) => Some(*f as f32),
        _ => None,
    };
    Some(match value {
        Variant::Color(c) => [c.r, c.g, c.b, c.a],
        Variant::Vec2(v) => [v.x, v.y, 0.0, 0.0],
        Variant::Vec3(v) => [v.x, v.y, v.z, 0.0],
        Variant::Array(list) => {
            let mut out = [0.0; 4];
            for (to, from) in out.iter_mut().zip(list) {
                *to = number(from)?;
            }
            out
        }
        Variant::Bool(on) => [f32::from(*on), 0.0, 0.0, 0.0],
        other => [number(other)?, 0.0, 0.0, 0.0],
    })
}

/// The file of the paint a node names.
pub fn paint_of(tree: &SceneTree, h: Handle<Node>) -> Option<&str> {
    match tree.property(h, PAINT) {
        Some(Variant::Str(file)) if !file.is_empty() => Some(file),
        _ => None,
    }
}

/// What a node sets of its paint.
pub fn paint_settings(tree: &SceneTree, h: Handle<Node>) -> Option<&BTreeMap<String, Variant>> {
    match tree.property(h, PAINT_VALUES) {
        Some(Variant::Dict(set)) if !set.is_empty() => Some(set),
        _ => None,
    }
}

impl Coat {
    /// The paint on its own, with the pictures its file names.
    pub fn new(paint: Paint, pictures: [Option<Arc<Texture>>; MAX_PICTURES]) -> Coat {
        Coat {
            values: Values::of(&paint),
            paint: Arc::new(paint),
            pictures,
            left: 1.0,
            reach: f32::INFINITY,
        }
    }

    /// Whether it moves the surface.
    pub fn moves(&self) -> bool {
        self.paint.sets(Output::Move)
    }

    /// Whether it sees what is drawn behind it.
    pub fn sees_behind(&self) -> bool {
        self.paint.sees_behind()
    }

    /// Whether it asks how far what is behind it is.
    pub fn measures_behind(&self) -> bool {
        self.paint.measures_behind()
    }

    /// The paint with what the node `h` sets of it. `find` gives the picture of a file, as it is
    /// seen or, when asked to, as numbers.
    pub fn worn_by(
        self: &Arc<Coat>,
        tree: &SceneTree,
        h: Handle<Node>,
        find: &dyn Fn(&str, bool) -> Option<Arc<Texture>>,
    ) -> Arc<Coat> {
        let Some(set) = paint_settings(tree, h) else {
            return Arc::clone(self);
        };
        let mut own = Coat::clone(self);
        for (name, value) in set {
            if let Some(value) = paint_value(value) {
                own.values.set(&own.paint, name, value);
            }
        }
        for (picture, to) in own.paint.pictures().iter().zip(&mut own.pictures) {
            if let Some(Variant::Str(file)) = set.get(&picture.name) {
                *to = find(file, picture.numbers);
            }
        }
        Arc::new(own)
    }

    /// The colour of its picture `i` at a place. They repeat.
    pub fn picture(&self, i: usize, [u, v]: [f32; 2]) -> [f32; 4] {
        let wrap = |v: f32| v - v.floor();
        match self.pictures.get(i) {
            Some(Some(t)) => t.sample(wrap(u), wrap(v), Filter::Linear),
            _ => [1.0; 4],
        }
    }
}

/// The paint a node wears over what it draws in the plane. Each place is told from where the
/// item is drawn, that is, from what [`DrawItem::world`] gives.
#[derive(Clone, Debug, PartialEq)]
pub struct Worn {
    /// The paint.
    pub coat: Arc<Coat>,
    /// To the node's own place, in its pixels.
    pub place: Transform2D,
    /// To the world, before anything magnifies it.
    pub world: Transform2D,
    /// To 0..1 across all the node draws.
    pub uv: Transform2D,
    /// Where the node is in the world.
    pub origin: Vec2,
    /// To the item's own texture, or to 0..1 across it when it has none.
    pub own: Transform2D,
    /// The part of that the item shows, as `[u0, v0, u1, v1]` with the lower ends first. What is
    /// outside is not drawn.
    pub shown: [f32; 4],
    /// How much of `uv` one pixel of its picture takes.
    pub pixel: [f32; 2],
}

/// What a corner or a pixel of a painted item knows, besides where it is seen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Told {
    /// See [`Worn::place`].
    pub place: Vec2,
    /// See [`Worn::world`].
    pub world: Vec2,
    /// See [`Worn::uv`].
    pub uv: Vec2,
    /// See [`Worn::own`].
    pub own: Vec2,
}

/// The transform that takes the box from `low` to `high` to 0..1.
fn across(low: Vec2, high: Vec2) -> Transform2D {
    let part = |a: f32, b: f32| {
        let size = b - a;
        if size.is_finite() && size > 0.0 {
            1.0 / size
        } else {
            0.0
        }
    };
    let scale = Vec2::new(part(low.x, high.x), part(low.y, high.y));
    let origin = Vec2::new(-low.x * scale.x, -low.y * scale.y);
    Transform2D::from_rotation_scale_origin(0.0, scale, origin)
}

/// The box around the corners of `shape`, put through `by`.
fn bounds(shape: &Shape, by: Transform2D) -> Option<(Vec2, Vec2)> {
    let mut found: Option<(Vec2, Vec2)> = None;
    for p in shape.corners().iter().map(|p| by.apply(*p)) {
        if !p.is_finite() {
            return None;
        }
        let (low, high) = found.get_or_insert((p, p));
        *low = Vec2::new(low.x.min(p.x), low.y.min(p.y));
        *high = Vec2::new(high.x.max(p.x), high.y.max(p.y));
    }
    found
}

/// Whether a node draws many of the same thing, each with a place of its own in the pictures.
fn is_a_crowd(kind: &str) -> bool {
    matches!(
        kind,
        "CPUParticles2D" | "GPUParticles2D" | "MultiMeshInstance2D"
    )
}

/// Lays the paint `h` wears, if any, on the items it draws, `world` being where it is.
pub(crate) fn wear(
    tree: &SceneTree,
    h: Handle<Node>,
    textures: &Textures,
    world: Transform2D,
    items: &mut [DrawItem],
) {
    let Some(coat) = paint_of(tree, h).and_then(|file| textures.coat(file)) else {
        return;
    };
    let Some(place) = world.inverse() else {
        return;
    };
    let coat = coat.worn_by(tree, h, &|file, numbers| {
        textures.coat_picture(file, numbers)
    });
    let boxes: Vec<_> = items
        .iter()
        .map(|item| bounds(&item.shape, place.then(item.world)))
        .collect();
    let whole = boxes.iter().flatten().copied().reduce(|(a, b), (c, d)| {
        (
            Vec2::new(a.x.min(c.x), a.y.min(c.y)),
            Vec2::new(b.x.max(d.x), b.y.max(d.y)),
        )
    });
    let crowd = tree.node(h).is_some_and(|n| is_a_crowd(n.kind()));
    for (item, own_box) in items.iter_mut().zip(boxes) {
        let (Some((low, high)), Some(local)) =
            (if crowd { own_box } else { whole }, item.world.inverse())
        else {
            continue;
        };
        let uv = across(low, high);
        let Some((start, end)) = bounds(&item.shape, Transform2D::IDENTITY) else {
            continue;
        };
        let unit = across(start, end);
        // From the item's own space to its texture, how many pixels that has, and what it shows.
        let (texture, dots, [u0, v0, u1, v1]) = match &item.shape {
            Shape::Sprite { texture, uv, .. } => {
                let [u0, v0, u1, v1] = *uv;
                let part = Transform2D::from_rotation_scale_origin(
                    0.0,
                    Vec2::new(u1 - u0, v1 - v0),
                    Vec2::new(u0, v0),
                );
                let dots = Vec2::new(texture.width() as f32, texture.height() as f32);
                (part.then(unit), dots, *uv)
            }
            _ => (unit, end - start, [0.0, 0.0, 1.0, 1.0]),
        };
        // What a step along `uv` is in the texture, in its pixels.
        let step = uv
            .then(place)
            .inverse()
            .map(|back| texture.then(local).then(back));
        let along = |way: fn(Transform2D) -> Vec2| {
            let Some(way) = step.map(way) else {
                return 0.0;
            };
            let long = Vec2::new(way.x * dots.x, way.y * dots.y).length();
            if long.is_finite() && long > 0.0 {
                1.0 / long
            } else {
                0.0
            }
        };
        // Half a pixel more, as the edge of a texture reaches the edge of what shows it.
        let rim = |dots: f32| if dots > 0.0 { 0.5 / dots } else { 0.0 };
        let (rim_u, rim_v) = (rim(dots.x), rim(dots.y));
        item.coat = Some(Arc::new(Worn {
            coat: Arc::clone(&coat),
            place,
            world: Transform2D::IDENTITY,
            uv: uv.then(place),
            origin: world.origin,
            own: texture.then(local),
            // What its corners lay on it has no edge.
            shown: if matches!(item.shape, Shape::Faces(_)) {
                [-1.0e6, -1.0e6, 1.0e6, 1.0e6]
            } else {
                [
                    u0.min(u1) - rim_u,
                    v0.min(v1) - rim_v,
                    u0.max(u1) + rim_u,
                    v0.max(v1) + rim_v,
                ]
            },
            pixel: [along(|t| t.x), along(|t| t.y)],
        }));
    }
}

impl Worn {
    /// The same paint once what it is on has been put through `step`: each point of it goes on
    /// being told what it was.
    pub(crate) fn after(&self, step: Transform2D) -> Option<Worn> {
        let back = step.inverse()?;
        Some(Worn {
            place: self.place.then(back),
            world: self.world.then(back),
            uv: self.uv.then(back),
            own: self.own.then(back),
            ..self.clone()
        })
    }

    /// What the point drawn at `at` knows.
    pub fn told(&self, at: Vec2) -> Told {
        Told {
            place: self.place.apply(at),
            world: self.world.apply(at),
            uv: self.uv.apply(at),
            own: self.own.apply(at),
        }
    }

    /// How a step along `uv` goes in the item's texture: that of `u` and that of `v`.
    pub fn slope(&self) -> [Vec2; 2] {
        match self.uv.inverse() {
            Some(back) => {
                let step = self.own.then(back);
                [step.x, step.y]
            }
            None => [Vec2::ZERO; 2],
        }
    }

    fn spot(&self, told: &Told, time: f32, look: Look, sight: Sight) -> Spot {
        Spot {
            away: 0.0,
            uv: [told.uv.x, told.uv.y],
            time,
            place: [told.place.x, told.place.y, 0.0],
            world: [told.world.x, told.world.y, 0.0],
            origin: [self.origin.x, self.origin.y, 0.0],
            pixel: self.pixel,
            screen: sight.screen,
            screen_size: sight.size,
            normal: [0.0, 0.0, 1.0],
            view: [0.0, 0.0, 1.0],
            look,
        }
    }

    /// How far the paint takes a point, where it is drawn.
    pub(crate) fn moved(&self, told: &Told, time: f32) -> Vec2 {
        let look = Look {
            color: [1.0; 3],
            alpha: 1.0,
            roughness: 1.0,
            normal: [0.0, 0.0, 1.0],
            ..Look::default()
        };
        let spot = self.spot(told, time, look, Sight::default());
        let pictures = |i, uv| self.coat.picture(i, uv);
        let [x, y, _] = self.coat.paint.moved(&spot, &self.coat.values, &pictures);
        match self.world.inverse() {
            Some(back) => back.apply_vector(Vec2::new(x, y)),
            None => Vec2::ZERO,
        }
    }

    /// How a point looks. `drawn` is its own colour in its texture, or white without one, and
    /// `tint` what multiplies it.
    pub(crate) fn look(
        &self,
        told: &Told,
        time: f32,
        texture: &dyn Fn(Vec2) -> [f32; 4],
        tint: [f32; 3],
        sight: Sight,
    ) -> Look {
        let [red, green, blue] = tint;
        let dyed = |[r, g, b, a]: [f32; 4]| [r * red, g * green, b * blue, a];
        let [r, g, b, a] = dyed(texture(told.own));
        let look = Look {
            color: [r, g, b],
            alpha: a,
            metallic: 0.0,
            roughness: 1.0,
            glow: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
        };
        let [along_u, along_v] = self.slope();
        let [low_u, low_v, high_u, high_v] = self.shown;
        let pictures = |i: usize, uv: [f32; 2]| {
            if i == GAP {
                // Everything drawn flat is at one place.
                return [NOTHING_BEHIND, 0.0, 0.0, 0.0];
            }
            if i == BEHIND {
                return sight.behind.map_or([0.0; 4], |b| b.light(uv));
            }
            if i != OWN {
                return self.coat.picture(i, uv);
            }
            let [u, v] = uv;
            let at = told.own + along_u * (u - told.uv.x) + along_v * (v - told.uv.y);
            let within = at.x >= low_u && at.x <= high_u && at.y >= low_v && at.y <= high_v;
            if within {
                dyed(texture(at))
            } else {
                [0.0; 4]
            }
        };
        let spot = self.spot(told, time, look, sight);
        self.coat.paint.look(&spot, &self.coat.values, &pictures)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{build_draw_list_with, DrawList};
    use crate::raster::{render, render_on, Image};
    use orbe_math::Color;

    const CLEAR: Color = Color::new(0.0, 0.0, 0.0, 1.0);

    fn coat(source: &str) -> Arc<Coat> {
        let paint = Paint::parse(&format!("orbe_paint 1\n{source}")).unwrap();
        Arc::new(Coat::new(paint, Default::default()))
    }

    /// A white dot of two pixels in the middle of a clear picture of eight.
    fn dot() -> Texture {
        let mut bytes = vec![0u8; 8 * 8 * 4];
        for (x, y) in [(3, 3), (4, 3), (3, 4), (4, 4)] {
            bytes[(y * 8 + x) * 4..][..4].copy_from_slice(&[255; 4]);
        }
        Texture::from_rgba8(8, 8, &bytes).unwrap()
    }

    /// A scene with one node that wears `source`, and the files it needs.
    fn scene(
        class: &str,
        props: &[(&str, Variant)],
        source: &str,
    ) -> (SceneTree, Handle<Node>, Textures) {
        let mut tree = SceneTree::new("Root", "Node2D").unwrap();
        let h = tree.add_child(tree.root(), "It", class).unwrap();
        for (key, value) in props {
            tree.set_property(h, key, value.clone()).unwrap();
        }
        tree.set_property(h, PAINT, Variant::Str("a.paint".into()))
            .unwrap();
        let mut textures = Textures::default();
        textures.insert("dot.png", dot());
        textures.insert_coat("a.paint", coat(source));
        (tree, h, textures)
    }

    fn picture(tree: &SceneTree, textures: &Textures, time: f32) -> Image {
        let mut list = build_draw_list_with(tree, textures);
        list.time = time;
        render(&list, 32, 32, CLEAR).unwrap()
    }

    fn at(x: f32, y: f32) -> Variant {
        Variant::Vec2(Vec2::new(x, y))
    }

    fn sprite() -> [(&'static str, Variant); 2] {
        [
            ("texture", Variant::Str("dot.png".into())),
            ("position", at(16.0, 16.0)),
        ]
    }

    #[test]
    fn a_paint_knows_where_it_is() {
        let square = [("size", at(16.0, 16.0)), ("position", at(8.0, 8.0))];
        let look = |source| {
            let (tree, _, textures) = scene("ColorRect", &square, source);
            picture(&tree, &textures, 0.0)
        };
        let across = look("color = vec3(uv, 0)");
        assert_eq!(across.pixel(2, 2), Some([0, 0, 0, 255]));
        let [r, g, ..] = across.pixel(23, 8).unwrap();
        assert!(r > 245 && g < 60, "{r} {g}");
        let place = look("color = vec3(step(4, place.x), step(12, world.y), origin.x / 8)");
        assert_eq!(place.pixel(11, 11), Some([0, 0, 255, 255]));
        assert_eq!(place.pixel(12, 12), Some([255, 255, 255, 255]));
    }

    #[test]
    fn what_is_drawn_can_be_read_beside_it() {
        // A line of one pixel around the dot.
        let source = orbe_paint::EXAMPLES
            .iter()
            .find(|(name, _)| *name == "Outline")
            .unwrap()
            .1
            .replace("orbe_paint 1\n", "");
        let (mut tree, h, textures) = scene("Sprite2D", &sprite(), &source);
        let set = |width: f64| {
            Variant::Dict(BTreeMap::from([
                ("width".to_string(), Variant::Float(width)),
                (
                    "line".to_string(),
                    Variant::Color(Color::new(1.0, 0.0, 0.0, 1.0)),
                ),
            ]))
        };
        tree.set_property(h, PAINT_VALUES, set(1.0)).unwrap();
        let image = picture(&tree, &textures, 0.0);
        // The dot is where it was, the line is next to it, and past it there is nothing.
        assert_eq!(image.pixel(15, 15), Some([255, 255, 255, 255]));
        assert_eq!(image.pixel(14, 15), Some([255, 0, 0, 255]));
        assert_eq!(image.pixel(17, 16), Some([255, 0, 0, 255]));
        assert_eq!(image.pixel(12, 15), Some([0, 0, 0, 255]));
        tree.set_property(h, PAINT_VALUES, set(0.0)).unwrap();
        let bare = picture(&tree, &textures, 0.0);
        assert_eq!(bare.pixel(14, 15), Some([0, 0, 0, 255]));
    }

    #[test]
    fn nothing_is_read_out_of_the_part_of_a_picture_that_is_shown() {
        let mut props = sprite().to_vec();
        // The four pixels in the middle, which are all white.
        props.push(("region_enabled", Variant::Bool(true)));
        props.push((
            "region_rect",
            Variant::Array([3.0, 3.0, 2.0, 2.0].map(Variant::Float).to_vec()),
        ));
        let source = "alpha = 1\ncolor = vec3(drawn(uv + vec2(0.5, 0)).w, drawn(uv).w, 0)";
        let (tree, _, textures) = scene("Sprite2D", &props, source);
        let image = picture(&tree, &textures, 0.0);
        assert_eq!(image.pixel(15, 15), Some([255, 255, 0, 255]));
        assert_eq!(image.pixel(16, 15), Some([0, 255, 0, 255]));
    }

    #[test]
    fn a_paint_moves_what_wears_it_and_is_faded_with_it() {
        let square = [("size", at(8.0, 8.0)), ("position", at(4.0, 4.0))];
        let source = "move = vec3(time, 0, 0)\ncolor = vec3(1, 1, 1)\nalpha = 1";
        let (mut tree, h, textures) = scene("ColorRect", &square, source);
        let moved = picture(&tree, &textures, 10.0);
        assert_eq!(moved.pixel(8, 8), Some([0, 0, 0, 255]));
        assert_eq!(moved.pixel(18, 8), Some([255, 255, 255, 255]));
        let half = Variant::Color(Color::new(1.0, 1.0, 1.0, 0.0));
        tree.set_property(h, "modulate", half).unwrap();
        let faded = picture(&tree, &textures, 10.0);
        assert_eq!(faded.pixel(18, 8), Some([0, 0, 0, 255]));
    }

    #[test]
    fn a_finer_picture_is_painted_the_same() {
        let source =
            "color = vec3(step(20, world.x), step(0.5, uv.y), step(4, place.x))\nalpha = 1";
        let (tree, _, textures) = scene("Sprite2D", &sprite(), source);
        let list = build_draw_list_with(&tree, &textures);
        let plain = render(&list, 32, 32, CLEAR).unwrap();
        let fine = render(&list.magnified(32, 32, 2.0), 64, 64, CLEAR).unwrap();
        for y in 0..32 {
            for x in 0..32 {
                assert_eq!(plain.pixel(x, y), fine.pixel(x * 2, y * 2), "{x} {y}");
            }
        }
    }

    #[test]
    fn the_tint_of_the_scene_reaches_a_painted_item() {
        let square = [("size", at(8.0, 8.0))];
        let source = "color = vec3(1, 1, 1)\nglow = vec3(0, 0, 1)";
        let (mut tree, _, textures) = scene("ColorRect", &square, source);
        let tint = tree
            .add_child(tree.root(), "Night", "CanvasModulate")
            .unwrap();
        let red = Variant::Color(Color::new(1.0, 0.0, 0.0, 1.0));
        tree.set_property(tint, "color", red).unwrap();
        let image = picture(&tree, &textures, 0.0);
        assert_eq!(image.pixel(4, 4), Some([255, 0, 255, 255]));
    }

    #[test]
    fn a_paint_sees_what_was_drawn_before_it_and_nothing_else() {
        let square = [("size", at(16.0, 16.0)), ("position", at(8.0, 8.0))];
        // From four pixels to the left.
        let source = "color = vec3(0, 0, 0)\nglow = behind(screen - vec2(4, 0) / screen_size)";
        let (mut tree, _, textures) = scene("ColorRect", &square, source);
        let list = build_draw_list_with(&tree, &textures);
        assert!(list.sees_behind());
        let red = Variant::Color(Color::new(1.0, 0.0, 0.0, 1.0));
        let bar = |tree: &mut SceneTree, z: i64| {
            let h = tree.add_child(tree.root(), "Bar", "ColorRect").unwrap();
            for (key, value) in [
                ("size", at(2.0, 32.0)),
                ("position", at(12.0, 0.0)),
                ("color", red.clone()),
                ("z_index", Variant::Int(z)),
            ] {
                tree.set_property(h, key, value).unwrap();
            }
        };
        bar(&mut tree, -1);
        let image = picture(&tree, &textures, 0.0);
        assert_eq!(image.pixel(12, 4), Some([255, 0, 0, 255]));
        assert_eq!(image.pixel(12, 12), Some([0, 0, 0, 255]));
        assert_eq!(image.pixel(16, 12), Some([255, 0, 0, 255]));
        assert_eq!(image.pixel(18, 12), Some([0, 0, 0, 255]));
        // The background too, and what a finished picture has under a list.
        let blue = Color::new(0.0, 0.0, 1.0, 1.0);
        let list = build_draw_list_with(&tree, &textures);
        let over = render(&list, 32, 32, blue).unwrap();
        assert_eq!(over.pixel(20, 12), Some([0, 0, 255, 255]));
        let nothing = DrawList {
            items: Vec::new(),
            ..list.clone()
        };
        let under = render(&nothing, 32, 32, blue).unwrap();
        assert_eq!(render_on(&list, &under).unwrap(), over);
    }

    #[test]
    fn light_is_read_between_pixels_and_never_past_the_edges() {
        let grey = |v: f32| [v, v, v, 1.0];
        let two = Backdrop::new(2, 1, vec![grey(0.0), grey(1.0)]);
        assert_eq!(two.light([0.5, 0.5]), grey(0.5));
        assert_eq!(two.light([0.25, 0.0]), grey(0.0));
        assert_eq!(two.light([-9.0, 9.0]), grey(0.0));
        assert_eq!(two.light([9.0, f32::NAN]), grey(1.0));
        assert_eq!(
            Backdrop::new(3, 1, vec![grey(1.0)]).light([0.5; 2]),
            [0.0; 4]
        );
    }

    #[test]
    fn many_paints_that_see_behind_are_all_drawn() {
        let square = [("size", at(32.0, 32.0))];
        let source = "color = vec3(0, 0, 0)\nglow = behind(screen) + vec3(0.01, 0, 0)";
        let (mut tree, _, textures) = scene("ColorRect", &square, source);
        for i in 0..MAX_LOOKS + 4 {
            let h = tree
                .add_child(tree.root(), &format!("N{i}"), "ColorRect")
                .unwrap();
            tree.set_property(h, "size", at(32.0, 32.0)).unwrap();
            tree.set_property(h, PAINT, Variant::Str("a.paint".into()))
                .unwrap();
        }
        // Each adds a little, up to the last copy.
        let image = picture(&tree, &textures, 0.0);
        let light = crate::raster::srgb_byte(0.01 * MAX_LOOKS as f32);
        assert_eq!(image.pixel(16, 16), Some([light, 0, 0, 255]));
    }

    #[test]
    fn a_paint_that_is_not_there_changes_nothing() {
        let square = [("size", at(8.0, 8.0))];
        let (mut tree, h, textures) = scene("ColorRect", &square, "color = vec3(1, 0, 0)");
        tree.set_property(h, PAINT, Variant::Str("lost.paint".into()))
            .unwrap();
        let list = build_draw_list_with(&tree, &textures);
        assert!(list.items.iter().all(|i| i.coat.is_none()));
        // Nor does one on something with no size at all.
        tree.set_property(h, PAINT, Variant::Str("a.paint".into()))
            .unwrap();
        tree.set_property(h, "scale", at(0.0, 0.0)).unwrap();
        picture(&tree, &textures, 0.0);
    }
}
