// SPDX-License-Identifier: MIT
//! Buffers, buffer views and accessors: the typed arrays of a glTF file.

use crate::{GltfError, MAX_PART_VERTICES};
use serde_json::Value;

pub(crate) fn error(text: impl Into<String>) -> GltfError {
    GltfError(text.into())
}

pub(crate) fn item<'a>(doc: &'a Value, list: &str, i: usize) -> Result<&'a Value, GltfError> {
    doc.get(list)
        .and_then(|l| l.get(i))
        .ok_or_else(|| error(format!("the file names a missing entry of {list}")))
}

pub(crate) fn index(v: &Value, key: &str) -> Option<usize> {
    v.get(key)
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
}

/// The bytes a buffer view covers, and its stride when it has one.
pub(crate) fn view<'a>(
    doc: &Value,
    buffers: &'a [Vec<u8>],
    i: usize,
) -> Result<(&'a [u8], Option<usize>), GltfError> {
    let v = item(doc, "bufferViews", i)?;
    let buffer = index(v, "buffer")
        .and_then(|b| buffers.get(b))
        .ok_or_else(|| error("a buffer view names a missing buffer"))?;
    let start = index(v, "byteOffset").unwrap_or(0);
    let bytes = index(v, "byteLength")
        .and_then(|len| start.checked_add(len))
        .and_then(|end| buffer.get(start..end))
        .ok_or_else(|| error("a buffer view reaches past its buffer"))?;
    Ok((bytes, index(v, "byteStride")))
}

/// One accessor read into numbers: `width` values for each element. Integers marked `normalized`
/// become `0..=1` or `-1..=1`.
pub(crate) fn numbers(
    doc: &Value,
    buffers: &[Vec<u8>],
    i: usize,
    width: usize,
) -> Result<Vec<f64>, GltfError> {
    let a = item(doc, "accessors", i)?;
    if a.get("sparse").is_some() {
        return Err(error("sparse accessors are not read yet"));
    }
    let kind = a.get("type").and_then(Value::as_str).unwrap_or("");
    let has = match kind {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        _ => 0,
    };
    if has != width {
        return Err(error("an accessor has the wrong shape"));
    }
    let count = index(a, "count").ok_or_else(|| error("an accessor has no count"))?;
    // Index lists have up to six entries for each vertex.
    if count > MAX_PART_VERTICES * 6 {
        return Err(error("the model is too large"));
    }
    let component = index(a, "componentType").unwrap_or(0);
    let size = match component {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        _ => return Err(error("an accessor has an unknown number type")),
    };
    let normalized = a
        .get("normalized")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let view_index = index(a, "bufferView").ok_or_else(|| error("an accessor has no data"))?;
    let (bytes, stride) = view(doc, buffers, view_index)?;
    let element = size * width;
    let stride = stride.unwrap_or(element);
    if stride < element {
        return Err(error("a buffer view has too small a stride"));
    }
    let offset = index(a, "byteOffset").unwrap_or(0);
    let needed = count
        .checked_sub(1)
        .and_then(|last| last.checked_mul(stride))
        .and_then(|n| n.checked_add(element))
        .and_then(|n| n.checked_add(offset));
    if count > 0 && needed.is_none_or(|n| n > bytes.len()) {
        return Err(error("an accessor reaches past its buffer view"));
    }
    let mut out = Vec::with_capacity(count * width);
    for e in 0..count {
        for c in 0..width {
            let at = offset + e * stride + c * size;
            let raw = bytes
                .get(at..at + size)
                .ok_or_else(|| error("an accessor reaches past its buffer view"))?;
            let mut four = [0u8; 4];
            for (to, from) in four.iter_mut().zip(raw) {
                *to = *from;
            }
            let [b0, b1, ..] = four;
            let (value, scale) = match component {
                5120 => (f64::from(b0 as i8), 127.0),
                5121 => (f64::from(b0), 255.0),
                5122 => (f64::from(i16::from_le_bytes([b0, b1])), 32767.0),
                5123 => (f64::from(u16::from_le_bytes([b0, b1])), 65535.0),
                5125 => (f64::from(u32::from_le_bytes(four)), f64::from(u32::MAX)),
                _ => (f64::from(f32::from_le_bytes(four)), 1.0),
            };
            out.push(if normalized && component != 5126 {
                (value / scale).max(-1.0)
            } else {
                value
            });
        }
    }
    Ok(out)
}
