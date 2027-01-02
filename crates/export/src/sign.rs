// SPDX-License-Identifier: MIT
//! The signature of an exported Mac app. macOS starts no program for Apple silicon without one,
//! and says that a downloaded app is damaged when its files are not the ones its signature
//! lists, so a game is signed after it is put together, whatever system it is made on.
//!
//! The signature is an "ad hoc" one: it says that nothing changed, not who made it. Whoever has
//! an Apple certificate signs the app again with it.

use crate::page::to_base64;
use crate::ExportError;
use sha2::{Digest, Sha256};

/// Where the list of an app's files goes, from its `Contents` folder.
pub(crate) const SEAL: &str = "_CodeSignature/CodeResources";

/// A program for one processor, 64 bits.
const THIN: u32 = 0xfeed_facf;
/// Programs for several processors in one file.
const FAT: u32 = 0xcafe_babe;
/// The part of the header that goes before its commands.
const HEADER: usize = 32;
const LC_SEGMENT_64: u32 = 0x19;
const LC_CODE_SIGNATURE: u32 = 0x1d;
/// How long the command that says where the signature is.
const SIGNATURE_COMMAND: usize = 16;
/// The code is checked by pages of this many bytes.
const PAGE: usize = 4096;
/// A digest.
const HASH: usize = 32;
/// The fields of a code directory before its name.
const DIRECTORY: usize = 88;
/// More than the kinds of processor there are.
const MOST_PROGRAMS: u32 = 16;

/// The files of an app that its signature speaks for.
pub(crate) struct Sealed<'a> {
    /// The app's identifier, the one in its `Info.plist`.
    pub(crate) identifier: &'a str,
    /// Its `Info.plist`.
    pub(crate) info: &'a [u8],
    /// The list [`seal`] makes.
    pub(crate) seal: &'a [u8],
}

/// The list of an app's resources, each with its path from `Contents`.
pub(crate) fn seal(resources: &[(&str, &[u8])]) -> String {
    let mut resources = resources.to_vec();
    resources.sort_by_key(|(path, _)| *path);
    let files: String = resources
        .iter()
        .map(|(path, bytes)| {
            let hash = to_base64(&Sha256::digest(bytes));
            format!("<key>{path}</key><dict><key>hash2</key><data>{hash}</data></dict>\n")
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
<key>files</key><dict/>
<key>files2</key><dict>
{files}</dict>
<key>rules</key><dict>
<key>^Resources/</key><true/>
<key>^version.plist$</key><true/>
</dict>
<key>rules2</key><dict>
<key>.*\.dSYM($|/)</key><dict><key>weight</key><real>11</real></dict>
<key>^(.*/)?\.DS_Store$</key><dict><key>omit</key><true/><key>weight</key><real>2000</real></dict>
<key>^.*</key><true/>
<key>^Info\.plist$</key><dict><key>omit</key><true/><key>weight</key><real>20</real></dict>
<key>^PkgInfo$</key><dict><key>omit</key><true/><key>weight</key><real>20</real></dict>
<key>^[^/]+$</key><dict><key>nested</key><true/><key>weight</key><real>10</real></dict>
<key>^Resources/</key><dict><key>weight</key><real>20</real></dict>
</dict>
</dict>
</plist>
"#
    )
}

/// `program` signed as the one of the app `sealed` tells about, in place of any signature it had.
pub(crate) fn sign(program: &[u8], sealed: &Sealed) -> Result<Vec<u8>, ExportError> {
    if be32(program, 0)? != FAT {
        return sign_one(program, sealed);
    }
    let count = be32(program, 4)?;
    if count == 0 || count > MOST_PROGRAMS {
        return Err(damaged());
    }
    let mut out = slice(program, 0, 8)?.to_vec();
    let mut programs = Vec::new();
    for n in 0..size(count)? {
        let entry = 8 + n * 20;
        let (at, len) = (be32(program, entry + 8)?, be32(program, entry + 12)?);
        let align = be32(program, entry + 16)?;
        if align > 16 {
            return Err(damaged());
        }
        programs.push((
            slice(program, entry, 8)?,
            align,
            sign_one(slice(program, size(at)?, size(len)?)?, sealed)?,
        ));
    }
    let mut at = 8 + programs.len() * 20;
    for (kind, align, signed) in &programs {
        at = at.next_multiple_of(1 << align);
        out.extend_from_slice(kind);
        for field in [word(at)?, word(signed.len())?, *align] {
            out.extend_from_slice(&field.to_be_bytes());
        }
        at += signed.len();
    }
    for (_, align, signed) in &programs {
        out.resize(out.len().next_multiple_of(1 << align), 0);
        out.extend_from_slice(signed);
    }
    Ok(out)
}

/// What signing needs to know of a program for one processor.
struct Layout {
    /// How many commands its header has, and how long they are.
    commands: (u32, usize),
    /// Where its code starts and how long it is.
    text: (u64, u64),
    /// Where the command for its last segment is, and where that segment starts.
    last: (usize, u64),
    /// Where the command for its signature is, and where the signature starts.
    signature: Option<(usize, usize)>,
    /// Where the first thing after the commands is.
    first: usize,
}

fn layout(program: &[u8]) -> Result<Layout, ExportError> {
    if le32(program, 0)? != THIN {
        return Err(ExportError::new("the player is not a program for macOS"));
    }
    let count = le32(program, 16)?;
    let length = size(le32(program, 20)?)?;
    let end = HEADER.checked_add(length).ok_or_else(damaged)?;
    slice(program, 0, end)?;
    let (mut text, mut last, mut signature) = (None, None, None);
    let mut first = program.len();
    let mut at = HEADER;
    for _ in 0..count {
        let (kind, long) = (le32(program, at)?, size(le32(program, at + 4)?)?);
        if long < 8 || at + long > end {
            return Err(damaged());
        }
        if kind == LC_CODE_SIGNATURE {
            signature = Some((at, size(le32(program, at + 8)?)?));
        } else if kind == LC_SEGMENT_64 {
            let (from, len) = (le64(program, at + 40)?, le64(program, at + 48)?);
            let name = slice(program, at + 8, 16)?;
            if name.starts_with(b"__TEXT\0") {
                text = Some((from, len));
                for n in 0..size(le32(program, at + 64)?)? {
                    let section = 72 + n * 80;
                    if section + 80 > long {
                        return Err(damaged());
                    }
                    let start = size(le32(program, at + section + 48)?)?;
                    if start > 0 {
                        first = first.min(start);
                    }
                }
            } else if name.starts_with(b"__LINKEDIT\0") {
                last = Some((at, from));
            }
        }
        at += long;
    }
    Ok(Layout {
        commands: (count, length),
        text: text.ok_or_else(damaged)?,
        last: last.ok_or_else(damaged)?,
        signature,
        first,
    })
}

/// `program`, for one processor, signed.
fn sign_one(program: &[u8], sealed: &Sealed) -> Result<Vec<u8>, ExportError> {
    let layout = layout(program)?;
    let mut out = match layout.signature {
        Some((_, start)) => slice(program, 0, start)?.to_vec(),
        None => program.to_vec(),
    };
    out.resize(out.len().next_multiple_of(16), 0);
    let code = out.len();
    let command = match layout.signature {
        Some((command, _)) => command,
        None => {
            let (count, length) = layout.commands;
            let command = HEADER + length;
            if command + SIGNATURE_COMMAND > layout.first {
                return Err(ExportError::new(
                    "the player has no room for its signature: sign it with codesign first",
                ));
            }
            put(&mut out, 16, &(count + 1).to_le_bytes())?;
            put(
                &mut out,
                20,
                &word(length + SIGNATURE_COMMAND)?.to_le_bytes(),
            )?;
            put(&mut out, command, &LC_CODE_SIGNATURE.to_le_bytes())?;
            let long = word(SIGNATURE_COMMAND)?;
            put(&mut out, command + 4, &long.to_le_bytes())?;
            command
        }
    };
    let long = signature_len(sealed.identifier, code);
    put(&mut out, command + 8, &word(code)?.to_le_bytes())?;
    put(&mut out, command + 12, &word(long)?.to_le_bytes())?;
    // The signature is the end of the last segment, which grows or shrinks with it.
    let (segment, from) = layout.last;
    let whole = u64::try_from(code + long).map_err(|_| damaged())?;
    let len = whole.checked_sub(from).ok_or_else(damaged)?;
    put(&mut out, segment + 48, &len.to_le_bytes())?;
    put(
        &mut out,
        segment + 32,
        &len.next_multiple_of(0x4000).to_le_bytes(),
    )?;
    let signature = signature(&out, sealed, layout.text)?;
    out.extend_from_slice(&signature);
    // Its length is written in the code it speaks for, so both have to agree.
    if out.len() == code + long {
        Ok(out)
    } else {
        Err(damaged())
    }
}

/// The requirements of an app that asks for none.
fn requirements() -> Vec<u8> {
    blob(0xfade_0c01, &0u32.to_be_bytes())
}

/// The place of a signature by somebody, which these have not.
fn signer() -> Vec<u8> {
    blob(0xfade_0b01, &[])
}

/// `body` with what it is and how long it is before.
fn blob(magic: u32, body: &[u8]) -> Vec<u8> {
    let long = u32::try_from(body.len() + 8).unwrap_or(u32::MAX);
    let mut out = magic.to_be_bytes().to_vec();
    out.extend_from_slice(&long.to_be_bytes());
    out.extend_from_slice(body);
    out
}

/// Digests of the code directory that are not of code: of `Info.plist`, the requirements and the
/// list of files.
const SPECIAL: usize = 3;
/// What a signature starts with: its three parts and where each one is.
const INDEX: usize = 12 + 3 * 8;

/// How long the signature of `code` bytes is.
fn signature_len(identifier: &str, code: usize) -> usize {
    let hashes = SPECIAL + code.div_ceil(PAGE);
    let directory = DIRECTORY + identifier.len() + 1 + hashes * HASH;
    INDEX + directory + requirements().len() + signer().len()
}

/// The signature of `code`, whose instructions are at `text`.
fn signature(code: &[u8], sealed: &Sealed, text: (u64, u64)) -> Result<Vec<u8>, ExportError> {
    let requirements = requirements();
    let named = DIRECTORY + sealed.identifier.len() + 1;
    let mut body = Vec::new();
    for field in [
        0x2_0400,                         // the form of what follows
        2,                                // ad hoc
        word(named + SPECIAL * HASH)?,    // where the digests of the code are
        word(DIRECTORY)?,                 // where the name is
        word(SPECIAL)?,                   // digests before those of the code
        word(code.len().div_ceil(PAGE))?, // digests of the code
        word(code.len())?,                // how much code
    ] {
        body.extend_from_slice(&field.to_be_bytes());
    }
    // Digests of 32 bytes, SHA-256, no platform, pages of 2^12 bytes.
    body.extend_from_slice(&[32, 2, 0, 12]);
    // Nothing scattered, no team, no other length.
    body.extend_from_slice(&[0; 24]);
    // Where the instructions are, and that this is an app's main program.
    for field in [text.0, text.1, 1] {
        body.extend_from_slice(&field.to_be_bytes());
    }
    body.extend_from_slice(sealed.identifier.as_bytes());
    body.push(0);
    for special in [sealed.seal, &requirements, sealed.info] {
        body.extend_from_slice(&Sha256::digest(special));
    }
    for page in code.chunks(PAGE) {
        body.extend_from_slice(&Sha256::digest(page));
    }
    let directory = blob(0xfade_0c02, &body);
    let mut index = 3u32.to_be_bytes().to_vec();
    let mut parts = Vec::new();
    for (kind, part) in [(0u32, directory), (2, requirements), (0x1_0000, signer())] {
        index.extend_from_slice(&kind.to_be_bytes());
        index.extend_from_slice(&word(INDEX + parts.len())?.to_be_bytes());
        parts.extend_from_slice(&part);
    }
    index.extend_from_slice(&parts);
    Ok(blob(0xfade_0cc0, &index))
}

fn damaged() -> ExportError {
    ExportError::new("the player for macOS is damaged")
}

fn size(value: u32) -> Result<usize, ExportError> {
    usize::try_from(value).map_err(|_| damaged())
}

fn word(value: usize) -> Result<u32, ExportError> {
    u32::try_from(value).map_err(|_| ExportError::new("the player is too large to sign"))
}

fn slice(bytes: &[u8], at: usize, len: usize) -> Result<&[u8], ExportError> {
    at.checked_add(len)
        .and_then(|end| bytes.get(at..end))
        .ok_or_else(damaged)
}

fn put(bytes: &mut [u8], at: usize, value: &[u8]) -> Result<(), ExportError> {
    let place = at
        .checked_add(value.len())
        .and_then(|end| bytes.get_mut(at..end))
        .ok_or_else(damaged)?;
    place.copy_from_slice(value);
    Ok(())
}

fn four(bytes: &[u8], at: usize) -> Result<[u8; 4], ExportError> {
    slice(bytes, at, 4)?.try_into().map_err(|_| damaged())
}

fn be32(bytes: &[u8], at: usize) -> Result<u32, ExportError> {
    four(bytes, at).map(u32::from_be_bytes)
}

fn le32(bytes: &[u8], at: usize) -> Result<u32, ExportError> {
    four(bytes, at).map(u32::from_le_bytes)
}

fn le64(bytes: &[u8], at: usize) -> Result<u64, ExportError> {
    let eight = slice(bytes, at, 8)?.try_into().map_err(|_| damaged())?;
    Ok(u64::from_le_bytes(eight))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The smallest thing with the shape of a Mac program: code, a last segment and, if asked, a
    /// signature.
    pub(crate) fn program(signed: bool) -> Vec<u8> {
        let segment = |name: &[u8], from: u64, len: u64, section: Option<u32>| {
            let mut out = LC_SEGMENT_64.to_le_bytes().to_vec();
            let sections = u32::from(section.is_some());
            out.extend((72 + sections * 80).to_le_bytes());
            let mut named = name.to_vec();
            named.resize(16, 0);
            out.extend(&named);
            for v in [from, 0x4000, from, len] {
                out.extend(v.to_le_bytes());
            }
            for v in [5, 5, sections, 0] {
                out.extend(v.to_le_bytes());
            }
            if let Some(start) = section {
                let mut of = vec![0; 80];
                of[48..52].copy_from_slice(&start.to_le_bytes());
                out.extend(of);
            }
            out
        };
        let mut commands = segment(b"__TEXT", 0, 0x4000, Some(0x1000));
        commands.extend(segment(b"__LINKEDIT", 0x4000, 100, None));
        let mut count = 2u32;
        if signed {
            count = 3;
            for v in [LC_CODE_SIGNATURE, 16, 0x4000 + 64, 36] {
                commands.extend(v.to_le_bytes());
            }
        }
        let mut out = Vec::new();
        for v in [THIN, 0x0100_000c, 0, 2, count] {
            out.extend(v.to_le_bytes());
        }
        out.extend(u32::try_from(commands.len()).unwrap().to_le_bytes());
        out.extend([0; 8]);
        out.extend(commands);
        out.resize(0x4000 + 100, 7);
        out
    }

    fn sealed() -> Sealed<'static> {
        Sealed {
            identifier: "game.orbe.gnave",
            info: b"info",
            seal: b"seal",
        }
    }

    /// Reads the signature of `program` as macOS does and checks every digest in it.
    fn check(program: &[u8], sealed: &Sealed) {
        let layout = layout(program).unwrap();
        let (command, code) = layout.signature.unwrap();
        let long = size(le32(program, command + 12).unwrap()).unwrap();
        assert_eq!(code + long, program.len());
        let (segment, from) = layout.last;
        let len = le64(program, segment + 48).unwrap();
        assert_eq!(from + len, program.len() as u64);
        assert!(le64(program, segment + 32).unwrap() >= len);

        let at = |n: usize| size(be32(program, code + n).unwrap()).unwrap();
        assert_eq!((at(0), at(4), at(8)), (0xfade_0cc0, long, 3));
        let directory = at(16);
        let of = |n: usize| at(directory + n);
        assert_eq!(of(0), 0xfade_0c02);
        assert_eq!(of(32), code);
        let hash = |n: isize| {
            let start = code + directory + of(16);
            let start = start.checked_add_signed(n * 32).unwrap();
            program[start..start + 32].to_vec()
        };
        for (n, page) in program[..code].chunks(PAGE).enumerate() {
            assert_eq!(hash(n as isize), Sha256::digest(page).to_vec(), "page {n}");
        }
        assert_eq!(of(28), code.div_ceil(PAGE));
        assert_eq!(hash(-1), Sha256::digest(sealed.info).to_vec());
        assert_eq!(hash(-3), Sha256::digest(sealed.seal).to_vec());
        let wants = code + at(24);
        assert_eq!(
            hash(-2),
            Sha256::digest(&program[wants..wants + 12]).to_vec()
        );
        let name = code + directory + of(20);
        assert!(program[name..].starts_with(sealed.identifier.as_bytes()));
    }

    #[test]
    fn a_program_is_signed_whether_it_was_or_not() {
        for signed in [false, true] {
            let out = sign(&program(signed), &sealed()).unwrap();
            check(&out, &sealed());
            // Signing what is signed already changes nothing.
            assert_eq!(sign(&out, &sealed()).unwrap(), out);
        }
    }

    #[test]
    fn each_program_of_a_universal_one_is_signed() {
        let (one, two) = (program(true), program(false));
        let mut fat = FAT.to_be_bytes().to_vec();
        fat.extend(2u32.to_be_bytes());
        for (at, p) in [(0x4000u32, &one), (0xc000, &two)] {
            for v in [0x0100_000c, 0, at, p.len() as u32, 14] {
                fat.extend(v.to_be_bytes());
            }
        }
        fat.resize(0x4000, 0);
        fat.extend(&one);
        fat.resize(0xc000, 0);
        fat.extend(&two);
        let out = sign(&fat, &sealed()).unwrap();
        for n in 0..2 {
            let at = size(be32(&out, 8 + n * 20 + 8).unwrap()).unwrap();
            let len = size(be32(&out, 8 + n * 20 + 12).unwrap()).unwrap();
            assert_eq!(at % 0x4000, 0);
            check(&out[at..at + len], &sealed());
        }
    }

    #[test]
    fn what_is_not_a_whole_program_is_told_and_never_crashes() {
        let whole = program(true);
        for len in 0..HEADER + 400 {
            assert!(sign(&whole[..len], &sealed()).is_err(), "{len}");
        }
        assert!(sign(b"MZ and something longer", &sealed()).is_err());
        for at in 0..HEADER + 400 {
            for value in [0, 0x7f, 0xff] {
                let mut bad = whole.clone();
                bad[at] = value;
                let _ = sign(&bad, &sealed());
                let mut fat = FAT.to_be_bytes().to_vec();
                fat.extend(&bad[4..]);
                let _ = sign(&fat, &sealed());
            }
        }
    }

    #[test]
    fn the_list_has_every_resource() {
        let list = seal(&[("Resources/b", b"abc"), ("Resources/a", b"")]);
        let a = list.find("<key>Resources/a</key>").unwrap();
        let b = list.find("<key>Resources/b</key>").unwrap();
        assert!(a < b);
        assert!(list.contains("ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0="));
    }
}
