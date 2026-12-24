// SPDX-License-Identifier: MIT
//! The Ogg container (RFC 3533): the packets of the first stream in the file.

use crate::AudioError;

/// Most bytes all the packets of a file may hold.
const MAX_BYTES: usize = 256 * 1024 * 1024;

/// The packets of the first logical stream, and the position the last page says it ends at.
pub(crate) struct Packets {
    pub packets: Vec<Vec<u8>>,
    pub end: Option<u64>,
}

fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    for (i, entry) in (0u32..).zip(table.iter_mut()) {
        *entry = (0..8).fold(i << 24, |r, _| {
            if r & 0x8000_0000 != 0 {
                (r << 1) ^ 0x04c1_1db7
            } else {
                r << 1
            }
        });
    }
    table
}

pub(crate) fn packets(data: &[u8]) -> Result<Packets, AudioError> {
    let cut = || AudioError::Malformed("an Ogg page is cut short");
    let table = crc_table();
    let mut out = Packets {
        packets: Vec::new(),
        end: None,
    };
    let mut serial = None;
    let mut open: Vec<u8> = Vec::new();
    let mut total = 0usize;
    let mut at = 0usize;
    while at < data.len() {
        let header = data.get(at..at.saturating_add(27)).ok_or_else(cut)?;
        if header.get(0..5) != Some(b"OggS\0") {
            return Err(AudioError::Malformed("not an Ogg page"));
        }
        let segments = usize::from(header.get(26).copied().unwrap_or(0));
        let lacing = data.get(at + 27..at + 27 + segments).ok_or_else(cut)?;
        let body: usize = lacing.iter().map(|&l| usize::from(l)).sum();
        let end = at + 27 + segments + body;
        let page = data.get(at..end).ok_or_else(cut)?;
        let field = |range: std::ops::Range<usize>| {
            header.get(range).map_or(0, |b| {
                b.iter().rev().fold(0u64, |v, &b| v << 8 | u64::from(b))
            })
        };
        let crc = (0usize..).zip(page).fold(0u32, |crc, (i, &b)| {
            // The checksum is taken with its own field as zero.
            let b = if (22..26).contains(&i) { 0 } else { b };
            let index = ((crc >> 24) as u8 ^ b) as usize;
            (crc << 8) ^ table.get(index).copied().unwrap_or(0)
        });
        if u64::from(crc) != field(22..26) {
            return Err(AudioError::Malformed("an Ogg page is damaged"));
        }
        at = end;
        let this = field(14..18);
        if *serial.get_or_insert(this) != this {
            continue;
        }
        let continued = header.get(5).is_some_and(|&f| f & 1 != 0);
        if !continued {
            open.clear();
        }
        let mut from = 27 + segments;
        for &length in lacing {
            let piece = page.get(from..from + usize::from(length)).ok_or_else(cut)?;
            from += usize::from(length);
            total += piece.len();
            if total > MAX_BYTES {
                return Err(AudioError::TooLong);
            }
            open.extend_from_slice(piece);
            if length < 255 {
                out.packets.push(std::mem::take(&mut open));
            }
        }
        let position = field(6..14);
        if position != u64::MAX {
            out.end = Some(position);
        }
    }
    Ok(out)
}
