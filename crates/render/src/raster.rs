// SPDX-License-Identifier: MIT
//! The CPU reference rasteriser.

use crate::coat::{Backdrop, Sight, Worn, MAX_LOOKS};
use crate::draw::{DrawItem, DrawList, Shape};
use crate::faces::{shares, Faces};
use crate::mesh::{painted_triangles, seen_faces, tint, PaintedCorner};
use orbe_math::{Color, Vec2};
use std::fmt;

/// Largest image side, in pixels.
pub const MAX_DIMENSION: u32 = 16_384;
/// Largest image area, in pixels.
pub const MAX_PIXELS: u64 = 64 * 1024 * 1024;

/// Checks an image size against [`MAX_DIMENSION`] and [`MAX_PIXELS`].
pub fn check_size(width: u32, height: u32) -> Result<(), RenderError> {
    if width == 0 || height == 0 {
        return Err(RenderError::EmptyImage);
    }
    if width > MAX_DIMENSION
        || height > MAX_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        return Err(RenderError::TooLarge);
    }
    Ok(())
}

/// Subsamples per pixel side used for anti-aliasing.
const SAMPLES: usize = 4;

/// Why an image could not be rendered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderError {
    /// A side is zero.
    EmptyImage,
    /// A side or the area is over [`MAX_DIMENSION`] / [`MAX_PIXELS`].
    TooLarge,
    /// The pixel buffer does not match the image size.
    WrongLength,
    /// An image file could not be decoded, with the reason.
    Undecodable(&'static str),
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RenderError::EmptyImage => "the image has no pixels",
            RenderError::TooLarge => "the image is too large",
            RenderError::WrongLength => "the pixel buffer does not match the image size",
            RenderError::Undecodable(why) => why,
        })
    }
}

impl std::error::Error for RenderError {}

/// An 8-bit sRGB RGBA image, rows from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Image {
    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The bytes: `width * height * 4`, as R, G, B, A with straight alpha.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Wraps existing pixels: `pixels` must hold exactly `width * height * 4` bytes and the size
    /// must be within the limits of [`render`].
    pub fn from_rgba(width: u32, height: u32, pixels: Vec<u8>) -> Result<Image, RenderError> {
        if width == 0 || height == 0 {
            return Err(RenderError::EmptyImage);
        }
        if width > MAX_DIMENSION
            || height > MAX_DIMENSION
            || u64::from(width) * u64::from(height) > MAX_PIXELS
        {
            return Err(RenderError::TooLarge);
        }
        if pixels.len() as u64 != u64::from(width) * u64::from(height) * 4 {
            return Err(RenderError::WrongLength);
        }
        Ok(Image {
            width,
            height,
            pixels,
        })
    }

    /// Encodes linear premultiplied RGBA pixels (rows from the top) as an 8-bit sRGB image. Both
    /// the CPU rasteriser and GPU backends finish with this, so they encode identically.
    pub fn from_premultiplied_linear(
        width: u32,
        height: u32,
        pixels: &[[f32; 4]],
    ) -> Result<Image, RenderError> {
        let mut bytes = Vec::with_capacity(pixels.len().saturating_mul(4));
        for px in pixels {
            let [r, g, b, a] = *px;
            let (r, g, b) = if a > 0.0 {
                (r / a, g / a, b / a)
            } else {
                (0.0, 0.0, 0.0)
            };
            bytes.extend_from_slice(&[
                srgb_byte(r),
                srgb_byte(g),
                srgb_byte(b),
                (if a.is_finite() {
                    a.clamp(0.0, 1.0)
                } else {
                    0.0
                } * 255.0
                    + 0.5) as u8,
            ]);
        }
        Image::from_rgba(width, height, bytes)
    }

    /// Lays `over`, a picture of the same size, on top of this one, in linear light. Nothing
    /// happens when their sizes differ.
    pub fn lay(&mut self, over: &Image) {
        if (self.width, self.height) != (over.width, over.height) {
            return;
        }
        let linear: Vec<f32> = (0..=255).map(crate::texture::srgb_to_linear).collect();
        let light = |byte: u8| linear.get(usize::from(byte)).copied().unwrap_or(0.0);
        let pixels = self.pixels.as_chunks_mut::<4>().0;
        let above = over.pixels.as_chunks::<4>().0;
        for ([r, g, b, a], [x, y, z, c]) in pixels.iter_mut().zip(above) {
            let (above, below) = (f32::from(*c) / 255.0, f32::from(*a) / 255.0);
            if *c == 0 {
                continue;
            }
            let left = below * (1.0 - above);
            let whole = above + left;
            for (u, o) in [(r, x), (g, y), (b, z)] {
                *u = srgb_byte((light(*o) * above + light(*u) * left) / whole);
            }
            *a = (whole * 255.0 + 0.5) as u8;
        }
    }

    /// One pixel, or `None` outside the image.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        match self.pixels.get(i..i + 4)? {
            [r, g, b, a] => Some([*r, *g, *b, *a]),
            _ => None,
        }
    }
}

/// The 8-bit sRGB value of a linear light value, as every renderer stores it.
pub fn srgb_byte(linear: f32) -> u8 {
    let c = if linear.is_finite() {
        linear.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let e = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (e * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

/// Whether `p` is inside `poly` by the even-odd rule.
fn inside(poly: &[Vec2], p: Vec2) -> bool {
    let mut odd = false;
    let Some(mut prev) = poly.last().copied() else {
        return false;
    };
    for &cur in poly {
        if (cur.y > p.y) != (prev.y > p.y) {
            let t = (p.y - cur.y) / (prev.y - cur.y);
            if p.x < cur.x + t * (prev.x - cur.x) {
                odd = !odd;
            }
        }
        prev = cur;
    }
    odd
}

/// The corners of `item` in image pixels, or `None` when it cannot be drawn (too few points or
/// a non-finite coordinate).
pub(crate) fn screen_polygon(
    list: &DrawList,
    item: &DrawItem,
    width: u32,
    height: u32,
) -> Option<Vec<Vec2>> {
    let seen = seen_at(list, item, width, height);
    let corners = item.shape.corners();
    let pts: Vec<Vec2> = corners.iter().map(|&p| seen(item.world.apply(p))).collect();
    (pts.len() >= 3 && pts.iter().all(|p| p.is_finite())).then_some(pts)
}

/// Where in the image is what `item` draws at a point.
pub(crate) fn seen_at(
    list: &DrawList,
    item: &DrawItem,
    width: u32,
    height: u32,
) -> impl Fn(Vec2) -> Vec2 {
    let view = list
        .camera
        .filter(|_| !item.fixed)
        .map(|c| c.view(width, height));
    move |w| match view {
        Some(view) => view.show(w),
        None => w,
    }
}

/// The pixels of an image of `width` x `height` that a shape with these corners may touch, as
/// `(x0, x1, y0, y1)`.
fn touched(
    pts: impl Iterator<Item = Vec2>,
    width: u32,
    height: u32,
) -> Option<(usize, usize, usize, usize)> {
    let far = Vec2::new(f32::INFINITY, f32::INFINITY);
    let (low, high) = pts.fold((far, -far), |(low, high), p| {
        (
            Vec2::new(low.x.min(p.x), low.y.min(p.y)),
            Vec2::new(high.x.max(p.x), high.y.max(p.y)),
        )
    });
    let (x0, y0) = (low.x.floor().max(0.0), low.y.floor().max(0.0));
    let (x1, y1) = (
        high.x.ceil().min(width as f32),
        high.y.ceil().min(height as f32),
    );
    (x0 < x1 && y0 < y1).then_some((x0 as usize, x1 as usize, y0 as usize, y1 as usize))
}

/// What the covered samples of a pixel add up to.
#[derive(Clone, Copy, Default)]
struct Covered {
    drawn: Vec2,
    own: Option<Vec2>,
    color: [f32; 4],
    hits: u32,
}

impl Covered {
    /// Adds a sample with these shares of the corners of `triangle`.
    fn add(&mut self, triangle: &[PaintedCorner; 3], shares: [f32; 3]) {
        for (corner, share) in triangle.iter().zip(shares) {
            self.drawn = self.drawn + corner.drawn * share;
            if let Some(own) = corner.own {
                self.own = Some(self.own.unwrap_or(Vec2::ZERO) + own * share);
            }
            for (to, c) in self.color.iter_mut().zip(corner.color) {
                *to += c * share;
            }
        }
        self.hits += 1;
    }
}

/// Draws an item that wears a paint: each pixel is asked once how it looks, in the middle of
/// what the item covers of it.
fn draw_painted(
    list: &DrawList,
    item: &DrawItem,
    worn: &Worn,
    (width, height): (u32, u32),
    lit: &dyn Fn(usize) -> [f32; 3],
    behind: Option<&Backdrop>,
    buf: &mut [[f32; 4]],
) -> bool {
    let Some(triangles) = painted_triangles(list, item, worn, (width, height)) else {
        return false;
    };
    let Some([r, g, b, left]) = tint(item) else {
        return true;
    };
    let corners = triangles.iter().flatten().map(|c| c.seen);
    let Some((x0, x1, y0, y1)) = touched(corners, width, height) else {
        return true;
    };
    // Where each pixel is in what is drawn, added up over the samples of it that are covered.
    let across = x1 - x0;
    let mut covered = vec![Covered::default(); across * (y1 - y0)];
    for triangle in &triangles {
        let [p, q, r] = triangle.map(|c| c.seen);
        let det = (q - p).cross(r - p);
        if !det.is_finite() || det.abs() <= f32::EPSILON {
            continue;
        }
        let Some((tx0, tx1, ty0, ty1)) = touched([p, q, r].into_iter(), width, height) else {
            continue;
        };
        for y in ty0..ty1 {
            for x in tx0..tx1 {
                let Some(to) = covered.get_mut((y - y0) * across + x - x0) else {
                    continue;
                };
                for sample in 0..SAMPLES * SAMPLES {
                    let at = Vec2::new(
                        x as f32 + ((sample % SAMPLES) as f32 + 0.5) / SAMPLES as f32,
                        y as f32 + ((sample / SAMPLES) as f32 + 0.5) / SAMPLES as f32,
                    );
                    if inside(&[p, q, r], at) {
                        let v = (at - p).cross(r - p) / det;
                        let w = (q - p).cross(at - p) / det;
                        to.add(triangle, [1.0 - v - w, v, w]);
                    }
                }
            }
        }
    }
    let texture = |at: Vec2| match &item.shape {
        Shape::Sprite {
            texture, filter, ..
        } => texture.sample(at.x, at.y, *filter),
        Shape::Faces(faces) => match &faces.texture {
            Some((texture, filter)) => texture.sample(at.x, at.y, *filter),
            None => [1.0; 4],
        },
        _ => [1.0; 4],
    };
    for (i, covered) in covered.iter().enumerate() {
        if covered.hits == 0 {
            continue;
        }
        let each = 1.0 / covered.hits as f32;
        let (x, y) = (x0 + i % across, y0 + i / across);
        let at = y * width as usize + x;
        let size = [width as f32, height as f32];
        let [w, h] = size;
        let sight = Sight {
            screen: [(x as f32 + 0.5) / w, (y as f32 + 0.5) / h],
            size,
            behind,
        };
        let mut told = worn.told(covered.drawn * each);
        if let Some(own) = covered.own {
            told.own = own * each;
        }
        let [cr, cg, cb, ca] = covered.color.map(|v| v * each);
        let look = worn.look(&told, list.time, &texture, [r * cr, g * cg, b * cb], sight);
        let part = (covered.hits as f32 / (SAMPLES * SAMPLES) as f32).min(1.0);
        let cov = look.alpha.clamp(0.0, 1.0) * left * ca * part;
        let Some([red, green, blue, alpha]) = buf.get_mut(at) else {
            continue;
        };
        let all = look.color.iter().zip(look.glow).zip(lit(at));
        for (d, ((color, glow), light)) in [red, green, blue].into_iter().zip(all) {
            *d = (color * light + glow).max(0.0) * cov + *d * (1.0 - cov);
        }
        *alpha = cov + *alpha * (1.0 - cov);
    }
    true
}

/// Draws triangles that each have their own colours and place in a picture: each sample of a pixel
/// gets them one after the other, and then the pixel gets what its samples add up to.
fn draw_faces(
    list: &DrawList,
    item: &DrawItem,
    faces: &Faces,
    (width, height): (u32, u32),
    lit: &dyn Fn(usize) -> [f32; 3],
    buf: &mut [[f32; 4]],
) {
    const COUNT: usize = SAMPLES * SAMPLES;
    let Some(tint) = tint(item) else { return };
    let seen = seen_at(list, item, width, height);
    let triangles: Vec<_> = seen_faces(faces, tint, |p| seen(item.world.apply(p)))
        .filter_map(|t| {
            let places = t.map(|(p, _, _)| p);
            let (x0, x1, y0, y1) = touched(places.into_iter(), width, height)?;
            Some((t, places, x0..x1, y0..y1))
        })
        .collect();
    let (Some(x0), Some(x1), Some(y0), Some(y1)) = (
        triangles.iter().map(|t| t.2.start).min(),
        triangles.iter().map(|t| t.2.end).max(),
        triangles.iter().map(|t| t.3.start).min(),
        triangles.iter().map(|t| t.3.end).max(),
    ) else {
        return;
    };
    let mut row = vec![[[0.0f32; 4]; COUNT]; x1 - x0];
    for y in y0..y1 {
        row.fill([[0.0; 4]; COUNT]);
        for (corners, places, xs, _) in triangles.iter().filter(|t| t.3.contains(&y)) {
            for x in xs.clone() {
                let Some(samples) = row.get_mut(x - x0) else {
                    continue;
                };
                for (i, to) in samples.iter_mut().enumerate() {
                    let p = Vec2::new(
                        x as f32 + ((i % SAMPLES) as f32 + 0.5) / SAMPLES as f32,
                        y as f32 + ((i / SAMPLES) as f32 + 0.5) / SAMPLES as f32,
                    );
                    if !inside(places, p) {
                        continue;
                    }
                    let Some(shares) = shares(*places, p) else {
                        continue;
                    };
                    let shares = shares.map(|s| s.clamp(0.0, 1.0));
                    let (mut color, mut uv) = ([0.0f32; 4], Vec2::ZERO);
                    for ((_, place, own), share) in corners.iter().zip(shares) {
                        uv = uv + *place * share;
                        for (c, o) in color.iter_mut().zip(own) {
                            *c += o * share;
                        }
                    }
                    if let Some((texture, filter)) = &faces.texture {
                        let texel = texture.sample(uv.x, uv.y, *filter);
                        for (c, t) in color.iter_mut().zip(texel) {
                            *c *= t;
                        }
                    }
                    let [r, g, b, a] = color;
                    for (d, s) in to.iter_mut().zip([r * a, g * a, b * a, a]) {
                        *d = s + *d * (1.0 - a);
                    }
                }
            }
        }
        for (x, samples) in (x0..).zip(&row) {
            let at = y * width as usize + x;
            let mut sum = [0.0f32; 4];
            for sample in samples {
                for (s, v) in sum.iter_mut().zip(sample) {
                    *s += v / COUNT as f32;
                }
            }
            let [r, g, b, cov] = sum;
            if cov <= 0.0 {
                continue;
            }
            let [lr, lg, lb] = lit(at);
            if let Some(px) = buf.get_mut(at) {
                for (d, s) in px.iter_mut().zip([r * lr, g * lg, b * lb, cov]) {
                    *d = s + *d * (1.0 - cov);
                }
            }
        }
    }
}

/// Maps a point in a quad's plane to texture coordinates: `(u, v)` with `p = p0 + u*e1 + v*e2`.
#[derive(Clone, Copy)]
struct QuadBasis {
    p0: Vec2,
    e1: Vec2,
    e2: Vec2,
    inv_det: f32,
}

impl QuadBasis {
    fn new(pts: &[Vec2]) -> Option<QuadBasis> {
        let (p0, p1, p3) = (*pts.first()?, *pts.get(1)?, *pts.get(3)?);
        let (e1, e2) = (p1 - p0, p3 - p0);
        let det = e1.x * e2.y - e1.y * e2.x;
        (det.is_finite() && det.abs() > f32::EPSILON).then_some(QuadBasis {
            p0,
            e1,
            e2,
            inv_det: 1.0 / det,
        })
    }

    fn uv(&self, p: Vec2) -> (f32, f32) {
        let d = p - self.p0;
        (
            (d.x * self.e2.y - d.y * self.e2.x) * self.inv_det,
            (self.e1.x * d.y - self.e1.y * d.x) * self.inv_det,
        )
    }
}

/// Whether an image can have this size.
fn sized(width: u32, height: u32) -> Result<(), RenderError> {
    if width == 0 || height == 0 {
        return Err(RenderError::EmptyImage);
    }
    if width > MAX_DIMENSION
        || height > MAX_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        return Err(RenderError::TooLarge);
    }
    Ok(())
}

/// Draws `list` into a new `width` x `height` image on a background of `clear`.
pub fn render(
    list: &DrawList,
    width: u32,
    height: u32,
    clear: Color,
) -> Result<Image, RenderError> {
    sized(width, height)?;
    let (w, h) = (width as usize, height as usize);
    let clear_a = if clear.a.is_finite() {
        clear.a.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let premul = |v: f32| {
        if v.is_finite() {
            v.clamp(0.0, 1.0) * clear_a
        } else {
            0.0
        }
    };
    let mut buf = vec![[premul(clear.r), premul(clear.g), premul(clear.b), clear_a]; w * h];
    draw(list, width, height, &mut buf);
    Image::from_premultiplied_linear(width, height, &buf)
}

/// Draws `list` over `image`, which its paints can see.
///
/// # Errors
/// When there is no image of that size.
pub fn render_on(list: &DrawList, image: &Image) -> Result<Image, RenderError> {
    let (width, height) = (image.width, image.height);
    sized(width, height)?;
    let linear: Vec<f32> = (0..=255).map(crate::texture::srgb_to_linear).collect();
    let light = |byte: u8| linear.get(usize::from(byte)).copied().unwrap_or(0.0);
    let pixels = image.pixels.as_chunks::<4>().0.iter();
    let mut buf: Vec<[f32; 4]> = pixels
        .map(|[r, g, b, a]| {
            let a = f32::from(*a) / 255.0;
            [light(*r) * a, light(*g) * a, light(*b) * a, a]
        })
        .collect();
    draw(list, width, height, &mut buf);
    Image::from_premultiplied_linear(width, height, &buf)
}

/// Draws `list` over the light in `buf`, which has `width` by `height` pixels.
fn draw(list: &DrawList, width: u32, height: u32, buf: &mut [[f32; 4]]) {
    let w = width as usize;
    let mut behind = Backdrop::default();
    let mut looks = 0;
    let lightmap = list
        .lighting
        .as_ref()
        .map(|l| l.map(list.camera, width, height));

    for item in &list.items {
        let lit = |at: usize| match lightmap.as_ref().filter(|_| !item.fixed) {
            Some(map) => map.get(at).copied().unwrap_or([1.0; 3]),
            None => [1.0; 3],
        };
        let Some(pts) = screen_polygon(list, item, width, height) else {
            continue;
        };
        let a = item.color.a;
        if !a.is_finite() || a <= 0.0 {
            continue;
        }
        if let Some(worn) = &item.coat {
            let sees = worn.coat.sees_behind();
            if sees && looks < MAX_LOOKS {
                behind = Backdrop::new(w, height as usize, buf.to_vec());
                looks += 1;
            }
            let behind = sees.then_some(&behind);
            if draw_painted(list, item, worn, (width, height), &lit, behind, buf) {
                continue;
            }
        }
        if let Shape::Faces(faces) = &item.shape {
            draw_faces(list, item, faces, (width, height), &lit, buf);
            continue;
        }
        let Some((x0, x1, y0, y1)) = touched(pts.iter().copied(), width, height) else {
            continue;
        };
        let src = [item.color.r, item.color.g, item.color.b].map(|v| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            }
        });
        let a = a.min(1.0);
        let basis = QuadBasis::new(&pts);
        for y in y0..y1 {
            for x in x0..x1 {
                let mut hits = 0u32;
                for sy in 0..SAMPLES {
                    for sx in 0..SAMPLES {
                        let p = Vec2::new(
                            x as f32 + (sx as f32 + 0.5) / SAMPLES as f32,
                            y as f32 + (sy as f32 + 0.5) / SAMPLES as f32,
                        );
                        if inside(&pts, p) {
                            hits += 1;
                        }
                    }
                }
                if hits == 0 {
                    continue;
                }
                if let Shape::Sprite {
                    texture,
                    filter,
                    uv,
                    ..
                } = &item.shape
                {
                    let Some(basis) = basis else { continue };
                    let mut acc = [0.0f32; 4];
                    for sy in 0..SAMPLES {
                        for sx in 0..SAMPLES {
                            let p = Vec2::new(
                                x as f32 + (sx as f32 + 0.5) / SAMPLES as f32,
                                y as f32 + (sy as f32 + 0.5) / SAMPLES as f32,
                            );
                            if !inside(&pts, p) {
                                continue;
                            }
                            let (u, v) = basis.uv(p);
                            let u = uv[0] + u * (uv[2] - uv[0]);
                            let v = uv[1] + v * (uv[3] - uv[1]);
                            let t = texture.sample(u, v, *filter);
                            let sa = t[3] * a;
                            acc[0] += t[0] * src[0].min(1.0) * sa;
                            acc[1] += t[1] * src[1].min(1.0) * sa;
                            acc[2] += t[2] * src[2].min(1.0) * sa;
                            acc[3] += sa;
                        }
                    }
                    let n = (SAMPLES * SAMPLES) as f32;
                    if let Some(px) = buf.get_mut(y * w + x) {
                        let cov = acc[3] / n;
                        for (s, l) in acc.iter_mut().zip(lit(y * w + x)) {
                            *s *= l;
                        }
                        for (d, s) in px.iter_mut().zip(acc.iter()) {
                            *d = s / n + *d * (1.0 - cov);
                        }
                    }
                    continue;
                }
                let cov = a * hits as f32 / (SAMPLES * SAMPLES) as f32;
                if let Some(px) = buf.get_mut(y * w + x) {
                    let [r, g, b] = lit(y * w + x);
                    let shaded = [src[0] * r, src[1] * g, src[2] * b, 1.0];
                    for (d, s) in px.iter_mut().zip(shaded.iter()) {
                        *d = s * cov + *d * (1.0 - cov);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{build_draw_list, DrawItem};
    use crate::Camera;
    use orbe_core::Variant;
    use orbe_math::Transform2D;
    use orbe_scene::SceneTree;

    const WHITE: Color = Color::new(1.0, 1.0, 1.0, 1.0);
    const BLACK: Color = Color::new(0.0, 0.0, 0.0, 1.0);

    fn rect_item(x: f32, y: f32, w: f32, h: f32, color: Color) -> DrawItem {
        DrawItem {
            world: Transform2D::from_rotation_scale_origin(0.0, Vec2::ONE, Vec2::new(x, y)),
            z: 0,
            shape: Shape::Rect(Vec2::new(w, h)),
            color,
            fixed: false,
            coat: None,
        }
    }

    #[test]
    fn a_picture_is_laid_over_another_by_how_opaque_it_is() {
        let of = |p: [u8; 4]| Image::from_rgba(1, 1, p.to_vec()).unwrap();
        let laid = |under, over| {
            let mut image = of(under);
            image.lay(&of(over));
            image.pixel(0, 0).unwrap()
        };
        let blue = [0, 0, 255, 255];
        assert_eq!(laid(blue, [255, 0, 0, 0]), blue);
        assert_eq!(laid(blue, [255, 0, 0, 255]), [255, 0, 0, 255]);
        // Half of each in light is more than half in bytes.
        assert_eq!(laid(blue, [255, 0, 0, 128]), [188, 0, 187, 255]);
        assert_eq!(laid([0; 4], [255, 0, 0, 128]), [255, 0, 0, 128]);
        let mut two = Image::from_rgba(2, 1, vec![9; 8]).unwrap();
        two.lay(&of(blue));
        assert_eq!(two.pixel(0, 0), Some([9; 4]), "of another size");
    }

    #[test]
    fn a_magnified_list_shows_the_same_with_more_pixels() {
        let mut list = DrawList::default();
        list.items.push(rect_item(2.0, 3.0, 5.0, 4.0, WHITE));
        let mut pinned = rect_item(10.0, 1.0, 3.0, 9.0, WHITE);
        pinned.fixed = true;
        list.items.push(pinned);
        for camera in [
            None,
            Some(crate::Camera::new(Vec2::new(6.0, 7.0), Vec2::ONE)),
        ] {
            list.camera = camera;
            let small = render(&list, 20, 16, BLACK).unwrap();
            let large = render(&list.clone().magnified(20, 16, 3.0), 60, 48, BLACK).unwrap();
            for y in 0..48 {
                for x in 0..60 {
                    assert_eq!(large.pixel(x, y), small.pixel(x / 3, y / 3), "{x} {y}");
                }
            }
        }
    }

    #[test]
    fn a_picture_is_placed_in_a_larger_one_with_the_world_around_it() {
        let mut list = DrawList::default();
        list.items.push(rect_item(-4.0, 3.0, 9.0, 4.0, WHITE));
        let mut pinned = rect_item(10.0, 1.0, 3.0, 9.0, WHITE);
        pinned.fixed = true;
        list.items.push(pinned);
        // The last camera is held back by its limits: where it looks counts, not its centre.
        let held = crate::Camera {
            low: Vec2::new(0.0, 0.0),
            ..crate::Camera::new(Vec2::new(-90.0, 8.0), Vec2::ONE)
        };
        for camera in [
            None,
            Some(crate::Camera::new(Vec2::new(6.0, 8.0), Vec2::ONE)),
            Some(held),
        ] {
            list.camera = camera;
            let small = render(&list, 20, 16, BLACK).unwrap();
            let placed = list
                .clone()
                .placed((20, 16), 2.0, Vec2::new(12.0, 6.0), (70, 50));
            let large = render(&placed, 70, 50, BLACK).unwrap();
            for y in 0..32 {
                for x in 0..40 {
                    let there = large.pixel(x + 12, y + 6);
                    assert_eq!(there, small.pixel(x / 2, y / 2), "{x} {y}");
                }
            }
            if camera.is_none() {
                assert_eq!(large.pixel(5, 14), Some([255; 4]), "left of the image");
            }
        }
    }

    #[test]
    fn rejects_bad_sizes() {
        let l = DrawList::default();
        assert_eq!(render(&l, 0, 4, BLACK), Err(RenderError::EmptyImage));
        assert_eq!(
            render(&l, MAX_DIMENSION + 1, 1, BLACK),
            Err(RenderError::TooLarge)
        );
        assert_eq!(
            render(&l, 16_384, 16_384, BLACK),
            Err(RenderError::TooLarge)
        );
    }

    #[test]
    fn clear_and_exact_rect() {
        let l = DrawList {
            items: vec![rect_item(
                2.0,
                1.0,
                3.0,
                2.0,
                Color::new(1.0, 0.0, 0.0, 1.0),
            )],
            camera: None,
            lighting: None,
            time: 0.0,
        };
        let img = render(&l, 8, 4, BLACK).unwrap();
        assert_eq!(img.pixel(0, 0), Some([0, 0, 0, 255]));
        assert_eq!(img.pixel(2, 1), Some([255, 0, 0, 255]));
        assert_eq!(img.pixel(4, 2), Some([255, 0, 0, 255]));
        assert_eq!(img.pixel(5, 1), Some([0, 0, 0, 255]));
        assert_eq!(img.pixel(2, 3), Some([0, 0, 0, 255]));
        assert_eq!(img.pixel(8, 0), None);
        assert_eq!(img.pixels().len(), 8 * 4 * 4);
    }

    #[test]
    fn partial_coverage_is_anti_aliased() {
        let l = DrawList {
            items: vec![rect_item(0.0, 0.0, 0.5, 1.0, WHITE)],
            camera: None,
            lighting: None,
            time: 0.0,
        };
        let img = render(&l, 1, 1, BLACK).unwrap();
        // Half the pixel is white in linear light: 0.5 linear encodes to 188 in sRGB.
        assert_eq!(img.pixel(0, 0), Some([188, 188, 188, 255]));
    }

    #[test]
    fn alpha_blends_over_what_is_below() {
        let half = Color::new(1.0, 1.0, 1.0, 0.5);
        let l = DrawList {
            items: vec![rect_item(0.0, 0.0, 1.0, 1.0, half)],
            camera: None,
            lighting: None,
            time: 0.0,
        };
        let img = render(&l, 1, 1, BLACK).unwrap();
        assert_eq!(img.pixel(0, 0), Some([188, 188, 188, 255]));
        let transparent = render(&l, 1, 1, Color::new(0.0, 0.0, 0.0, 0.0)).unwrap();
        assert_eq!(transparent.pixel(0, 0), Some([255, 255, 255, 128]));
    }

    #[test]
    fn camera_centres_and_zooms() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let r = t.add_child(root, "R", "ColorRect").unwrap();
        t.set_property(r, "size", Variant::Vec2(Vec2::new(2.0, 2.0)))
            .unwrap();
        t.set_property(r, "color", Variant::Color(Color::new(0.0, 1.0, 0.0, 1.0)))
            .unwrap();
        t.set_property(r, "position", Variant::Vec2(Vec2::new(-1.0, -1.0)))
            .unwrap();
        let cam = t.add_child(root, "Cam", "Camera2D").unwrap();
        t.set_property(cam, "zoom", Variant::Float(2.0)).unwrap();
        let img = render(&build_draw_list(&t), 8, 8, BLACK).unwrap();
        // The 2x2 square centred on the camera fills the middle 4x4 pixels at zoom 2.
        assert_eq!(img.pixel(2, 2), Some([0, 255, 0, 255]));
        assert_eq!(img.pixel(5, 5), Some([0, 255, 0, 255]));
        assert_eq!(img.pixel(1, 1), Some([0, 0, 0, 255]));
        assert_eq!(img.pixel(6, 6), Some([0, 0, 0, 255]));
    }

    #[test]
    fn a_camera_turns_with_its_node_when_asked_and_may_stand_in_the_corner() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let r = t.add_child(root, "R", "ColorRect").unwrap();
        let green = Variant::Color(Color::new(0.0, 1.0, 0.0, 1.0));
        t.set_property(r, "size", Variant::Vec2(Vec2::new(2.0, 2.0)))
            .unwrap();
        t.set_property(r, "color", green).unwrap();
        // To the right of the camera.
        t.set_property(r, "position", Variant::Vec2(Vec2::new(2.0, -1.0)))
            .unwrap();
        let cam = t.add_child(root, "Cam", "Camera2D").unwrap();
        let quarter = Variant::Float(std::f64::consts::FRAC_PI_2);
        t.set_property(cam, "rotation", quarter).unwrap();
        let lit = |t: &SceneTree| {
            let img = render(&build_draw_list(t), 8, 8, BLACK).unwrap();
            let on = |(x, y): &(u32, u32)| img.pixel(*x, *y) == Some([0, 255, 0, 255]);
            let all = (0..8).flat_map(|y| (0..8).map(move |x| (x, y)));
            all.filter(on).collect::<Vec<_>>()
        };
        let upright = vec![(6, 3), (7, 3), (6, 4), (7, 4)];
        assert_eq!(lit(&t), upright);
        // Turned a quarter clockwise, what was to the right is above.
        t.set_property(cam, "ignore_rotation", Variant::Bool(false))
            .unwrap();
        assert_eq!(lit(&t), vec![(3, 0), (4, 0), (3, 1), (4, 1)]);
        // Standing in the corner, it sees what is to the right and below.
        t.set_property(cam, "ignore_rotation", Variant::Bool(true))
            .unwrap();
        t.set_property(cam, "anchor_mode", Variant::Int(0)).unwrap();
        assert_eq!(lit(&t), vec![(2, 0), (3, 0)]);
    }

    #[test]
    fn a_view_goes_there_and_back_and_a_turned_one_keeps_its_limits() {
        let mut camera = Camera::new(Vec2::new(30.0, -12.0), Vec2::new(2.0, 0.5));
        camera.turn = 0.7;
        let view = camera.view(200, 100);
        let p = Vec2::new(41.0, 7.0);
        let seen = view.show(p);
        assert!((view.under(seen) - p).length() < 1e-3);
        assert!((view.transform().apply(p) - seen).length() < 1e-3);
        // Turned a quarter, a 200 by 100 view is 100 wide and 200 high.
        let mut camera = Camera::new(Vec2::ZERO, Vec2::ONE);
        camera.turn = std::f32::consts::FRAC_PI_2;
        (camera.low, camera.high) = (Vec2::ZERO, Vec2::new(1000.0, 1000.0));
        assert!((camera.eye(200, 100) - Vec2::new(50.0, 100.0)).length() < 1e-3);
        camera.turn = f32::NAN;
        assert_eq!(camera.eye(200, 100), Vec2::new(100.0, 50.0));
    }

    #[test]
    fn triangles_and_rotation() {
        let tri = DrawItem {
            world: Transform2D::IDENTITY,
            z: 0,
            shape: Shape::Polygon(vec![
                Vec2::new(0.0, 0.0),
                Vec2::new(8.0, 0.0),
                Vec2::new(0.0, 8.0),
            ]),
            color: WHITE,
            fixed: false,
            coat: None,
        };
        let img = render(
            &DrawList {
                items: vec![tri],
                camera: None,
                lighting: None,
                time: 0.0,
            },
            8,
            8,
            BLACK,
        )
        .unwrap();
        assert_eq!(img.pixel(1, 1), Some([255, 255, 255, 255]));
        assert_eq!(img.pixel(7, 7), Some([0, 0, 0, 255]));
        let mut spin = rect_item(4.0, 4.0, 2.0, 2.0, WHITE);
        spin.world = Transform2D::from_rotation_scale_origin(
            std::f32::consts::FRAC_PI_2,
            Vec2::ONE,
            Vec2::new(4.0, 4.0),
        );
        let img = render(
            &DrawList {
                items: vec![spin],
                camera: None,
                lighting: None,
                time: 0.0,
            },
            8,
            8,
            BLACK,
        )
        .unwrap();
        // Rotated a quarter turn the square covers x in 2..4, y in 4..6.
        assert_eq!(img.pixel(3, 4), Some([255, 255, 255, 255]));
        assert_eq!(img.pixel(5, 5), Some([0, 0, 0, 255]));
    }

    #[test]
    fn hostile_items_do_not_panic() {
        let nasty = [f32::NAN, f32::INFINITY, -f32::INFINITY, 1e30, -1e30, 0.0];
        for &a in &nasty {
            for &b in &nasty {
                let mut item = rect_item(a, b, b, a, Color::new(a, b, a, b));
                item.world.x = Vec2::new(a, b);
                let l = DrawList {
                    items: vec![item],
                    camera: None,
                    lighting: None,
                    time: 0.0,
                };
                let _ = render(&l, 4, 4, Color::new(a, b, a, b));
            }
        }
    }

    #[test]
    fn sprite_paints_its_texture_and_honours_alpha() {
        use crate::texture::{Filter, Texture};
        use std::sync::Arc;
        // Left texel red, right texel fully transparent.
        let tex = Texture::from_rgba8(2, 1, &[255, 0, 0, 255, 0, 255, 0, 0]).unwrap();
        let item = DrawItem {
            world: Transform2D::IDENTITY,
            z: 0,
            shape: Shape::Sprite {
                size: Vec2::new(4.0, 2.0),
                texture: Arc::new(tex),
                filter: Filter::Nearest,
                uv: crate::draw::FULL_UV,
            },
            color: WHITE,
            fixed: false,
            coat: None,
        };
        let list = DrawList {
            items: vec![item],
            camera: None,
            lighting: None,
            time: 0.0,
        };
        let img = render(&list, 6, 4, BLACK).unwrap();
        assert_eq!(img.pixel(1, 1), Some([255, 0, 0, 255]));
        assert_eq!(img.pixel(3, 1), Some([0, 0, 0, 255]));
        assert_eq!(img.pixel(5, 3), Some([0, 0, 0, 255]));
    }

    #[test]
    fn a_frame_of_a_sheet_paints_only_its_cells() {
        // Red, green on top; blue, white below, each cell one texel.
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let s = t.add_child(root, "S", "Sprite2D").unwrap();
        t.set_property(s, "texture", Variant::Str("res://a.png".into()))
            .unwrap();
        t.set_property(s, "centered", Variant::Bool(false)).unwrap();
        t.set_property(s, "size", Variant::Vec2(Vec2::new(4.0, 4.0)))
            .unwrap();
        t.set_property(s, "hframes", Variant::Int(2)).unwrap();
        t.set_property(s, "vframes", Variant::Int(2)).unwrap();
        let mut store = crate::Textures::new();
        store.insert(
            "res://a.png",
            crate::Texture::from_rgba8(
                2,
                2,
                &[
                    255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
                ],
            )
            .unwrap(),
        );
        let paint = |t: &SceneTree| {
            let list = crate::draw::build_draw_list_with(t, &store);
            render(&list, 4, 4, BLACK).unwrap()
        };
        for (frame, flip, colour) in [
            (0, false, [255, 0, 0, 255]),
            (1, false, [0, 255, 0, 255]),
            (2, false, [0, 0, 255, 255]),
            (3, false, [255, 255, 255, 255]),
        ] {
            t.set_property(s, "frame", Variant::Int(frame)).unwrap();
            t.set_property(s, "flip_h", Variant::Bool(flip)).unwrap();
            let img = paint(&t);
            // A cell is a single texel, so the whole sprite is its colour.
            assert_eq!(img.pixel(1, 1), Some(colour), "frame {frame} flip {flip}");
            assert_eq!(img.pixel(2, 2), Some(colour), "frame {frame} flip {flip}");
        }
    }

    #[test]
    fn degenerate_sprite_is_skipped_without_panicking() {
        use crate::texture::{Filter, Texture};
        use std::sync::Arc;
        let tex = Texture::from_rgba8(1, 1, &[255, 255, 255, 255]).unwrap();
        let item = DrawItem {
            world: Transform2D::IDENTITY,
            z: 0,
            shape: Shape::Sprite {
                size: Vec2::new(4.0, 0.0),
                texture: Arc::new(tex),
                filter: Filter::Linear,
                uv: crate::draw::FULL_UV,
            },
            color: WHITE,
            fixed: false,
            coat: None,
        };
        let list = DrawList {
            items: vec![item],
            camera: None,
            lighting: None,
            time: 0.0,
        };
        assert!(render(&list, 4, 4, BLACK).is_ok());
    }
}
