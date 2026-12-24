// SPDX-License-Identifier: MIT
//! The glow around bright things. It works on the finished picture, so the processor's renderer
//! and the card's one look the same.

use orbe_render::{srgb_byte, Image};

use crate::environment::Glow;

/// The picture is shrunk by this before it is blurred, which is what makes the glow wide and cheap.
const SHRINK: usize = 4;
/// How many times the blur runs over the small picture.
const PASSES: usize = 2;
/// The blur's reach, in small pixels.
const REACH: isize = 4;

fn linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A picture of light: rows of linear red, green and blue.
struct Light {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 3]>,
}

impl Light {
    fn at(&self, x: isize, y: isize) -> [f32; 3] {
        let x = x.clamp(0, self.width as isize - 1) as usize;
        let y = y.clamp(0, self.height as isize - 1) as usize;
        self.pixels
            .get(y * self.width + x)
            .copied()
            .unwrap_or([0.0; 3])
    }

    /// One direction of a gaussian blur.
    fn blurred(&self, dx: isize, dy: isize) -> Light {
        let sigma = REACH as f32 / 2.0;
        let weights: Vec<f32> = (-REACH..=REACH)
            .map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp())
            .collect();
        let total: f32 = weights.iter().sum();
        let mut pixels = Vec::with_capacity(self.pixels.len());
        for y in 0..self.height as isize {
            for x in 0..self.width as isize {
                let mut acc = [0.0f32; 3];
                for (i, w) in (-REACH..=REACH).zip(&weights) {
                    let p = self.at(x + i * dx, y + i * dy);
                    for (a, v) in acc.iter_mut().zip(p) {
                        *a += v * w / total;
                    }
                }
                pixels.push(acc);
            }
        }
        Light {
            width: self.width,
            height: self.height,
            pixels,
        }
    }

    /// The light at a point between pixels.
    fn between(&self, x: f32, y: f32) -> [f32; 3] {
        let (left, top) = (x.floor(), y.floor());
        let (tx, ty) = (x - left, y - top);
        let (left, top) = (left as isize, top as isize);
        let mut out = [0.0f32; 3];
        for (dx, dy, w) in [
            (0, 0, (1.0 - tx) * (1.0 - ty)),
            (1, 0, tx * (1.0 - ty)),
            (0, 1, (1.0 - tx) * ty),
            (1, 1, tx * ty),
        ] {
            for (o, v) in out.iter_mut().zip(self.at(left + dx, top + dy)) {
                *o += v * w;
            }
        }
        out
    }
}

/// The part of `image` brighter than the threshold, shrunk.
fn bright(image: &Image, threshold: f32, backdrop: Option<[u8; 4]>) -> Light {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let (width, height) = (w.div_ceil(SHRINK), h.div_ceil(SHRINK));
    let mut pixels = vec![[0.0f32; 3]; width * height];
    for (y, row) in image.pixels().chunks_exact(w * 4).enumerate() {
        for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
            let &[r, g, b, a] = px;
            if backdrop == Some([r, g, b, a]) {
                continue;
            }
            let color = [linear(r), linear(g), linear(b)];
            let peak = color.into_iter().fold(0.0, f32::max);
            if peak <= threshold {
                continue;
            }
            let keep = (peak - threshold) / peak / (SHRINK * SHRINK) as f32;
            if let Some(p) = pixels.get_mut(y / SHRINK * width + x / SHRINK) {
                for (p, c) in p.iter_mut().zip(color) {
                    // What is over the threshold is stretched back to the full range.
                    *p += c * keep / (1.0 - threshold).max(0.05);
                }
            }
        }
    }
    Light {
        width,
        height,
        pixels,
    }
}

/// `image` with the light of its bright parts spread around them. Pixels of the `backdrop` colour
/// give off none.
pub(crate) fn add_glow(image: Image, glow: &Glow, backdrop: Option<[u8; 4]>) -> Image {
    if glow.intensity <= 0.0 {
        return image;
    }
    let mut light = bright(&image, glow.threshold, backdrop);
    for _ in 0..PASSES {
        light = light.blurred(1, 0).blurred(0, 1);
    }
    let (width, height) = (image.width(), image.height());
    let mut bytes = image.pixels().to_vec();
    for (i, px) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = (i % width as usize) as f32;
        let y = (i / width as usize) as f32;
        let at = |v: f32| (v + 0.5) / SHRINK as f32 - 0.5;
        let add = light.between(at(x), at(y));
        let mut strongest = 0.0f32;
        for (byte, add) in px.iter_mut().zip(add) {
            let add = add * glow.intensity;
            if add > 0.000_5 {
                *byte = srgb_byte(linear(*byte) + add);
                strongest = strongest.max(add);
            }
        }
        if let Some(alpha) = px.get_mut(3) {
            *alpha = (*alpha).max((strongest.min(1.0) * 255.0) as u8);
        }
    }
    Image::from_rgba(width, height, bytes).unwrap_or(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(value: u8) -> Image {
        let mut bytes = [0, 0, 0, 255].repeat(64 * 64);
        for y in 28..36 {
            for x in 28..36 {
                let i = (y * 64 + x) * 4;
                bytes[i..i + 3].fill(value);
            }
        }
        Image::from_rgba(64, 64, bytes).unwrap()
    }

    const GLOW: Glow = Glow {
        intensity: 1.0,
        threshold: 0.8,
    };

    #[test]
    fn a_bright_square_lights_up_what_is_around_it() {
        let lit = add_glow(square(255), &GLOW, None);
        let near = lit.pixel(40, 32).unwrap()[0];
        let far = lit.pixel(2, 2).unwrap()[0];
        assert!(near > 20, "{near}");
        assert!(far < near, "{far} {near}");
        // The other side looks the same.
        assert!(lit.pixel(23, 32).unwrap()[0].abs_diff(near) < 8);
    }

    #[test]
    fn dim_things_and_no_strength_leave_the_picture_alone() {
        assert_eq!(add_glow(square(128), &GLOW, None), square(128));
        let off = Glow {
            intensity: 0.0,
            ..GLOW
        };
        assert_eq!(add_glow(square(255), &off, None), square(255));
    }

    #[test]
    fn a_pale_backdrop_gives_off_no_light() {
        let white = Image::from_rgba(16, 16, [255; 4].repeat(256)).unwrap();
        let out = add_glow(white.clone(), &GLOW, Some([255; 4]));
        assert_eq!(out, white);
        let mut dark_on_white = [255u8; 4].repeat(256);
        dark_on_white[0..4].copy_from_slice(&[10, 10, 10, 255]);
        let picture = Image::from_rgba(16, 16, dark_on_white).unwrap();
        assert_eq!(add_glow(picture.clone(), &GLOW, Some([255; 4])), picture);
    }
}
