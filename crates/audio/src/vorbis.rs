// SPDX-License-Identifier: MIT
//! Ogg Vorbis, from the Vorbis I specification: mono or stereo, floor type 1 (the only one
//! encoders write; type 0 is refused) and residue types 0, 1 and 2.

use crate::ogg::Packets;
use crate::{AudioError, Sound, MAX_FRAMES};

/// What the codebooks of a file may hold together.
struct Budget {
    entries: usize,
    values: usize,
}

const BUDGET: Budget = Budget {
    entries: 1 << 20,
    values: 1 << 22,
};

fn bad(why: &'static str) -> AudioError {
    AudioError::Malformed(why)
}

/// Bits of a packet, least significant first.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    /// `n` bits (at most 32), or `None` at the end of the packet.
    fn read(&mut self, n: u32) -> Option<u32> {
        let mut value = 0u32;
        for i in 0..n.min(32) {
            let byte = *self.data.get(self.at / 8)?;
            value |= u32::from(byte >> (self.at % 8) & 1) << i;
            self.at += 1;
        }
        Some(value)
    }

    /// Like [`read`](Self::read) where the packet must not end, as in the headers.
    fn need(&mut self, n: u32) -> Result<u32, AudioError> {
        self.read(n).ok_or_else(|| bad("a header is cut short"))
    }

    fn size(&mut self, n: u32) -> Result<usize, AudioError> {
        self.need(n).map(|v| v as usize)
    }

    fn flag(&mut self) -> Result<bool, AudioError> {
        self.need(1).map(|v| v != 0)
    }
}

/// Bits needed to write `value`.
fn ilog(value: u32) -> u32 {
    32 - value.leading_zeros()
}

/// The 32-bit float of the codebook headers.
fn float(value: u32) -> f32 {
    let mantissa = (value & 0x1f_ffff) as f32;
    let mantissa = if value >> 31 != 0 {
        -mantissa
    } else {
        mantissa
    };
    let exponent = ((value >> 21) & 0x3ff) as i32 - 788;
    mantissa * 2f32.powi(exponent)
}

struct Codebook {
    dimensions: usize,
    /// The Huffman tree: for each node and bit, a node index, or a leaf as `!entry`.
    tree: Vec<[i32; 2]>,
    /// `dimensions` values for each entry, for books that carry vectors.
    vectors: Vec<f32>,
}

/// Builds the tree of codewords given out in entry order, each the lowest free one of its length.
fn tree(lengths: &[u8]) -> Result<Vec<[i32; 2]>, AudioError> {
    const EMPTY: i32 = 0;
    let mut nodes = vec![[EMPTY; 2]];
    let used = lengths.iter().filter(|&&l| l > 0).count();
    let mut free = [0u32; 33];
    let mut first = true;
    for (entry, &length) in (0i32..).zip(lengths) {
        let length = usize::from(length);
        if length == 0 {
            continue;
        }
        if length > 32 {
            return Err(bad("a codeword is too long"));
        }
        let code = if first {
            first = false;
            for (depth, slot) in free.iter_mut().enumerate().take(length + 1).skip(1) {
                *slot = 1 << (32 - depth);
            }
            0
        } else {
            let mut depth = length;
            while depth > 0 && free.get(depth) == Some(&0) {
                depth -= 1;
            }
            let code = match free.get_mut(depth) {
                Some(slot) if depth > 0 => std::mem::take(slot),
                _ => return Err(bad("a codebook has too many codewords")),
            };
            for (deeper, slot) in free.iter_mut().enumerate().take(length + 1).skip(depth + 1) {
                *slot = code + (1 << (32 - deeper));
            }
            code
        };
        // Far more nodes than words only happens in a book with most of its codes missing.
        if nodes.len() > 4 * used + 64 {
            return Err(bad("a codebook is mostly empty"));
        }
        let mut node = 0usize;
        for i in 0..length {
            let bit = (code >> (31 - i) & 1) as usize;
            let next = nodes.len() as i32;
            let slot = nodes
                .get_mut(node)
                .and_then(|n| n.get_mut(bit))
                .ok_or_else(|| bad("bad codebook"))?;
            if i + 1 == length {
                *slot = !entry;
                break;
            }
            if *slot == EMPTY {
                *slot = next;
                node = next as usize;
                nodes.push([EMPTY; 2]);
            } else {
                node = usize::try_from(*slot).map_err(|_| bad("codewords overlap"))?;
            }
        }
        // A book of one word takes either bit.
        if used == 1 {
            if let Some(root) = nodes.first_mut() {
                *root = [!entry; 2];
            }
        }
    }
    Ok(nodes)
}

impl Codebook {
    fn read(bits: &mut Bits, budget: &mut Budget) -> Result<Codebook, AudioError> {
        if bits.need(24)? != 0x56_4342 {
            return Err(bad("bad codebook"));
        }
        let dimensions = bits.size(16)?;
        let entries = bits.size(24)?;
        budget.entries = budget
            .entries
            .checked_sub(entries)
            .ok_or_else(|| bad("the codebooks are too large"))?;
        let mut lengths = vec![0u8; entries];
        if bits.flag()? {
            let mut length = bits.need(5)? + 1;
            let mut entry = 0;
            while entry < entries {
                let count = bits.size(ilog((entries - entry) as u32))?;
                let run = lengths
                    .get_mut(entry..entry.saturating_add(count))
                    .ok_or_else(|| bad("bad codebook"))?;
                if length > 32 {
                    return Err(bad("a codeword is too long"));
                }
                run.fill(length as u8);
                entry += count;
                length += 1;
            }
        } else {
            let sparse = bits.flag()?;
            for length in &mut lengths {
                if !sparse || bits.flag()? {
                    *length = bits.need(5)? as u8 + 1;
                }
            }
        }
        let kind = bits.need(4)?;
        let mut vectors = Vec::new();
        if kind > 2 {
            return Err(bad("unknown codebook lookup"));
        }
        if kind > 0 {
            let minimum = float(bits.need(32)?);
            let delta = float(bits.need(32)?);
            let width = bits.need(4)? + 1;
            let sequence = bits.flag()?;
            let total = entries.saturating_mul(dimensions);
            budget.values = budget
                .values
                .checked_sub(total)
                .filter(|_| dimensions > 0)
                .ok_or_else(|| bad("the codebooks are too large"))?;
            let values = if kind == 1 {
                // The most values whose `dimensions`th power still fits in the entries.
                let fits = |v: usize| {
                    u32::try_from(dimensions)
                        .ok()
                        .and_then(|d| v.checked_pow(d))
                        .is_some_and(|p| p <= entries)
                };
                let mut v = (entries as f64).powf(1.0 / dimensions as f64) as usize;
                while v > 0 && !fits(v) {
                    v -= 1;
                }
                while v < entries && fits(v + 1) {
                    v += 1;
                }
                v
            } else {
                total
            };
            let mut multiplicands = Vec::new();
            for _ in 0..values {
                multiplicands.push(bits.need(width)? as f32);
            }
            if values == 0 {
                return Err(bad("bad codebook"));
            }
            vectors.reserve_exact(total);
            for entry in 0..entries {
                let (mut last, mut divisor) = (0.0, 1usize);
                for i in 0..dimensions {
                    let offset = if kind == 1 {
                        entry / divisor % values
                    } else {
                        entry * dimensions + i
                    };
                    let v =
                        multiplicands.get(offset).copied().unwrap_or(0.0) * delta + minimum + last;
                    if sequence {
                        last = v;
                    }
                    vectors.push(v);
                    divisor = divisor.saturating_mul(values).max(1);
                }
            }
        }
        Ok(Codebook {
            dimensions,
            tree: tree(&lengths)?,
            vectors,
        })
    }

    /// The next entry, or `None` at the end of the packet or for a codeword no entry has.
    fn entry(&self, bits: &mut Bits) -> Option<usize> {
        let mut node = 0usize;
        loop {
            let next = *self.tree.get(node)?.get(bits.read(1)? as usize)?;
            match usize::try_from(next) {
                Ok(0) => return None,
                Ok(n) => node = n,
                Err(_) => return usize::try_from(!next).ok(),
            }
        }
    }

    fn vector(&self, bits: &mut Bits) -> Option<&[f32]> {
        let start = self.entry(bits)?.checked_mul(self.dimensions)?;
        self.vectors.get(start..start + self.dimensions)
    }
}

struct Class {
    dimensions: usize,
    subclasses: u32,
    master: usize,
    books: Vec<Option<usize>>,
}

struct Floor {
    partitions: Vec<usize>,
    classes: Vec<Class>,
    multiplier: i32,
    x: Vec<usize>,
    /// For each point after the first two, the nearest earlier points below and above it.
    near: Vec<(usize, usize)>,
    /// The points from left to right.
    order: Vec<usize>,
}

fn point(x0: usize, y0: i32, x1: usize, y1: i32, x: usize) -> i32 {
    let run = x1 as i64 - x0 as i64;
    if run == 0 {
        return y0;
    }
    let off = (i64::from((y1 - y0).abs()) * (x as i64 - x0 as i64) / run) as i32;
    if y1 < y0 {
        y0 - off
    } else {
        y0 + off
    }
}

impl Floor {
    fn read(bits: &mut Bits, books: usize) -> Result<Floor, AudioError> {
        let count = bits.size(5)?;
        let mut partitions = Vec::with_capacity(count);
        for _ in 0..count {
            partitions.push(bits.size(4)?);
        }
        let classes_count = partitions.iter().max().map_or(0, |&m| m + 1);
        let book = |b: usize| {
            if b < books {
                Ok(b)
            } else {
                Err(bad("a floor names a missing codebook"))
            }
        };
        let mut classes = Vec::with_capacity(classes_count);
        for _ in 0..classes_count {
            let dimensions = bits.size(3)? + 1;
            let subclasses = bits.need(2)?;
            let master = if subclasses > 0 {
                book(bits.size(8)?)?
            } else {
                0
            };
            let mut sub = Vec::with_capacity(1 << subclasses);
            for _ in 0..1u32 << subclasses {
                sub.push(match bits.size(8)?.checked_sub(1) {
                    Some(b) => Some(book(b)?),
                    None => None,
                });
            }
            classes.push(Class {
                dimensions,
                subclasses,
                master,
                books: sub,
            });
        }
        let multiplier = bits.need(2)? as i32 + 1;
        let range = bits.need(4)?;
        let mut x = vec![0usize, 1 << range];
        for &p in &partitions {
            let dimensions = classes.get(p).map_or(0, |c| c.dimensions);
            for _ in 0..dimensions {
                x.push(bits.size(range)?);
            }
        }
        if x.len() > 65 {
            return Err(bad("a floor has too many points"));
        }
        let mut order: Vec<usize> = (0..x.len()).collect();
        order.sort_by_key(|&i| x.get(i).copied());
        let mut sorted = x.clone();
        sorted.sort_unstable();
        sorted.dedup();
        if sorted.len() != x.len() {
            return Err(bad("a floor repeats a point"));
        }
        let near = (2..x.len())
            .map(|i| {
                let here = x.get(i).copied().unwrap_or(0);
                let earlier = || x.iter().copied().enumerate().take(i);
                let low = earlier()
                    .filter(|&(_, v)| v < here)
                    .max_by_key(|&(_, v)| v)
                    .map_or(0, |(n, _)| n);
                let high = earlier()
                    .filter(|&(_, v)| v > here)
                    .min_by_key(|&(_, v)| v)
                    .map_or(1, |(n, _)| n);
                (low, high)
            })
            .collect();
        Ok(Floor {
            partitions,
            classes,
            multiplier,
            x,
            near,
            order,
        })
    }

    fn range(&self) -> i32 {
        match self.multiplier {
            1 => 256,
            2 => 128,
            3 => 86,
            _ => 64,
        }
    }

    /// The heights of the floor's points as coded, or `None` for a silent channel.
    fn decode(&self, bits: &mut Bits, books: &[Codebook]) -> Option<Vec<i32>> {
        if bits.read(1)? == 0 {
            return None;
        }
        let width = ilog(self.range() as u32 - 1);
        let mut y = vec![bits.read(width)? as i32, bits.read(width)? as i32];
        for &p in &self.partitions {
            let class = self.classes.get(p)?;
            let mask = (1usize << class.subclasses) - 1;
            let mut value = if class.subclasses > 0 {
                books.get(class.master)?.entry(bits)?
            } else {
                0
            };
            for _ in 0..class.dimensions {
                let book = *class.books.get(value & mask)?;
                value >>= class.subclasses;
                y.push(match book {
                    Some(b) => i32::try_from(books.get(b)?.entry(bits)?).ok()?,
                    None => 0,
                });
            }
        }
        Some(y)
    }

    /// Draws the curve through the coded points over `out`, as linear gain.
    fn curve(&self, y: &[i32], gain: &[f32; 256], out: &mut [f32]) {
        let range = self.range();
        let mut height = vec![0i32; self.x.len()];
        let mut used = vec![false; self.x.len()];
        for i in 0..2 {
            if let (Some(h), Some(u), Some(&v)) = (height.get_mut(i), used.get_mut(i), y.get(i)) {
                *h = v.clamp(0, range - 1);
                *u = true;
            }
        }
        for (i, &(low, high)) in (2..).zip(&self.near) {
            let at = |n: usize| {
                (
                    self.x.get(n).copied().unwrap_or(0),
                    height.get(n).copied().unwrap_or(0),
                )
            };
            let (lx, ly) = at(low);
            let (hx, hy) = at(high);
            let predicted = point(lx, ly, hx, hy, at(i).0);
            let value = y.get(i).copied().unwrap_or(0);
            let (above, below) = (range - predicted, predicted);
            let room = above.min(below) * 2;
            let new = if value == 0 {
                predicted
            } else {
                for n in [low, high, i] {
                    if let Some(u) = used.get_mut(n) {
                        *u = true;
                    }
                }
                if value >= room {
                    if above > below {
                        value.saturating_sub(below).saturating_add(predicted)
                    } else {
                        predicted - value.min(1 << 20) + above - 1
                    }
                } else if value & 1 == 1 {
                    predicted - (value + 1) / 2
                } else {
                    predicted + value / 2
                }
            };
            if let Some(h) = height.get_mut(i) {
                *h = new.clamp(0, range - 1);
            }
        }
        let level = |y: i32| gain.get(y.clamp(0, 255) as usize).copied().unwrap_or(0.0);
        let (mut lx, mut ly) = (
            0usize,
            height.first().copied().unwrap_or(0) * self.multiplier,
        );
        for &i in self.order.iter().skip(1) {
            if used.get(i) != Some(&true) {
                continue;
            }
            let hx = self.x.get(i).copied().unwrap_or(0);
            let hy = height.get(i).copied().unwrap_or(0) * self.multiplier;
            // An integer line, stepping as the specification draws it.
            let run = (hx - lx).max(1) as i32;
            let rise = hy - ly;
            let base = rise / run;
            let step = if rise < 0 { base - 1 } else { base + 1 };
            let extra = rise.abs() - base.abs() * run;
            let (mut height_here, mut error) = (ly, 0);
            for (n, out) in out.iter_mut().enumerate().take(hx).skip(lx) {
                if n > lx {
                    error += extra;
                    if error >= run {
                        error -= run;
                        height_here += step;
                    } else {
                        height_here += base;
                    }
                }
                *out = level(height_here);
            }
            (lx, ly) = (hx, hy);
        }
        for out in out.iter_mut().skip(lx) {
            *out = level(ly);
        }
    }
}

struct Residue {
    kind: u32,
    begin: usize,
    end: usize,
    size: usize,
    classes: usize,
    classbook: usize,
    books: Vec<[Option<usize>; 8]>,
}

impl Residue {
    fn read(bits: &mut Bits, books: &[Codebook]) -> Result<Residue, AudioError> {
        let kind = bits.need(16)?;
        if kind > 2 {
            return Err(bad("unknown residue type"));
        }
        let begin = bits.size(24)?;
        let end = bits.size(24)?;
        let size = bits.size(24)? + 1;
        let classes = bits.size(6)? + 1;
        let classbook = bits.size(8)?;
        if books.get(classbook).is_none_or(|b| b.dimensions == 0) {
            return Err(bad("a residue names a missing codebook"));
        }
        let mut cascades = Vec::with_capacity(classes);
        for _ in 0..classes {
            let low = bits.need(3)?;
            let high = if bits.flag()? { bits.need(5)? } else { 0 };
            cascades.push(high * 8 + low);
        }
        let mut chosen = Vec::with_capacity(classes);
        for cascade in cascades {
            let mut row = [None; 8];
            for (pass, slot) in row.iter_mut().enumerate() {
                if cascade >> pass & 1 == 1 {
                    let b = bits.size(8)?;
                    if books.get(b).is_none_or(|b| b.vectors.is_empty()) {
                        return Err(bad("a residue names a book without vectors"));
                    }
                    *slot = Some(b);
                }
            }
            chosen.push(row);
        }
        Ok(Residue {
            kind,
            begin,
            end,
            size,
            classes,
            classbook,
            books: chosen,
        })
    }

    /// Adds the residue of `vectors`, those of them that are wanted, stopping where the packet
    /// does.
    fn decode(
        &self,
        bits: &mut Bits,
        books: &[Codebook],
        vectors: &mut [Vec<f32>],
        wanted: &[bool],
    ) -> Option<()> {
        let length = vectors.first()?.len();
        let begin = self.begin.min(length);
        let count = self.end.min(length).saturating_sub(begin) / self.size;
        let classbook = books.get(self.classbook)?;
        let per_word = classbook.dimensions;
        let mut classes = vec![vec![0usize; count + per_word]; vectors.len()];
        for pass in 0..8usize {
            let mut partition = 0;
            while partition < count {
                if pass == 0 {
                    for (row, _) in classes.iter_mut().zip(wanted).filter(|(_, &w)| w) {
                        let mut word = classbook.entry(bits)?;
                        for class in row
                            .get_mut(partition..partition + per_word)?
                            .iter_mut()
                            .rev()
                        {
                            *class = word % self.classes;
                            word /= self.classes;
                        }
                    }
                }
                for _ in 0..per_word {
                    if partition >= count {
                        break;
                    }
                    for ((vector, row), _) in vectors
                        .iter_mut()
                        .zip(&classes)
                        .zip(wanted)
                        .filter(|(_, &w)| w)
                    {
                        let class = *row.get(partition)?;
                        if let Some(book) = *self.books.get(class)?.get(pass)? {
                            let start = begin + partition * self.size;
                            let out = vector.get_mut(start..start + self.size)?;
                            self.partition(bits, books.get(book)?, out)?;
                        }
                    }
                    partition += 1;
                }
            }
        }
        Some(())
    }

    fn partition(&self, bits: &mut Bits, book: &Codebook, out: &mut [f32]) -> Option<()> {
        if self.kind == 0 {
            let step = out.len() / book.dimensions;
            for i in 0..step {
                for (j, v) in book.vector(bits)?.iter().enumerate() {
                    *out.get_mut(i + j * step)? += v;
                }
            }
        } else {
            let mut at = 0;
            while at < out.len() {
                for (o, v) in out.iter_mut().skip(at).zip(book.vector(bits)?) {
                    *o += v;
                }
                at += book.dimensions;
            }
        }
        Some(())
    }
}

struct Mapping {
    coupling: Vec<(usize, usize)>,
    mux: Vec<usize>,
    /// Floor and residue of each submap.
    submaps: Vec<(usize, usize)>,
}

impl Mapping {
    fn read(
        bits: &mut Bits,
        channels: usize,
        floors: usize,
        residues: usize,
    ) -> Result<Mapping, AudioError> {
        if bits.need(16)? != 0 {
            return Err(bad("unknown mapping type"));
        }
        let submaps = if bits.flag()? { bits.size(4)? + 1 } else { 1 };
        let mut coupling = Vec::new();
        if bits.flag()? {
            let width = ilog(channels as u32 - 1);
            for _ in 0..bits.size(8)? + 1 {
                let (magnitude, angle) = (bits.size(width)?, bits.size(width)?);
                if magnitude == angle || magnitude >= channels || angle >= channels {
                    return Err(bad("bad channel coupling"));
                }
                coupling.push((magnitude, angle));
            }
        }
        if bits.need(2)? != 0 {
            return Err(bad("bad mapping"));
        }
        let mut mux = vec![0; channels];
        if submaps > 1 {
            for m in &mut mux {
                *m = bits.size(4)?;
                if *m >= submaps {
                    return Err(bad("bad mapping"));
                }
            }
        }
        let mut chosen = Vec::with_capacity(submaps);
        for _ in 0..submaps {
            bits.need(8)?;
            let (floor, residue) = (bits.size(8)?, bits.size(8)?);
            if floor >= floors || residue >= residues {
                return Err(bad("a mapping names a missing floor or residue"));
            }
            chosen.push((floor, residue));
        }
        Ok(Mapping {
            coupling,
            mux,
            submaps: chosen,
        })
    }
}

struct Setup {
    books: Vec<Codebook>,
    floors: Vec<Floor>,
    residues: Vec<Residue>,
    mappings: Vec<Mapping>,
    /// Whether the block is long, and its mapping.
    modes: Vec<(bool, usize)>,
}

fn header<'a>(packet: Option<&'a Vec<u8>>, kind: u8) -> Result<Bits<'a>, AudioError> {
    packet
        .filter(|p| p.first() == Some(&kind) && p.get(1..7) == Some(b"vorbis"))
        .and_then(|p| p.get(7..))
        .map(|data| Bits { data, at: 0 })
        .ok_or(AudioError::Unsupported("only Vorbis is read in Ogg files"))
}

fn setup(mut bits: Bits, channels: usize) -> Result<Setup, AudioError> {
    let mut budget = BUDGET;
    let mut books = Vec::new();
    for _ in 0..bits.size(8)? + 1 {
        books.push(Codebook::read(&mut bits, &mut budget)?);
    }
    for _ in 0..bits.size(6)? + 1 {
        if bits.need(16)? != 0 {
            return Err(bad("bad time transform"));
        }
    }
    let mut floors = Vec::new();
    for _ in 0..bits.size(6)? + 1 {
        match bits.need(16)? {
            1 => floors.push(Floor::read(&mut bits, books.len())?),
            0 => return Err(AudioError::Unsupported("Vorbis floor type 0")),
            _ => return Err(bad("unknown floor type")),
        }
    }
    let mut residues = Vec::new();
    for _ in 0..bits.size(6)? + 1 {
        residues.push(Residue::read(&mut bits, &books)?);
    }
    let mut mappings = Vec::new();
    for _ in 0..bits.size(6)? + 1 {
        mappings.push(Mapping::read(
            &mut bits,
            channels,
            floors.len(),
            residues.len(),
        )?);
    }
    let mut modes = Vec::new();
    for _ in 0..bits.size(6)? + 1 {
        let long = bits.flag()?;
        let (window, transform) = (bits.need(16)?, bits.need(16)?);
        let mapping = bits.size(8)?;
        if window != 0 || transform != 0 || mapping >= mappings.len() {
            return Err(bad("bad mode"));
        }
        modes.push((long, mapping));
    }
    if !bits.flag()? {
        return Err(bad("a header is cut short"));
    }
    Ok(Setup {
        books,
        floors,
        residues,
        mappings,
        modes,
    })
}

/// The inverse MDCT of one block size, by way of a complex FFT a quarter of its length.
struct Transform {
    half: usize,
    /// Rotations before and after the FFT, and the FFT's roots of unity.
    pre: Vec<(f32, f32)>,
    post: Vec<(f32, f32)>,
    roots: Vec<(f32, f32)>,
}

fn turn(fraction: f64) -> (f32, f32) {
    let angle = -std::f64::consts::PI * fraction;
    (angle.cos() as f32, angle.sin() as f32)
}

fn times(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}

impl Transform {
    fn new(n: usize) -> Transform {
        let half = n / 2;
        let quarter = half / 2;
        let size = half as f64;
        Transform {
            half,
            pre: (0..quarter)
                .map(|m| turn((4 * m + 1) as f64 / (4.0 * size)))
                .collect(),
            post: (0..quarter).map(|p| turn(p as f64 / size)).collect(),
            roots: (0..quarter / 2)
                .map(|k| turn(2.0 * k as f64 / quarter as f64))
                .collect(),
        }
    }

    fn fft(&self, values: &mut [(f32, f32)]) {
        let n = values.len();
        let shift = usize::BITS - n.trailing_zeros();
        for i in 0..n {
            let j = i.reverse_bits() >> (shift % usize::BITS);
            if j > i {
                values.swap(i, j);
            }
        }
        let mut width = 2;
        while width <= n {
            let stride = n / width;
            for group in values.chunks_exact_mut(width) {
                let (low, high) = group.split_at_mut(width / 2);
                for ((a, b), root) in low
                    .iter_mut()
                    .zip(high)
                    .zip(self.roots.iter().step_by(stride))
                {
                    let t = times(*b, *root);
                    *b = (a.0 - t.0, a.1 - t.1);
                    *a = (a.0 + t.0, a.1 + t.1);
                }
            }
            width *= 2;
        }
    }

    /// Writes the `2 * spectrum.len()` samples of a spectrum into `out`.
    fn inverse(&self, spectrum: &[f32], out: &mut Vec<f32>) {
        let half = self.half;
        let get = |i: usize| spectrum.get(i).copied().unwrap_or(0.0);
        let mut values: Vec<(f32, f32)> = self
            .pre
            .iter()
            .enumerate()
            .map(|(m, &w)| times((get(2 * m), get(half - 1 - 2 * m)), w))
            .collect();
        self.fft(&mut values);
        // A cosine transform of the fourth kind, then its symmetries.
        let mut u = vec![0.0f32; half];
        for (p, (&v, &w)) in values.iter().zip(&self.post).enumerate() {
            let c = times(v, w);
            if let Some(o) = u.get_mut(2 * p) {
                *o = c.0;
            }
            if let Some(o) = u.get_mut(half - 1 - 2 * p) {
                *o = -c.1;
            }
        }
        let at = |i: usize| u.get(i).copied().unwrap_or(0.0);
        let quarter = half / 2;
        out.clear();
        out.extend((0..quarter).map(|i| at(i + quarter)));
        out.extend((quarter..quarter + half).map(|i| -at(half + quarter - 1 - i)));
        out.extend((half + quarter..2 * half).map(|i| -at(i - half - quarter)));
    }
}

/// Shapes a block with the slopes its neighbours share with it.
fn window(block: &mut [f32], left: usize, right: usize) {
    let n = block.len();
    let slope = |i: usize, width: usize| {
        let inner = ((i as f32 + 0.5) / width as f32 * std::f32::consts::FRAC_PI_2).sin();
        (std::f32::consts::FRAC_PI_2 * inner * inner).sin()
    };
    let left_start = n / 4 - left / 2;
    let right_start = 3 * n / 4 - right / 2;
    for (i, v) in block.iter_mut().enumerate() {
        if i < left_start {
            *v = 0.0;
        } else if i < left_start + left {
            *v *= slope(i - left_start, left);
        } else if i >= right_start + right {
            *v = 0.0;
        } else if i >= right_start {
            *v *= slope(right - 1 - (i - right_start), right);
        }
    }
}

struct Decoder {
    channels: usize,
    short: usize,
    long: usize,
    setup: Setup,
    transforms: [Transform; 2],
    gain: [f32; 256],
    /// The last block of each channel, waiting to overlap the next.
    previous: Vec<Vec<f32>>,
}

impl Decoder {
    /// Decodes an audio packet, adding the samples it finishes to `out`.
    fn packet(&mut self, data: &[u8], out: &mut [Vec<f32>]) -> Option<()> {
        let mut bits = Bits { data, at: 0 };
        if bits.read(1)? != 0 {
            return None;
        }
        let setup = &self.setup;
        let mode = bits.read(ilog(setup.modes.len() as u32 - 1))? as usize;
        let &(long, mapping) = setup.modes.get(mode)?;
        let n = if long { self.long } else { self.short };
        let (mut left, mut right) = (n / 2, n / 2);
        if long {
            if bits.read(1)? == 0 {
                left = self.short / 2;
            }
            if bits.read(1)? == 0 {
                right = self.short / 2;
            }
        }
        let mapping = setup.mappings.get(mapping)?;
        let mut floors = Vec::with_capacity(self.channels);
        for &submap in &mapping.mux {
            let &(floor, _) = mapping.submaps.get(submap)?;
            let floor = setup.floors.get(floor)?;
            floors.push(floor.decode(&mut bits, &setup.books).map(|y| (floor, y)));
        }
        // A silent channel coupled to a sounding one still has residue to decode.
        let mut wanted: Vec<bool> = floors.iter().map(Option::is_some).collect();
        for &(m, a) in &mapping.coupling {
            if wanted.get(m) == Some(&true) || wanted.get(a) == Some(&true) {
                for c in [m, a] {
                    if let Some(w) = wanted.get_mut(c) {
                        *w = true;
                    }
                }
            }
        }
        let mut residue = vec![vec![0.0f32; n / 2]; self.channels];
        for (submap, &(_, r)) in mapping.submaps.iter().enumerate() {
            let members: Vec<usize> = (0..self.channels)
                .filter(|&c| mapping.mux.get(c) == Some(&submap))
                .collect();
            let decode: Vec<bool> = members
                .iter()
                .map(|&c| wanted.get(c) == Some(&true))
                .collect();
            if members.is_empty() || !decode.contains(&true) {
                continue;
            }
            let r = setup.residues.get(r)?;
            if r.kind == 2 {
                // One vector with the channels' samples in turn.
                let count = members.len();
                let mut joined = [vec![0.0f32; n / 2 * count]];
                let _ = r.decode(&mut bits, &setup.books, &mut joined, &[true]);
                for (i, &c) in members.iter().enumerate() {
                    let values = joined.first()?.iter().skip(i).step_by(count);
                    for (o, &v) in residue.get_mut(c)?.iter_mut().zip(values) {
                        *o = v;
                    }
                }
            } else {
                let mut parts: Vec<Vec<f32>> = members.iter().map(|_| vec![0.0; n / 2]).collect();
                let _ = r.decode(&mut bits, &setup.books, &mut parts, &decode);
                for (part, &c) in parts.into_iter().zip(&members) {
                    *residue.get_mut(c)? = part;
                }
            }
        }
        for &(m, a) in mapping.coupling.iter().rev() {
            let mut angle = std::mem::take(residue.get_mut(a)?);
            for (m, a) in residue.get_mut(m)?.iter_mut().zip(&mut angle) {
                let (x, y) = (*m, *a);
                (*m, *a) = match (x > 0.0, y > 0.0) {
                    (true, true) => (x, x - y),
                    (true, false) => (x + y, x),
                    (false, true) => (x, x + y),
                    (false, false) => (x - y, x),
                };
            }
            *residue.get_mut(a)? = angle;
        }
        let transform = self.transforms.get(usize::from(long))?;
        let mut curve = vec![0.0f32; n / 2];
        for (((spectrum, floor), previous), out) in residue
            .iter_mut()
            .zip(&floors)
            .zip(&mut self.previous)
            .zip(out)
        {
            match floor {
                Some((floor, y)) => {
                    floor.curve(y, &self.gain, &mut curve);
                    for (s, c) in spectrum.iter_mut().zip(&curve) {
                        *s *= c;
                    }
                }
                None => spectrum.fill(0.0),
            }
            let mut block = Vec::with_capacity(n);
            transform.inverse(spectrum, &mut block);
            window(&mut block, left, right);
            let before = previous.len();
            if before > 0 {
                // From the middle of the last block to the middle of this one.
                for t in 0..before / 4 + n / 4 {
                    let old = previous.get(before / 2 + t).copied().unwrap_or(0.0);
                    let new = (n / 4 + t)
                        .checked_sub(before / 4)
                        .and_then(|i| block.get(i))
                        .copied()
                        .unwrap_or(0.0);
                    out.push(old + new);
                }
            }
            *previous = block;
        }
        Some(())
    }
}

/// Decodes a whole Ogg Vorbis file.
pub(crate) fn decode(data: &[u8]) -> Result<Sound, AudioError> {
    from_packets(&crate::ogg::packets(data)?)
}

fn from_packets(stream: &Packets) -> Result<Sound, AudioError> {
    let mut ident = header(stream.packets.first(), 1)?;
    if ident.need(32)? != 0 {
        return Err(AudioError::Unsupported("unknown Vorbis version"));
    }
    let channels = ident.size(8)?;
    let rate = ident.need(32)?;
    for _ in 0..3 {
        ident.need(32)?;
    }
    let (short, long) = (1usize << ident.need(4)?, 1usize << ident.need(4)?);
    if !(1..=2).contains(&channels) {
        return Err(AudioError::Unsupported("only mono and stereo"));
    }
    if rate == 0 || short < 64 || long > 8192 || short > long || !ident.flag()? {
        return Err(bad("bad identification header"));
    }
    header(stream.packets.get(1), 3)?;
    let setup = setup(header(stream.packets.get(2), 5)?, channels)?;
    let mut gain = [0.0f32; 256];
    // The floor's loudness table: even steps in decibels from about -140 dB to 0.
    for (i, g) in (0u16..).zip(gain.iter_mut()) {
        *g = 1.064_986_3e-7f64.powf(1.0 - f64::from(i) / 255.0) as f32;
    }
    let mut decoder = Decoder {
        channels,
        short,
        long,
        setup,
        transforms: [Transform::new(short), Transform::new(long)],
        gain,
        previous: vec![Vec::new(); channels],
    };
    let mut out = vec![Vec::new(); channels];
    for packet in stream.packets.iter().skip(3) {
        // A damaged packet is left out, as players do.
        let _ = decoder.packet(packet, &mut out);
        if out.first().is_some_and(|c| c.len() > MAX_FRAMES) {
            return Err(AudioError::TooLong);
        }
    }
    let mut frames = out.first().map_or(0, Vec::len);
    if let Some(end) = stream.end {
        frames = frames.min(usize::try_from(end).unwrap_or(usize::MAX));
    }
    let mut samples = Vec::with_capacity(frames * channels);
    for i in 0..frames {
        for channel in &out {
            let v = channel.get(i).copied().unwrap_or(0.0);
            samples.push(if v.is_finite() {
                v.clamp(-1.0, 1.0)
            } else {
                0.0
            });
        }
    }
    Sound::new(rate, channels as u8, samples).ok_or_else(|| bad("bad layout"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONO: &[u8] = include_bytes!("../tests/data/mono.ogg");
    const MONO_PCM: &[u8] = include_bytes!("../tests/data/mono.s16");
    const STEREO: &[u8] = include_bytes!("../tests/data/stereo.ogg");
    const STEREO_PCM: &[u8] = include_bytes!("../tests/data/stereo.s16");

    /// Compares with the samples libvorbis made of the same file, stored as 16-bit.
    fn matches(file: &[u8], pcm: &[u8], channels: u8, frames: usize) {
        let sound = decode(file).unwrap();
        assert_eq!((sound.channels(), sound.sample_rate()), (channels, 22_050));
        let expected: Vec<f32> = pcm
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0)
            .collect();
        // The length is the source's; ffmpeg's output is padded or short by part of a block.
        assert_eq!(sound.frames(), frames);
        assert!(expected.len() + 1024 > frames * usize::from(channels));
        let worst = sound
            .samples
            .iter()
            .zip(&expected)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(worst < 2.0 / 32768.0, "worst difference {worst}");
    }

    #[test]
    fn files_sound_as_libvorbis_decodes_them() {
        matches(MONO, MONO_PCM, 1, 6615);
        matches(STEREO, STEREO_PCM, 2, 7718);
    }

    #[test]
    fn damaged_files_are_refused_or_read_never_panicked_on() {
        for end in (0..STEREO.len()).step_by(7) {
            let _ = decode(&STEREO[..end]);
        }
        let mut flipped = STEREO.to_vec();
        flipped[100] ^= 1;
        assert!(decode(&flipped).is_err(), "the page checksum is checked");
        // Past the checksum: damage the packets themselves, headers and audio alike.
        let whole = crate::ogg::packets(STEREO).unwrap();
        for packet in 0..whole.packets.len().min(8) {
            let length = whole.packets[packet].len();
            for at in (0..length).step_by(1 + length / 400) {
                for mask in [0x01, 0x80, 0xff] {
                    let mut stream = Packets {
                        packets: whole.packets.clone(),
                        end: whole.end,
                    };
                    stream.packets[packet][at] ^= mask;
                    let _ = from_packets(&stream);
                }
            }
            let mut stream = Packets {
                packets: whole.packets.clone(),
                end: whole.end,
            };
            stream.packets[packet].truncate(length / 2);
            let _ = from_packets(&stream);
        }
    }
}
