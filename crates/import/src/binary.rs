// SPDX-License-Identifier: MIT
//! Reads the binary scene (`.scn`) and resource (`.res`) files into the same shapes the text
//! importers produce.
//!
//! A binary file is a header, a string table, the list of external resources, and the internal
//! resources one after another; the last internal resource is the file's own. Every value is
//! little endian unless the header says otherwise. The reader never trusts a length: counts are
//! checked against the bytes that are left, nesting is bounded, and a truncated or corrupt file
//! is an [`ImportError`], never a panic.

use crate::import::{
    ExtResource, ImportError, ResourceImport, SceneImport, SubResource, Warning, MAX_FILE_BYTES,
};
use orbe_core::{ResPath, Variant, MAX_DEPTH};
use orbe_math::{Color, Vec2, Vec3};
use orbe_scene::{valid_property, SceneError, SceneTree};
use std::collections::BTreeMap;
use std::str::FromStr;

type R<T> = Result<T, String>;

/// Newest file layout this reader knows.
const FORMAT_VERSION: u32 = 6;
/// Newest engine major version whose files this reader accepts.
const MAJOR_VERSION: u32 = 4;
/// Layout versions before this one wrote a node path with one more sub name.
const NO_NODEPATH_PROPERTY: u32 = 3;
const FLAG_NAMED_IDS: u32 = 1;
const FLAG_UIDS: u32 = 2;
const FLAG_REAL_IS_DOUBLE: u32 = 4;
const FLAG_SCRIPT_CLASS: u32 = 8;
const RESERVED_FIELDS: usize = 11;
/// Newest bundled scene layout.
const SCENE_VERSION: i64 = 3;

// Value type numbers.
const V_NIL: u32 = 1;
const V_BOOL: u32 = 2;
const V_INT: u32 = 3;
const V_FLOAT: u32 = 4;
const V_STRING: u32 = 5;
const V_VECTOR2: u32 = 10;
const V_RECT2: u32 = 11;
const V_VECTOR3: u32 = 12;
const V_PLANE: u32 = 13;
const V_QUATERNION: u32 = 14;
const V_AABB: u32 = 15;
const V_BASIS: u32 = 16;
const V_TRANSFORM3D: u32 = 17;
const V_TRANSFORM2D: u32 = 18;
const V_COLOR: u32 = 20;
const V_NODE_PATH: u32 = 22;
const V_RID: u32 = 23;
const V_OBJECT: u32 = 24;
const V_INPUT_EVENT: u32 = 25;
const V_DICTIONARY: u32 = 26;
const V_ARRAY: u32 = 30;
const V_PACKED_BYTE: u32 = 31;
const V_PACKED_INT32: u32 = 32;
const V_PACKED_FLOAT32: u32 = 33;
const V_PACKED_STRING: u32 = 34;
const V_PACKED_VECTOR3: u32 = 35;
const V_PACKED_COLOR: u32 = 36;
const V_PACKED_VECTOR2: u32 = 37;
const V_INT64: u32 = 40;
const V_DOUBLE: u32 = 41;
const V_CALLABLE: u32 = 42;
const V_SIGNAL: u32 = 43;
const V_STRING_NAME: u32 = 44;
const V_VECTOR2I: u32 = 45;
const V_RECT2I: u32 = 46;
const V_VECTOR3I: u32 = 47;
const V_PACKED_INT64: u32 = 48;
const V_PACKED_FLOAT64: u32 = 49;
const V_VECTOR4: u32 = 50;
const V_VECTOR4I: u32 = 51;
const V_PROJECTION: u32 = 52;
const V_PACKED_VECTOR4: u32 = 53;

// Object reference kinds.
const O_EMPTY: u32 = 0;
const O_EXTERNAL: u32 = 1;
const O_INTERNAL: u32 = 2;
const O_EXTERNAL_INDEX: u32 = 3;

// Bundled scene flags.
const FLAG_ID_IS_PATH: i64 = 1 << 30;
const TYPE_INSTANTIATED: i64 = 0x7FFF_FFFF;
const FLAG_PROP_NAME_MASK: i64 = (1 << 30) - 1;
const FLAG_MASK: i64 = (1 << 24) - 1;
const NAME_INDEX_MASK: i64 = (1 << 18) - 1;

fn marker(key: &str, v: Variant) -> Variant {
    let mut d = BTreeMap::new();
    d.insert(key.to_string(), v);
    Variant::Dict(d)
}

fn floats(key: &str, values: Vec<f64>) -> Variant {
    marker(
        key,
        Variant::Array(values.into_iter().map(Variant::Float).collect()),
    )
}

/// A cursor over the file's bytes.
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    big: bool,
    real64: bool,
}

impl<'a> Reader<'a> {
    fn left(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn take(&mut self, n: usize) -> R<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or("the file is truncated")?;
        let s = self
            .data
            .get(self.pos..end)
            .ok_or("the file is truncated")?;
        self.pos = end;
        Ok(s)
    }

    fn array<const N: usize>(&mut self) -> R<[u8; N]> {
        let s = self.take(N)?;
        let mut a = [0u8; N];
        a.copy_from_slice(s);
        if self.big {
            a.reverse();
        }
        Ok(a)
    }

    fn u16(&mut self) -> R<u16> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn u32(&mut self) -> R<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn i32(&mut self) -> R<i32> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    fn u64(&mut self) -> R<u64> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    fn i64(&mut self) -> R<i64> {
        Ok(i64::from_le_bytes(self.array()?))
    }

    fn f32(&mut self) -> R<f32> {
        Ok(f32::from_le_bytes(self.array()?))
    }

    fn f64(&mut self) -> R<f64> {
        Ok(f64::from_le_bytes(self.array()?))
    }

    /// A number that is single or double precision depending on the file. Single precision values
    /// are widened through their shortest text form so `0.1` stays `0.1`.
    fn real(&mut self) -> R<f64> {
        if self.real64 {
            self.f64()
        } else {
            Ok(widen(self.f32()?))
        }
    }

    fn reals(&mut self, n: usize) -> R<Vec<f64>> {
        (0..n).map(|_| self.real()).collect()
    }

    /// A count that must fit in what is left of the file, given the bytes each item needs.
    fn count(&mut self, item_bytes: usize) -> R<usize> {
        let n = self.u32()? as usize;
        if n.saturating_mul(item_bytes.max(1)) > self.left() {
            return Err("a length is larger than the file".to_string());
        }
        Ok(n)
    }

    /// A length-prefixed string; the stored form ends with a NUL that is not part of the text.
    fn string(&mut self) -> R<String> {
        let n = self.count(1)?;
        let bytes = self.take(n)?;
        Ok(text(bytes))
    }
}

fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(bytes.get(..end).unwrap_or(bytes)).into_owned()
}

fn widen(v: f32) -> f64 {
    f64::from_str(&v.to_string()).unwrap_or_else(|_| f64::from(v))
}

/// What a file's header and tables hold.
struct Header {
    kind: String,
    format: u32,
    named_ids: bool,
    strings: Vec<String>,
    ext: Vec<(String, String)>,
    internal: Vec<(String, u64)>,
}

fn read_header(r: &mut Reader, compressed: bool) -> R<Header> {
    if !compressed && r.take(4)? != b"RSRC" {
        return Err("this is not a binary scene or resource".to_string());
    }
    let big = r.u32()? != 0;
    let _real64 = r.u32()?;
    r.big = big;
    let major = r.u32()?;
    let _minor = r.u32()?;
    let format = r.u32()?;
    if format > FORMAT_VERSION || major > MAJOR_VERSION {
        return Err(format!(
            "the file uses a layout (version {format}, engine {major}) that is newer than this reader"
        ));
    }
    let kind = r.string()?;
    let _metadata_offset = r.u64()?;
    let flags = r.u32()?;
    r.real64 = flags & FLAG_REAL_IS_DOUBLE != 0;
    let _uid = r.u64()?;
    if flags & FLAG_SCRIPT_CLASS != 0 {
        let _ = r.string()?;
    }
    for _ in 0..RESERVED_FIELDS {
        r.u32()?;
    }
    let n = r.count(4)?;
    let mut strings = Vec::with_capacity(n);
    for _ in 0..n {
        strings.push(r.string()?);
    }
    let n = r.count(8)?;
    let mut ext = Vec::with_capacity(n);
    for _ in 0..n {
        let kind = r.string()?;
        let path = r.string()?;
        if flags & FLAG_UIDS != 0 {
            r.u64()?;
        }
        ext.push((kind, path));
    }
    let n = r.count(12)?;
    let mut internal = Vec::with_capacity(n);
    for _ in 0..n {
        let path = r.string()?;
        let offset = r.u64()?;
        internal.push((path, offset));
    }
    Ok(Header {
        kind,
        format,
        named_ids: flags & FLAG_NAMED_IDS != 0,
        strings,
        ext,
        internal,
    })
}

/// Reads the values of one file.
struct Values<'a> {
    header: &'a Header,
    /// External resource index -> normalised path, when usable.
    ext_paths: Vec<Option<String>>,
    /// Internal resource index -> the id sub-resource markers use.
    ids: Vec<String>,
    warnings: Vec<Warning>,
}

impl Values<'_> {
    fn warn(&mut self, message: String) {
        self.warnings.push(Warning { line: 0, message });
    }

    fn name(&mut self, r: &mut Reader) -> R<String> {
        let id = r.u32()?;
        if id & 0x8000_0000 != 0 {
            let n = (id & 0x7FFF_FFFF) as usize;
            if n > r.left() {
                return Err("a length is larger than the file".to_string());
            }
            return Ok(text(r.take(n)?));
        }
        self.header
            .strings
            .get(id as usize)
            .cloned()
            .ok_or_else(|| "a name points outside the string table".to_string())
    }

    fn value(&mut self, r: &mut Reader, depth: usize) -> R<Variant> {
        if depth > MAX_DEPTH {
            return Err("values are nested too deeply".to_string());
        }
        let kind = r.u32()?;
        Ok(match kind {
            V_NIL => Variant::Nil,
            V_BOOL => Variant::Bool(r.u32()? != 0),
            V_INT => Variant::Int(i64::from(r.i32()?)),
            V_INT64 => Variant::Int(r.i64()?),
            V_FLOAT => Variant::Float(r.real()?),
            V_DOUBLE => Variant::Float(r.f64()?),
            V_STRING | V_STRING_NAME => Variant::Str(r.string()?),
            V_VECTOR2 => Variant::Vec2(Vec2::new(r.real()? as f32, r.real()? as f32)),
            V_VECTOR2I => Variant::Vec2(Vec2::new(r.i32()? as f32, r.i32()? as f32)),
            V_VECTOR3 => Variant::Vec3(Vec3::new(
                r.real()? as f32,
                r.real()? as f32,
                r.real()? as f32,
            )),
            V_VECTOR3I => {
                Variant::Vec3(Vec3::new(r.i32()? as f32, r.i32()? as f32, r.i32()? as f32))
            }
            V_COLOR => Variant::Color(Color::new(r.f32()?, r.f32()?, r.f32()?, r.f32()?)),
            V_RECT2 => floats("$rect2", r.reals(4)?),
            V_PLANE => floats("$plane", r.reals(4)?),
            V_QUATERNION => floats("$quaternion", r.reals(4)?),
            V_VECTOR4 => floats("$vector4", r.reals(4)?),
            V_AABB => floats("$aabb", r.reals(6)?),
            V_TRANSFORM2D => floats("$transform2d", r.reals(6)?),
            V_BASIS => floats("$basis", r.reals(9)?),
            V_TRANSFORM3D => floats("$transform3d", r.reals(12)?),
            V_PROJECTION => floats("$projection", r.reals(16)?),
            V_RECT2I => floats("$rect2i", ints(r, 4)?),
            V_VECTOR4I => floats("$vector4i", ints(r, 4)?),
            V_NODE_PATH => self.node_path(r)?,
            V_RID => Variant::Int(i64::from(r.u32()?)),
            V_OBJECT => self.object(r)?,
            V_INPUT_EVENT | V_CALLABLE | V_SIGNAL => {
                self.warn("a callable, signal or input event value was dropped".to_string());
                Variant::Nil
            }
            V_DICTIONARY => {
                let n = (r.u32()? & 0x7FFF_FFFF) as usize;
                if n.saturating_mul(8) > r.left() {
                    return Err("a length is larger than the file".to_string());
                }
                let mut map = BTreeMap::new();
                for i in 0..n {
                    let key = self.value(r, depth + 1)?;
                    let value = self.value(r, depth + 1)?;
                    map.insert(key_text(&key, i), value);
                }
                Variant::Dict(map)
            }
            V_ARRAY => {
                let n = (r.u32()? & 0x7FFF_FFFF) as usize;
                if n.saturating_mul(4) > r.left() {
                    return Err("a length is larger than the file".to_string());
                }
                let mut items = Vec::with_capacity(n);
                for _ in 0..n {
                    items.push(self.value(r, depth + 1)?);
                }
                Variant::Array(items)
            }
            V_PACKED_BYTE => {
                let n = r.count(1)?;
                let bytes = r.take(n)?;
                let items = bytes.iter().map(|b| Variant::Int(i64::from(*b))).collect();
                let pad = (4 - n % 4) % 4;
                r.take(pad.min(r.left()))?;
                Variant::Array(items)
            }
            V_PACKED_INT32 => {
                let n = r.count(4)?;
                Variant::Array(
                    (0..n)
                        .map(|_| r.i32().map(|v| Variant::Int(i64::from(v))))
                        .collect::<R<_>>()?,
                )
            }
            V_PACKED_INT64 => {
                let n = r.count(8)?;
                Variant::Array(
                    (0..n)
                        .map(|_| r.i64().map(Variant::Int))
                        .collect::<R<_>>()?,
                )
            }
            V_PACKED_FLOAT32 => {
                let n = r.count(4)?;
                Variant::Array(
                    (0..n)
                        .map(|_| r.f32().map(|v| Variant::Float(widen(v))))
                        .collect::<R<_>>()?,
                )
            }
            V_PACKED_FLOAT64 => {
                let n = r.count(8)?;
                Variant::Array(
                    (0..n)
                        .map(|_| r.f64().map(Variant::Float))
                        .collect::<R<_>>()?,
                )
            }
            V_PACKED_STRING => {
                let n = r.count(4)?;
                Variant::Array(
                    (0..n)
                        .map(|_| r.string().map(Variant::Str))
                        .collect::<R<_>>()?,
                )
            }
            V_PACKED_VECTOR2 => {
                let n = r.count(if r.real64 { 16 } else { 8 })?;
                Variant::Array(
                    (0..n)
                        .map(|_| Ok(Variant::Vec2(Vec2::new(r.real()? as f32, r.real()? as f32))))
                        .collect::<R<_>>()?,
                )
            }
            V_PACKED_VECTOR3 => {
                let n = r.count(if r.real64 { 24 } else { 12 })?;
                Variant::Array(
                    (0..n)
                        .map(|_| {
                            Ok(Variant::Vec3(Vec3::new(
                                r.real()? as f32,
                                r.real()? as f32,
                                r.real()? as f32,
                            )))
                        })
                        .collect::<R<_>>()?,
                )
            }
            V_PACKED_COLOR => {
                let n = r.count(16)?;
                Variant::Array(
                    (0..n)
                        .map(|_| {
                            Ok(Variant::Color(Color::new(
                                r.f32()?,
                                r.f32()?,
                                r.f32()?,
                                r.f32()?,
                            )))
                        })
                        .collect::<R<_>>()?,
                )
            }
            V_PACKED_VECTOR4 => {
                let n = r.count(if r.real64 { 32 } else { 16 })?;
                Variant::Array(
                    (0..n)
                        .map(|_| Ok(floats("$vector4", r.reals(4)?)))
                        .collect::<R<_>>()?,
                )
            }
            other => return Err(format!("unknown value type {other}")),
        })
    }

    fn node_path(&mut self, r: &mut Reader) -> R<Variant> {
        let names = usize::from(r.u16()?);
        let flagged = r.u16()?;
        let absolute = flagged & 0x8000 != 0;
        let mut subs = usize::from(flagged & 0x7FFF);
        if self.header.format < NO_NODEPATH_PROPERTY {
            subs += 1;
        }
        let mut path = String::new();
        for i in 0..names {
            if i > 0 {
                path.push('/');
            }
            path.push_str(&self.name(r)?);
        }
        if absolute {
            path.insert(0, '/');
        }
        for _ in 0..subs {
            path.push(':');
            path.push_str(&self.name(r)?);
        }
        Ok(marker("$nodepath", Variant::Str(path)))
    }

    fn object(&mut self, r: &mut Reader) -> R<Variant> {
        match r.u32()? {
            O_EMPTY => Ok(Variant::Nil),
            O_INTERNAL => {
                let index = r.u32()? as usize;
                let id = if self.header.named_ids {
                    match self.ids.get(index) {
                        Some(id) => id.clone(),
                        None => {
                            self.warn("a reference to an internal resource is out of range".into());
                            return Ok(Variant::Nil);
                        }
                    }
                } else {
                    index.to_string()
                };
                Ok(marker("$sub", Variant::Str(id)))
            }
            O_EXTERNAL_INDEX => {
                let index = r.u32()? as usize;
                match self.ext_paths.get(index) {
                    Some(Some(path)) => Ok(marker("$ext", Variant::Str(path.clone()))),
                    _ => {
                        self.warn(format!("external resource {index} is missing or unusable"));
                        Ok(marker("$ext", Variant::Nil))
                    }
                }
            }
            O_EXTERNAL => {
                let _kind = r.string()?;
                let path = r.string()?;
                match ResPath::parse(&path) {
                    Ok(p) => Ok(marker("$ext", Variant::Str(p.to_string()))),
                    Err(_) => {
                        self.warn(format!("external resource path `{path}` is not usable"));
                        Ok(marker("$ext", Variant::Nil))
                    }
                }
            }
            _ => Err("unknown resource reference".to_string()),
        }
    }
}

fn ints(r: &mut Reader, n: usize) -> R<Vec<f64>> {
    (0..n).map(|_| r.i32().map(f64::from)).collect()
}

/// Dictionary keys are text in an imported value.
fn key_text(key: &Variant, index: usize) -> String {
    match key {
        Variant::Str(s) => s.clone(),
        Variant::Int(i) => i.to_string(),
        Variant::Bool(b) => b.to_string(),
        Variant::Float(f) => f.to_string(),
        _ => format!("key{index}"),
    }
}

/// One internal resource.
struct Parsed {
    id: String,
    kind: String,
    properties: BTreeMap<String, Variant>,
}

/// The whole file.
struct File {
    kind: String,
    ext_resources: BTreeMap<String, ExtResource>,
    resources: Vec<Parsed>,
    warnings: Vec<Warning>,
}

fn read_file(data: &[u8]) -> R<File> {
    if data.len() > MAX_FILE_BYTES {
        return Err("the file is too large".to_string());
    }
    if data.get(..4) == Some(b"RSCC") {
        return read_plain(&inflate(data)?, true);
    }
    read_plain(data, false)
}

/// Compression mode of a compressed file that holds zstd blocks.
const MODE_ZSTD: u32 = 2;

/// The bytes inside a compressed file, without the magic: `RSCC`, the mode, the block size, the total size, one
/// compressed size per block, then the blocks. Only zstd is read; the total and every block are
/// checked, so a hostile size can neither allocate much nor read past the file.
fn inflate(data: &[u8]) -> R<Vec<u8>> {
    use std::io::Read;
    let mut r = Reader {
        data,
        pos: 4,
        big: false,
        real64: false,
    };
    let mode = r.u32()?;
    if mode != MODE_ZSTD {
        return Err(format!(
            "this compressed file uses method {mode}, and only zstd (2) is read"
        ));
    }
    let block = r.u32()? as usize;
    let total = r.u32()? as usize;
    if block == 0 {
        return Err("the compressed file has blocks of no size".to_string());
    }
    if total > MAX_FILE_BYTES {
        return Err("the file is too large once decompressed".to_string());
    }
    let count = total / block + 1;
    if count.checked_mul(4).is_none_or(|n| n > r.left()) {
        return Err("the compressed file ends inside its block table".to_string());
    }
    let sizes = (0..count)
        .map(|_| r.u32().map(|n| n as usize))
        .collect::<R<Vec<_>>>()?;
    let mut out = Vec::with_capacity(total.min(MAX_FILE_BYTES));
    for (i, csize) in sizes.into_iter().enumerate() {
        let expected = total.saturating_sub(i.saturating_mul(block)).min(block);
        let packed = r.take(csize)?;
        if expected == 0 {
            continue;
        }
        let mut decoder = ruzstd::decoding::StreamingDecoder::new(packed)
            .map_err(|e| format!("block {i} is not zstd data: {e}"))?;
        let before = out.len();
        decoder
            .by_ref()
            .take(expected as u64 + 1)
            .read_to_end(&mut out)
            .map_err(|e| format!("block {i} is damaged: {e}"))?;
        if out.len() - before != expected {
            return Err(format!("block {i} does not have the size the file says"));
        }
    }
    Ok(out)
}

/// `compressed` says the bytes are a decompressed stream: it has no magic (`RSCC` took its
/// place) and its offsets count from its own start.
fn read_plain(data: &[u8], compressed: bool) -> R<File> {
    let mut r = Reader {
        data,
        pos: 0,
        big: false,
        real64: false,
    };
    let header = read_header(&mut r, compressed)?;
    let mut warnings = Vec::new();
    let mut ext_paths = Vec::new();
    let mut ext_resources = BTreeMap::new();
    for (i, (kind, path)) in header.ext.iter().enumerate() {
        match ResPath::parse(path) {
            Ok(p) => {
                let path = p.to_string();
                ext_paths.push(Some(path.clone()));
                ext_resources.insert(
                    i.to_string(),
                    ExtResource {
                        kind: kind.clone(),
                        path,
                    },
                );
            }
            Err(e) => {
                warnings.push(Warning {
                    line: 0,
                    message: format!(
                        "external resource path `{path}` is not usable ({e}); ignored"
                    ),
                });
                ext_paths.push(None);
            }
        }
    }
    let ids: Vec<String> = header
        .internal
        .iter()
        .enumerate()
        .map(|(i, (path, _))| {
            let tail = path
                .strip_prefix("local://")
                .or_else(|| path.rsplit_once("::").map(|(_, t)| t));
            match tail {
                Some(t) if !t.is_empty() => t.to_string(),
                _ => i.to_string(),
            }
        })
        .collect();
    let mut values = Values {
        header: &header,
        ext_paths,
        ids: ids.clone(),
        warnings,
    };
    let mut resources = Vec::new();
    for (i, (_, offset)) in header.internal.iter().enumerate() {
        let offset = usize::try_from(*offset).map_err(|_| "a resource offset is too large")?;
        if offset > data.len() {
            return Err("a resource starts outside the file".to_string());
        }
        r.pos = offset;
        let kind = r.string()?;
        let n = r.count(8)?;
        let mut properties = BTreeMap::new();
        for _ in 0..n {
            let name = values.name(&mut r)?;
            if name.is_empty() {
                return Err("a property has no name".to_string());
            }
            let value = values.value(&mut r, 0)?;
            properties.insert(name, value);
        }
        resources.push(Parsed {
            id: ids.get(i).cloned().unwrap_or_default(),
            kind,
            properties,
        });
    }
    if resources.is_empty() {
        return Err("the file holds no resource".to_string());
    }
    Ok(File {
        kind: header.kind.clone(),
        ext_resources,
        resources,
        warnings: values.warnings,
    })
}

fn fail(message: String) -> ImportError {
    ImportError { line: 0, message }
}

fn split(file: File) -> (Parsed, File) {
    let mut file = file;
    let main = file.resources.pop().unwrap_or(Parsed {
        id: String::new(),
        kind: String::new(),
        properties: BTreeMap::new(),
    });
    (main, file)
}

fn sub_resources(file: &mut File) -> BTreeMap<String, SubResource> {
    let mut map = BTreeMap::new();
    for res in std::mem::take(&mut file.resources) {
        if map.contains_key(&res.id) {
            file.warnings.push(Warning {
                line: 0,
                message: format!("internal resource id `{}` is used twice", res.id),
            });
            continue;
        }
        map.insert(
            res.id,
            SubResource {
                kind: res.kind,
                properties: res.properties,
            },
        );
    }
    map
}

/// `true` when the bytes start like a binary scene or resource.
pub fn is_binary(data: &[u8]) -> bool {
    matches!(data.get(..4), Some(b"RSRC" | b"RSCC"))
}

/// Imports a binary `.res` resource.
pub fn import_binary_resource(data: &[u8]) -> Result<ResourceImport, ImportError> {
    let file = read_file(data).map_err(fail)?;
    let (main, mut rest) = split(file);
    let kind = if main.kind.is_empty() {
        rest.kind.clone()
    } else {
        main.kind
    };
    let sub = sub_resources(&mut rest);
    Ok(ResourceImport {
        kind,
        ext_resources: rest.ext_resources,
        sub_resources: sub,
        properties: main.properties,
        warnings: rest.warnings,
    })
}

fn array_of<'a>(bundled: &'a BTreeMap<String, Variant>, key: &str) -> &'a [Variant] {
    match bundled.get(key) {
        Some(Variant::Array(a)) => a,
        _ => &[],
    }
}

fn int_list(bundled: &BTreeMap<String, Variant>, key: &str) -> Vec<i64> {
    array_of(bundled, key)
        .iter()
        .map(|v| match v {
            Variant::Int(i) => *i,
            _ => 0,
        })
        .collect()
}

fn nodepath_text(v: &Variant) -> Option<String> {
    match v {
        Variant::Dict(d) => match d.get("$nodepath") {
            Some(Variant::Str(s)) => Some(s.clone()),
            _ => None,
        },
        _ => None,
    }
}

fn scene_error(e: SceneError) -> ImportError {
    fail(e.to_string())
}

/// Imports a binary `.scn` scene.
pub fn import_binary_scene(data: &[u8]) -> Result<SceneImport, ImportError> {
    let file = read_file(data).map_err(fail)?;
    let (main, mut rest) = split(file);
    if main.kind != "PackedScene" {
        return Err(fail(format!(
            "this is a `{}` resource, not a scene",
            main.kind
        )));
    }
    let Some(Variant::Dict(bundled)) = main.properties.get("_bundled") else {
        return Err(fail("the scene has no node data".to_string()));
    };
    let mut warnings = std::mem::take(&mut rest.warnings);
    let version = match bundled.get("version") {
        Some(Variant::Int(v)) => *v,
        _ => 1,
    };
    if version > SCENE_VERSION {
        return Err(fail(
            "the scene was saved with a newer layout than this reader knows".to_string(),
        ));
    }
    let names: Vec<String> = array_of(bundled, "names")
        .iter()
        .map(|v| match v {
            Variant::Str(s) => s.clone(),
            _ => String::new(),
        })
        .collect();
    let variants = array_of(bundled, "variants");
    let node_paths: Vec<String> = array_of(bundled, "node_paths")
        .iter()
        .map(|v| nodepath_text(v).unwrap_or_default())
        .collect();
    let nodes = int_list(bundled, "nodes");
    let node_count = match bundled.get("node_count") {
        Some(Variant::Int(n)) => usize::try_from(*n).unwrap_or(0),
        _ => 0,
    };
    let base_scene = match bundled.get("base_scene") {
        Some(Variant::Int(i)) => Some(*i),
        _ => None,
    };
    let name_at =
        |i: i64| -> Option<&String> { usize::try_from(i).ok().and_then(|i| names.get(i)) };
    let variant_at =
        |i: i64| -> Option<&Variant> { usize::try_from(i).ok().and_then(|i| variants.get(i)) };

    let mut tree: Option<SceneTree> = None;
    let mut handles = Vec::new();
    let mut paths: Vec<Option<String>> = Vec::new();
    let mut pos = 0usize;
    let next = |pos: &mut usize| -> Result<i64, ImportError> {
        let v = nodes
            .get(*pos)
            .copied()
            .ok_or_else(|| fail("the node list is truncated".to_string()))?;
        *pos += 1;
        Ok(v)
    };
    for index in 0..node_count {
        let parent = next(&mut pos)?;
        let _owner = next(&mut pos)?;
        let kind_id = next(&mut pos)?;
        let name_id = next(&mut pos)? & NAME_INDEX_MASK;
        let instance = next(&mut pos)?;
        let prop_count = usize::try_from(next(&mut pos)?).unwrap_or(0);
        if prop_count.saturating_mul(2) > nodes.len().saturating_sub(pos) {
            return Err(fail("the node list is truncated".to_string()));
        }
        let mut props = Vec::with_capacity(prop_count);
        for _ in 0..prop_count {
            let name = next(&mut pos)? & FLAG_PROP_NAME_MASK;
            let value = next(&mut pos)?;
            props.push((name, value));
        }
        let group_count = usize::try_from(next(&mut pos)?).unwrap_or(0);
        if group_count > nodes.len().saturating_sub(pos) {
            return Err(fail("the node list is truncated".to_string()));
        }
        let mut groups = Vec::with_capacity(group_count);
        for _ in 0..group_count {
            if let Some(g) = name_at(next(&mut pos)?) {
                groups.push(Variant::Str(g.clone()));
            }
        }

        let Some(name) = name_at(name_id).cloned() else {
            warnings.push(Warning {
                line: 0,
                message: format!("node {index} has no usable name; skipped"),
            });
            handles.push(None);
            paths.push(None);
            continue;
        };
        let mut scene_meta = None;
        let kind = if kind_id == TYPE_INSTANTIATED {
            if instance >= 0 {
                scene_meta = variant_at(instance & FLAG_MASK).cloned();
                "SceneInstance".to_string()
            } else if index == 0 && base_scene.is_some() {
                scene_meta = base_scene.and_then(variant_at).cloned();
                "SceneInstance".to_string()
            } else {
                warnings.push(Warning {
                    line: 0,
                    message: format!(
                        "node `{name}` overrides a node of an instanced scene; it takes that node's type"
                    ),
                });
                orbe_scene::PLACEHOLDER_KIND.to_string()
            }
        } else {
            if instance >= 0 {
                scene_meta = variant_at(instance & FLAG_MASK).cloned();
            }
            match name_at(kind_id) {
                Some(k) => k.clone(),
                None => {
                    warnings.push(Warning {
                        line: 0,
                        message: format!("node `{name}` has no usable type; kept as `Node`"),
                    });
                    "Node".to_string()
                }
            }
        };

        let handle = match tree.as_mut() {
            None => {
                if parent != -1 {
                    return Err(fail("the first node must be the root".to_string()));
                }
                let t = SceneTree::new(&name, &kind).map_err(scene_error)?;
                let root = t.root();
                tree = Some(t);
                Some(root)
            }
            Some(t) => {
                let parent_handle = if parent & FLAG_ID_IS_PATH != 0 {
                    usize::try_from(parent & FLAG_MASK)
                        .ok()
                        .and_then(|i| node_paths.get(i))
                        .and_then(|p| t.find(t.root(), p))
                } else {
                    usize::try_from(parent & FLAG_MASK)
                        .ok()
                        .filter(|i| *i < index)
                        .and_then(|i| handles.get(i).copied().flatten())
                };
                match parent_handle {
                    None => {
                        warnings.push(Warning {
                            line: 0,
                            message: format!("node `{name}` has no parent; skipped"),
                        });
                        None
                    }
                    Some(p) => match t.add_child(p, &name, &kind) {
                        Ok(h) => Some(h),
                        Err(e @ (SceneError::TooManyNodes | SceneError::TooDeep)) => {
                            return Err(scene_error(e))
                        }
                        Err(e) => {
                            warnings.push(Warning {
                                line: 0,
                                message: format!("node `{name}` skipped: {e}"),
                            });
                            None
                        }
                    },
                }
            }
        };
        paths.push(match (handle, tree.as_ref()) {
            (Some(h), Some(t)) if index > 0 => t.path_of(h),
            (Some(_), _) => Some(".".to_string()),
            _ => None,
        });
        handles.push(handle);
        let (Some(h), Some(t)) = (handle, tree.as_mut()) else {
            continue;
        };
        if let Some(v) = scene_meta {
            set(t, h, "meta/scene", v, &mut warnings);
        }
        if !groups.is_empty() {
            set(t, h, "meta/groups", Variant::Array(groups), &mut warnings);
        }
        for (name_id, value_id) in props {
            let (Some(key), Some(value)) = (name_at(name_id), variant_at(value_id)) else {
                warnings.push(Warning {
                    line: 0,
                    message: format!("a property of `{name}` points outside the tables; skipped"),
                });
                continue;
            };
            set(t, h, key, value.clone(), &mut warnings);
        }
    }
    let mut tree = tree.ok_or_else(|| fail("the scene has no nodes".to_string()))?;
    let connections = read_connections(bundled, &names, &node_paths, &paths, &mut warnings);
    crate::import::wire(&mut tree, &connections);
    let sub = sub_resources(&mut rest);
    Ok(SceneImport {
        tree,
        ext_resources: rest.ext_resources,
        sub_resources: sub,
        connections,
        warnings,
    })
}

fn set(
    t: &mut SceneTree,
    h: orbe_core::Handle<orbe_scene::Node>,
    key: &str,
    value: Variant,
    warnings: &mut Vec<Warning>,
) {
    if !valid_property(key) {
        warnings.push(Warning {
            line: 0,
            message: format!("property `{key}` has an unusable name; skipped"),
        });
    } else if let Err(e) = t.set_property(h, key, value) {
        warnings.push(Warning {
            line: 0,
            message: format!("property `{key}` skipped: {e}"),
        });
    }
}

fn read_connections(
    bundled: &BTreeMap<String, Variant>,
    names: &[String],
    node_paths: &[String],
    paths: &[Option<String>],
    warnings: &mut Vec<Warning>,
) -> Vec<crate::import::Connection> {
    let count = match bundled.get("conn_count") {
        Some(Variant::Int(n)) => usize::try_from(*n).unwrap_or(0),
        _ => 0,
    };
    let version = match bundled.get("version") {
        Some(Variant::Int(v)) => *v,
        _ => 1,
    };
    let conns = int_list(bundled, "conns");
    let mut out = Vec::new();
    let mut pos = 0usize;
    let node = |id: i64| -> Option<String> {
        let index = usize::try_from(id & FLAG_MASK).ok()?;
        if id & FLAG_ID_IS_PATH != 0 {
            node_paths.get(index).cloned()
        } else {
            paths.get(index).cloned().flatten()
        }
    };
    for _ in 0..count {
        let Some(&[from_id, to_id, signal_id, method_id, flags, bind_count]) =
            conns.get(pos..pos.saturating_add(6))
        else {
            warnings.push(Warning {
                line: 0,
                message: "the connection list is truncated".to_string(),
            });
            break;
        };
        let binds = usize::try_from(bind_count).unwrap_or(0);
        let from = node(from_id);
        let to = node(to_id);
        let signal = usize::try_from(signal_id).ok().and_then(|i| names.get(i));
        let method = usize::try_from(method_id).ok().and_then(|i| names.get(i));
        pos = pos
            .saturating_add(6)
            .saturating_add(binds)
            .saturating_add(usize::from(version >= 3));
        match (from, to, signal, method) {
            (Some(from), Some(to), Some(signal), Some(method)) => {
                if binds > 0 {
                    warnings.push(Warning {
                        line: 0,
                        message: format!(
                            "the extra values of the connection to {method} are not brought over"
                        ),
                    });
                }
                out.push(crate::import::Connection {
                    signal: signal.clone(),
                    from,
                    to,
                    method: method.clone(),
                    flags,
                    binds: Vec::new(),
                })
            }
            _ => warnings.push(Warning {
                line: 0,
                message: "a connection points at a missing node or name; skipped".to_string(),
            }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes files in the layout the reader expects, so the tests do not depend on a fixture.
    #[derive(Default)]
    struct W {
        out: Vec<u8>,
    }

    impl W {
        fn u32(&mut self, v: u32) {
            self.out.extend_from_slice(&v.to_le_bytes());
        }
        fn i32(&mut self, v: i32) {
            self.out.extend_from_slice(&v.to_le_bytes());
        }
        fn u64(&mut self, v: u64) {
            self.out.extend_from_slice(&v.to_le_bytes());
        }
        fn f32(&mut self, v: f32) {
            self.out.extend_from_slice(&v.to_le_bytes());
        }
        fn str(&mut self, s: &str) {
            self.u32(s.len() as u32 + 1);
            self.out.extend_from_slice(s.as_bytes());
            self.out.push(0);
        }
        fn int(&mut self, v: i32) {
            self.u32(V_INT);
            self.i32(v);
        }
        fn string(&mut self, s: &str) {
            self.u32(V_STRING);
            self.str(s);
        }
        fn name(&mut self, s: &str) {
            self.u32(V_STRING_NAME);
            self.str(s);
        }
        fn ints(&mut self, v: &[i32]) {
            self.u32(V_PACKED_INT32);
            self.u32(v.len() as u32);
            for i in v {
                self.i32(*i);
            }
        }
    }

    /// A file with the given string table, external resources and internal resource bodies.
    fn file(
        kind: &str,
        strings: &[&str],
        ext: &[(&str, &str)],
        bodies: &[(&str, Vec<u8>)],
    ) -> Vec<u8> {
        let mut w = W::default();
        w.out.extend_from_slice(b"RSRC");
        w.u32(0);
        w.u32(0);
        w.u32(4);
        w.u32(3);
        w.u32(6);
        w.str(kind);
        w.u64(0);
        w.u32(FLAG_NAMED_IDS);
        w.u64(0);
        for _ in 0..RESERVED_FIELDS {
            w.u32(0);
        }
        w.u32(strings.len() as u32);
        for s in strings {
            w.str(s);
        }
        w.u32(ext.len() as u32);
        for (k, p) in ext {
            w.str(k);
            w.str(p);
        }
        w.u32(bodies.len() as u32);
        let table_at = w.out.len();
        for (path, _) in bodies {
            w.str(path);
            w.u64(0);
        }
        let mut offsets = Vec::new();
        for (_, body) in bodies {
            offsets.push(w.out.len() as u64);
            w.out.extend_from_slice(body);
        }
        // Patch the offsets in.
        let mut at = table_at;
        for (i, (path, _)) in bodies.iter().enumerate() {
            at += 4 + path.len() + 1;
            w.out[at..at + 8].copy_from_slice(&offsets[i].to_le_bytes());
            at += 8;
        }
        w.out
    }

    type Put<'a> = &'a dyn Fn(&mut W);

    fn body(kind: &str, props: &[(u32, Put)]) -> Vec<u8> {
        let mut w = W::default();
        w.str(kind);
        w.u32(props.len() as u32);
        for (name, put) in props {
            w.u32(*name);
            put(&mut w);
        }
        w.out
    }

    fn strings() -> Vec<&'static str> {
        vec![
            "_bundled",
            "names",
            "variants",
            "node_count",
            "nodes",
            "conn_count",
            "conns",
            "version",
            "Root",
            "Node2D",
            "Kid",
            "Sprite2D",
            "position",
            "hits",
            "Player",
            "pressed",
            "_on_pressed",
            "texture",
            "radius",
        ]
    }

    /// Two nodes (a `Node2D` root and a `Sprite2D` child with a position and a group), one
    /// signal connection and one external texture.
    fn scene() -> Vec<u8> {
        let bundled = |w: &mut W| {
            w.u32(V_DICTIONARY);
            w.u32(8);
            for (key, put) in [
                (
                    "names",
                    Box::new(|w: &mut W| {
                        w.u32(V_PACKED_STRING);
                        let names = [
                            "Root",
                            "Node2D",
                            "Kid",
                            "Sprite2D",
                            "position",
                            "Player",
                            "pressed",
                            "_on_pressed",
                            "texture",
                        ];
                        w.u32(names.len() as u32);
                        for n in names {
                            w.str(n);
                        }
                    }) as Box<dyn Fn(&mut W)>,
                ),
                (
                    "variants",
                    Box::new(|w: &mut W| {
                        w.u32(V_ARRAY);
                        w.u32(2);
                        w.u32(V_VECTOR2);
                        w.f32(3.5);
                        w.f32(-2.0);
                        w.u32(V_OBJECT);
                        w.u32(O_EXTERNAL_INDEX);
                        w.u32(0);
                    }),
                ),
                ("node_count", Box::new(|w| w.int(2))),
                (
                    "nodes",
                    Box::new(|w| {
                        w.ints(&[
                            // root: parent, owner, type, name, instance, props, groups
                            -1, -1, 1, 0, -1, 0, 0,
                            // kid: parent 0, owner 0, type Sprite2D, name Kid, props 2, group Player
                            0, 0, 3, 2, -1, 2, 4, 0, 8, 1, 1, 5,
                        ]);
                    }),
                ),
                ("conn_count", Box::new(|w| w.int(1))),
                ("conns", Box::new(|w| w.ints(&[1, 0, 6, 7, 0, 0, 0]))),
                ("version", Box::new(|w| w.int(3))),
                ("base_scene", Box::new(|w| w.int(-1))),
            ] {
                w.name(key);
                put(w);
            }
        };
        file(
            "PackedScene",
            &strings(),
            &[("Texture2D", "res://icon.png")],
            &[("res://x.scn", body("PackedScene", &[(0, &bundled)]))],
        )
    }

    #[test]
    fn a_binary_scene_imports_its_nodes_properties_groups_and_connections() {
        let s = import_binary_scene(&scene()).unwrap();
        let root = s.tree.root();
        assert_eq!(s.tree.node(root).unwrap().kind(), "Node2D");
        let kid = s.tree.find(root, "Kid").unwrap();
        assert_eq!(s.tree.node(kid).unwrap().kind(), "Sprite2D");
        assert_eq!(
            s.tree.property(kid, "position"),
            Some(&Variant::Vec2(Vec2::new(3.5, -2.0)))
        );
        assert_eq!(
            s.tree.property(kid, "texture").and_then(|v| match v {
                Variant::Dict(d) => d.get("$ext").cloned(),
                _ => None,
            }),
            Some(Variant::Str("res://icon.png".to_string()))
        );
        assert_eq!(
            s.tree.property(kid, "meta/groups"),
            Some(&Variant::Array(vec![Variant::Str("Player".to_string())]))
        );
        assert_eq!(s.connections.len(), 1);
        let c = &s.connections[0];
        assert_eq!(
            (c.signal.as_str(), c.method.as_str()),
            ("pressed", "_on_pressed")
        );
        assert_eq!(c.from, "Kid");
        assert_eq!(c.to, ".");
        // The emitting node carries it in Orbe's own form.
        let wired = orbe_scene::connections(&s.tree, kid);
        assert_eq!(wired.len(), 1);
        assert_eq!(
            (wired[0].signal.as_str(), wired[0].target.as_str()),
            ("pressed", "..")
        );
        assert_eq!(s.ext_resources["0"].path, "res://icon.png");
    }

    #[test]
    fn a_binary_resource_imports_its_values_and_sub_resources() {
        let sub = body(
            "CircleShape2D",
            &[(18, &|w: &mut W| {
                w.u32(V_FLOAT);
                w.f32(0.1);
            })],
        );
        let main = body(
            "Resource",
            &[
                (13, &|w: &mut W| w.int(7)),
                (12, &|w: &mut W| {
                    w.u32(V_OBJECT);
                    w.u32(O_INTERNAL);
                    w.u32(0);
                }),
                (17, &|w: &mut W| {
                    w.u32(V_COLOR);
                    for v in [1.0, 0.5, 0.0, 1.0] {
                        w.f32(v);
                    }
                }),
            ],
        );
        let data = file(
            "Resource",
            &strings(),
            &[],
            &[("local://circle_1", sub), ("res://x.res", main)],
        );
        let r = import_binary_resource(&data).unwrap();
        assert_eq!(r.kind, "Resource");
        assert_eq!(r.properties["hits"], Variant::Int(7));
        assert_eq!(
            r.properties["position"],
            marker("$sub", Variant::Str("circle_1".to_string()))
        );
        assert_eq!(
            r.properties["texture"],
            Variant::Color(Color::new(1.0, 0.5, 0.0, 1.0))
        );
        let circle = &r.sub_resources["circle_1"];
        assert_eq!(circle.kind, "CircleShape2D");
        // A single precision 0.1 reads back as 0.1, not 0.10000000149.
        assert_eq!(circle.properties["radius"], Variant::Float(0.1));
    }

    #[test]
    fn strings_paths_bytes_dictionaries_and_rects_read_as_their_text_equivalents() {
        let main = body(
            "Resource",
            &[
                (13, &|w: &mut W| w.string("héllo")),
                (14, &|w: &mut W| {
                    w.u32(V_NODE_PATH);
                    w.out.extend_from_slice(&2u16.to_le_bytes());
                    w.out.extend_from_slice(&(1u16 | 0x8000).to_le_bytes());
                    w.u32(8);
                    w.u32(10);
                    w.u32(12);
                }),
                (15, &|w: &mut W| {
                    // Three bytes, then the padding that keeps what follows aligned.
                    w.u32(V_PACKED_BYTE);
                    w.u32(3);
                    w.out.extend_from_slice(&[1, 2, 3, 0]);
                }),
                (16, &|w: &mut W| {
                    w.u32(V_DICTIONARY);
                    w.u32(1);
                    w.string("k");
                    w.int(-4);
                }),
                (17, &|w: &mut W| {
                    w.u32(V_RECT2);
                    for v in [1.0, 2.0, 3.0, 4.0] {
                        w.f32(v);
                    }
                }),
            ],
        );
        let data = file("Resource", &strings(), &[], &[("res://x.res", main)]);
        let r = import_binary_resource(&data).unwrap();
        assert_eq!(r.properties["hits"], Variant::Str("héllo".to_string()));
        assert_eq!(
            r.properties["Player"],
            marker("$nodepath", Variant::Str("/Root/Kid:position".to_string()))
        );
        assert_eq!(
            r.properties["pressed"],
            Variant::Array(vec![Variant::Int(1), Variant::Int(2), Variant::Int(3)])
        );
        assert_eq!(
            r.properties["_on_pressed"],
            Variant::Dict(BTreeMap::from([("k".to_string(), Variant::Int(-4))]))
        );
        assert_eq!(
            r.properties["texture"],
            floats("$rect2", vec![1.0, 2.0, 3.0, 4.0])
        );
    }

    #[test]
    fn what_is_not_a_binary_file_is_refused_with_a_reason() {
        assert!(is_binary(b"RSRC...."));
        assert!(!is_binary(b"[gd_scene]"));
        let e = import_binary_scene(b"[gd_scene]").unwrap_err();
        assert!(e.message.contains("not a binary"));
        let mut cut = b"RSCC".to_vec();
        for n in [MODE_ZSTD, 4096, 10] {
            cut.extend(n.to_le_bytes());
        }
        let e = import_binary_scene(&cut).unwrap_err();
        assert!(e.message.contains("ends"), "{e}");
        let e = import_binary_scene(b"RSCC\0\0\0\0").unwrap_err();
        assert!(e.message.contains("only zstd"), "{e}");
        let mut other = b"RSCC".to_vec();
        other.extend(3u32.to_le_bytes());
        let e = import_binary_scene(&other).unwrap_err();
        assert!(e.message.contains("only zstd"), "{e}");
        let e = import_binary_resource(&file("Resource", &[], &[], &[])).unwrap_err();
        assert!(e.message.contains("no resource"));
    }

    #[test]
    fn a_resource_is_not_a_scene() {
        let data = file(
            "Resource",
            &strings(),
            &[],
            &[("res://x.res", body("Resource", &[]))],
        );
        let e = import_binary_scene(&data).unwrap_err();
        assert!(e.message.contains("not a scene"));
    }

    #[test]
    fn every_truncation_and_bit_flip_of_a_scene_is_an_error_or_an_import_never_a_panic() {
        let good = scene();
        for len in 0..good.len() {
            let _ = import_binary_scene(&good[..len]);
            let _ = import_binary_resource(&good[..len]);
        }
        for i in 0..good.len() {
            for bit in [0u8, 3, 7] {
                let mut bad = good.clone();
                bad[i] ^= 1 << bit;
                let _ = import_binary_scene(&bad);
                let _ = import_binary_resource(&bad);
            }
        }
    }

    #[test]
    fn a_huge_length_does_not_allocate() {
        let mut data = scene();
        // Overwrite the string table count (right after the 11 reserved fields) with the maximum.
        let at = 4 + 5 * 4 + 4 + "PackedScene".len() + 1 + 8 + 4 + 8 + RESERVED_FIELDS * 4;
        data[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        let e = import_binary_scene(&data).unwrap_err();
        assert!(e.message.contains("larger than the file"));
    }
}
