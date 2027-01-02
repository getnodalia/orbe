// SPDX-License-Identifier: MIT
//! Orbe's own image decoding: PNG (all colour types and bit depths, not interlaced), through a
//! built-in inflate, JPEG (baseline and progressive) and
//! SVG drawings (see [`decode_svg`]) and, through the `image-webp` crate, WebP. Every input is hostile: sizes are capped
//! before anything is allocated, checksums are verified where the format has them, and nothing
//! panics.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

mod heights;
mod inflate;
mod jpeg;
mod png;
mod svg;
mod svg_shape;
mod webp;
mod xml;

pub use heights::{decode_heights, Heights};
pub use inflate::{inflate, zlib_decompress};
pub use jpeg::decode_jpeg;
pub use png::decode_png;
pub use svg::decode_svg;
pub use webp::decode_webp;

/// Decodes a PNG, JPEG, WebP or SVG file, told apart by how it starts.
pub fn decode(bytes: &[u8]) -> Result<Image, ImageError> {
    if bytes.starts_with(&[0xff, 0xd8]) {
        decode_jpeg(bytes)
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        decode_webp(bytes)
    } else if svg::looks_like(bytes) {
        decode_svg(bytes)
    } else {
        decode_png(bytes)
    }
}

/// Largest width or height accepted.
pub const MAX_DIMENSION: u32 = 16_384;
/// Most pixels accepted.
pub const MAX_PIXELS: u64 = 64 * 1024 * 1024;

/// A decoded image: 8-bit sRGB RGBA with straight alpha, rows from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

/// Why an image could not be decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageError {
    /// The data ends before the image does.
    Truncated,
    /// The data is not what its format says, with the reason.
    Corrupt(&'static str),
    /// A valid feature this decoder does not handle yet.
    Unsupported(&'static str),
    /// The image or its data exceed the size limits.
    TooLarge,
}

impl std::fmt::Display for ImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImageError::Truncated => write!(f, "the image data is cut short"),
            ImageError::Corrupt(why) => write!(f, "the image data is corrupt: {why}"),
            ImageError::Unsupported(what) => write!(f, "not supported yet: {what}"),
            ImageError::TooLarge => write!(f, "the image is too large"),
        }
    }
}

impl std::error::Error for ImageError {}

#[cfg(test)]
mod tests;
