// SPDX-License-Identifier: MIT
//! Triangles for GPU backends: the same shapes the CPU rasteriser draws, in the same order.

use crate::coat::{Coat, Worn};
use crate::draw::{DrawItem, DrawList, Shape};
use crate::faces::{Corner, Faces};
use crate::raster::{screen_polygon, seen_at};
use crate::texture::{Filter, Texture};
use orbe_math::Vec2;
use std::sync::Arc;

/// Most points of a polygon that are triangulated; larger ones are not drawn by GPU backends.
pub const MAX_TRIANGULATED_POINTS: usize = 1024;

/// One corner of a triangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    /// Position in image pixels, origin at the top-left corner.
    pub position: [f32; 2],
    /// Linear RGBA with straight alpha.
    pub color: [f32; 4],
}

/// One corner of a textured triangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TexVertex {
    /// Position in image pixels, origin at the top-left corner.
    pub position: [f32; 2],
    /// Texture coordinates, `0..=1` across the texture.
    pub uv: [f32; 2],
    /// Linear RGBA tint with straight alpha, multiplied with the texel.
    pub color: [f32; 4],
}

/// How little two edges turn, as a sine, to count as one.
const STRAIGHT: f32 = 1.0e-6;

/// One corner of a triangle that wears a paint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoatVertex {
    /// Position in image pixels, origin at the top-left corner.
    pub position: [f32; 2],
    /// Texture coordinates, `0..=1` across the texture.
    pub own: [f32; 2],
    /// Linear RGBA tint: what multiplies the texel, and how much of the surface is left.
    pub color: [f32; 4],
    /// Where it is in its node.
    pub place: [f32; 2],
    /// Where it is in the world.
    pub world: [f32; 2],
    /// Where its node is in the world.
    pub origin: [f32; 2],
    /// Where it is across all its node draws.
    pub uv: [f32; 2],
    /// How a step along `u` and one along `v` go in the texture.
    pub slope: [f32; 4],
    /// The part of the texture that is shown: the lower ends, then the higher.
    pub shown: [f32; 4],
    /// How much of `uv` one pixel of the texture takes.
    pub pixel: [f32; 2],
}

/// A run of triangles painted the same way. Batches come in painting order.
#[derive(Clone, Debug, PartialEq)]
pub enum Batch {
    /// Flat colour triangles.
    Colored {
        /// Whether the lights of the scene reach it.
        lit: bool,
        /// The triangles.
        vertices: Vec<Vertex>,
    },
    /// Triangles painted with one texture.
    Textured {
        /// The image.
        texture: Arc<Texture>,
        /// How texels are sampled.
        filter: Filter,
        /// Whether the lights of the scene reach it.
        lit: bool,
        /// The triangles.
        vertices: Vec<TexVertex>,
    },
    /// Triangles that wear a paint of the game.
    Painted {
        /// The paint.
        coat: Arc<Coat>,
        /// The image under it; none is white.
        texture: Option<Arc<Texture>>,
        /// How texels are sampled.
        filter: Filter,
        /// Whether the lights of the scene reach it.
        lit: bool,
        /// The triangles.
        vertices: Vec<CoatVertex>,
    },
}

/// Longest side, in pixels, of the triangles of something that its paint moves.
const MOVED_SIDE: f32 = 12.0;
/// Most parts each side of a triangle is split in for that.
const MOVED_PARTS: usize = 32;
/// Most triangles one item is split in for that.
const MOVED_TRIANGLES: usize = 8192;

/// A corner of a painted item: where it is drawn, before its paint moves it, and where it is
/// seen in the image.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PaintedCorner {
    pub drawn: Vec2,
    pub seen: Vec2,
    /// Its own place in the picture, when it has one.
    pub own: Option<Vec2>,
    /// What multiplies the colour of the item there.
    pub color: [f32; 4],
}

/// The colour of a corner, within what can be shown.
pub(crate) fn corner_color(c: &Corner) -> [f32; 4] {
    [c.color.r, c.color.g, c.color.b, c.color.a].map(|v| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    })
}

/// The triangles of some faces as they are seen: where each corner is, its place in the picture
/// and its colour once multiplied by `tint`.
pub(crate) fn seen_faces<'a>(
    faces: &'a Faces,
    tint: [f32; 4],
    seen: impl Fn(Vec2) -> Vec2 + 'a,
) -> impl Iterator<Item = [(Vec2, Vec2, [f32; 4]); 3]> + 'a {
    let [r, g, b, a] = tint;
    faces.triangles.iter().filter_map(move |t| {
        let corners = t.map(|c| {
            let [cr, cg, cb, ca] = corner_color(&c);
            (seen(c.at), c.uv, [cr * r, cg * g, cb * b, ca * a])
        });
        let fine = corners
            .iter()
            .all(|(p, uv, _)| p.is_finite() && uv.is_finite());
        fine.then_some(corners)
    })
}

/// The triangles of an item that wears a paint, in an image of `size`. When the paint moves it
/// they are small. `None` when it cannot be split into triangles.
pub(crate) fn painted_triangles(
    list: &DrawList,
    item: &DrawItem,
    worn: &Worn,
    size: (u32, u32),
) -> Option<Vec<[PaintedCorner; 3]>> {
    let seen_at = seen_at(list, item, size.0, size.1);
    let corners: Vec<PaintedCorner> = item
        .shape
        .corners()
        .iter()
        .map(|&p| {
            let drawn = item.world.apply(p);
            PaintedCorner {
                drawn,
                seen: seen_at(drawn),
                own: None,
                color: [1.0; 4],
            }
        })
        .collect();
    let seen: Vec<Vec2> = corners.iter().map(|c| c.seen).collect();
    if is_flat(&seen) {
        return Some(Vec::new());
    }
    let whole: Vec<[PaintedCorner; 3]> = match &item.shape {
        Shape::Faces(faces) => {
            let corner = |c: Corner| {
                let drawn = item.world.apply(c.at);
                PaintedCorner {
                    drawn,
                    seen: seen_at(drawn),
                    own: Some(c.uv),
                    color: corner_color(&c),
                }
            };
            faces.triangles.iter().map(|t| t.map(corner)).collect()
        }
        _ => triangulate(&seen)?
            .iter()
            .filter_map(|[a, b, c]| Some([*corners.get(*a)?, *corners.get(*b)?, *corners.get(*c)?]))
            .collect(),
    };
    if !worn.coat.moves() {
        return Some(whole);
    }
    let longest = whole
        .iter()
        .flat_map(|[a, b, c]| [b.seen - a.seen, c.seen - b.seen, a.seen - c.seen])
        .fold(0.0f32, |long, side| long.max(side.length()));
    let most = ((MOVED_TRIANGLES / whole.len().max(1)) as f32).sqrt() as usize;
    let parts = ((longest / MOVED_SIDE).ceil() as usize).clamp(1, MOVED_PARTS.min(most).max(1));
    let corner = |[a, b, c]: &[PaintedCorner; 3], i: usize, j: usize| {
        let (v, w) = (i as f32 / parts as f32, j as f32 / parts as f32);
        let drawn = a.drawn + (b.drawn - a.drawn) * v + (c.drawn - a.drawn) * w;
        let mut told = worn.told(drawn);
        let own = match (a.own, b.own, c.own) {
            (Some(a), Some(b), Some(c)) => Some(a + (b - a) * v + (c - a) * w),
            _ => None,
        };
        told.own = own.unwrap_or(told.own);
        let gone = worn.moved(&told, list.time);
        let mut color = a.color;
        for ((to, b), c) in color.iter_mut().zip(b.color).zip(c.color) {
            *to += (b - *to) * v + (c - *to) * w;
        }
        PaintedCorner {
            drawn,
            seen: seen_at(drawn + gone),
            own,
            color,
        }
    };
    let mut out = Vec::with_capacity(whole.len() * parts * parts);
    for t in &whole {
        for i in 0..parts {
            for j in 0..parts - i {
                let (b, c) = (corner(t, i + 1, j), corner(t, i, j + 1));
                out.push([corner(t, i, j), b, c]);
                if i + j + 2 <= parts {
                    out.push([b, corner(t, i + 1, j + 1), c]);
                }
            }
        }
    }
    out.iter()
        .flatten()
        .all(|c| c.seen.is_finite())
        .then_some(out)
}

/// The corners of an item that wears a paint, as a GPU draws them.
fn painted_corners(
    list: &DrawList,
    item: &DrawItem,
    worn: &Worn,
    size: (u32, u32),
    color: [f32; 4],
) -> Option<Vec<CoatVertex>> {
    let triangles = painted_triangles(list, item, worn, size)?;
    let pair = |v: Vec2| [v.x, v.y];
    let [u, v] = worn.slope();
    let made = triangles.iter().flatten().map(|c| {
        let told = worn.told(c.drawn);
        let mut dyed = color;
        for (to, by) in dyed.iter_mut().zip(c.color) {
            *to *= by;
        }
        CoatVertex {
            position: pair(c.seen),
            own: pair(c.own.unwrap_or(told.own)),
            color: dyed,
            place: pair(told.place),
            world: pair(told.world),
            origin: pair(worn.origin),
            uv: pair(told.uv),
            slope: [u.x, u.y, v.x, v.y],
            shown: worn.shown,
            pixel: worn.pixel,
        }
    });
    Some(made.collect())
}

/// Adds a painted item after what is there, with the last batch when it is drawn like it.
fn add_painted(
    out: &mut Vec<Batch>,
    item: &DrawItem,
    worn: &Worn,
    shone: bool,
    corners: Vec<CoatVertex>,
) {
    let (picture, sampling) = match &item.shape {
        Shape::Sprite {
            texture, filter, ..
        } => (Some(texture), *filter),
        Shape::Faces(faces) => match &faces.texture {
            Some((texture, filter)) => (Some(texture), *filter),
            None => (None, Filter::Nearest),
        },
        _ => (None, Filter::Nearest),
    };
    if let Some(Batch::Painted {
        coat,
        texture,
        filter,
        lit,
        vertices,
    }) = out.last_mut()
    {
        let same = Arc::ptr_eq(coat, &worn.coat)
            && texture.as_ref().map(Arc::as_ptr) == picture.map(Arc::as_ptr);
        if same && !coat.sees_behind() && *filter == sampling && *lit == shone {
            vertices.extend(corners);
            return;
        }
    }
    out.push(Batch::Painted {
        coat: Arc::clone(&worn.coat),
        texture: picture.cloned(),
        filter: sampling,
        lit: shone,
        vertices: corners,
    });
}

/// Whether every corner of `poly` turns the same way and it goes round only once.
fn is_convex(poly: &[Vec2]) -> bool {
    let n = poly.len();
    let at = |i: usize| poly.get(i % n).copied().unwrap_or(Vec2::ZERO);
    let (mut left, mut right, mut flips) = (false, false, 0);
    let mut heading = 0.0f32;
    for i in 0..n {
        let turn = (at(i + 1) - at(i)).cross(at(i + 2) - at(i + 1));
        left |= turn > 0.0;
        right |= turn < 0.0;
    }
    // Once more past the start, so that the first change of heading is counted too.
    for i in 0..=n {
        let dx = at(i + 1).x - at(i).x;
        if dx != 0.0 {
            if heading * dx < 0.0 {
                flips += 1;
            }
            heading = dx.signum();
        }
    }
    left != right && flips <= 3
}

/// Whether two edges of `poly` that are not neighbours cross.
fn crosses_itself(poly: &[Vec2]) -> bool {
    let n = poly.len();
    let edge = |i: usize| Some((*poly.get(i)?, *poly.get((i + 1) % n)?));
    (0..n).any(|i| {
        let Some((a, b)) = edge(i) else { return false };
        (i + 2..n).filter(|j| (j + 1) % n != i).any(|j| {
            edge(j).is_some_and(|(c, d)| {
                (b - a).cross(c - a) * (b - a).cross(d - a) < 0.0
                    && (d - c).cross(a - c) * (d - c).cross(b - c) < 0.0
            })
        })
    })
}

/// Whether `poly` covers no area whatever its corners do: all of them stand on one line.
fn is_flat(poly: &[Vec2]) -> bool {
    let Some(&first) = poly.first() else {
        return true;
    };
    let far = poly.iter().copied().fold(first, |far, p| {
        if (p - first).length() > (far - first).length() {
            p
        } else {
            far
        }
    });
    poly.iter().all(|p| (far - first).cross(*p - first) == 0.0)
}

fn area2(poly: &[Vec2]) -> f32 {
    let mut sum = 0.0;
    let Some(mut prev) = poly.last().copied() else {
        return 0.0;
    };
    for &cur in poly {
        sum += prev.cross(cur);
        prev = cur;
    }
    sum
}

fn in_triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let d1 = (b - a).cross(p - a);
    let d2 = (c - b).cross(p - b);
    let d3 = (a - c).cross(p - c);
    d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0
}

/// Splits a simple polygon into triangles by ear clipping, as indices into `poly`. Returns `None`
/// for polygons that are degenerate, self-intersecting or longer than [`MAX_TRIANGULATED_POINTS`].
pub fn triangulate(poly: &[Vec2]) -> Option<Vec<[usize; 3]>> {
    let n = poly.len();
    if !(3..=MAX_TRIANGULATED_POINTS).contains(&n) || !poly.iter().all(|p| p.is_finite()) {
        return None;
    }
    let area = area2(poly);
    if !area.is_finite() || area == 0.0 {
        return None;
    }
    if is_convex(poly) {
        return Some((1..n - 1).map(|i| [0, i, i + 1]).collect());
    }
    if crosses_itself(poly) {
        return None;
    }
    let sign = if area > 0.0 { 1.0 } else { -1.0 };
    let mut idx: Vec<usize> = (0..n).collect();
    let mut out = Vec::with_capacity(n - 2);
    while idx.len() > 3 {
        let m = idx.len();
        let mut cut = None;
        for k in 0..m {
            let (ia, ib, ic) = (
                *idx.get((k + m - 1) % m)?,
                *idx.get(k)?,
                *idx.get((k + 1) % m)?,
            );
            let (a, b, c) = (*poly.get(ia)?, *poly.get(ib)?, *poly.get(ic)?);
            let turn = (b - a).cross(c - b) * sign;
            // A corner that adds nothing goes away: two in one place, or one along a line.
            if turn.abs() <= (b - a).length() * (c - b).length() * STRAIGHT {
                cut = Some((k, None));
                break;
            }
            if turn < 0.0 {
                continue;
            }
            let (a2, b2, c2) = if sign > 0.0 { (a, b, c) } else { (c, b, a) };
            let blocked = idx.iter().any(|&j| {
                // An outline that goes in to a hole and back passes twice by the same corners.
                poly.get(j)
                    .is_some_and(|&p| ![a, b, c].contains(&p) && in_triangle(p, a2, b2, c2))
            });
            if !blocked {
                cut = Some((k, Some([ia, ib, ic])));
                break;
            }
        }
        let (k, triangle) = cut?;
        out.extend(triangle);
        idx.remove(k);
    }
    if let [a, b, c] = idx[..] {
        out.push([a, b, c]);
    }
    Some(out)
}

/// The item's colour as clamped linear RGBA, or `None` when it is invisible or not finite.
pub(crate) fn tint(item: &DrawItem) -> Option<[f32; 4]> {
    let c = item.color;
    if ![c.r, c.g, c.b, c.a].iter().all(|v| v.is_finite()) || c.a <= 0.0 {
        return None;
    }
    Some([
        c.r.clamp(0.0, 1.0),
        c.g.clamp(0.0, 1.0),
        c.b.clamp(0.0, 1.0),
        c.a.min(1.0),
    ])
}

/// The triangles of every item in `list` for an image of `width` x `height`, back to front.
/// What shows a picture is left out; see [`build_batches`].
pub fn build_mesh(list: &DrawList, width: u32, height: u32) -> Vec<Vertex> {
    let mut out = Vec::new();
    for item in &list.items {
        if matches!(item.shape, Shape::Sprite { .. }) {
            continue;
        }
        let Some(color) = tint(item) else { continue };
        if let Shape::Faces(faces) = &item.shape {
            if faces.texture.is_none() {
                out.extend(plain_faces(list, item, faces, color, (width, height)));
            }
            continue;
        }
        let Some(pts) = screen_polygon(list, item, width, height) else {
            continue;
        };
        let Some(tris) = triangulate(&pts) else {
            continue;
        };
        for [a, b, c3] in tris {
            for i in [a, b, c3] {
                if let Some(p) = pts.get(i) {
                    out.push(Vertex {
                        position: [p.x, p.y],
                        color,
                    });
                }
            }
        }
    }
    out
}

/// The corners of faces without a picture.
fn plain_faces<'a>(
    list: &'a DrawList,
    item: &'a DrawItem,
    faces: &'a Faces,
    tint: [f32; 4],
    (width, height): (u32, u32),
) -> impl Iterator<Item = Vertex> + 'a {
    let seen = seen_at(list, item, width, height);
    let seen = seen_faces(faces, tint, move |p| seen(item.world.apply(p)));
    seen.flatten().map(|(p, _, color)| Vertex {
        position: [p.x, p.y],
        color,
    })
}

/// Adds triangles of one colour each corner after what is there, with the last batch when that is
/// of the same kind.
fn add_colored(out: &mut Vec<Batch>, shone: bool, corners: impl Iterator<Item = Vertex>) {
    match out.last_mut() {
        Some(Batch::Colored { lit, vertices }) if *lit == shone => vertices.extend(corners),
        _ => out.push(Batch::Colored {
            lit: shone,
            vertices: corners.collect(),
        }),
    }
}

/// The same for triangles with a picture.
fn add_textured(
    out: &mut Vec<Batch>,
    shone: bool,
    (image, sampling): (&Arc<Texture>, Filter),
    corners: impl Iterator<Item = TexVertex>,
) {
    if let Some(Batch::Textured {
        texture,
        filter,
        lit,
        vertices,
    }) = out.last_mut()
    {
        if Arc::ptr_eq(texture, image) && *filter == sampling && *lit == shone {
            vertices.extend(corners);
            return;
        }
    }
    out.push(Batch::Textured {
        texture: Arc::clone(image),
        filter: sampling,
        lit: shone,
        vertices: corners.collect(),
    });
}

/// Like [`build_mesh`], but sprites are included: the items become batches in painting order,
/// with neighbouring items of the same kind (and texture) merged. Sprites whose quad is
/// degenerate are skipped, as the CPU rasteriser does, and so is what is wholly out of the image.
/// `None` when a polygon cannot be split into triangles (it crosses itself or has more than
/// [`MAX_TRIANGULATED_POINTS`] corners): only the CPU rasteriser draws those.
pub fn build_batches(list: &DrawList, width: u32, height: u32) -> Option<Vec<Batch>> {
    let mut out: Vec<Batch> = Vec::new();
    for item in &list.items {
        let Some(color) = tint(item) else { continue };
        let Some(pts) = screen_polygon(list, item, width, height) else {
            continue;
        };
        let shone = list.lighting.is_some() && !item.fixed;
        if let Some(worn) = &item.coat {
            let corners = painted_corners(list, item, worn, (width, height), color)?;
            let seen: Vec<Vec2> = corners
                .iter()
                .map(|c| Vec2::new(c.position[0], c.position[1]))
                .collect();
            if !out_of_image(&seen, width, height) {
                add_painted(&mut out, item, worn, shone, corners);
            }
            continue;
        }
        if out_of_image(&pts, width, height) {
            continue;
        }
        if let Shape::Faces(faces) = &item.shape {
            let Some((texture, filter)) = &faces.texture else {
                let corners = plain_faces(list, item, faces, color, (width, height));
                add_colored(&mut out, shone, corners);
                continue;
            };
            let seen = seen_at(list, item, width, height);
            let seen = seen_faces(faces, color, |p| seen(item.world.apply(p)));
            let corners = seen.flatten().map(|(p, uv, color)| TexVertex {
                position: [p.x, p.y],
                uv: [uv.x, uv.y],
                color,
            });
            add_textured(&mut out, shone, (texture, *filter), corners);
            continue;
        }
        if let Shape::Sprite {
            texture,
            filter,
            uv,
            ..
        } = &item.shape
        {
            let (Some(&p0), Some(&p1), Some(&p2), Some(&p3)) =
                (pts.first(), pts.get(1), pts.get(2), pts.get(3))
            else {
                continue;
            };
            let det = (p1 - p0).cross(p3 - p0);
            if !det.is_finite() || det.abs() <= f32::EPSILON {
                continue;
            }
            let corner = |p: Vec2, u: f32, v: f32| TexVertex {
                position: [p.x, p.y],
                uv: [u, v],
                color,
            };
            let quad = [
                corner(p0, uv[0], uv[1]),
                corner(p1, uv[2], uv[1]),
                corner(p2, uv[2], uv[3]),
                corner(p0, uv[0], uv[1]),
                corner(p2, uv[2], uv[3]),
                corner(p3, uv[0], uv[3]),
            ];
            add_textured(&mut out, shone, (texture, *filter), quad.into_iter());
            continue;
        }
        let Some(tris) = triangulate(&pts) else {
            if is_flat(&pts) {
                continue;
            }
            return None;
        };
        let mut verts = Vec::with_capacity(tris.len() * 3);
        for [a, b, c3] in tris {
            for i in [a, b, c3] {
                if let Some(p) = pts.get(i) {
                    verts.push(Vertex {
                        position: [p.x, p.y],
                        color,
                    });
                }
            }
        }
        add_colored(&mut out, shone, verts.into_iter());
    }
    Some(out)
}

/// Whether the shape with these corners has nothing to show in an image of `width` x `height`.
fn out_of_image(pts: &[Vec2], width: u32, height: u32) -> bool {
    pts.iter().all(|p| p.x <= 0.0)
        || pts.iter().all(|p| p.y <= 0.0)
        || pts.iter().all(|p| p.x >= width as f32)
        || pts.iter().all(|p| p.y >= height as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DrawItem, Shape};
    use orbe_math::{Color, Transform2D};

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    fn total_area(poly: &[Vec2], tris: &[[usize; 3]]) -> f32 {
        let _ = poly;
        tris.iter()
            .map(|t| {
                let p: Vec<Vec2> = t.iter().map(|&i| poly[i]).collect();
                area2(&p).abs() / 2.0
            })
            .sum()
    }

    #[test]
    fn squares_and_concave_shapes() {
        let sq = [v(0.0, 0.0), v(4.0, 0.0), v(4.0, 4.0), v(0.0, 4.0)];
        let t = triangulate(&sq).unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(total_area(&sq, &t), 16.0);
        let rev: Vec<Vec2> = sq.iter().rev().copied().collect();
        assert_eq!(total_area(&rev, &triangulate(&rev).unwrap()), 16.0);
        // An L shape of area 12.
        let l = [
            v(0.0, 0.0),
            v(4.0, 0.0),
            v(4.0, 2.0),
            v(2.0, 2.0),
            v(2.0, 4.0),
            v(0.0, 4.0),
        ];
        let t = triangulate(&l).unwrap();
        assert_eq!(t.len(), 4);
        assert_eq!(total_area(&l, &t), 12.0);
    }

    #[test]
    fn bad_polygons_are_refused() {
        assert!(triangulate(&[v(0.0, 0.0), v(1.0, 1.0)]).is_none());
        assert!(triangulate(&[v(0.0, 0.0), v(1.0, 1.0), v(2.0, 2.0)]).is_none());
        assert!(triangulate(&[v(0.0, 0.0), v(f32::NAN, 1.0), v(2.0, 2.0)]).is_none());
        let big: Vec<Vec2> = (0..MAX_TRIANGULATED_POINTS + 1)
            .map(|i| v(i as f32, (i * i) as f32))
            .collect();
        assert!(triangulate(&big).is_none());
        // A bow tie crosses itself; it must not panic, whatever it returns.
        let _ = triangulate(&[v(0.0, 0.0), v(2.0, 2.0), v(2.0, 0.0), v(0.0, 2.0)]);
    }

    #[test]
    fn mesh_follows_draw_order_and_skips_invisible() {
        let item = |x: f32, a: f32| DrawItem {
            world: Transform2D::from_rotation_scale_origin(0.0, Vec2::ONE, v(x, 0.0)),
            z: 0,
            shape: Shape::Rect(v(2.0, 2.0)),
            color: Color::new(1.0, 0.0, 0.0, a),
            fixed: false,
            coat: None,
        };
        let list = DrawList {
            items: vec![item(0.0, 1.0), item(5.0, 0.0), item(8.0, 0.5)],
            camera: None,
            lighting: None,
            time: 0.0,
        };
        let m = build_mesh(&list, 16, 16);
        assert_eq!(m.len(), 12);
        assert_eq!(m[0].color, [1.0, 0.0, 0.0, 1.0]);
        assert!(m[6..]
            .iter()
            .all(|vx| vx.position[0] >= 8.0 && vx.color[3] == 0.5));
    }

    #[test]
    fn batches_keep_order_and_merge_neighbours() {
        let tex = Arc::new(Texture::from_rgba8(1, 1, &[255, 255, 255, 255]).unwrap());
        let rect = |x: f32| DrawItem {
            world: Transform2D::from_rotation_scale_origin(0.0, Vec2::ONE, v(x, 0.0)),
            z: 0,
            shape: Shape::Rect(v(2.0, 2.0)),
            color: Color::new(1.0, 0.0, 0.0, 1.0),
            fixed: false,
            coat: None,
        };
        let sprite = |x: f32, t: &Arc<Texture>| DrawItem {
            world: Transform2D::from_rotation_scale_origin(0.0, Vec2::ONE, v(x, 0.0)),
            z: 0,
            shape: Shape::Sprite {
                size: v(2.0, 2.0),
                texture: Arc::clone(t),
                filter: Filter::Nearest,
                uv: crate::draw::FULL_UV,
            },
            color: Color::new(1.0, 1.0, 1.0, 1.0),
            fixed: false,
            coat: None,
        };
        let other = Arc::new(Texture::from_rgba8(1, 1, &[0, 0, 0, 255]).unwrap());
        let list = DrawList {
            items: vec![
                rect(0.0),
                rect(3.0),
                sprite(6.0, &tex),
                sprite(9.0, &tex),
                sprite(12.0, &other),
                rect(15.0),
            ],
            camera: None,
            lighting: None,
            time: 0.0,
        };
        let b = build_batches(&list, 32, 32).unwrap();
        assert_eq!(b.len(), 4);
        assert!(matches!(&b[0], Batch::Colored { vertices, .. } if vertices.len() == 12));
        assert!(matches!(&b[1], Batch::Textured { vertices, .. } if vertices.len() == 12));
        assert!(matches!(&b[2], Batch::Textured { vertices, .. } if vertices.len() == 6));
        assert!(matches!(&b[3], Batch::Colored { vertices, .. } if vertices.len() == 6));
        if let Batch::Textured { vertices, .. } = &b[2] {
            assert_eq!(vertices[0].uv, [0.0, 0.0]);
            assert_eq!(vertices[2].uv, [1.0, 1.0]);
        }
    }

    #[test]
    fn degenerate_sprites_make_no_batch() {
        let tex = Arc::new(Texture::from_rgba8(1, 1, &[255, 255, 255, 255]).unwrap());
        let list = DrawList {
            items: vec![DrawItem {
                world: Transform2D::from_rotation_scale_origin(0.0, Vec2::ONE, v(0.0, 0.0)),
                z: 0,
                shape: Shape::Sprite {
                    size: v(0.0, 4.0),
                    texture: tex,
                    filter: Filter::Linear,
                    uv: crate::draw::FULL_UV,
                },
                color: Color::new(1.0, 1.0, 1.0, 1.0),
                fixed: false,
                coat: None,
            }],
            camera: None,
            lighting: None,
            time: 0.0,
        };
        assert!(build_batches(&list, 8, 8).unwrap().is_empty());
    }

    #[test]
    fn shapes_that_cross_themselves_are_left_to_the_processor() {
        let list = |points: Vec<Vec2>| DrawList {
            items: vec![DrawItem {
                world: Transform2D::from_rotation_scale_origin(0.0, Vec2::ONE, v(1.0, 1.0)),
                z: 0,
                shape: Shape::Polygon(points),
                color: Color::new(1.0, 1.0, 1.0, 1.0),
                fixed: false,
                coat: None,
            }],
            camera: None,
            lighting: None,
            time: 0.0,
        };
        let bow = vec![v(0.0, 0.0), v(6.0, 6.0), v(6.0, 0.0), v(0.0, 6.0)];
        assert!(build_batches(&list(bow), 8, 8).is_none());
        // A five-pointed star drawn in one stroke turns the same way at each corner.
        let star: Vec<Vec2> = (0..5)
            .map(|i| {
                let a = i as f32 * 2.0 * std::f32::consts::TAU / 5.0;
                v(3.0 + 3.0 * a.sin(), 3.0 - 3.0 * a.cos())
            })
            .collect();
        assert!(build_batches(&list(star), 8, 8).is_none());
        // A line covers nothing, and neither does what is out of sight.
        let line = vec![v(0.0, 0.0), v(3.0, 3.0), v(6.0, 6.0)];
        assert_eq!(build_batches(&list(line), 8, 8), Some(Vec::new()));
        let away = vec![v(20.0, 0.0), v(26.0, 0.0), v(26.0, 6.0)];
        assert_eq!(build_batches(&list(away), 8, 8), Some(Vec::new()));
        // A long round shape is split at once.
        let round: Vec<Vec2> = (0..1000)
            .map(|i| {
                let a = i as f32 * std::f32::consts::TAU / 1000.0;
                v(300.0 * a.cos(), 300.0 * a.sin())
            })
            .collect();
        assert!(is_convex(&round));
        assert_eq!(triangulate(&round).unwrap().len(), 998);
    }
}
