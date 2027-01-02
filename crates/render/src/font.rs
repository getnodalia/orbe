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

/// How lines of text are laid out in one picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Block {
    /// Where a line that is not the widest goes: 0 to the left, 0.5 in the middle, 1 to the right.
    pub align: f32,
    /// Pixels more from a line to the next.
    pub gap: f32,
    /// Empty pixels all around.
    pub margin: f32,
}

impl TextBitmap {
    /// The same letters made thicker by `by` pixels on every side.
    pub fn grown(&self, by: f32) -> TextBitmap {
        if !(by > 0.0 && by.is_finite()) {
            return self.clone();
        }
        let (w, h) = (self.width as usize, self.height as usize);
        // How far each dot is from the letters, squared: first along its row, then across rows.
        let mut away: Vec<f32> = self
            .alpha
            .iter()
            .map(|&a| {
                let out = 1.0 - f32::from(a) / 255.0;
                if a == 0 {
                    FAR
                } else {
                    out * out
                }
            })
            .collect();
        let mut line = Vec::new();
        for row in away.chunks_mut(w.max(1)) {
            line.clear();
            line.extend_from_slice(row);
            nearest(&line, |x, d| {
                if let Some(to) = row.get_mut(x) {
                    *to = d;
                }
            });
        }
        for x in 0..w {
            line.clear();
            line.extend((0..h).map(|y| away.get(y * w + x).copied().unwrap_or(FAR)));
            nearest(&line, |y, d| {
                if let Some(to) = away.get_mut(y * w + x) {
                    *to = d;
                }
            });
        }
        let alpha = away.iter().map(|d| {
            let part = (by + 1.0 - d.sqrt()).clamp(0.0, 1.0);
            (part * 255.0 + 0.5) as u8
        });
        TextBitmap {
            alpha: alpha.collect(),
            ..*self
        }
    }
}

/// Farther than any dot of a picture, squared.
const FAR: f32 = 1e12;

/// For each place of a line, the least of `line[i] + (place - i)²`, in a single pass over the
/// parabolas that make it (Felzenszwalb and Huttenlocher, 2012).
fn nearest(line: &[f32], mut each: impl FnMut(usize, f32)) {
    // The parabolas of the lower envelope: where each stands, its height and where it begins.
    let mut low: Vec<(f32, f32, f32)> = Vec::new();
    for (i, &high) in line.iter().enumerate() {
        if high >= FAR {
            continue;
        }
        let at = i as f32;
        let mut from = f32::NEG_INFINITY;
        while let Some(&(other, under, begins)) = low.last() {
            from = ((high + at * at) - (under + other * other)) / (2.0 * (at - other));
            if from > begins {
                break;
            }
            low.pop();
            from = f32::NEG_INFINITY;
        }
        low.push((at, high, from));
    }
    let mut now = 0;
    for i in 0..line.len() {
        let at = i as f32;
        while low.get(now + 1).is_some_and(|(_, _, begins)| *begins <= at) {
            now += 1;
        }
        let d = low.get(now).map_or(FAR, |(stands, high, _)| {
            high + (at - stands) * (at - stands)
        });
        each(i, d);
    }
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
        // An eviction also makes the previously cached letters in this line unknown.
        if known.0.len() > MAX_KNOWN {
            known.0.clear();
        }
        let new: BTreeSet<char> = text.chars().filter(|c| !known.0.contains_key(c)).collect();
        if !new.is_empty() {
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
        let lines: Vec<&str> = text.split('\n').collect();
        self.block(
            &lines,
            px,
            &Block {
                margin: 1.0,
                ..Block::default()
            },
        )
    }

    /// Draws `lines` one under the other with an em of `px` pixels, laid out as `block` says.
    /// `None` as for [`Font::render`].
    pub fn block(&self, lines: &[&str], px: f32, block: &Block) -> Option<TextBitmap> {
        if !px.is_finite() || px <= 0.0 {
            return None;
        }
        let px = px.min(MAX_FONT_PIXELS);
        let gap = if block.gap.is_finite() {
            block.gap
        } else {
            0.0
        };
        let margin = if block.margin.is_finite() {
            block.margin.max(0.0)
        } else {
            0.0
        };
        let font = FontRef::from_index(&self.data, 0).ok()?;
        let size = Size::new(px);
        let loc = LocationRef::default();
        let metrics = font.metrics(size, loc);
        let line_height = (metrics.ascent - metrics.descent + metrics.leading).max(px * 0.5);
        let charmap = font.charmap();
        let glyph_metrics = font.glyph_metrics(size, loc);
        let outlines = font.outline_glyphs();

        // Lay out: the pen position of every glyph, each line from its own left.
        let mut placed: Vec<(skrifa::GlyphId, f32, f32)> = Vec::new();
        let mut ends = Vec::with_capacity(lines.len());
        let mut left = crate::MAX_LABEL_CHARS;
        let pitch = (line_height + gap).max(0.0);
        for (line, text) in lines.iter().enumerate() {
            let mut pen = 0.0f32;
            let first = placed.len();
            for c in text.chars().take(left) {
                let Some(gid) = charmap.map(c) else {
                    continue;
                };
                placed.push((gid, pen, line as f32 * pitch + metrics.ascent));
                pen += glyph_metrics.advance_width(gid).unwrap_or(0.0);
            }
            left = left.saturating_sub(text.chars().count());
            ends.push((first, pen));
        }
        let widest = ends.iter().fold(0.0f32, |all, (_, pen)| all.max(*pen));
        let mut last = placed.len();
        for &(first, pen) in ends.iter().rev() {
            let free = (widest - pen) * block.align;
            for (_, x, _) in placed.get_mut(first..last).unwrap_or(&mut []) {
                *x += free;
            }
            last = first;
        }
        let width = (widest.ceil() + 2.0 * margin).max(1.0);
        let rows = lines.len().max(1) as f32;
        let height = ((rows - 1.0) * pitch + line_height).ceil() + 2.0 * margin;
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
                dx: x + margin,
                dy: baseline + margin,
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
    fn letters_grow_evenly_all_around() {
        let mut alpha = vec![0u8; 11 * 11];
        alpha[5 * 11 + 5] = 255;
        let dot = TextBitmap {
            width: 11,
            height: 11,
            alpha,
        };
        let big = dot.grown(3.0);
        let at = |x: usize, y: usize| big.alpha[y * 11 + x];
        assert_eq!((at(5, 5), at(8, 5), at(5, 2)), (255, 255, 255));
        assert_eq!((at(9, 5), at(8, 8), at(0, 0)), (0, 0, 0));
        assert!(at(7, 8) > 0 && at(7, 8) < 255, "round, with smooth edges");
        assert_eq!(dot.grown(0.0), dot);
        assert_eq!(dot.grown(f32::NAN), dot);
        let none = TextBitmap {
            width: 4,
            height: 2,
            alpha: vec![0; 8],
        };
        assert_eq!(none.grown(2.0), none);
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

        let widths = font.letters("iW").unwrap();
        {
            let mut cache = font.known.lock().unwrap();
            for c in (0x1000..).filter_map(char::from_u32).take(MAX_KNOWN) {
                cache.0.insert(c, 0.5);
            }
            cache.0.remove(&'W');
        }
        assert_eq!(font.letters("iW").unwrap(), widths);
    }
}
