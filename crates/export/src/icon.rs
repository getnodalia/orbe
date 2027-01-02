// SPDX-License-Identifier: MIT
//! A game's icon, from the picture its project names: as the window shows it, and written the way
//! a web page (PNG), a Mac app (`.icns`) and a Windows program (`.ico`, or inside the program
//! itself) keep theirs.

use crate::crc::crc32;
use crate::pack::Pack;
use crate::ExportError;
use orbe_image::Image;
use std::io::Write;

/// Largest picture file read as an icon, in bytes.
const MAX_BYTES: usize = 32 * 1024 * 1024;
/// Largest side kept: what the largest icon of a Mac app takes.
const MAX_SIDE: u32 = 1024;
/// The sides of the icons in a Windows program, in pixels.
pub const WINDOWS_SIDES: [u32; 6] = [16, 24, 32, 48, 64, 256];
/// Orbe's own icon, which a game with none shows.
const ORBE: &[u8] =
    include_bytes!("../../../misc/logo/hicolor/256x256/apps/dev.danielmiguelt.Orbe.png");

/// A square picture: sRGB with straight alpha, rows from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icon {
    side: u32,
    rgba: Vec<u8>,
}

impl Icon {
    /// The icon the game in `pack` names: `Ok(None)` when it names none.
    pub fn of_game(pack: &Pack) -> Result<Option<Icon>, ExportError> {
        let text = pack
            .get(orbe_project::FILE_NAME)
            .or_else(|| pack.get(orbe_project::OLDER_FILE_NAME))
            .and_then(|bytes| std::str::from_utf8(bytes).ok());
        // A project that cannot be read is told where the game is loaded.
        let Some(name) = text
            .and_then(|text| orbe_project::Project::from_text(text).ok())
            .and_then(|project| project.icon)
        else {
            return Ok(None);
        };
        let bytes = pack
            .get(&name)
            .ok_or_else(|| ExportError::new(format!("the icon {name} is not in the game")))?;
        Icon::read(bytes)
            .map(Some)
            .map_err(|e| ExportError::new(format!("the icon {name}: {e}")))
    }

    /// The icon the game in `pack` is shown with: its own, or Orbe's when it names none.
    pub fn shown(pack: &Pack) -> Result<Icon, ExportError> {
        match Icon::of_game(pack)? {
            Some(icon) => Ok(icon),
            None => Icon::read(ORBE),
        }
    }

    /// The icon in a PNG, JPEG, WebP or SVG file. One that is not square is centred in a square,
    /// clear around it.
    pub fn read(bytes: &[u8]) -> Result<Icon, ExportError> {
        if bytes.len() > MAX_BYTES {
            return Err(ExportError::new("the picture is too large for an icon"));
        }
        let image = orbe_image::decode(bytes).map_err(|e| ExportError::new(e.to_string()))?;
        if image.width == 0 || image.height == 0 {
            return Err(ExportError::new("the picture is empty"));
        }
        let side = image.width.max(image.height).min(MAX_SIDE);
        Ok(Icon {
            side,
            rgba: squared(&image, side),
        })
    }

    /// Its side, in pixels.
    pub fn side(&self) -> u32 {
        self.side
    }

    /// Its pixels.
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// The icon with a side of `side` pixels.
    pub fn at(&self, side: u32) -> Icon {
        let side = side.clamp(1, MAX_SIDE);
        if side == self.side {
            return self.clone();
        }
        let image = Image {
            width: self.side,
            height: self.side,
            rgba: self.rgba.clone(),
        };
        Icon {
            side,
            rgba: squared(&image, side),
        }
    }

    /// The icon as a PNG file.
    pub fn png(&self) -> Result<Vec<u8>, ExportError> {
        let failed = |e: std::io::Error| ExportError::new(e.to_string());
        let row = self.side as usize * 4;
        let mut packed =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        for line in self.rgba.chunks_exact(row) {
            // Each row as it is: no filter.
            packed.write_all(&[0]).map_err(failed)?;
            packed.write_all(line).map_err(failed)?;
        }
        let packed = packed.finish().map_err(failed)?;
        let mut head = Vec::with_capacity(13);
        head.extend_from_slice(&self.side.to_be_bytes());
        head.extend_from_slice(&self.side.to_be_bytes());
        // Eight bits for each of red, green, blue and alpha, not interlaced.
        head.extend_from_slice(&[8, 6, 0, 0, 0]);
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        for (kind, data) in [(b"IHDR", &head[..]), (b"IDAT", &packed), (b"IEND", &[])] {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let mut chunk = kind.to_vec();
            chunk.extend_from_slice(data);
            out.extend_from_slice(&chunk);
            out.extend_from_slice(&crc32(&chunk).to_be_bytes());
        }
        Ok(out)
    }

    /// The icon of a Mac app, with every size the system asks for.
    pub fn icns(&self) -> Result<Vec<u8>, ExportError> {
        // The kinds that hold a PNG: 16 and 32 points at twice their size, then 128, 256 and 512
        // points, plain and at twice their size.
        const KINDS: [(&[u8; 4], u32); 8] = [
            (b"ic11", 32),
            (b"ic12", 64),
            (b"ic07", 128),
            (b"ic13", 256),
            (b"ic08", 256),
            (b"ic14", 512),
            (b"ic09", 512),
            (b"ic10", 1024),
        ];
        let mut body = Vec::new();
        for (kind, side) in KINDS {
            let png = self.at(side).png()?;
            body.extend_from_slice(kind);
            body.extend_from_slice(&(png.len() as u32 + 8).to_be_bytes());
            body.extend_from_slice(&png);
        }
        let mut out = b"icns".to_vec();
        out.extend_from_slice(&(body.len() as u32 + 8).to_be_bytes());
        out.extend_from_slice(&body);
        Ok(out)
    }

    /// The icon as Windows keeps one in a program: a bitmap from the bottom row up, blue first,
    /// and a mask of what is clear.
    pub(crate) fn bitmap(&self) -> Vec<u8> {
        let side = self.side as usize;
        let mut out = Vec::with_capacity(bitmap_len(self.side));
        for v in [40, self.side, self.side * 2] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        // One plane of 32 bits, not compressed; the rest of the header stays at nothing.
        out.extend_from_slice(&[1, 0, 32, 0]);
        out.extend_from_slice(&[0; 24]);
        let mut mask = Vec::new();
        for line in self.rgba.chunks_exact(side * 4).rev() {
            let mut bits = vec![0u8; side.div_ceil(32) * 4];
            for (x, pixel) in line.as_chunks::<4>().0.iter().enumerate() {
                let [r, g, b, a] = *pixel;
                out.extend_from_slice(&[b, g, r, a]);
                if let (0, Some(byte)) = (a, bits.get_mut(x / 8)) {
                    *byte |= 0x80 >> (x % 8);
                }
            }
            mask.extend_from_slice(&bits);
        }
        out.extend_from_slice(&mask);
        out
    }

    /// The icon as an `.ico` file with a bitmap of each of [`WINDOWS_SIDES`]. The player for
    /// Windows is built with one, so that a game's can take its place.
    pub fn ico(&self) -> Vec<u8> {
        let mut out = vec![0, 0, 1, 0, WINDOWS_SIDES.len() as u8, 0];
        let mut at = 6 + 16 * WINDOWS_SIDES.len();
        let mut bitmaps = Vec::new();
        for side in WINDOWS_SIDES {
            let bitmap = self.at(side).bitmap();
            // A side of 256 is written as nothing.
            let short = u8::try_from(side).unwrap_or(0);
            out.extend_from_slice(&[short, short, 0, 0, 1, 0, 32, 0]);
            out.extend_from_slice(&(bitmap.len() as u32).to_le_bytes());
            out.extend_from_slice(&(at as u32).to_le_bytes());
            at += bitmap.len();
            bitmaps.extend_from_slice(&bitmap);
        }
        out.extend_from_slice(&bitmaps);
        out
    }
}

/// How long [`Icon::bitmap`] is for an icon of `side` pixels: its header, its pixels and its mask,
/// whose rows are whole groups of 32 bits.
pub(crate) fn bitmap_len(side: u32) -> usize {
    let side = side as usize;
    40 + side * side * 4 + side.div_ceil(32) * 4 * side
}

/// `image` centred in a clear square of `side` pixels, as large as it fits.
fn squared(image: &Image, side: u32) -> Vec<u8> {
    let longest = image.width.max(image.height);
    // Which part of the image, in its pixels, each column and row of the square shows.
    let spans = |of: u32| -> Vec<Vec<(usize, f32)>> {
        let scale = f64::from(longest) / f64::from(side);
        let before = f64::from(longest - of) / 2.0;
        (0..side)
            .map(|i| span(f64::from(i) * scale - before, scale, of))
            .collect()
    };
    let (columns, rows) = (spans(image.width), spans(image.height));
    let width = image.width as usize;
    let mut out = Vec::with_capacity(side as usize * side as usize * 4);
    for row in &rows {
        for column in &columns {
            // Colours weigh by how solid they are, so what is clear does not tint the edges.
            let mut sum = [0f32; 4];
            for &(y, down) in row {
                for &(x, across) in column {
                    let at = (y * width + x) * 4;
                    if let Some(&[r, g, b, a]) = image.rgba.get(at..at + 4) {
                        let share = down * across * f32::from(a) / 255.0;
                        for (total, v) in sum.iter_mut().zip([r, g, b]) {
                            *total += f32::from(v) * share;
                        }
                        sum[3] += share;
                    }
                }
            }
            let [r, g, b, a] = sum;
            if a <= 0.0 {
                out.extend_from_slice(&[0; 4]);
                continue;
            }
            for v in [r / a, g / a, b / a, a * 255.0] {
                out.push(v.round().clamp(0.0, 255.0) as u8);
            }
        }
    }
    out
}

/// The pixels, out of `count`, that a pixel of the result covers from `from` on, each with its
/// share. When the image grows, the two around its middle instead, so that it stays smooth.
fn span(from: f64, scale: f64, count: u32) -> Vec<(usize, f32)> {
    let last = i64::from(count) - 1;
    if scale < 1.0 {
        let middle = from + scale / 2.0;
        if middle < 0.0 || middle > f64::from(count) {
            return Vec::new();
        }
        let low = (middle - 0.5).floor();
        let part = (middle - 0.5 - low) as f32;
        let kept = |i: f64| (i as i64).clamp(0, last) as usize;
        return vec![(kept(low), 1.0 - part), (kept(low + 1.0), part)];
    }
    let to = from + scale;
    let (first, end) = (from.floor() as i64, to.ceil() as i64);
    (first.max(0)..end.min(last + 1))
        .map(|i| {
            let covered = to.min(i as f64 + 1.0) - from.max(i as f64);
            (i as usize, (covered.max(0.0) / scale) as f32)
        })
        .collect()
}

/// A PNG of `side` pixels a side, for the tests of what carries icons.
#[cfg(test)]
pub(crate) fn tests_png(side: u32) -> Vec<u8> {
    let rgba = (0..side * side)
        .flat_map(|i| [side as u8, i as u8, (i / side) as u8, 255])
        .collect();
    Icon { side, rgba }.png().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(width: u32, height: u32, pixel: [u8; 4]) -> Image {
        Image {
            width,
            height,
            rgba: pixel.repeat((width * height) as usize),
        }
    }

    #[test]
    fn orbes_icon_reads_and_a_game_that_names_none_shows_it() {
        let mut pack = Pack::new();
        pack.insert("project.orb", b"orbe_project 1\n".to_vec())
            .unwrap();
        assert_eq!(Icon::of_game(&pack).unwrap(), None);
        assert_eq!(Icon::shown(&pack).unwrap().side(), 256);
    }

    #[test]
    fn a_game_names_its_icon_and_a_missing_or_damaged_one_is_told() {
        let mut pack = Pack::new();
        pack.insert(
            "project.orb",
            b"orbe_project 1\nicon = \"res://art/icon.png\"\n".to_vec(),
        )
        .unwrap();
        let missing = Icon::of_game(&pack).unwrap_err().to_string();
        assert!(missing.contains("res://art/icon.png"), "{missing}");
        let icon = Icon {
            side: 2,
            rgba: [10, 200, 30, 255].repeat(4),
        };
        let mut damaged = pack.clone();
        damaged
            .insert("res://art/icon.png", b"not a picture".to_vec())
            .unwrap();
        assert!(Icon::shown(&damaged).is_err());
        pack.insert("res://art/icon.png", icon.png().unwrap())
            .unwrap();
        assert_eq!(Icon::of_game(&pack).unwrap(), Some(icon));
    }

    #[test]
    fn a_picture_that_is_not_square_is_centred_and_keeps_its_colour() {
        let red = [200, 0, 0, 255];
        for side in [4, 8, 3] {
            let icon = squared(&flat(8, 4, red), side);
            assert_eq!(icon.len(), (side * side * 4) as usize);
            let at = |x: u32, y: u32| {
                let i = ((y * side + x) * 4) as usize;
                &icon[i..i + 4]
            };
            assert_eq!(at(0, 0)[3], if side == 3 { 64 } else { 0 }, "{side}");
            assert_eq!(at(side / 2, side / 2), red, "{side}");
            // Half clear at an edge is still red, not dark.
            assert!(icon.chunks(4).all(|p| p[3] == 0 || p[0] == 200), "{side}");
        }
        let grown = squared(&flat(2, 1, red), 16);
        assert_eq!(grown.chunks(4).filter(|p| p[3] == 255).count(), 16 * 8);
    }

    #[test]
    fn a_png_reads_back_as_it_was() {
        let icon = Icon {
            side: 5,
            rgba: (0..100).collect(),
        };
        assert_eq!(Icon::read(&icon.png().unwrap()).unwrap(), icon);
    }

    #[test]
    fn a_mac_icon_holds_each_size() {
        let icns = Icon::read(ORBE).unwrap().icns().unwrap();
        assert_eq!(&icns[4..8], (icns.len() as u32).to_be_bytes());
        let (mut at, mut sides) = (8, Vec::new());
        while at < icns.len() {
            let len = u32::from_be_bytes(icns[at + 4..at + 8].try_into().unwrap()) as usize;
            sides.push(Icon::read(&icns[at + 8..at + len]).unwrap().side());
            at += len;
        }
        assert_eq!(sides, [32, 64, 128, 256, 256, 512, 512, 1024]);
    }

    #[test]
    fn a_windows_icon_is_made_of_bitmaps_of_known_lengths() {
        let ico = Icon::read(ORBE).unwrap().ico();
        let word = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().unwrap());
        for (i, side) in WINDOWS_SIDES.into_iter().enumerate() {
            let entry = 6 + 16 * i;
            let (len, at) = (word(entry + 8) as usize, word(entry + 12) as usize);
            assert_eq!(len, bitmap_len(side));
            assert_eq!([word(at), word(at + 4), word(at + 8)], [40, side, side * 2]);
            assert!(at + len <= ico.len());
        }
        // The bottom row comes first, blue before red, and what is clear is in the mask.
        let mut rgba = vec![0; 16];
        rgba[8..12].copy_from_slice(&[1, 2, 3, 255]);
        let bitmap = Icon { side: 2, rgba }.bitmap();
        assert_eq!(bitmap.len(), bitmap_len(2));
        assert_eq!(&bitmap[40..44], [3, 2, 1, 255]);
        assert_eq!(&bitmap[56..], [0x40, 0, 0, 0, 0xC0, 0, 0, 0]);
    }
}
