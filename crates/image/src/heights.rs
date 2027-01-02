// SPDX-License-Identifier: MIT
//! Pictures that say how high the ground is: the lighter, the higher.

use crate::{decode, png, ImageError, MAX_DIMENSION};

/// How high each dot of a picture is.
#[derive(Clone, Debug, PartialEq)]
pub struct Heights {
    /// Dots across.
    pub width: u32,
    /// Dots from top to bottom.
    pub height: u32,
    /// From 0 to 1, rows from the top.
    pub values: Vec<f32>,
    /// How far apart two heights that follow each other are: 1/255 in most pictures, and much less
    /// in those with 16 bits.
    pub step: f32,
}

const FINE: f32 = 1.0 / 65_535.0;

/// Reads the heights of a picture of any kind, or of the bare numbers of 16 bits other programs
/// write (`.raw` and `.r16`: a square of them, the smaller byte first). PNG files with 16 bits keep
/// all of theirs.
pub fn decode_heights(bytes: &[u8]) -> Result<Heights, ImageError> {
    if let Some((width, height, greys)) = png::fine_greys(bytes)? {
        return Ok(Heights {
            width,
            height,
            values: greys.iter().map(|v| f32::from(*v) * FINE).collect(),
            step: FINE,
        });
    }
    match decode(bytes) {
        Ok(image) => {
            let dots = image.rgba.as_chunks::<4>().0;
            let light = |[r, g, b, _]: &[u8; 4]| {
                let part = |v: u8, share: f32| f32::from(v) / 255.0 * share;
                part(*r, 0.2126) + part(*g, 0.7152) + part(*b, 0.0722)
            };
            Ok(Heights {
                width: image.width,
                height: image.height,
                values: dots.iter().map(light).collect(),
                step: 1.0 / 255.0,
            })
        }
        Err(why) => bare(bytes).ok_or(why),
    }
}

/// A square of bare numbers of 16 bits.
fn bare(bytes: &[u8]) -> Option<Heights> {
    let (pairs, left) = bytes.as_chunks::<2>();
    let side = pairs.len().isqrt();
    let fits = left.is_empty() && side * side == pairs.len();
    if !fits || side < 17 || side > MAX_DIMENSION as usize {
        return None;
    }
    let values = pairs
        .iter()
        .map(|p| f32::from(u16::from_le_bytes(*p)) * FINE);
    Some(Heights {
        width: side as u32,
        height: side as u32,
        values: values.collect(),
        step: FINE,
    })
}
