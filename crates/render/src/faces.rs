// SPDX-License-Identifier: MIT
//! Triangles whose corners have a colour and a place in a picture of their own, and the polygons
//! made of them.

use crate::draw::{number, vec2, Shape};
use crate::mesh::triangulate;
use crate::texture::{Filter, Texture, Textures};
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Transform2D, Vec2};
use orbe_scene::{Node, SceneTree};
use std::sync::Arc;

/// A corner of a triangle of [`Faces`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    /// Where it is, in local coordinates.
    pub at: Vec2,
    /// Its place in the picture, from 0 to 1.
    pub uv: Vec2,
    /// Its colour, which multiplies that of the item.
    pub color: Color,
}

impl Corner {
    /// What there is at `share` of the way from this corner to another.
    pub(crate) fn toward(&self, to: &Corner, share: f32) -> Corner {
        let mix = |a: f32, b: f32| a + (b - a) * share;
        let (a, b) = (self.color, to.color);
        Corner {
            at: self.at + (to.at - self.at) * share,
            uv: self.uv + (to.uv - self.uv) * share,
            color: Color::new(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b), mix(a.a, b.a)),
        }
    }
}

/// Triangles that go from the colour of one corner to that of the next, with or without a picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Faces {
    /// The triangles. They are drawn in order.
    pub triangles: Vec<[Corner; 3]>,
    /// The picture on them, and how its texels are sampled.
    pub texture: Option<(Arc<Texture>, Filter)>,
}

impl Faces {
    /// Every corner of every triangle.
    pub(crate) fn corners(&self) -> impl Iterator<Item = &Corner> {
        self.triangles.iter().flatten()
    }

    /// The box around them, as its corners.
    pub(crate) fn frame(&self) -> Vec<Vec2> {
        let far = Vec2::new(f32::INFINITY, f32::INFINITY);
        let (low, high) = self.corners().fold((far, -far), |(low, high), c| {
            (
                Vec2::new(low.x.min(c.at.x), low.y.min(c.at.y)),
                Vec2::new(high.x.max(c.at.x), high.y.max(c.at.y)),
            )
        });
        if low.x > high.x {
            return Vec::new();
        }
        vec![
            low,
            Vec2::new(high.x, low.y),
            high,
            Vec2::new(low.x, high.y),
        ]
    }

    /// Whether `p` is on one of them.
    pub(crate) fn holds(&self, p: Vec2) -> bool {
        self.triangles
            .iter()
            .any(|t| shares(t.map(|c| c.at), p).is_some_and(|all| all.iter().all(|s| *s >= 0.0)))
    }
}

/// How much of each corner of a triangle there is at `p`, less than nothing of one when it is out
/// of it; `None` when the triangle covers nothing.
pub(crate) fn shares([a, b, c]: [Vec2; 3], p: Vec2) -> Option<[f32; 3]> {
    let whole = (b - a).cross(c - a);
    if !whole.is_finite() || whole.abs() <= f32::EPSILON {
        return None;
    }
    let v = (p - a).cross(c - a) / whole;
    let w = (b - a).cross(p - a) / whole;
    Some([1.0 - v - w, v, w])
}

/// The picture of a node and how it is sampled.
pub(crate) fn picture(
    tree: &SceneTree,
    h: Handle<Node>,
    textures: &Textures,
) -> Option<(Arc<Texture>, Filter)> {
    let Some(Variant::Str(path)) = tree.property(h, "texture") else {
        return None;
    };
    let filter = match tree.property(h, "texture_filter") {
        Some(Variant::Str(s)) if s == "linear" => Filter::Linear,
        _ => Filter::Nearest,
    };
    // `Enabled`: it repeats past its edges.
    let filter = match tree.property(h, "texture_repeat") {
        Some(Variant::Int(2)) => filter.tiled(),
        _ => filter,
    };
    Some((textures.get(path)?, filter))
}

/// A `Polygon2D` as it is drawn: plain, or in triangles when its corners have colours
/// (`vertex_colors`) or it shows a picture. `still` are its points, and `points` where its bones
/// have taken them. The picture is laid on it pixel by pixel, or as `uv` says, a place in it for
/// each point.
pub(crate) fn polygon(
    tree: &SceneTree,
    h: Handle<Node>,
    textures: &Textures,
    still: &[Vec2],
    points: Vec<Vec2>,
) -> Shape {
    let colors: Vec<Color> = match tree.property(h, "vertex_colors") {
        Some(Variant::Array(all)) => all
            .iter()
            .filter_map(|v| match v {
                Variant::Color(c) => Some(*c),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    let texture = picture(tree, h, textures);
    if colors.is_empty() && texture.is_none() {
        return Shape::Polygon(points);
    }
    let Some(triangles) = triangulate(&points) else {
        return Shape::Polygon(points);
    };
    let uv = crate::draw::point_list(tree, h, "uv", points.len());
    let size = texture.as_ref().map_or(Vec2::ONE, |(t, _)| {
        Vec2::new(t.width().max(1) as f32, t.height().max(1) as f32)
    });
    let turn = tree.property(h, "texture_rotation").and_then(number);
    let turned = Transform2D::from_rotation_scale_origin(
        turn.unwrap_or(0.0),
        Vec2::ONE,
        vec2(tree, h, "texture_offset").unwrap_or(Vec2::ZERO),
    );
    let scale = vec2(tree, h, "texture_scale").unwrap_or(Vec2::ONE);
    let corner = |i: usize| {
        let place = uv.as_deref().unwrap_or(still).get(i).copied()?;
        let place = turned.apply(place);
        Some(Corner {
            at: *points.get(i)?,
            uv: Vec2::new(place.x * scale.x / size.x, place.y * scale.y / size.y),
            color: colors
                .get(i)
                .copied()
                .unwrap_or(Color::new(1.0, 1.0, 1.0, 1.0)),
        })
    };
    let triangles = triangles
        .into_iter()
        .filter_map(|[a, b, c]| Some([corner(a)?, corner(b)?, corner(c)?]))
        .collect();
    Shape::Faces(Arc::new(Faces { triangles, texture }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_draw_list_with, pick, render};

    const BLACK: Color = Color::new(0.0, 0.0, 0.0, 1.0);

    fn square(set: &[(&str, Variant)]) -> (SceneTree, Textures) {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let p = t.add_child(root, "P", "Polygon2D").unwrap();
        let at = [(4.0, 4.0), (20.0, 4.0), (20.0, 20.0), (4.0, 20.0)];
        let at = at.map(|(x, y)| Variant::Vec2(Vec2::new(x, y)));
        t.set_property(p, "polygon", Variant::Array(at.to_vec()))
            .unwrap();
        for (key, v) in set {
            t.set_property(p, key, v.clone()).unwrap();
        }
        let mut textures = Textures::default();
        // Red and green over blue and white.
        let four = [
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [255, 255, 255, 255],
        ];
        textures.insert(
            "four.png",
            Texture::from_rgba8(2, 2, &four.concat()).unwrap(),
        );
        (t, textures)
    }

    fn shown(set: &[(&str, Variant)]) -> crate::Image {
        let (t, textures) = square(set);
        render(&build_draw_list_with(&t, &textures), 24, 24, BLACK).unwrap()
    }

    #[test]
    fn a_polygon_goes_from_the_colour_of_one_corner_to_the_next() {
        let all = [
            Color::new(1.0, 0.0, 0.0, 1.0),
            Color::new(0.0, 1.0, 0.0, 1.0),
            Color::new(0.0, 1.0, 0.0, 1.0),
            Color::new(1.0, 0.0, 0.0, 1.0),
        ];
        let image = shown(&[(
            "vertex_colors",
            Variant::Array(all.map(Variant::Color).to_vec()),
        )]);
        let at = |x| image.pixel(x, 12).unwrap();
        assert!(at(4)[0] > 245 && at(4)[1] < 60);
        assert!(at(19)[1] > 245 && at(19)[0] < 60);
        assert_eq!(at(11)[1], at(12)[0], "as much of each in the middle");
        // Those left without one are white.
        let one = Variant::Array(vec![Variant::Color(BLACK)]);
        let image = shown(&[("vertex_colors", one)]);
        assert!(image.pixel(4, 4).unwrap()[0] < 80);
        assert!(image.pixel(19, 19).unwrap()[0] > 230);
    }

    #[test]
    fn a_picture_lies_on_a_polygon_as_it_is_told() {
        let red = Some([255, 0, 0, 255]);
        let (green, white) = (Some([0, 255, 0, 255]), Some([255; 4]));
        let picture = ("texture", Variant::from("four.png"));
        // A pixel each and then its edge goes on, unless it repeats.
        let image = shown(std::slice::from_ref(&picture));
        assert_eq!(image.pixel(12, 12), white);
        let image = shown(&[picture.clone(), ("texture_repeat", Variant::Int(2))]);
        assert_eq!((image.pixel(12, 12), image.pixel(13, 12)), (red, green));
        // Smaller, and moved to where the shape begins.
        let scale = ("texture_scale", Variant::Vec2(Vec2::new(0.125, 0.125)));
        let moved = ("texture_offset", Variant::Vec2(Vec2::new(-4.0, -4.0)));
        let image = shown(&[picture.clone(), scale, moved]);
        assert_eq!((image.pixel(5, 5), image.pixel(18, 5)), (red, green));
        assert_eq!(image.pixel(18, 18), white);
        // Or each corner says where it is in it.
        let uv = [(2.0, 0.0), (0.0, 0.0), (0.0, 2.0), (2.0, 2.0)];
        let uv = uv.map(|(x, y)| Variant::Vec2(Vec2::new(x, y)));
        let image = shown(&[picture, ("uv", Variant::Array(uv.to_vec()))]);
        assert_eq!((image.pixel(5, 5), image.pixel(18, 5)), (green, red));
    }

    #[test]
    fn a_polygon_with_a_picture_is_still_picked_by_its_shape() {
        let (mut t, textures) = square(&[("texture", Variant::from("four.png"))]);
        let p = t.subtree(t.root())[1];
        let bend = [(0.0, 0.0), (20.0, 0.0), (0.0, 20.0)];
        let bend = bend.map(|(x, y)| Variant::Vec2(Vec2::new(x, y)));
        t.set_property(p, "polygon", Variant::Array(bend.to_vec()))
            .unwrap();
        let at = |x, y| pick(&t, &textures, Vec2::new(x, y), Vec2::new(x, y));
        assert_eq!(at(5.0, 5.0), Some(p));
        assert_eq!(at(15.0, 15.0), None);
    }
}
