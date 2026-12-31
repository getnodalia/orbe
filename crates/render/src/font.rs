// SPDX-License-Identifier: MIT
//! Real fonts: TrueType and OpenType files turned into anti-aliased coverage bitmaps.
//!
//! The outlines come from `skrifa`; the filling is a small exact-area scanline accumulator
//! written for Orbe, so every glyph edge gets smooth partial coverage. Layout is plain: glyph
//! advances, the font's own line height, no kerning, ligatures or right-to-left text.

use crate::raster::{RenderError, MAX_DIMENSION, MAX_PIXELS};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

/// Largest font file that is accepted, in bytes.
pub const MAX_FONT_BYTES: usize = 64 * 1024 * 1024;

/// Largest em size a text is drawn at, in pixels.
pub const MAX_FONT_PIXELS: f32 = 1024.0;

/// A font file that has been checked to be a usable font.
#[derive(Clone, Debug)]
pub struct Font {
    data: Arc<Vec<u8>>,
    /// The letters measured so far and how tall a line is, for letters of size 1.
    known: Arc<Mutex<(HashMap<char, f32>, f32)>>,
}

/// Most letters a font remembers the width of.
const MAX_KNOWN: usize = 20_000;

/// Coverage of a block of text: one byte per pixel, rows from the top, `255` fully covered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextBitmap {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height` coverage bytes.
    pub alpha: Vec<u8>,
}

impl Font {
    /// Checks that `bytes` hold a font with outlines and keeps them.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Font, RenderError> {
        if bytes.len() > MAX_FONT_BYTES {
            return Err(RenderError::TooLarge);
        }
        let font =
            FontRef::from_index(&bytes, 0).map_err(|_| RenderError::Undecodable("not a font"))?;
        if font.outline_glyphs().iter().next().is_none() {
            return Err(RenderError::Undecodable("the font has no outlines"));
        }
        Ok(Font {
            data: Arc::new(bytes),
            known: Arc::default(),
        })
    }

    /// How far the pen moves after each of `text`'s characters and how tall a line is, for letters
    /// of size 1. What was measured once is remembered.
    pub(crate) fn letters(&self, text: &str) -> Option<(Vec<f32>, f32)> {
        const AT: f32 = 1000.0;
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let new: BTreeSet<char> = text.chars().filter(|c| !known.0.contains_key(c)).collect();
        if !new.is_empty() || known.1 == 0.0 {
            if known.0.len() > MAX_KNOWN {
                known.0.clear();
            }
            let new: Vec<char> = new.into_iter().collect();
            for some in new.chunks(crate::MAX_LABEL_CHARS) {
                let some: String = some.iter().collect();
                let (widths, line) = self.metrics(&some, AT)?;
                known.0.extend(widths.into_iter().map(|(c, w)| (c, w / AT)));
                known.1 = line / AT;
            }
        }
        if known.1 == 0.0 {
            known.1 = self.metrics("", AT)?.1 / AT;
        }
        let all = &known.0;
        let widths = text.chars().map(|c| all.get(&c).copied().unwrap_or(0.75));
        Some((widths.collect(), known.1))
    }

    /// How far the pen moves after each of `text`'s characters and from line to line, at `px`
    /// pixels per em.
    pub fn metrics(&self, text: &str, px: f32) -> Option<(Vec<(char, f32)>, f32)> {
        if !px.is_finite() || px <= 0.0 {
            return None;
        }
        let px = px.min(MAX_FONT_PIXELS);
        let font = FontRef::from_index(&self.data, 0).ok()?;
        let size = Size::new(px);
        let loc = LocationRef::default();
        let line = font.metrics(size, loc);
        let line_height = (line.ascent - line.descent + line.leading).max(px * 0.5);
        let charmap = font.charmap();
        let glyph_metrics = font.glyph_metrics(size, loc);
        let advances = text
            .chars()
            .take(crate::MAX_LABEL_CHARS)
            .map(|c| {
                let w = charmap
                    .map(c)
                    .and_then(|gid| glyph_metrics.advance_width(gid))
                    .unwrap_or(0.0);
                (c, w)
            })
            .collect();
        Some((advances, line_height))
    }

    /// Draws `text` with an em of `px` pixels. A newline starts a new line; a character the font
    /// lacks is skipped. `None` when there is nothing to draw or the result would be too large.
    pub fn render(&self, text: &str, px: f32) -> Option<TextBitmap> {
        if !px.is_finite() || px <= 0.0 {
            return None;
        }
        let px = px.min(MAX_FONT_PIXELS);
        let font = FontRef::from_index(&self.data, 0).ok()?;
        let size = Size::new(px);
        let loc = LocationRef::default();
        let metrics = font.metrics(size, loc);
        let line_height = (metrics.ascent - metrics.descent + metrics.leading).max(px * 0.5);
        let charmap = font.charmap();
        let glyph_metrics = font.glyph_metrics(size, loc);
        let outlines = font.outline_glyphs();

        // Lay out: the pen position of every glyph.
        let mut placed: Vec<(skrifa::GlyphId, f32, f32)> = Vec::new();
        let (mut pen_x, mut line) = (0.0f32, 0usize);
        let mut widest = 0.0f32;
        for c in text.chars().take(crate::MAX_LABEL_CHARS) {
            if c == '\n' {
                widest = widest.max(pen_x);
                pen_x = 0.0;
                line += 1;
                continue;
            }
            let Some(gid) = charmap.map(c) else {
                continue;
            };
            placed.push((gid, pen_x, line as f32 * line_height + metrics.ascent));
            pen_x += glyph_metrics.advance_width(gid).unwrap_or(0.0);
        }
        widest = widest.max(pen_x);
        let width = (widest.ceil() + 2.0).max(1.0);
        let height = ((line + 1) as f32 * line_height).ceil() + 2.0;
        if width > MAX_DIMENSION as f32
            || height > MAX_DIMENSION as f32
            || width * height > MAX_PIXELS as f32
            || placed.is_empty()
        {
            return None;
        }
        let (w, h) = (width as usize, height as usize);
        let mut acc = Accumulator::new(w, h);
        for (gid, x, baseline) in placed {
            let Some(glyph) = outlines.get(gid) else {
                continue;
            };
            let mut pen = Flatten {
                acc: &mut acc,
                // One pixel of margin so antialiasing at the left edge is kept.
                dx: x + 1.0,
                dy: baseline + 1.0,
                start: (0.0, 0.0),
                at: (0.0, 0.0),
            };
            let _ = glyph.draw(DrawSettings::unhinted(size, loc), &mut pen);
        }
        Some(TextBitmap {
            width: w as u32,
            height: h as u32,
            alpha: acc.coverage(),
        })
    }
}

/// Signed-area accumulation buffer: each edge adds the area it covers to the cells it crosses,
/// and a running sum along a row turns that into coverage.
struct Accumulator {
    w: usize,
    h: usize,
    cells: Vec<f32>,
}

impl Accumulator {
    fn new(w: usize, h: usize) -> Accumulator {
        Accumulator {
            w,
            h,
            cells: vec![0.0; (w + 2) * h],
        }
    }

    fn add(&mut self, row: usize, x: usize, v: f32) {
        let stride = self.w + 2;
        if let Some(c) = self.cells.get_mut(row * stride + x.min(self.w + 1)) {
            *c += v;
        }
    }

    /// Adds the edge from `a` to `b` (pixel coordinates, `y` down).
    fn line(&mut self, a: (f32, f32), b: (f32, f32)) {
        if !(a.0.is_finite() && a.1.is_finite() && b.0.is_finite() && b.1.is_finite()) || a.1 == b.1
        {
            return;
        }
        let (dir, p0, p1) = if a.1 < b.1 { (1.0, a, b) } else { (-1.0, b, a) };
        let h = self.h as f32;
        if p1.1 <= 0.0 || p0.1 >= h {
            return;
        }
        let dxdy = (p1.0 - p0.0) / (p1.1 - p0.1);
        let mut x = p0.0;
        let mut y_start = p0.1;
        if y_start < 0.0 {
            x -= y_start * dxdy;
            y_start = 0.0;
        }
        let y_end = p1.1.min(h);
        let wf = self.w as f32;
        let mut y = y_start.floor() as usize;
        while (y as f32) < y_end {
            let dy = ((y + 1) as f32).min(y_end) - (y as f32).max(y_start);
            let xnext = x + dxdy * dy;
            let d = dy * dir;
            let (x0, x1) = if x < xnext { (x, xnext) } else { (xnext, x) };
            let (x0, x1) = (x0.clamp(0.0, wf), x1.clamp(0.0, wf));
            let x0floor = x0.floor();
            let x0i = x0floor as usize;
            let x1ceil = x1.ceil();
            let x1i = x1ceil as usize;
            if x1i <= x0i + 1 {
                let xmf = 0.5 * (x0 + x1) - x0floor;
                self.add(y, x0i, d - d * xmf);
                self.add(y, x0i + 1, d * xmf);
            } else {
                let s = 1.0 / (x1 - x0);
                let x0f = x0 - x0floor;
                let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
                let x1f = x1 - x1ceil + 1.0;
                let am = 0.5 * s * x1f * x1f;
                self.add(y, x0i, d * a0);
                if x1i == x0i + 2 {
                    self.add(y, x0i + 1, d * (1.0 - a0 - am));
                } else {
                    let a1 = s * (1.5 - x0f);
                    self.add(y, x0i + 1, d * (a1 - a0));
                    for xi in x0i + 2..x1i - 1 {
                        self.add(y, xi, d * s);
                    }
                    let a2 = a1 + (x1i - x0i - 3) as f32 * s;
                    self.add(y, x1i - 1, d * (1.0 - a2 - am));
                }
                self.add(y, x1i, d * am);
            }
            x = xnext;
            y += 1;
        }
    }

    /// The coverage bytes.
    fn coverage(&self) -> Vec<u8> {
        let stride = self.w + 2;
        let mut out = Vec::with_capacity(self.w * self.h);
        for row in self.cells.chunks(stride) {
            let mut sum = 0.0f32;
            for v in row.iter().take(self.w) {
                sum += v;
                out.push((sum.abs().min(1.0) * 255.0 + 0.5) as u8);
            }
        }
        out
    }
}

/// Receives a glyph outline (font units already scaled to pixels, `y` up), flattens the curves
/// and feeds the edges to the accumulator with `y` down.
struct Flatten<'a> {
    acc: &'a mut Accumulator,
    dx: f32,
    dy: f32,
    start: (f32, f32),
    at: (f32, f32),
}

impl Flatten<'_> {
    fn map(&self, x: f32, y: f32) -> (f32, f32) {
        (self.dx + x, self.dy - y)
    }

    fn edge_to(&mut self, p: (f32, f32)) {
        self.acc.line(self.at, p);
        self.at = p;
    }
}

/// Segments a curve of about `span` pixels is cut into.
fn steps(span: f32) -> usize {
    (span.max(0.0).sqrt().ceil() as usize).clamp(2, 24)
}

impl OutlinePen for Flatten<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        // A contour left open is closed before the next one starts.
        self.edge_to(self.start);
        self.start = self.map(x, y);
        self.at = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.map(x, y);
        self.edge_to(p);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (p0, p1, p2) = (self.at, self.map(cx, cy), self.map(x, y));
        let n = steps((p2.0 - p0.0).abs() + (p2.1 - p0.1).abs());
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            self.edge_to((
                u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0,
                u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1,
            ));
        }
    }

    fn curve_to(&mut self, c0x: f32, c0y: f32, c1x: f32, c1y: f32, x: f32, y: f32) {
        let (p0, p1, p2, p3) = (
            self.at,
            self.map(c0x, c0y),
            self.map(c1x, c1y),
            self.map(x, y),
        );
        let n = steps((p3.0 - p0.0).abs() + (p3.1 - p0.1).abs());
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            self.edge_to((
                u * u * u * p0.0
                    + 3.0 * u * u * t * p1.0
                    + 3.0 * u * t * t * p2.0
                    + t * t * t * p3.0,
                u * u * u * p0.1
                    + 3.0 * u * u * t * p1.1
                    + 3.0 * u * t * t * p2.1
                    + t * t * t * p3.1,
            ));
        }
    }

    fn close(&mut self) {
        self.edge_to(self.start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_covers_exactly_its_pixels() {
        let mut acc = Accumulator::new(6, 6);
        // A square from (1,1) to (4,4), wound one way.
        for (a, b) in [
            ((1.0, 1.0), (4.0, 1.0)),
            ((4.0, 1.0), (4.0, 4.0)),
            ((4.0, 4.0), (1.0, 4.0)),
            ((1.0, 4.0), (1.0, 1.0)),
        ] {
            acc.line(a, b);
        }
        let cov = acc.coverage();
        for y in 0..6usize {
            for x in 0..6usize {
                let inside = (1..4).contains(&x) && (1..4).contains(&y);
                assert_eq!(cov[y * 6 + x], if inside { 255 } else { 0 }, "({x},{y})");
            }
        }
    }

    #[test]
    fn a_half_covered_pixel_gets_half_coverage() {
        let mut acc = Accumulator::new(4, 4);
        for (a, b) in [
            ((1.5, 1.0), (3.0, 1.0)),
            ((3.0, 1.0), (3.0, 2.0)),
            ((3.0, 2.0), (1.5, 2.0)),
            ((1.5, 2.0), (1.5, 1.0)),
        ] {
            acc.line(a, b);
        }
        let cov = acc.coverage();
        assert_eq!(cov[4 + 1], 128);
        assert_eq!(cov[4 + 2], 255);
    }

    #[test]
    fn hostile_edges_do_not_panic() {
        let mut acc = Accumulator::new(4, 4);
        acc.line((f32::NAN, 0.0), (1.0, 1.0));
        acc.line((-1e9, -1e9), (1e9, 1e9));
        acc.line((0.0, 1e12), (3.0, -1e12));
        acc.line((100.0, 1.0), (-100.0, 3.0));
        let _ = acc.coverage();
    }

    #[test]
    fn bytes_that_are_not_a_font_are_refused() {
        assert!(Font::from_bytes(Vec::new()).is_err());
        assert!(Font::from_bytes(vec![0u8; 4096]).is_err());
        assert!(Font::from_bytes(b"OTTO not really".to_vec()).is_err());
    }

    /// With `ORBE_TEST_FONT` set to a font file, real text is drawn with smooth edges.
    #[test]
    fn a_real_font_draws_antialiased_text() {
        let Ok(path) = std::env::var("ORBE_TEST_FONT") else {
            return;
        };
        let font = Font::from_bytes(std::fs::read(path).unwrap()).unwrap();
        let bmp = font.render("Hola\nÑu", 32.0).unwrap();
        assert!(bmp.width > 40 && bmp.height > 60);
        assert!(bmp.alpha.contains(&255));
        assert!(bmp.alpha.iter().any(|a| *a > 0 && *a < 255));
        assert!(font.render("", 32.0).is_none());
        assert!(font.render("x", f32::NAN).is_none());
        assert!(font.render("x", -1.0).is_none());
    }
}
