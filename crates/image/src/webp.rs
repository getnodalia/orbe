// SPDX-License-Identifier: MIT
//! WebP, lossy and lossless, through the `image-webp` crate. Of an animation, the first picture.

use crate::{Image, ImageError, MAX_DIMENSION, MAX_PIXELS};
use image_webp::{DecodingError, WebPDecoder};
use std::io::Cursor;

fn error(e: DecodingError) -> ImageError {
    match e {
        DecodingError::IoError(_) => ImageError::Truncated,
        DecodingError::UnsupportedFeature(_) => ImageError::Unsupported("this kind of WebP"),
        DecodingError::ImageTooLarge | DecodingError::MemoryLimitExceeded => ImageError::TooLarge,
        _ => ImageError::Corrupt("not a WebP picture"),
    }
}

/// Decodes a WebP file.
pub fn decode_webp(bytes: &[u8]) -> Result<Image, ImageError> {
    let mut decoder = WebPDecoder::new(Cursor::new(bytes)).map_err(error)?;
    decoder.set_memory_limit(MAX_PIXELS as usize * 4);
    let (width, height) = decoder.dimensions();
    let pixels = u64::from(width) * u64::from(height);
    if width > MAX_DIMENSION || height > MAX_DIMENSION || pixels > MAX_PIXELS {
        return Err(ImageError::TooLarge);
    }
    let size = decoder.output_buffer_size().ok_or(ImageError::TooLarge)?;
    let mut data = vec![0; size];
    decoder.read_image(&mut data).map_err(error)?;
    let rgba = if decoder.has_alpha() {
        data
    } else {
        let mut out = Vec::with_capacity(data.len() / 3 * 4);
        for p in data.as_chunks::<3>().0 {
            out.extend_from_slice(p);
            out.push(255);
        }
        out
    };
    Ok(Image {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4x2 of one colour, lossless, written by libwebp.
    const LOSSLESS: [u8; 38] = [
        82, 73, 70, 70, 30, 0, 0, 0, 87, 69, 66, 80, 86, 80, 56, 76, 17, 0, 0, 0, 47, 3, 64, 0, 0,
        7, 80, 143, 34, 23, 165, 255, 129, 136, 232, 127, 0, 0,
    ];
    /// 3x3 half see-through, lossy with alpha, written by libwebp.
    const LOSSY: [u8; 110] = [
        82, 73, 70, 70, 102, 0, 0, 0, 87, 69, 66, 80, 86, 80, 56, 88, 10, 0, 0, 0, 16, 0, 0, 0, 2,
        0, 0, 2, 0, 0, 65, 76, 80, 72, 10, 0, 0, 0, 1, 7, 80, 192, 136, 8, 68, 68, 255, 3, 86, 80,
        56, 32, 54, 0, 0, 0, 80, 2, 0, 157, 1, 42, 3, 0, 3, 0, 0, 0, 0, 37, 160, 2, 116, 186, 1,
        248, 1, 250, 1, 252, 0, 7, 144, 0, 254, 237, 206, 223, 255, 164, 180, 87, 128, 70, 63, 253,
        37, 175, 255, 237, 133, 225, 187, 78, 147, 255, 246, 184, 64, 0,
    ];

    #[test]
    fn both_kinds_of_webp_are_read() {
        let image = crate::decode(&LOSSLESS).unwrap();
        assert_eq!((image.width, image.height), (4, 2));
        assert_eq!(image.rgba.len(), 32);
        assert_eq!(image.rgba[..4], [200, 30, 40, 255]);
        let image = crate::decode(&LOSSY).unwrap();
        assert_eq!((image.width, image.height), (3, 3));
        let p = &image.rgba[..4];
        let near = |a: u8, b: u8| a.abs_diff(b) <= 8;
        assert!(near(p[0], 10) && near(p[1], 200) && near(p[2], 40) && near(p[3], 128));
    }

    #[test]
    fn a_cut_or_damaged_file_is_an_error() {
        for n in 0..LOSSY.len() {
            let _ = decode_webp(&LOSSY[..n]);
        }
        assert!(decode_webp(&LOSSY[..30]).is_err());
    }
}
