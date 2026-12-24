// SPDX-License-Identifier: MIT
//! JPEG (ITU-T T.81 / ISO/IEC 10918-1) with Huffman coding and 8-bit samples: baseline, extended
//! and progressive frames, grey or three components with any sampling factors, restart markers.
//! Arithmetic coding, lossless and four-component (CMYK) files are refused, and the orientation
//! of Exif is not applied.
//!
//! Every scan is read into the coefficients of its blocks, so progressive and sequential files
//! share one path; the picture is made of them at the end.

use crate::{Image, ImageError, MAX_DIMENSION, MAX_PIXELS};

/// Most scans a progressive file may have.
const MAX_SCANS: u32 = 256;

/// Where each coefficient, in the order it is coded, goes in its block.
#[rustfmt::skip]
const ZIGZAG: [usize; 64] = [
     0,  1,  8, 16,  9,  2,  3, 10, 17, 24, 32, 25, 18, 11,  4,  5,
    12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13,  6,  7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

fn corrupt(why: &'static str) -> ImageError {
    ImageError::Corrupt(why)
}

/// A canonical Huffman table: for each length, the codes of it and where their values start.
#[derive(Clone)]
struct Huffman {
    first: [i32; 17],
    last: [i32; 17],
    start: [i32; 17],
    values: Vec<u8>,
}

impl Huffman {
    fn new(counts: &[u8], values: Vec<u8>) -> Huffman {
        let mut table = Huffman {
            first: [0; 17],
            last: [-1; 17],
            start: [0; 17],
            values,
        };
        let (mut code, mut index) = (0i32, 0i32);
        let rows = table
            .first
            .iter_mut()
            .zip(&mut table.last)
            .zip(&mut table.start);
        for (((first, last), start), &count) in rows.skip(1).zip(counts) {
            *first = code;
            *start = index;
            code += i32::from(count);
            index += i32::from(count);
            *last = code - 1;
            code <<= 1;
        }
        table
    }
}

/// The entropy-coded bits of a scan.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    held: u32,
    count: u32,
    /// Bytes made up after the data ran out.
    missing: u32,
}

impl Bits<'_> {
    fn bit(&mut self) -> u32 {
        if self.count == 0 {
            let byte = match (self.data.get(self.at), self.data.get(self.at + 1)) {
                // A stuffed zero follows every 0xFF that is data.
                (Some(0xff), Some(0x00)) => {
                    self.at += 2;
                    0xff
                }
                // A marker ends the data; it is left to be read.
                (Some(0xff), _) | (None, _) => {
                    self.missing = self.missing.saturating_add(1);
                    0
                }
                (Some(&b), _) => {
                    self.at += 1;
                    b
                }
            };
            self.held = u32::from(byte);
            self.count = 8;
        }
        self.count -= 1;
        (self.held >> self.count) & 1
    }

    fn take(&mut self, n: u32) -> i32 {
        (0..n.min(16)).fold(0, |v, _| (v << 1) | self.bit() as i32)
    }

    /// A number of `n` bits, negative when its first bit is zero.
    fn signed(&mut self, n: u32) -> i32 {
        // Sizes past 16 bits only come from damaged tables.
        let n = n.min(16);
        let v = self.take(n);
        if n > 0 && v < 1 << (n - 1) {
            v - (1 << n) + 1
        } else {
            v
        }
    }

    fn decode(&mut self, table: &Huffman) -> Result<u8, ImageError> {
        let mut code = 0i32;
        for length in 1..=16 {
            code = (code << 1) | self.bit() as i32;
            let (Some(&first), Some(&last), Some(&start)) = (
                table.first.get(length),
                table.last.get(length),
                table.start.get(length),
            ) else {
                break;
            };
            if code <= last {
                return usize::try_from(start + code - first)
                    .ok()
                    .and_then(|i| table.values.get(i).copied())
                    .ok_or_else(|| corrupt("bad Huffman code"));
            }
        }
        Err(corrupt("bad Huffman code"))
    }

    /// Goes past the restart marker that is due.
    fn restart(&mut self) -> Result<(), ImageError> {
        self.count = 0;
        while self.data.get(self.at..self.at + 2) == Some(&[0xff, 0xff]) {
            self.at += 1;
        }
        match self.data.get(self.at..self.at + 2) {
            Some(&[0xff, 0xd0..=0xd7]) => {
                self.at += 2;
                Ok(())
            }
            _ => Err(corrupt("a restart marker is missing")),
        }
    }
}

struct Component {
    id: u8,
    h: usize,
    v: usize,
    table: usize,
    /// Blocks across and down, a whole number of units.
    across: usize,
    down: usize,
    /// Blocks across and down that hold the picture.
    wide: usize,
    tall: usize,
    blocks: Vec<[i16; 64]>,
}

struct Frame {
    width: usize,
    height: usize,
    hmax: usize,
    vmax: usize,
    progressive: bool,
    components: Vec<Component>,
}

#[derive(Default)]
struct Tables {
    quant: [Option<[u16; 64]>; 4],
    dc: [Option<Huffman>; 4],
    ac: [Option<Huffman>; 4],
    restart: usize,
    /// What Adobe's marker says about the colours.
    transform: Option<u8>,
}

fn byte(data: &[u8], at: usize) -> Result<u8, ImageError> {
    data.get(at).copied().ok_or(ImageError::Truncated)
}

fn word(data: &[u8], at: usize) -> Result<usize, ImageError> {
    Ok(usize::from(byte(data, at)?) << 8 | usize::from(byte(data, at + 1)?))
}

fn quant_tables(mut s: &[u8], tables: &mut Tables) -> Result<(), ImageError> {
    while let Some((&head, rest)) = s.split_first() {
        let (wide, id) = (head >> 4, usize::from(head & 15));
        let size = if wide == 0 { 64 } else { 128 };
        if wide > 1 {
            return Err(corrupt("bad quantization table"));
        }
        let body = rest.get(..size).ok_or(ImageError::Truncated)?;
        let mut q = [0u16; 64];
        for (i, value) in q.iter_mut().enumerate() {
            *value = if wide == 0 {
                u16::from(byte(body, i)?)
            } else {
                word(body, i * 2)? as u16
            };
        }
        *tables
            .quant
            .get_mut(id)
            .ok_or_else(|| corrupt("bad quantization table"))? = Some(q);
        s = rest.get(size..).unwrap_or(&[]);
    }
    Ok(())
}

fn huffman_tables(mut s: &[u8], tables: &mut Tables) -> Result<(), ImageError> {
    while let Some((&head, rest)) = s.split_first() {
        let counts = rest.get(..16).ok_or(ImageError::Truncated)?;
        let total: usize = counts.iter().map(|&c| usize::from(c)).sum();
        let values = rest.get(16..16 + total).ok_or(ImageError::Truncated)?;
        let set = match head >> 4 {
            0 => &mut tables.dc,
            1 => &mut tables.ac,
            _ => return Err(corrupt("bad Huffman table")),
        };
        *set.get_mut(usize::from(head & 15))
            .ok_or_else(|| corrupt("bad Huffman table"))? =
            Some(Huffman::new(counts, values.to_vec()));
        s = rest.get(16 + total..).unwrap_or(&[]);
    }
    Ok(())
}

fn frame_header(s: &[u8], progressive: bool) -> Result<Frame, ImageError> {
    if byte(s, 0)? != 8 {
        return Err(ImageError::Unsupported("samples that are not 8-bit"));
    }
    let (height, width) = (word(s, 1)?, word(s, 3)?);
    if width == 0 || height == 0 {
        return Err(ImageError::Unsupported("a size given after the scan"));
    }
    let max = MAX_DIMENSION as usize;
    if width > max || height > max || width as u64 * height as u64 > MAX_PIXELS {
        return Err(ImageError::TooLarge);
    }
    let count = usize::from(byte(s, 5)?);
    if count != 1 && count != 3 {
        return Err(ImageError::Unsupported("four colour components (CMYK)"));
    }
    let mut components = Vec::with_capacity(count);
    for i in 0..count {
        let at = 6 + i * 3;
        let sampling = byte(s, at + 1)?;
        let (h, v) = (usize::from(sampling >> 4), usize::from(sampling & 15));
        if !(1..=4).contains(&h) || !(1..=4).contains(&v) {
            return Err(corrupt("bad sampling factor"));
        }
        components.push(Component {
            id: byte(s, at)?,
            h,
            v,
            table: usize::from(byte(s, at + 2)?),
            across: 0,
            down: 0,
            wide: 0,
            tall: 0,
            blocks: Vec::new(),
        });
    }
    let hmax = components.iter().map(|c| c.h).max().unwrap_or(1);
    let vmax = components.iter().map(|c| c.v).max().unwrap_or(1);
    let (units_across, units_down) = (width.div_ceil(8 * hmax), height.div_ceil(8 * vmax));
    for c in &mut components {
        // With one component a unit is one block, whatever its factors say.
        c.across = units_across * c.h;
        c.down = units_down * c.v;
        c.wide = (width * c.h).div_ceil(hmax).div_ceil(8);
        c.tall = (height * c.v).div_ceil(vmax).div_ceil(8);
        c.blocks = vec![[0; 64]; c.across * c.down];
    }
    Ok(Frame {
        width,
        height,
        hmax,
        vmax,
        progressive,
        components,
    })
}

/// What a scan says of the blocks it codes.
struct Scan {
    /// Component, DC table and AC table.
    parts: Vec<(usize, usize, usize)>,
    from: usize,
    to: usize,
    /// The bit already sent, and the one sent now.
    high: u32,
    low: u32,
}

fn scan_header(s: &[u8], frame: &Frame) -> Result<Scan, ImageError> {
    let count = usize::from(byte(s, 0)?);
    if count == 0 || count > frame.components.len() {
        return Err(corrupt("bad scan"));
    }
    let mut parts = Vec::with_capacity(count);
    for i in 0..count {
        let id = byte(s, 1 + i * 2)?;
        let tables = byte(s, 2 + i * 2)?;
        let index = frame
            .components
            .iter()
            .position(|c| c.id == id)
            .ok_or_else(|| corrupt("a scan of an unknown component"))?;
        parts.push((index, usize::from(tables >> 4), usize::from(tables & 15)));
    }
    let at = 1 + count * 2;
    let (from, to) = (usize::from(byte(s, at)?), usize::from(byte(s, at + 1)?));
    let approximation = byte(s, at + 2)?;
    let (high, low) = (u32::from(approximation >> 4), u32::from(approximation & 15));
    let fits = if frame.progressive {
        to < 64 && from <= to && (from == 0) == (to == 0) && (from == 0 || count == 1) && low < 14
    } else {
        true
    };
    if !fits {
        return Err(corrupt("bad progressive scan"));
    }
    let (from, to, high, low) = if frame.progressive {
        (from, to, high, low)
    } else {
        (0, 63, 0, 0)
    };
    Ok(Scan {
        parts,
        from,
        to,
        high,
        low,
    })
}

/// The coefficient at `k` of a block, in coding order.
fn slot(block: &mut [i16; 64], k: usize) -> Result<&mut i16, ImageError> {
    ZIGZAG
        .get(k)
        .and_then(|&at| block.get_mut(at))
        .ok_or_else(|| corrupt("too many coefficients"))
}

/// One more bit for a coefficient that already has a value.
fn refine(bits: &mut Bits, value: &mut i16, low: u32) {
    if bits.bit() == 1 {
        let one = 1i16 << low;
        if *value & one == 0 {
            *value = value.saturating_add(if *value >= 0 { one } else { -one });
        }
    }
}

struct Coder<'a> {
    scan: &'a Scan,
    progressive: bool,
    /// Blocks left of a run that have nothing more in this scan.
    run: u32,
}

impl Coder<'_> {
    fn block(
        &mut self,
        bits: &mut Bits,
        block: &mut [i16; 64],
        dc: Option<&Huffman>,
        ac: Option<&Huffman>,
        previous: &mut i32,
    ) -> Result<(), ImageError> {
        let Scan {
            from,
            to,
            high,
            low,
            ..
        } = *self.scan;
        let missing = || corrupt("a table is missing");
        if from == 0 {
            if high == 0 {
                let size = bits.decode(dc.ok_or_else(missing)?)?;
                *previous = previous.saturating_add(bits.signed(u32::from(size)));
                let value = previous.saturating_mul(1 << low);
                *slot(block, 0)? = value.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
            } else if bits.bit() == 1 {
                *slot(block, 0)? |= 1 << low;
            }
            if self.progressive {
                return Ok(());
            }
        }
        let ac = ac.ok_or_else(missing)?;
        if high == 0 {
            if self.run > 0 {
                self.run -= 1;
                return Ok(());
            }
            let mut k = from.max(1);
            while k <= to {
                let symbol = bits.decode(ac)?;
                let (zeros, size) = (usize::from(symbol >> 4), u32::from(symbol & 15));
                if size == 0 {
                    if zeros < 15 {
                        if self.progressive {
                            self.run = (1 << zeros) - 1 + bits.take(zeros as u32) as u32;
                        }
                        break;
                    }
                    k += 16;
                    continue;
                }
                k += zeros;
                let value = bits.signed(size).saturating_mul(1 << low);
                *slot(block, k)? = value.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
                k += 1;
            }
            return Ok(());
        }
        // A later pass over AC coefficients: new ones come between corrections of the old.
        let mut k = from;
        if self.run == 0 {
            while k <= to {
                let symbol = bits.decode(ac)?;
                let (mut zeros, size) = (symbol >> 4, symbol & 15);
                let mut new = 0i16;
                if size == 0 {
                    if zeros < 15 {
                        self.run = (1 << zeros) + bits.take(u32::from(zeros)) as u32;
                        break;
                    }
                } else {
                    new = if bits.bit() == 1 {
                        1 << low
                    } else {
                        -(1 << low)
                    };
                }
                while k <= to {
                    let value = slot(block, k)?;
                    if *value != 0 {
                        refine(bits, value, low);
                    } else if zeros == 0 {
                        break;
                    } else {
                        zeros -= 1;
                    }
                    k += 1;
                }
                if new != 0 && k <= to {
                    *slot(block, k)? = new;
                }
                k += 1;
            }
        }
        if self.run > 0 {
            while k <= to {
                let value = slot(block, k)?;
                if *value != 0 {
                    refine(bits, value, low);
                }
                k += 1;
            }
            self.run -= 1;
        }
        Ok(())
    }
}

/// Reads the coded data of a scan from `bytes[start..]` and says where it ended.
fn read_scan(
    bytes: &[u8],
    start: usize,
    scan: &Scan,
    tables: &Tables,
    frame: &mut Frame,
) -> Result<usize, ImageError> {
    let mut bits = Bits {
        data: bytes,
        at: start,
        held: 0,
        count: 0,
        missing: 0,
    };
    let alone = scan.parts.len() == 1;
    // A scan of one component goes block by block; more go by units of all of them.
    let (across, down) = match scan.parts.first() {
        Some(&(i, ..)) => {
            let c = frame.components.get(i).ok_or_else(|| corrupt("bad scan"))?;
            if alone {
                (c.wide, c.tall)
            } else {
                (c.across / c.h, c.down / c.v)
            }
        }
        None => return Err(corrupt("bad scan")),
    };
    let mut coder = Coder {
        scan,
        progressive: frame.progressive,
        run: 0,
    };
    let mut previous = [0i32; 4];
    for unit in 0..across * down {
        if tables.restart > 0 && unit > 0 && unit % tables.restart == 0 {
            bits.restart()?;
            previous = [0; 4];
            coder.run = 0;
        }
        let (x, y) = (unit % across, unit / across);
        for (&(index, dc, ac), previous) in scan.parts.iter().zip(&mut previous) {
            let c = frame
                .components
                .get_mut(index)
                .ok_or_else(|| corrupt("bad scan"))?;
            let (h, v) = if alone { (1, 1) } else { (c.h, c.v) };
            let dc = tables.dc.get(dc).and_then(Option::as_ref);
            let ac = tables.ac.get(ac).and_then(Option::as_ref);
            for by in 0..v {
                for bx in 0..h {
                    let at = (y * v + by) * c.across + x * h + bx;
                    let block = c.blocks.get_mut(at).ok_or_else(|| corrupt("bad scan"))?;
                    coder.block(&mut bits, block, dc, ac, previous)?;
                }
            }
        }
        // Encoders pad the last byte, so needing bits that are not there means a cut file.
        if bits.missing > 0 {
            return Err(ImageError::Truncated);
        }
    }
    Ok(bits.at)
}

/// The inverse cosine transform of a block of dequantized coefficients, into samples.
fn inverse(coefficients: &[f32; 64], basis: &[[f32; 8]; 8]) -> [u8; 64] {
    let mut rows = [[0f32; 8]; 8];
    for (row, input) in rows.iter_mut().zip(coefficients.as_chunks::<8>().0) {
        for (out, weights) in row.iter_mut().zip(basis) {
            *out = input.iter().zip(weights).map(|(c, w)| c * w).sum();
        }
    }
    let mut samples = [0u8; 64];
    for (line, weights) in samples.as_chunks_mut::<8>().0.iter_mut().zip(basis) {
        for (x, sample) in line.iter_mut().enumerate() {
            let value: f32 = rows
                .iter()
                .zip(weights)
                .map(|(row, w)| row.get(x).copied().unwrap_or(0.0) * w)
                .sum();
            *sample = (value + 128.5).clamp(0.0, 255.0) as u8;
        }
    }
    samples
}

/// A component's samples, at its own resolution.
struct Plane {
    width: usize,
    height: usize,
    samples: Vec<u8>,
}

fn plane(frame: &Frame, c: &Component, tables: &Tables) -> Result<Plane, ImageError> {
    let quant = tables
        .quant
        .get(c.table)
        .and_then(Option::as_ref)
        .ok_or_else(|| corrupt("a quantization table is missing"))?;
    let mut basis = [[0f32; 8]; 8];
    for (x, row) in basis.iter_mut().enumerate() {
        for (u, w) in row.iter_mut().enumerate() {
            let scale = if u == 0 {
                std::f32::consts::FRAC_1_SQRT_2
            } else {
                1.0
            };
            let angle = (2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0;
            *w = 0.5 * scale * angle.cos();
        }
    }
    // Quantization values come in coding order, coefficients are kept in place.
    let mut steps = [0f32; 64];
    for (&q, &at) in quant.iter().zip(&ZIGZAG) {
        if let Some(step) = steps.get_mut(at) {
            *step = f32::from(q);
        }
    }
    let stride = c.across * 8;
    let mut samples = vec![0u8; stride * c.down * 8];
    for (i, block) in c.blocks.iter().enumerate() {
        let mut values = [0f32; 64];
        for ((v, &k), step) in values.iter_mut().zip(block).zip(&steps) {
            *v = f32::from(k) * step;
        }
        let (x, y) = (i % c.across * 8, i / c.across * 8);
        for (line, from) in inverse(&values, &basis)
            .as_chunks::<8>()
            .0
            .iter()
            .enumerate()
        {
            let at = (y + line) * stride + x;
            if let Some(to) = samples.get_mut(at..at + 8) {
                to.copy_from_slice(from);
            }
        }
    }
    let width = (frame.width * c.h).div_ceil(frame.hmax);
    let height = (frame.height * c.v).div_ceil(frame.vmax);
    let samples = samples
        .chunks_exact(stride)
        .take(height)
        .flat_map(|row| row.iter().take(width).copied())
        .collect();
    Ok(Plane {
        width,
        height,
        samples,
    })
}

/// For each pixel along a side, the two samples it lies between and how far it is past the first,
/// with sample centres where JFIF puts them.
fn spread(pixels: usize, samples: usize, part: usize, whole: usize) -> Vec<(usize, usize, f32)> {
    (0..pixels)
        .map(|p| {
            let at = ((p as f32 + 0.5) * part as f32 / whole as f32 - 0.5).max(0.0);
            let first = (at as usize).min(samples.saturating_sub(1));
            let second = (first + 1).min(samples.saturating_sub(1));
            (first, second, at - first as f32)
        })
        .collect()
}

fn picture(frame: &Frame, tables: &Tables) -> Result<Image, ImageError> {
    let mut planes = Vec::with_capacity(3);
    for c in &frame.components {
        let plane = plane(frame, c, tables)?;
        let across = spread(frame.width, plane.width, c.h, frame.hmax);
        let down = spread(frame.height, plane.height, c.v, frame.vmax);
        planes.push((plane, across, down));
    }
    let rgb = tables.transform == Some(0) || frame.components.iter().map(|c| c.id).eq(*b"RGB");
    let mut rgba = vec![255u8; frame.width * frame.height * 4];
    for (y, line) in rgba.chunks_exact_mut(frame.width * 4).enumerate() {
        for (x, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let mut values = [128f32; 3];
            for (value, (plane, across, down)) in values.iter_mut().zip(&planes) {
                let (Some(&(x0, x1, fx)), Some(&(y0, y1, fy))) = (across.get(x), down.get(y))
                else {
                    continue;
                };
                let get = |x: usize, y: usize| {
                    f32::from(plane.samples.get(y * plane.width + x).copied().unwrap_or(0))
                };
                let top = get(x0, y0) + (get(x1, y0) - get(x0, y0)) * fx;
                let bottom = get(x0, y1) + (get(x1, y1) - get(x0, y1)) * fx;
                *value = top + (bottom - top) * fy;
            }
            let [a, b, c] = values;
            let colour = if planes.len() == 1 {
                [a, a, a]
            } else if rgb {
                [a, b, c]
            } else {
                let (cb, cr) = (b - 128.0, c - 128.0);
                [
                    a + 1.402 * cr,
                    a - 0.344_136 * cb - 0.714_136 * cr,
                    a + 1.772 * cb,
                ]
            };
            for (out, v) in pixel.iter_mut().zip(colour) {
                *out = (v + 0.5).clamp(0.0, 255.0) as u8;
            }
        }
    }
    Ok(Image {
        width: frame.width as u32,
        height: frame.height as u32,
        rgba,
    })
}

/// Decodes a JPEG file to RGBA.
pub fn decode_jpeg(bytes: &[u8]) -> Result<Image, ImageError> {
    if bytes.get(..2) != Some(&[0xff, 0xd8]) {
        return Err(corrupt("not a JPEG file"));
    }
    let mut tables = Tables::default();
    let mut frame: Option<Frame> = None;
    let mut scans = 0;
    let mut orientation = 1;
    let mut at = 2;
    loop {
        // Anything between segments is skipped up to the next marker.
        while byte(bytes, at).is_ok_and(|b| b != 0xff) {
            at += 1;
        }
        while byte(bytes, at) == Ok(0xff) {
            at += 1;
        }
        let marker = match byte(bytes, at) {
            Ok(m) => m,
            // A file cut after its last scan still shows.
            Err(_) if scans > 0 => break,
            Err(e) => return Err(e),
        };
        at += 1;
        match marker {
            0xd9 => break,
            0x00 | 0x01 | 0xd0..=0xd8 => continue,
            _ => {}
        }
        let length = word(bytes, at)?;
        let body = bytes
            .get(at + 2..at + length.max(2))
            .ok_or(ImageError::Truncated)?;
        at += length.max(2);
        match marker {
            0xdb => quant_tables(body, &mut tables)?,
            0xc4 => huffman_tables(body, &mut tables)?,
            0xdd => tables.restart = word(body, 0)?,
            0xe1 if body.starts_with(b"Exif\0\0") => {
                orientation = exif_orientation(body.get(6..).unwrap_or(&[])).unwrap_or(1);
            }
            0xee if body.starts_with(b"Adobe") => tables.transform = body.get(11).copied(),
            0xc0..=0xc2 => {
                if frame.is_some() {
                    return Err(corrupt("two frames"));
                }
                frame = Some(frame_header(body, marker == 0xc2)?);
            }
            0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => {
                return Err(ImageError::Unsupported("this kind of JPEG coding"));
            }
            0xda => {
                let frame = frame
                    .as_mut()
                    .ok_or_else(|| corrupt("a scan before the frame"))?;
                scans += 1;
                if scans > MAX_SCANS {
                    return Err(ImageError::TooLarge);
                }
                let scan = scan_header(body, frame)?;
                at = read_scan(bytes, at, &scan, &tables, frame)?;
            }
            _ => {}
        }
    }
    let frame = frame.ok_or_else(|| corrupt("no frame"))?;
    if scans == 0 {
        return Err(corrupt("no scan"));
    }
    picture(&frame, &tables).map(|image| oriented(image, orientation))
}

/// The orientation an Exif block says, from 1 to 8, if it says one.
fn exif_orientation(tiff: &[u8]) -> Option<u16> {
    let little = match tiff.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let short = |at: usize| -> Option<u16> {
        let b: [u8; 2] = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let long = |at: usize| -> Option<u32> {
        let b: [u8; 4] = tiff.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    let directory = usize::try_from(long(4)?).ok()?;
    let entries = usize::from(short(directory)?);
    (0..entries)
        .filter_map(|i| directory.checked_add(2 + 12 * i))
        .find(|at| short(*at) == Some(0x0112))
        .and_then(|at| short(at + 8))
        .filter(|o| (1..=8).contains(o))
}

/// `image` turned and mirrored the way its Exif orientation says it is to be seen.
fn oriented(image: Image, orientation: u16) -> Image {
    if orientation <= 1 {
        return image;
    }
    let (width, height) = (image.width as usize, image.height as usize);
    let (out_width, out_height) = if orientation >= 5 {
        (height, width)
    } else {
        (width, height)
    };
    let mut rgba = Vec::with_capacity(image.rgba.len());
    for y in 0..out_height {
        for x in 0..out_width {
            let (from_x, from_y) = match orientation {
                2 => (width - 1 - x, y),
                3 => (width - 1 - x, height - 1 - y),
                4 => (x, height - 1 - y),
                5 => (y, x),
                6 => (y, height - 1 - x),
                7 => (width - 1 - y, height - 1 - x),
                _ => (width - 1 - y, x),
            };
            let at = (from_y * width + from_x) * 4;
            rgba.extend_from_slice(image.rgba.get(at..at + 4).unwrap_or(&[0; 4]));
        }
    }
    Image {
        width: out_width as u32,
        height: out_height as u32,
        rgba,
    }
}

#[cfg(test)]
#[path = "jpeg_data.rs"]
mod data;

#[cfg(test)]
mod tests {
    use super::data::*;
    use super::*;

    /// `FULL` with an Exif block saying `orientation`.
    fn turned(orientation: u8, little: bool) -> Vec<u8> {
        let mut tiff: Vec<u8> = if little {
            b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec()
        } else {
            b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec()
        };
        tiff.extend(if little {
            [orientation, 0, 0, 0]
        } else {
            [0, orientation, 0, 0]
        });
        let mut body = b"Exif\0\0".to_vec();
        body.extend(tiff);
        let mut file = vec![0xff, 0xd8, 0xff, 0xe1];
        file.extend((body.len() as u16 + 2).to_be_bytes());
        file.extend(body);
        file.extend(&FULL[2..]);
        file
    }

    #[test]
    fn the_exif_orientation_turns_the_picture() {
        let upright = decode_jpeg(FULL).unwrap();
        let pixel = |i: &Image, x: u32, y: u32| {
            let at = ((y * i.width + x) * 4) as usize;
            i.rgba[at..at + 4].to_vec()
        };
        let (w, h) = (upright.width, upright.height);
        for (orientation, little) in (1..=8).zip([true, false].into_iter().cycle()) {
            let image = decode_jpeg(&turned(orientation, little)).unwrap();
            let size = if orientation >= 5 { (h, w) } else { (w, h) };
            assert_eq!((image.width, image.height), size, "{orientation}");
            // Where the top left corner of the stored picture ends up.
            let (x, y) = match orientation {
                1 | 5 => (0, 0),
                2 => (w - 1, 0),
                3 => (w - 1, h - 1),
                4 => (0, h - 1),
                6 => (h - 1, 0),
                7 => (h - 1, w - 1),
                _ => (0, w - 1),
            };
            assert_eq!(pixel(&image, x, y), pixel(&upright, 0, 0), "{orientation}");
        }
    }

    #[test]
    fn pictures_read_as_libjpeg_reads_them() {
        let cases = [
            ("full", FULL, FULL_RGB),
            ("halved", HALVED, HALVED_RGB),
            ("across", ACROSS, ACROSS_RGB),
            ("progressive", PROGRESSIVE, PROGRESSIVE_RGB),
            ("grey", GREY, GREY_RGB),
            ("restarts", RESTARTS, RESTARTS_RGB),
        ];
        for (name, file, expected) in cases {
            let image = decode_jpeg(file).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((image.width, image.height), (23, 19), "{name}");
            let got: Vec<u8> = image
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2]])
                .collect();
            let apart: Vec<u32> = got
                .iter()
                .zip(expected)
                .map(|(a, b)| u32::from(a.abs_diff(*b)))
                .collect();
            let worst = apart.iter().max().copied().unwrap_or(0);
            let mean = apart.iter().sum::<u32>() as f32 / apart.len() as f32;
            assert!(
                worst <= 6 && mean < 1.0,
                "{name}: worst {worst}, mean {mean}"
            );
        }
    }

    #[test]
    fn cut_and_damaged_files_are_refused_or_read_never_panicked_on() {
        for file in [FULL, HALVED, PROGRESSIVE, RESTARTS] {
            for end in 0..file.len() {
                let _ = decode_jpeg(&file[..end]);
            }
            for at in 2..file.len() {
                for value in [0x00, 0xff, file[at] ^ 0x5a] {
                    let mut damaged = file.to_vec();
                    damaged[at] = value;
                    let _ = decode_jpeg(&damaged);
                }
            }
        }
        // A sequential file cut inside its only scan is refused; a progressive one may show
        // the scans that arrived.
        for file in [FULL, HALVED, RESTARTS] {
            assert_eq!(
                decode_jpeg(&file[..file.len() - 12]),
                Err(ImageError::Truncated)
            );
        }
        assert!(decode_jpeg(b"nope").is_err());
    }
}
