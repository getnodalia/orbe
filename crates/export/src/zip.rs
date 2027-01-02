// SPDX-License-Identifier: MIT
//! A small zip writer: files kept as they are (not compressed) with the Unix permissions that make
//! a program runnable, which a file written on Windows cannot have by itself.

use crate::crc::crc32;
use crate::ExportError;
use std::io::Write;

/// The mode of a program and of a plain file, as Unix writes them (`0o100000` is a regular file).
const PROGRAM: u32 = 0o100_755;
const PLAIN: u32 = 0o100_644;
/// 1 January 1980, the first day a zip can say, so the same game always makes the same file.
const DATE: u16 = 0x21;
/// Names are UTF-8.
const UTF8: u16 = 0x0800;

/// A zip being written to `out`.
pub(crate) struct Zip<W: Write> {
    out: W,
    at: u64,
    directory: Vec<u8>,
    count: u16,
}

fn too_large() -> ExportError {
    ExportError::new("the game is too large for a zip file (4 GB)")
}

fn io(e: std::io::Error) -> ExportError {
    ExportError::new(e.to_string())
}

impl<W: Write> Zip<W> {
    pub(crate) fn new(out: W) -> Zip<W> {
        Zip {
            out,
            at: 0,
            directory: Vec::new(),
            count: 0,
        }
    }

    /// Adds the file `name` (with `/` between folders).
    pub(crate) fn add(
        &mut self,
        name: &str,
        bytes: &[u8],
        program: bool,
    ) -> Result<(), ExportError> {
        let size = u32::try_from(bytes.len()).map_err(|_| too_large())?;
        let offset = u32::try_from(self.at).map_err(|_| too_large())?;
        let name_len =
            u16::try_from(name.len()).map_err(|_| ExportError::new("a file name is too long"))?;
        let count = self.count.checked_add(1).ok_or_else(too_large)?;
        // What the entry and the directory say alike, from the flags to the name's length.
        let mut shared = Vec::with_capacity(24);
        for v in [UTF8, 0, 0, DATE] {
            shared.extend_from_slice(&v.to_le_bytes());
        }
        for v in [crc32(bytes), size, size] {
            shared.extend_from_slice(&v.to_le_bytes());
        }
        shared.extend_from_slice(&name_len.to_le_bytes());
        shared.extend_from_slice(&[0, 0]);

        let mut entry = b"PK\x03\x04\x14\x00".to_vec();
        entry.extend_from_slice(&shared);
        entry.extend_from_slice(name.as_bytes());
        self.out.write_all(&entry).map_err(io)?;
        self.out.write_all(bytes).map_err(io)?;
        self.at += entry.len() as u64 + u64::from(size);

        // "Made by" says Unix (3), so the mode below is read.
        self.directory
            .extend_from_slice(b"PK\x01\x02\x14\x03\x14\x00");
        self.directory.extend_from_slice(&shared);
        // No comment, first disk, no internal attributes.
        self.directory.extend_from_slice(&[0; 6]);
        let mode = if program { PROGRAM } else { PLAIN };
        self.directory
            .extend_from_slice(&(mode << 16).to_le_bytes());
        self.directory.extend_from_slice(&offset.to_le_bytes());
        self.directory.extend_from_slice(name.as_bytes());
        self.count = count;
        Ok(())
    }

    /// Writes the directory that ends the file.
    pub(crate) fn finish(mut self) -> Result<(), ExportError> {
        let offset = u32::try_from(self.at).map_err(|_| too_large())?;
        let size = u32::try_from(self.directory.len()).map_err(|_| too_large())?;
        let mut end = b"PK\x05\x06\0\0\0\0".to_vec();
        for _ in 0..2 {
            end.extend_from_slice(&self.count.to_le_bytes());
        }
        end.extend_from_slice(&size.to_le_bytes());
        end.extend_from_slice(&offset.to_le_bytes());
        end.extend_from_slice(&[0, 0]);
        self.out.write_all(&self.directory).map_err(io)?;
        self.out.write_all(&end).map_err(io)?;
        self.out.flush().map_err(io)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_is_what_readers_look_for() {
        let mut bytes = Vec::new();
        let mut zip = Zip::new(&mut bytes);
        zip.add("a/juego", b"hola", true).unwrap();
        zip.add("ñ.txt", b"", false).unwrap();
        zip.finish().unwrap();
        // The entry: its bytes come right after its 30-byte header and its name.
        assert!(bytes.starts_with(b"PK\x03\x04"));
        assert_eq!(&bytes[30..41], b"a/juegohola");
        let end = bytes.len() - 22;
        assert_eq!(&bytes[end..end + 4], b"PK\x05\x06");
        assert_eq!(&bytes[end + 10..end + 12], &[2, 0]);
        let at = u32::from_le_bytes(bytes[end + 16..end + 20].try_into().unwrap()) as usize;
        assert_eq!(&bytes[at..at + 4], b"PK\x01\x02");
        let mode = u32::from_le_bytes(bytes[at + 38..at + 42].try_into().unwrap()) >> 16;
        assert_eq!(mode & 0o777, 0o755);
        // The second one begins where the directory says.
        let second = at + 46 + "a/juego".len();
        let from = u32::from_le_bytes(bytes[second + 42..second + 46].try_into().unwrap());
        assert_eq!(&bytes[from as usize..from as usize + 4], b"PK\x03\x04");
    }
}
