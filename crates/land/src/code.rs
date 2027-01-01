// SPDX-License-Identifier: MIT
//! How a terrain is written in a scene: whole numbers in base 64, each the difference with what the
//! points before it foretell, so smooth ground takes a letter or two for each point and flat
//! ground next to nothing.

use crate::{Land, DETAILS, TALLEST};

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// How many steps of height there are in a metre.
const STEPS: f32 = 1024.0;

/// Writes whole numbers, with runs of zeros in one.
#[derive(Default)]
struct Writer {
    out: String,
    zeros: u64,
}

impl Writer {
    fn digits(&mut self, mut v: u64) {
        loop {
            let more = if v >= 32 { 32 } else { 0 };
            let digit = (v & 31) as usize | more;
            self.out
                .push(char::from(LETTERS.get(digit).copied().unwrap_or(b'A')));
            v >>= 5;
            if v == 0 {
                return;
            }
        }
    }

    fn rest(&mut self) {
        if self.zeros > 0 {
            let run = self.zeros - 1;
            self.zeros = 0;
            self.digits(0);
            self.digits(run);
        }
    }

    fn put(&mut self, v: i64) {
        if v == 0 {
            self.zeros += 1;
            return;
        }
        self.rest();
        // The sign goes in the lowest bit.
        self.digits(((v << 1) ^ (v >> 63)) as u64);
    }
}

/// Reads what [`Writer`] wrote.
struct Reader<'a> {
    from: std::slice::Iter<'a, u8>,
    zeros: u64,
}

impl Reader<'_> {
    fn digits(&mut self) -> Option<u64> {
        let (mut v, mut shift) = (0_u64, 0);
        loop {
            let digit = match *self.from.next()? {
                c @ b'A'..=b'Z' => c - b'A',
                c @ b'a'..=b'z' => c - b'a' + 26,
                c @ b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            v |= u64::from(digit & 31) << shift;
            shift += 5;
            if digit & 32 == 0 {
                return Some(v);
            }
            if shift > 40 {
                return None;
            }
        }
    }

    fn take(&mut self) -> Option<i64> {
        if self.zeros > 0 {
            self.zeros -= 1;
            return Some(0);
        }
        let v = self.digits()?;
        if v == 0 {
            self.zeros = self.digits()?;
            return Some(0);
        }
        Some((v >> 1) as i64 ^ -((v & 1) as i64))
    }
}

fn steps(h: f32) -> i64 {
    (h.clamp(-TALLEST, TALLEST) * STEPS).round() as i64
}

/// What the points before number `i` say it will be: as much over the one above as the one before
/// is over the one above that.
fn guess(before: &[i64], i: usize, across: usize) -> i64 {
    let at = |back: usize| {
        i.checked_sub(back)
            .and_then(|i| before.get(i))
            .copied()
            .unwrap_or(0)
    };
    match (i % across, i >= across) {
        (0, _) => at(across),
        (_, false) => at(1),
        _ => at(1) + at(across) - at(across + 1),
    }
}

impl Land {
    /// Puts each height where writing it would.
    pub(crate) fn round(&mut self) {
        for h in &mut self.heights {
            *h = steps(*h) as f32 / STEPS;
        }
    }

    /// The terrain as the text a scene keeps; nothing when it is bare. Heights are kept to a
    /// thousandth of a metre.
    pub fn encode(&self) -> String {
        if self.is_bare() {
            return String::new();
        }
        let across = self.cells + 1;
        let whole: Vec<i64> = self.heights.iter().map(|h| steps(*h)).collect();
        let mut out = Writer {
            out: format!("1;{};", self.cells),
            zeros: 0,
        };
        for (i, v) in whole.iter().enumerate() {
            out.put(v - guess(&whole, i, across));
        }
        out.rest();
        for channel in 0..3 {
            out.out.push(';');
            let plane: Vec<i64> = self
                .layers
                .iter()
                .map(|l| l.get(channel).copied().map_or(0, i64::from))
                .collect();
            for (i, v) in plane.iter().enumerate() {
                out.put(v - guess(&plane, i, across));
            }
            out.rest();
        }
        if self.has_holes() {
            out.out.push(';');
            let open: Vec<i64> = self.open.iter().map(|v| i64::from(*v)).collect();
            for (i, v) in open.iter().enumerate() {
                out.put(v - guess(&open, i, across));
            }
            out.rest();
        }
        out.out
    }

    /// Reads what [`Land::encode`] wrote. `None` when it is not that.
    pub fn decode(text: &str) -> Option<Land> {
        let mut parts = text.split(';');
        if parts.next()? != "1" {
            return None;
        }
        let cells: usize = parts.next()?.parse().ok()?;
        if !DETAILS.contains(&cells) {
            return None;
        }
        let across = cells + 1;
        let plane = |text: &str, most: i64| -> Option<Vec<i64>> {
            let mut from = Reader {
                from: text.as_bytes().iter(),
                zeros: 0,
            };
            let mut out = Vec::with_capacity(across * across);
            for i in 0..across * across {
                let v = guess(&out, i, across).checked_add(from.take()?)?;
                if v.abs() > most {
                    return None;
                }
                out.push(v);
            }
            Some(out)
        };
        let heights = plane(parts.next()?, steps(TALLEST))?;
        let mut shares = || plane(parts.next()?, 255);
        let (b, c, d) = (shares()?, shares()?, shares()?);
        // Only those with holes say where.
        let open = match parts.next() {
            Some(text) => plane(text, 255)?,
            None => Vec::new(),
        };
        let byte = |v: &i64| u8::try_from(*v).unwrap_or(0);
        let mut land = Land {
            cells,
            heights: heights.iter().map(|v| *v as f32 / STEPS).collect(),
            layers: b
                .iter()
                .zip(&c)
                .zip(&d)
                .map(|((b, c), d)| [byte(b), byte(c), byte(d)])
                .collect(),
            open: open.iter().map(byte).collect(),
        };
        land.trim();
        Some(land)
    }
}
