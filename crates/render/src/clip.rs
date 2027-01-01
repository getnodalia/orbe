// SPDX-License-Identifier: MIT
//! Cutting shapes to the part of the scene a scrolled view shows. It is done on the shapes
//! themselves, so every renderer draws the same.

use crate::draw::{DrawItem, Shape};
use crate::faces::{Corner, Faces};
use orbe_math::{Transform2D, Vec2};
use std::rc::Rc;
use std::sync::Arc;

/// A convex region of the scene, as its corners in order; an
/// empty list shows nothing.
#[derive(Clone, Debug)]
pub(crate) struct Clip(Rc<Vec<Vec2>>);

impl Clip {
    /// The rectangle of `size` in the space of `world`, inside `outer` when there is one.
    pub(crate) fn new(world: Transform2D, size: Vec2, outer: Option<&Clip>) -> Clip {
        let corners: Vec<Vec2> = corners(size).iter().map(|p| world.apply(*p)).collect();
        Clip(Rc::new(match outer {
            Some(outer) => cut(&corners, &outer.0),
            None => corners,
        }))
    }

    /// The part of `item` inside the region, or `None` when nothing of it is. A picture turned
    /// against the region cannot be cut: it is kept whole when any of it shows.
    pub(crate) fn apply(&self, mut item: DrawItem) -> Option<DrawItem> {
        if self.0.len() < 3 {
            return None;
        }
        let inverse = item.world.inverse()?;
        // The region as the shape sees it.
        let region: Vec<Vec2> = self.0.iter().map(|p| inverse.apply(*p)).collect();
        let whole = match &item.shape {
            Shape::Rect(size) | Shape::Sprite { size, .. } => corners(*size).to_vec(),
            Shape::Polygon(points) => points.clone(),
            Shape::Faces(faces) => faces.frame(),
        };
        if whole.iter().all(|p| inside(*p, &region)) {
            return Some(item);
        }
        if let Shape::Faces(faces) = &mut item.shape {
            let part = cut_faces(faces, &region);
            let left = !part.triangles.is_empty();
            *faces = Arc::new(part);
            return left.then_some(item);
        }
        let part = cut(&whole, &region);
        if part.len() < 3 {
            return None;
        }
        let (min, max) = bounds(&part);
        if max.x - min.x <= 0.0 || max.y - min.y <= 0.0 {
            return None;
        }
        // Only a region square to the shape leaves a rectangle.
        let square = part.iter().all(|p| {
            let on = |a: f32, b: f32| (a - b).abs() < 1.0e-3;
            (on(p.x, min.x) || on(p.x, max.x)) && (on(p.y, min.y) || on(p.y, max.y))
        });
        match &mut item.shape {
            Shape::Sprite { size, uv, .. } => {
                if !square || size.x <= 0.0 || size.y <= 0.0 {
                    return Some(item);
                }
                let [u0, v0, u1, v1] = *uv;
                let u = |x: f32| u0 + (u1 - u0) * (x / size.x);
                let v = |y: f32| v0 + (v1 - v0) * (y / size.y);
                *uv = [u(min.x), v(min.y), u(max.x), v(max.y)];
                *size = Vec2::new(max.x - min.x, max.y - min.y);
            }
            Shape::Rect(size) if square => *size = Vec2::new(max.x - min.x, max.y - min.y),
            shape => {
                *shape = Shape::Polygon(part);
                return Some(item);
            }
        }
        item.world = item
            .world
            .then(Transform2D::from_rotation_scale_origin(0.0, Vec2::ONE, min));
        Some(item)
    }
}

fn corners(size: Vec2) -> [Vec2; 4] {
    [
        Vec2::ZERO,
        Vec2::new(size.x, 0.0),
        size,
        Vec2::new(0.0, size.y),
    ]
}

fn bounds(points: &[Vec2]) -> (Vec2, Vec2) {
    let far = Vec2::new(f32::INFINITY, f32::INFINITY);
    let near = Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
    points.iter().fold((far, near), |(a, b), p| {
        (
            Vec2::new(a.x.min(p.x), a.y.min(p.y)),
            Vec2::new(b.x.max(p.x), b.y.max(p.y)),
        )
    })
}

/// How far `p` is to the inner side of the edge from `a` to `b` of a region turning `turn`.
fn side(p: Vec2, a: Vec2, b: Vec2, turn: f32) -> f32 {
    ((b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)) * turn
}

/// 1 or -1, by the way the corners of `region` go round.
fn turn(region: &[Vec2]) -> f32 {
    let area: f32 = edges(region).map(|(a, b)| a.x * b.y - b.x * a.y).sum();
    if area < 0.0 {
        -1.0
    } else {
        1.0
    }
}

fn edges(points: &[Vec2]) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
    let next = points.iter().cycle().skip(1);
    points.iter().copied().zip(next.copied())
}

fn inside(p: Vec2, region: &[Vec2]) -> bool {
    let turn = turn(region);
    edges(region).all(|(a, b)| side(p, a, b, turn) >= 0.0)
}

/// `points` cut to the convex `region`, an edge at a time.
fn cut(points: &[Vec2], region: &[Vec2]) -> Vec<Vec2> {
    cut_with(points, region, |p| *p, |p, q, t| *p + (*q - *p) * t)
}

/// The same for corners that hold more than their place: `at` is where one is, and `mix` what
/// there is part of the way from one to another.
fn cut_with<T: Copy>(
    points: &[T],
    region: &[Vec2],
    at: impl Fn(&T) -> Vec2,
    mix: impl Fn(&T, &T, f32) -> T,
) -> Vec<T> {
    let turn = turn(region);
    let mut out = points.to_vec();
    for (a, b) in edges(region) {
        let mut kept = Vec::with_capacity(out.len() + 2);
        let next = out.iter().cycle().skip(1);
        for (p, q) in out.iter().zip(next) {
            let (sp, sq) = (side(at(p), a, b, turn), side(at(q), a, b, turn));
            if sp >= 0.0 {
                kept.push(*p);
            }
            if (sp >= 0.0) != (sq >= 0.0) {
                kept.push(mix(p, q, sp / (sp - sq)));
            }
        }
        out = kept;
    }
    out
}

/// The part of `faces` in the convex `region`, in triangles again.
fn cut_faces(faces: &Faces, region: &[Vec2]) -> Faces {
    let mut triangles = Vec::with_capacity(faces.triangles.len());
    for t in &faces.triangles {
        let part = cut_with(t, region, |c| c.at, Corner::toward);
        let Some((first, rest)) = part.split_first() else {
            continue;
        };
        triangles.extend(rest.windows(2).filter_map(|pair| match pair {
            [b, c] => Some([*first, *b, *c]),
            _ => None,
        }));
    }
    Faces {
        triangles,
        texture: faces.texture.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Filter, Texture, FULL_UV};
    use orbe_math::Color;

    fn item(shape: Shape, x: f32, rotation: f32) -> DrawItem {
        DrawItem {
            world: Transform2D::from_rotation_scale_origin(rotation, Vec2::ONE, Vec2::new(x, 0.0)),
            z: 0,
            shape,
            color: Color::new(1.0, 1.0, 1.0, 1.0),
            fixed: false,
            coat: None,
        }
    }

    fn view(size: f32) -> Clip {
        Clip::new(Transform2D::IDENTITY, Vec2::new(size, size), None)
    }

    #[test]
    fn a_rectangle_is_cut_kept_or_dropped() {
        let rect = || Shape::Rect(Vec2::new(10.0, 4.0));
        let whole = item(rect(), 2.0, 0.0);
        assert_eq!(view(20.0).apply(whole.clone()), Some(whole));
        assert_eq!(view(20.0).apply(item(rect(), 30.0, 0.0)), None);
        let left = view(20.0).apply(item(rect(), -4.0, 0.0)).unwrap();
        assert_eq!(left.shape, Shape::Rect(Vec2::new(6.0, 4.0)));
        assert_eq!(left.world.origin, Vec2::ZERO);
        // One turned against the view becomes a polygon inside it.
        let turned = view(20.0).apply(item(rect(), 0.0, 0.5)).unwrap();
        let Shape::Polygon(points) = &turned.shape else {
            panic!("{turned:?}")
        };
        assert!(points.iter().all(|p| turned.world.apply(*p).x >= -1e-3));
    }

    #[test]
    fn a_picture_keeps_its_scale_when_it_is_cut() {
        let texture = std::sync::Arc::new(Texture::from_rgba8(1, 1, &[255; 4]).unwrap());
        let sprite = Shape::Sprite {
            size: Vec2::new(10.0, 10.0),
            texture,
            filter: Filter::Nearest,
            uv: FULL_UV,
        };
        let cut = view(20.0).apply(item(sprite, 15.0, 0.0)).unwrap();
        let Shape::Sprite { size, uv, .. } = cut.shape else {
            panic!("no longer a picture")
        };
        assert_eq!((size, uv), (Vec2::new(5.0, 10.0), [0.0, 0.0, 0.5, 1.0]));
    }

    #[test]
    fn faces_keep_their_colours_where_they_are_cut() {
        let corner = |x: f32, y: f32| Corner {
            at: Vec2::new(x, y),
            uv: Vec2::new(x / 10.0, 0.0),
            color: Color::new(x / 10.0, 0.0, 0.0, 1.0),
        };
        let faces = Faces {
            triangles: vec![
                [corner(0.0, 0.0), corner(10.0, 0.0), corner(0.0, 8.0)],
                [corner(0.0, 0.0), corner(1.0, 0.0), corner(0.0, 1.0)],
            ],
            texture: None,
        };
        let faces = || Shape::Faces(Arc::new(faces.clone()));
        let cut = view(20.0).apply(item(faces(), -5.0, 0.0)).unwrap();
        let Shape::Faces(left) = cut.shape else {
            panic!("no longer faces")
        };
        assert!(!left.triangles.is_empty());
        for c in left.corners() {
            assert!(c.at.x >= 4.999, "{c:?}");
            assert!((c.color.r - c.at.x / 10.0).abs() < 1e-5);
            assert!((c.uv.x - c.at.x / 10.0).abs() < 1e-5);
        }
        assert_eq!(view(20.0).apply(item(faces(), 30.0, 0.0)), None);
    }

    #[test]
    fn views_inside_views_show_only_what_both_do() {
        let outer = view(20.0);
        let at = Transform2D::from_rotation_scale_origin(0.0, Vec2::ONE, Vec2::new(15.0, 0.0));
        let inner = Clip::new(at, Vec2::new(50.0, 50.0), Some(&outer));
        let cut = inner
            .apply(item(Shape::Rect(Vec2::new(99.0, 99.0)), 0.0, 0.0))
            .unwrap();
        assert_eq!(cut.shape, Shape::Rect(Vec2::new(5.0, 20.0)));
        let apart = Transform2D::from_rotation_scale_origin(0.0, Vec2::ONE, Vec2::new(99.0, 0.0));
        let none = Clip::new(apart, Vec2::ONE, Some(&outer));
        assert_eq!(
            none.apply(item(Shape::Rect(Vec2::new(999.0, 9.0)), 0.0, 0.0)),
            None
        );
    }
}
