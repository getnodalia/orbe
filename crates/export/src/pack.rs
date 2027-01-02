// SPDX-License-Identifier: MIT
//! The pack: every file of a game in one blob, keyed by its `res://` path.
//!
//! ```text
//! "ORBEPACK" version:u32 count:u32
//! count × ( path_len:u16  path (UTF-8, no scheme)  size:u64  crc32:u32  bytes )
//! ```
//!
//! All numbers are little-endian. Reading is bounds-checked everywhere, rejects paths that would
//! leave the root, duplicates, absurd sizes and damaged contents, and never panics.

use crate::crc::crc32;
use crate::ExportError;
use orbe_core::{ResPath, Scheme};
use std::collections::BTreeMap;
use std::path::Path;

/// The first bytes of every pack.
pub const MAGIC: &[u8; 8] = b"ORBEPACK";
/// The format version this crate writes and reads.
pub const VERSION: u32 = 1;
/// Most files a pack holds.
pub const MAX_FILES: usize = 50_000;
/// Largest single file, in bytes.
pub const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
/// Largest pack, in bytes.
pub const MAX_PACK_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Deepest folder nesting walked when packing a folder.
const MAX_DEPTH: usize = 32;

/// A game's files, keyed by their path under the project folder (`art/player.png`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pack {
    files: BTreeMap<String, Vec<u8>>,
}

/// The key a `res://` path (or a plain path under the root) is stored under.
fn key_of(path: &str) -> Option<String> {
    let full = if path.starts_with("res://") {
        path.to_string()
    } else {
        format!("res://{path}")
    };
    let parsed = ResPath::parse(&full).ok()?;
    // A `:` in a name would be a scheme in disguise, or a drive on Windows.
    if parsed.scheme() != Scheme::Res
        || parsed.segments().is_empty()
        || parsed.segments().iter().any(|s| s.contains(':'))
    {
        return None;
    }
    Some(parsed.segments().join("/"))
}

/// Whether a file or folder is left out when a folder is packed: hidden ones, and what building
/// produces.
fn skipped(name: &str) -> bool {
    name.starts_with('.') || name == "target" || name == "export" || name.ends_with(".tmp")
}

impl Pack {
    /// An empty pack.
    pub fn new() -> Pack {
        Pack::default()
    }

    /// Adds (or replaces) a file under `path`, a `res://` path or one relative to the root.
    pub fn insert(&mut self, path: &str, bytes: Vec<u8>) -> Result<(), ExportError> {
        let key = key_of(path).ok_or_else(|| ExportError::new(format!("bad path `{path}`")))?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(ExportError::new(format!("{key}: the file is too large")));
        }
        if !self.files.contains_key(&key) && self.files.len() >= MAX_FILES {
            return Err(ExportError::new("too many files"));
        }
        self.files.insert(key, bytes);
        Ok(())
    }

    /// The file at `path` (a `res://` path or one relative to the root).
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.files.get(&key_of(path)?).map(Vec::as_slice)
    }

    /// Every stored path, in order.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    /// How many files the pack holds.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether the pack holds nothing.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Total size of the stored files, in bytes.
    pub fn total_bytes(&self) -> u64 {
        self.files.values().map(|v| v.len() as u64).sum()
    }

    /// Packs the game in `root`: its project file, its main scene and everything beside them,
    /// except hidden entries, `target`, `export` and links. The project must name a main scene
    /// that exists, since a game without one cannot start.
    pub fn from_folder(root: &Path) -> Result<Pack, ExportError> {
        let mut pack = Pack::new();
        let mut total = 0u64;
        walk(root, "", 0, &mut pack, &mut total)?;
        let project = orbe_project::Project::load(root)
            .map_err(|e| ExportError::new(e.to_string()))?
            .ok_or_else(|| {
                ExportError::new(format!(
                    "{} has no {}",
                    root.display(),
                    orbe_project::FILE_NAME
                ))
            })?;
        let main = project
            .main_scene
            .ok_or_else(|| ExportError::new("the project has no main scene to start with"))?;
        if pack.get(&main).is_none() {
            return Err(ExportError::new(format!(
                "the main scene {main} is not in the project"
            )));
        }
        Ok(pack)
    }

    /// The pack as bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>, ExportError> {
        let mut out = Vec::with_capacity(usize::try_from(self.total_bytes()).unwrap_or(0) + 4096);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(
            &u32::try_from(self.files.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        for (path, bytes) in &self.files {
            let len =
                u16::try_from(path.len()).map_err(|_| ExportError::new("a path is too long"))?;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(path.as_bytes());
            out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
            out.extend_from_slice(&crc32(bytes).to_le_bytes());
            out.extend_from_slice(bytes);
        }
        if out.len() as u64 > MAX_PACK_BYTES {
            return Err(ExportError::new("the pack is too large"));
        }
        Ok(out)
    }

    /// Reads the pack file at `path`.
    pub fn load(path: &Path) -> Result<Pack, ExportError> {
        let io = |e: std::io::Error| ExportError::new(format!("{}: {e}", path.display()));
        if std::fs::metadata(path).map_err(io)?.len() > MAX_PACK_BYTES {
            return Err(ExportError::new(format!("{}: too large", path.display())));
        }
        Pack::from_bytes(&std::fs::read(path).map_err(io)?)
    }

    /// Reads a pack, refusing anything damaged or hostile.
    pub fn from_bytes(data: &[u8]) -> Result<Pack, ExportError> {
        let mut r = Reader { data, at: 0 };
        if r.take(MAGIC.len())? != MAGIC {
            return Err(ExportError::new("not an Orbe pack"));
        }
        let version = r.u32()?;
        if version != VERSION {
            return Err(ExportError::new(format!(
                "pack version {version} is not supported"
            )));
        }
        let count = r.u32()? as usize;
        if count > MAX_FILES {
            return Err(ExportError::new("too many files"));
        }
        let mut pack = Pack::new();
        for _ in 0..count {
            let len = usize::from(r.u16()?);
            let path = std::str::from_utf8(r.take(len)?)
                .map_err(|_| ExportError::new("a path is not valid text"))?
                .to_string();
            let size = r.u64()?;
            if size > MAX_FILE_BYTES {
                return Err(ExportError::new(format!("{path}: the file is too large")));
            }
            let crc = r.u32()?;
            let size =
                usize::try_from(size).map_err(|_| ExportError::new("a file is too large"))?;
            let bytes = r.take(size)?;
            if crc32(bytes) != crc {
                return Err(ExportError::new(format!(
                    "{path}: the contents are damaged"
                )));
            }
            let key =
                key_of(&path).ok_or_else(|| ExportError::new(format!("bad path `{path}`")))?;
            if key != path {
                return Err(ExportError::new(format!(
                    "path `{path}` is not in its plain form"
                )));
            }
            if pack.files.insert(key, bytes.to_vec()).is_some() {
                return Err(ExportError::new(format!("{path} appears twice")));
            }
        }
        if r.at != data.len() {
            return Err(ExportError::new("unexpected bytes after the last file"));
        }
        Ok(pack)
    }
}

fn walk(
    dir: &Path,
    prefix: &str,
    depth: usize,
    pack: &mut Pack,
    total: &mut u64,
) -> Result<(), ExportError> {
    if depth > MAX_DEPTH {
        return Err(ExportError::new("the folders are nested too deeply"));
    }
    let io = |e: std::io::Error| ExportError::new(format!("{}: {e}", dir.display()));
    let mut entries: Vec<_> = std::fs::read_dir(dir).map_err(io)?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if skipped(&name) {
            continue;
        }
        let kind = entry.file_type().map_err(io)?;
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            walk(&entry.path(), &rel, depth + 1, pack, total)?;
        } else if kind.is_file() {
            let meta = entry.metadata().map_err(io)?;
            if meta.len() > MAX_FILE_BYTES {
                return Err(ExportError::new(format!("{rel}: the file is too large")));
            }
            *total = total.saturating_add(meta.len());
            if *total > MAX_PACK_BYTES {
                return Err(ExportError::new("the game is too large to pack"));
            }
            let bytes =
                std::fs::read(entry.path()).map_err(|e| ExportError::new(format!("{rel}: {e}")))?;
            pack.insert(&rel, bytes)?;
        }
    }
    Ok(())
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], ExportError> {
        let end = self.at.checked_add(n).ok_or_else(truncated)?;
        let slice = self.data.get(self.at..end).ok_or_else(truncated)?;
        self.at = end;
        Ok(slice)
    }

    fn u16(&mut self) -> Result<u16, ExportError> {
        let b: [u8; 2] = self.take(2)?.try_into().map_err(|_| truncated())?;
        Ok(u16::from_le_bytes(b))
    }

    fn u32(&mut self) -> Result<u32, ExportError> {
        let b: [u8; 4] = self.take(4)?.try_into().map_err(|_| truncated())?;
        Ok(u32::from_le_bytes(b))
    }

    fn u64(&mut self) -> Result<u64, ExportError> {
        let b: [u8; 8] = self.take(8)?.try_into().map_err(|_| truncated())?;
        Ok(u64::from_le_bytes(b))
    }
}

fn truncated() -> ExportError {
    ExportError::new("the pack ends too early")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Pack {
        let mut p = Pack::new();
        p.insert("res://project.orbe", b"orbe_project 1\n".to_vec())
            .unwrap();
        p.insert("art/a.png", vec![1, 2, 3]).unwrap();
        p.insert("level.orbe", vec![]).unwrap();
        p
    }

    #[test]
    fn a_pack_survives_a_round_trip_and_answers_either_spelling() {
        let pack = sample();
        let back = Pack::from_bytes(&pack.to_bytes().unwrap()).unwrap();
        assert_eq!(back, pack);
        assert_eq!(back.get("res://art/a.png"), Some(&[1u8, 2, 3][..]));
        assert_eq!(back.get("art/./a.png"), Some(&[1u8, 2, 3][..]));
        assert_eq!(back.get("res://missing"), None);
        assert_eq!(
            back.paths().collect::<Vec<_>>(),
            ["art/a.png", "level.orbe", "project.orbe"]
        );
    }

    #[test]
    fn paths_that_leave_the_root_are_refused() {
        let mut p = Pack::new();
        assert!(p.insert("res://../x", vec![]).is_err());
        assert!(p.insert("user://x", vec![]).is_err());
        assert!(p.insert("a\\b", vec![]).is_err());
        assert!(p.insert("res://", vec![]).is_err());
        assert_eq!(p.get("res://../x"), None);
    }

    #[test]
    fn damaged_and_hostile_bytes_are_refused_never_panicked_on() {
        let good = sample().to_bytes().unwrap();
        // Every truncation fails cleanly.
        for cut in 0..good.len() {
            assert!(
                Pack::from_bytes(good.get(..cut).unwrap()).is_err(),
                "cut {cut}"
            );
        }
        // Flipping a content byte is caught by the checksum.
        let mut bad = good.clone();
        let last = bad.len() - 1;
        bad[last - 2] ^= 0xFF;
        assert!(Pack::from_bytes(&bad).is_err() || bad == good);
        // Trailing bytes, a wrong magic and a wrong version are refused.
        let mut tail = good.clone();
        tail.push(0);
        assert!(Pack::from_bytes(&tail).is_err());
        let mut magic = good.clone();
        magic[0] = b'X';
        assert!(Pack::from_bytes(&magic).is_err());
        let mut version = good;
        version[8] = 9;
        assert!(Pack::from_bytes(&version).is_err());
    }

    #[test]
    fn an_escaping_path_and_a_huge_size_in_the_bytes_are_refused() {
        let mut data = Vec::new();
        data.extend_from_slice(MAGIC);
        data.extend_from_slice(&VERSION.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        let path = b"../x";
        data.extend_from_slice(&(path.len() as u16).to_le_bytes());
        data.extend_from_slice(path);
        data.extend_from_slice(&0u64.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        assert!(Pack::from_bytes(&data).is_err());

        let mut huge = Vec::new();
        huge.extend_from_slice(MAGIC);
        huge.extend_from_slice(&VERSION.to_le_bytes());
        huge.extend_from_slice(&1u32.to_le_bytes());
        huge.extend_from_slice(&1u16.to_le_bytes());
        huge.push(b'a');
        huge.extend_from_slice(&u64::MAX.to_le_bytes());
        huge.extend_from_slice(&0u32.to_le_bytes());
        assert!(Pack::from_bytes(&huge).is_err());
        // A file count far beyond the data fails without allocating for it.
        let mut many = Vec::new();
        many.extend_from_slice(MAGIC);
        many.extend_from_slice(&VERSION.to_le_bytes());
        many.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(Pack::from_bytes(&many).is_err());
    }

    #[test]
    fn a_duplicate_path_is_refused() {
        let entry = |data: &mut Vec<u8>| {
            data.extend_from_slice(&1u16.to_le_bytes());
            data.push(b'a');
            data.extend_from_slice(&0u64.to_le_bytes());
            data.extend_from_slice(&0u32.to_le_bytes());
        };
        let mut data = Vec::new();
        data.extend_from_slice(MAGIC);
        data.extend_from_slice(&VERSION.to_le_bytes());
        data.extend_from_slice(&2u32.to_le_bytes());
        entry(&mut data);
        entry(&mut data);
        assert!(Pack::from_bytes(&data).is_err());
    }

    #[test]
    fn a_folder_is_packed_without_hidden_files_and_needs_its_main_scene() {
        let dir = std::env::temp_dir().join(format!("orbe-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("art")).unwrap();
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join(".git/config"), "x").unwrap();
        std::fs::write(dir.join("art/a.png"), [9u8]).unwrap();
        std::fs::write(dir.join("notes.tmp"), "x").unwrap();
        std::fs::write(
            dir.join("project.orbe"),
            "orbe_project 1\nname = \"G\"\nmain_scene = \"res://level.orbe\"\n",
        )
        .unwrap();
        // The main scene is missing: refused with a reason.
        let e = Pack::from_folder(&dir).unwrap_err();
        assert!(e.to_string().contains("main scene"), "{e}");
        std::fs::write(dir.join("level.orbe"), "orbe_scene 1\n").unwrap();
        let pack = Pack::from_folder(&dir).unwrap();
        assert_eq!(
            pack.paths().collect::<Vec<_>>(),
            ["art/a.png", "level.orbe", "project.orbe"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_without_a_project_is_refused() {
        let dir = std::env::temp_dir().join(format!("orbe-pack-none-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(Pack::from_folder(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
