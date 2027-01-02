// SPDX-License-Identifier: MIT
//! The icons inside a Windows program, found through its table of resources and written over with
//! a game's own. The player is built with bitmaps of known sizes, so a game's take exactly their
//! place and nothing in the program moves.
//!
//! Every number read from the program is checked: a damaged one is an [`ExportError`].

use crate::icon::{bitmap_len, Icon};
use crate::ExportError;

/// The kind of resource that holds one picture of an icon.
const ICON: u32 = 3;
/// Most sections and entries of a table looked at.
const MOST: usize = 256;

fn u16_at(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(2)?)?;
    Some(usize::from(u16::from_le_bytes(bytes.try_into().ok()?)))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

fn usize_at(bytes: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u32_at(bytes, at)?).ok()
}

/// The parts of a program and where each is: its address once loaded, and in the file.
struct Program<'a> {
    bytes: &'a [u8],
    sections: Vec<[usize; 3]>,
    /// Where the table of resources is in the file.
    resources: usize,
}

impl Program<'_> {
    fn read(bytes: &[u8]) -> Option<Program<'_>> {
        let head = usize_at(bytes, 0x3c)?;
        if !bytes.starts_with(b"MZ") || bytes.get(head..head.checked_add(4)?)? != b"PE\0\0" {
            return None;
        }
        let count = u16_at(bytes, head + 6)?.min(MOST);
        let optional = head + 24;
        // The 64-bit form has wider fields before the list of tables.
        let tables = optional
            + if u16_at(bytes, optional)? == 0x20b {
                112
            } else {
                96
            };
        let first = optional + u16_at(bytes, head + 20)?;
        let sections = (0..count)
            .map(|i| {
                let at = first + 40 * i;
                Some([
                    usize_at(bytes, at + 12)?,
                    usize_at(bytes, at + 16)?,
                    usize_at(bytes, at + 20)?,
                ])
            })
            .collect::<Option<Vec<_>>>()?;
        let mut program = Program {
            bytes,
            sections,
            resources: 0,
        };
        // Resources are the third table.
        program.resources = program.in_file(usize_at(bytes, tables + 16)?)?;
        Some(program)
    }

    /// Where in the file what is loaded at `address` is.
    fn in_file(&self, address: usize) -> Option<usize> {
        self.sections.iter().find_map(|[loaded, len, file]| {
            let into = address.checked_sub(*loaded)?;
            (into < *len).then(|| file.checked_add(into))?
        })
    }

    /// What the table `at` bytes into the resources lists: each one's number and where it is.
    fn table(&self, at: usize) -> Vec<(u32, usize)> {
        let read = || {
            let at = self.resources.checked_add(at)?;
            let count = u16_at(self.bytes, at + 12)? + u16_at(self.bytes, at + 14)?;
            (0..count.min(MOST))
                .map(|i| {
                    let entry = at + 16 + 8 * i;
                    Some((u32_at(self.bytes, entry)?, usize_at(self.bytes, entry + 4)?))
                })
                .collect::<Option<Vec<_>>>()
        };
        read().unwrap_or_default()
    }

    /// Where in the file each picture of an icon is, and how long.
    fn icons(&self) -> Vec<(usize, usize)> {
        // The first bit says that a table follows, and not the resource itself.
        const TABLE: usize = 0x8000_0000;
        let inside = |found: usize| match found & TABLE {
            0 => Vec::new(),
            _ => self.table(found & !TABLE),
        };
        let mut icons = Vec::new();
        for (kind, by_name) in self.table(0) {
            if kind != ICON {
                continue;
            }
            for (_, by_language) in inside(by_name) {
                for (_, found) in inside(by_language) {
                    let place = || {
                        let at = self.resources.checked_add(found)?;
                        let start = self.in_file(usize_at(self.bytes, at)?)?;
                        Some((start, usize_at(self.bytes, at + 4)?))
                    };
                    icons.extend(place());
                }
            }
        }
        icons
    }
}

/// Puts `icon` in place of the icons of the Windows program in `program`.
pub(crate) fn put_icon(program: &mut [u8], icon: &Icon) -> Result<(), ExportError> {
    let none = || ExportError::new("this player for Windows has no icon to put the game's over");
    let places = Program::read(program).ok_or_else(none)?.icons();
    if places.is_empty() {
        return Err(none());
    }
    for (at, len) in places {
        let place = at
            .checked_add(len)
            .and_then(|end| program.get_mut(at..end))
            .ok_or_else(none)?;
        let side = u32_at(place, 4).unwrap_or(0);
        if side == 0 || side > 256 || bitmap_len(side) != len || u32_at(place, 0) != Some(40) {
            return Err(none());
        }
        place.copy_from_slice(&icon.at(side).bitmap());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOADED: u32 = 0x5000;
    const FILE: usize = 0x200;

    /// A program with nothing but the icons of `sides`, laid out as a linker does.
    fn program(sides: &[u32]) -> Vec<u8> {
        let mut rsrc: Vec<u8> = Vec::new();
        let table = |out: &mut Vec<u8>, entries: &[(u32, u32)]| {
            out.extend_from_slice(&[0; 14]);
            out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
            for (id, at) in entries {
                out.extend_from_slice(&id.to_le_bytes());
                out.extend_from_slice(&at.to_le_bytes());
            }
        };
        let n = sides.len() as u32;
        const SUB: u32 = 0x8000_0000;
        // Two kinds, so the icons are not simply the first.
        table(&mut rsrc, &[(3, SUB | 32), (16, SUB | 0xFFFF)]);
        let languages = 32 + 16 + 8 * n;
        let entries: Vec<(u32, u32)> = (0..n)
            .map(|i| (i + 1, SUB | (languages + 24 * i)))
            .collect();
        table(&mut rsrc, &entries);
        let datas = languages + 24 * n;
        for i in 0..n {
            table(&mut rsrc, &[(1033, datas + 16 * i)]);
        }
        let mut at = datas + 16 * n;
        for side in sides {
            let len = bitmap_len(*side) as u32;
            for v in [LOADED + at, len, 0, 0] {
                rsrc.extend_from_slice(&v.to_le_bytes());
            }
            at += len;
        }
        for side in sides {
            let blank = Icon::read(&crate::icon::tests_png(*side)).unwrap();
            rsrc.extend_from_slice(&blank.bitmap());
        }

        let mut out = vec![0; FILE];
        out[..2].copy_from_slice(b"MZ");
        out[0x3c] = 0x40;
        out[0x40..0x44].copy_from_slice(b"PE\0\0");
        out[0x46] = 1;
        out[0x54] = 240;
        out[0x58..0x5a].copy_from_slice(&0x20bu16.to_le_bytes());
        let mut word = |at: usize, v: u32| out[at..at + 4].copy_from_slice(&v.to_le_bytes());
        word(0x58 + 112 + 16, LOADED);
        let section = 0x58 + 240;
        word(section + 12, LOADED);
        word(section + 16, rsrc.len() as u32);
        word(section + 20, FILE as u32);
        out.extend_from_slice(&rsrc);
        out.extend_from_slice(b"after");
        out
    }

    #[test]
    fn a_games_icon_takes_the_place_of_each_of_the_players() {
        let icon = Icon::read(&crate::icon::tests_png(64)).unwrap();
        let plain = program(&[16, 48, 256]);
        let mut changed = plain.clone();
        put_icon(&mut changed, &icon).unwrap();
        assert_eq!(changed.len(), plain.len());
        for side in [16, 48, 256] {
            let bitmap = icon.at(side).bitmap();
            let found = changed.windows(bitmap.len()).any(|w| w == bitmap);
            assert!(found, "{side}");
        }
        assert!(changed.ends_with(b"after"));
        assert_eq!(changed[..FILE], plain[..FILE]);
    }

    #[test]
    fn a_program_with_no_icon_or_a_damaged_one_is_an_error() {
        let icon = Icon::read(&crate::icon::tests_png(16)).unwrap();
        for bad in [&b""[..], b"MZ", b"\x7fELF and more", &program(&[])] {
            assert!(put_icon(&mut bad.to_vec(), &icon).is_err());
        }
        // Cut anywhere, or with any byte of its tables wrong, it never panics.
        let whole = program(&[16, 24]);
        for cut in 0..whole.len() {
            let _ = put_icon(&mut whole[..cut].to_vec(), &icon);
        }
        for at in 0..FILE + 200 {
            for value in [0, 1, 0x7f, 0x80, 0xff] {
                let mut wrong = whole.clone();
                wrong[at] = value;
                let _ = put_icon(&mut wrong, &icon);
            }
        }
    }
}
