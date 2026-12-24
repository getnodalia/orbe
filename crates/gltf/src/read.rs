// SPDX-License-Identifier: MIT
//! From the file's bytes to a [`Model`].

use crate::access::{error, index, item, numbers, view};
use crate::{
    GltfError, Model, Part, Surface, MAX_BYTES, MAX_PARTS, MAX_PART_VERTICES, MAX_VERTICES,
};
use orbe_core::base64;
use orbe_math::{Mat4, Quat, Vec3};
use serde_json::Value;

const GLB_MAGIC: &[u8] = b"glTF";
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;

/// Extensions a file may require that do not change the geometry we read.
const HARMLESS: &[&str] = &[
    "KHR_materials_emissive_strength",
    "KHR_materials_ior",
    "KHR_materials_specular",
    "KHR_materials_clearcoat",
    "KHR_materials_sheen",
    "KHR_materials_transmission",
    "KHR_materials_unlit",
    "KHR_materials_volume",
];

/// Splits a `.glb` into its JSON and its binary chunk.
fn chunks(bytes: &[u8]) -> Result<(&[u8], Option<&[u8]>), GltfError> {
    let word = |at: usize| -> Result<u32, GltfError> {
        bytes
            .get(at..at + 4)
            .and_then(|b| <[u8; 4]>::try_from(b).ok())
            .map(u32::from_le_bytes)
            .ok_or_else(|| error("the GLB file is cut short"))
    };
    if word(4)? != 2 {
        return Err(error("only glTF 2.0 is read"));
    }
    let (mut json, mut bin) = (None, None);
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let len = word(at)? as usize;
        let kind = word(at + 4)?;
        let data = (at + 8)
            .checked_add(len)
            .and_then(|end| bytes.get(at + 8..end))
            .ok_or_else(|| error("the GLB file is cut short"))?;
        match kind {
            CHUNK_JSON if json.is_none() => json = Some(data),
            CHUNK_BIN if bin.is_none() => bin = Some(data),
            _ => {}
        }
        at += 8 + len;
    }
    Ok((json.ok_or_else(|| error("the GLB file has no JSON"))?, bin))
}

fn percent_decoded(uri: &str) -> String {
    let mut out = Vec::with_capacity(uri.len());
    let mut bytes = uri.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let mut rest = bytes.clone();
            let hex = |c: Option<u8>| c.and_then(|c| char::from(c).to_digit(16));
            if let (Some(h), Some(l)) = (hex(rest.next()), hex(rest.next())) {
                out.push((h * 16 + l) as u8);
                bytes = rest;
                continue;
            }
        }
        out.push(b);
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Reads what a `uri` names: a `data:` URI, or a file beside the model through `open`.
fn resolve(
    uri: &str,
    open: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, GltfError> {
    let bytes = if let Some(data) = uri.strip_prefix("data:") {
        data.split_once(";base64,")
            .and_then(|(_, body)| base64::decode(body))
            .ok_or_else(|| error("a data URI is not base64"))?
    } else {
        let name = percent_decoded(uri);
        open(&name).map_err(|e| error(format!("{name}: {e}")))?
    };
    if bytes.len() > MAX_BYTES {
        return Err(error("a file of the model is too large"));
    }
    Ok(bytes)
}

fn floats<const N: usize>(v: &Value, key: &str) -> Option<[f32; N]> {
    let list = v.get(key)?.as_array()?;
    if list.len() != N {
        return None;
    }
    let mut out = [0.0; N];
    for (to, from) in out.iter_mut().zip(list) {
        *to = from.as_f64()? as f32;
        if !to.is_finite() {
            return None;
        }
    }
    Some(out)
}

/// A node's own transform, from its matrix or its translation, rotation and scale.
fn local(node: &Value) -> Mat4 {
    if let Some(m) = floats::<16>(node, "matrix") {
        let mut out = Mat4::IDENTITY;
        for (col, from) in out.cols.iter_mut().zip(m.chunks_exact(4)) {
            for (to, v) in col.iter_mut().zip(from) {
                *to = *v;
            }
        }
        return out;
    }
    let [tx, ty, tz] = floats::<3>(node, "translation").unwrap_or([0.0; 3]);
    let [sx, sy, sz] = floats::<3>(node, "scale").unwrap_or([1.0; 3]);
    let [x, y, z, w] = floats::<4>(node, "rotation").unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let turn = Quat { x, y, z, w }.normalized().unwrap_or(Quat::IDENTITY);
    Mat4::from_translation(Vec3::new(tx, ty, tz))
        * Mat4::from_quat(turn)
        * Mat4::from_scale(Vec3::new(sx, sy, sz))
}

/// The meshes the scene places, each with where it goes.
fn placed(doc: &Value) -> Result<Vec<(usize, Mat4, Option<usize>)>, GltfError> {
    let nodes = doc
        .get("nodes")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    if nodes == 0 {
        // A file without nodes is a library of meshes; show them where they are.
        let meshes = doc
            .get("meshes")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        return Ok((0..meshes).map(|m| (m, Mat4::IDENTITY, None)).collect());
    }
    let scene = index(doc, "scene").unwrap_or(0);
    let mut stack: Vec<(usize, Mat4)> = match doc
        .get("scenes")
        .and_then(|s| s.get(scene))
        .and_then(|s| s.get("nodes"))
        .and_then(Value::as_array)
    {
        Some(roots) => roots
            .iter()
            .filter_map(Value::as_u64)
            .map(|n| (n as usize, Mat4::IDENTITY))
            .collect(),
        None => return Err(error("the file has no scene to show")),
    };
    stack.reverse();
    let mut seen = vec![false; nodes];
    let mut out = Vec::new();
    while let Some((i, parent)) = stack.pop() {
        let node = item(doc, "nodes", i)?;
        match seen.get_mut(i) {
            Some(seen) if !*seen => *seen = true,
            _ => return Err(error("the node tree loops or shares a node")),
        }
        let world = parent * local(node);
        if let Some(mesh) = index(node, "mesh") {
            out.push((mesh, world, Some(i)));
        }
        if let Some(children) = node.get("children").and_then(Value::as_array) {
            for child in children.iter().rev().filter_map(Value::as_u64) {
                stack.push((child as usize, world));
            }
        }
    }
    Ok(out)
}

fn vectors(values: &[f64]) -> Vec<Vec3> {
    values
        .chunks_exact(3)
        .filter_map(|c| match c {
            [x, y, z] => Some(Vec3::new(*x as f32, *y as f32, *z as f32)),
            _ => None,
        })
        .collect()
}

/// The triangles of a primitive as a list, whatever way the file strings them.
fn triangles(order: &[u32], mode: u64) -> Vec<u32> {
    match mode {
        4 => order.chunks_exact(3).flatten().copied().collect(),
        5 => order
            .windows(3)
            .enumerate()
            .flat_map(|(n, w)| match w {
                [a, b, c] if n % 2 == 0 => [*a, *b, *c],
                [a, b, c] => [*b, *a, *c],
                _ => [0; 3],
            })
            .collect(),
        _ => order
            .split_first()
            .map(|(&first, rest)| {
                rest.windows(2)
                    .flat_map(|w| match w {
                        [a, b] => [first, *a, *b],
                        _ => [0; 3],
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

struct Reader<'a> {
    doc: &'a Value,
    buffers: &'a [Vec<u8>],
    /// For each image of the file, its place in the model's images, once read.
    images: Vec<Option<usize>>,
    model: Model,
    vertices: usize,
}

impl Reader<'_> {
    fn warn(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.model.warnings.len() < 32 && !self.model.warnings.contains(&text) {
            self.model.warnings.push(text);
        }
    }

    /// The model image for the texture a material names.
    fn picture(
        &mut self,
        texture: &Value,
        open: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Option<usize> {
        if index(texture, "texCoord").unwrap_or(0) != 0 {
            self.warn("a picture uses a second set of coordinates");
            return None;
        }
        let source = index(texture, "index")
            .and_then(|t| self.doc.get("textures")?.get(t))
            .and_then(|t| index(t, "source"))?;
        if let Some(Some(known)) = self.images.get(source) {
            return Some(*known);
        }
        let image = self.doc.get("images")?.get(source)?;
        let bytes = if let Some(uri) = image.get("uri").and_then(Value::as_str) {
            resolve(uri, open)
        } else {
            index(image, "bufferView")
                .ok_or_else(|| error("a picture has no data"))
                .and_then(|v| view(self.doc, self.buffers, v))
                .map(|(bytes, _)| bytes.to_vec())
        };
        match bytes {
            Ok(bytes) => {
                let at = self.model.images.len();
                self.model.images.push(bytes);
                if let Some(slot) = self.images.get_mut(source) {
                    *slot = Some(at);
                }
                Some(at)
            }
            Err(e) => {
                self.warn(e.0);
                None
            }
        }
    }

    fn surface(
        &mut self,
        primitive: &Value,
        open: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Surface {
        let mut out = Surface::default();
        let Some(m) = index(primitive, "material").and_then(|i| self.doc.get("materials")?.get(i))
        else {
            return out;
        };
        out.double_sided = m
            .get("doubleSided")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if m.get("alphaMode").and_then(Value::as_str) == Some("MASK") {
            let cutoff = m.get("alphaCutoff").and_then(Value::as_f64).unwrap_or(0.5);
            out.cutoff = Some(cutoff as f32);
        }
        if let Some(e) = floats::<3>(m, "emissiveFactor") {
            let strength = m
                .get("extensions")
                .and_then(|x| x.get("KHR_materials_emissive_strength"))
                .and_then(|x| x.get("emissiveStrength"))
                .and_then(Value::as_f64)
                .map_or(1.0, |v| (v as f32).clamp(0.0, 16.0));
            out.emissive = e.map(|c| c.clamp(0.0, 1.0) * strength);
        }
        if let Some(texture) = m.get("emissiveTexture") {
            out.emissive_image = self.picture(texture, open);
        }
        if let Some(texture) = m.get("normalTexture") {
            out.normal_image = self.picture(texture, open);
            out.normal_scale = texture
                .get("scale")
                .and_then(Value::as_f64)
                .map_or(1.0, |v| (v as f32).clamp(-8.0, 8.0));
        }
        let Some(pbr) = m.get("pbrMetallicRoughness") else {
            return out;
        };
        let unit = |v: f32| v.clamp(0.0, 1.0);
        if let Some(c) = floats::<4>(pbr, "baseColorFactor") {
            out.base_color = c.map(unit);
        }
        let factor = |key: &str| {
            pbr.get(key)
                .and_then(Value::as_f64)
                .map_or(1.0, |v| unit(v as f32))
        };
        out.metallic = factor("metallicFactor");
        out.roughness = factor("roughnessFactor");
        if let Some(texture) = pbr.get("metallicRoughnessTexture") {
            out.metal_rough_image = self.picture(texture, open);
        }
        if let Some(t) = pbr.get("baseColorTexture") {
            out.image = self.picture(t, open);
        }
        out
    }

    fn part(
        &mut self,
        primitive: &Value,
        world: &Mat4,
        node: Option<usize>,
        skin: Option<usize>,
        weights: &[f32],
        open: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Result<(), GltfError> {
        let mode = primitive.get("mode").and_then(Value::as_u64).unwrap_or(4);
        if !(4..=6).contains(&mode) {
            self.warn("points and lines are not drawn");
            return Ok(());
        }
        let Some(attributes) = primitive.get("attributes") else {
            return Ok(());
        };
        let Some(position) = index(attributes, "POSITION") else {
            return Ok(());
        };
        let positions = vectors(&numbers(self.doc, self.buffers, position, 3)?);
        if positions.len() > MAX_PART_VERTICES {
            return Err(error("the model is too large"));
        }
        // A skinned mesh is placed by its joints alone: the node's own place does not count.
        let skin = skin.filter(|_| {
            attributes.get("JOINTS_0").is_some() && attributes.get("WEIGHTS_0").is_some()
        });
        let world = if skin.is_some() {
            &Mat4::IDENTITY
        } else {
            world
        };
        let order: Vec<u32> = match index(primitive, "indices") {
            Some(i) => numbers(self.doc, self.buffers, i, 1)?
                .into_iter()
                .map(|v| v as u32)
                .collect(),
            None => (0..positions.len() as u32).collect(),
        };
        let mut indices = triangles(&order, mode);
        if indices.iter().any(|&i| i as usize >= positions.len()) {
            return Err(error("a triangle names a vertex that does not exist"));
        }
        if indices.is_empty() || positions.is_empty() {
            return Ok(());
        }
        let normals = match index(attributes, "NORMAL") {
            Some(i) => Some(vectors(&numbers(self.doc, self.buffers, i, 3)?)),
            None => None,
        };
        let uvs: Vec<[f32; 2]> = match index(attributes, "TEXCOORD_0") {
            Some(i) => numbers(self.doc, self.buffers, i, 2)?
                .chunks_exact(2)
                .filter_map(|c| match c {
                    [u, v] => Some([*u as f32, *v as f32]),
                    _ => None,
                })
                .collect(),
            None => Vec::new(),
        };
        if normals.as_ref().is_some_and(|n| n.len() != positions.len())
            || (!uvs.is_empty() && uvs.len() != positions.len())
        {
            return Err(error("the vertex arrays have different lengths"));
        }

        // Place the part where the node tree puts it. Normals go through the cofactors of the
        // transform, which also turns them the right way when the transform mirrors.
        let [x, y, z, _] = world.axes();
        let mirrored = x.cross(y).dot(z) < 0.0;
        let sign = if mirrored { -1.0 } else { 1.0 };
        let (a, b, c) = (y.cross(z) * sign, z.cross(x) * sign, x.cross(y) * sign);
        let mut positions: Vec<Vec3> = positions
            .into_iter()
            .map(|p| world.transform_point(p))
            .collect();
        if mirrored {
            for t in indices.chunks_exact_mut(3) {
                t.swap(1, 2);
            }
        }
        let mut uvs = uvs;
        // The file vertex behind each one kept.
        let mut from: Vec<u32> = (0..positions.len() as u32).collect();
        let normals = match normals {
            Some(n) => n
                .into_iter()
                .map(|n| {
                    (a * n.x + b * n.y + c * n.z)
                        .normalized()
                        .unwrap_or(Vec3::Y)
                })
                .collect(),
            None => {
                // Flat shading, as the format asks: every triangle gets its own corners.
                if indices.len() > MAX_PART_VERTICES {
                    return Err(error("the model is too large"));
                }
                let take = |i: u32| positions.get(i as usize).copied().unwrap_or(Vec3::ZERO);
                let flat: Vec<Vec3> = indices.iter().map(|&i| take(i)).collect();
                if !uvs.is_empty() {
                    uvs = indices
                        .iter()
                        .map(|&i| uvs.get(i as usize).copied().unwrap_or([0.0; 2]))
                        .collect();
                }
                let normals: Vec<Vec3> = flat
                    .chunks_exact(3)
                    .flat_map(|t| {
                        let n = match t {
                            [p, q, r] => (*q - *p).cross(*r - *p).normalized().unwrap_or(Vec3::Y),
                            _ => Vec3::Y,
                        };
                        [n; 3]
                    })
                    .collect();
                from = std::mem::replace(&mut indices, (0..flat.len() as u32).collect());
                positions = flat;
                normals
            }
        };
        if !positions.iter().all(|p| p.is_finite()) {
            return Err(error("a coordinate is not a finite number"));
        }
        if !uvs.iter().flatten().all(|v| v.is_finite()) {
            return Err(error("a picture coordinate is not a finite number"));
        }
        self.vertices = self.vertices.saturating_add(positions.len());
        if self.vertices > MAX_VERTICES || self.model.parts.len() >= MAX_PARTS {
            return Err(error("the model is too large"));
        }
        let surface = self.surface(primitive, open);
        let bones = match skin {
            Some(skin) => crate::skin::read(
                self.doc,
                self.buffers,
                skin,
                attributes,
                positions.clone(),
                normals.clone(),
                &from,
            )?,
            None => None,
        };
        let shapes = match primitive.get("targets").and_then(Value::as_array) {
            Some(targets)
                if targets.len() <= crate::MAX_SHAPES
                    && targets.len().saturating_mul(positions.len()) <= MAX_VERTICES * 4 =>
            {
                // Differences turn like the vertices do. Normal differences are scaled like a
                // unit normal, which is exact unless the node stretches its axes unevenly.
                let still = world.transform_point(Vec3::ZERO);
                let turn = |d: Vec3| world.transform_point(d) - still;
                let size = a.length().max(f32::MIN_POSITIVE);
                let turn_normal = |d: Vec3| (a * d.x + b * d.y + c * d.z) * (1.0 / size);
                let mut weights = weights.to_vec();
                weights.resize(targets.len(), 0.0);
                Some(crate::morph::read(
                    self.doc,
                    self.buffers,
                    targets,
                    weights,
                    &crate::morph::Placed {
                        node,
                        positions: &positions,
                        normals: &normals,
                        from: &from,
                        turn: &turn,
                        turn_normal: &turn_normal,
                    },
                )?)
            }
            Some(_) => {
                self.warn("a mesh has too many shape keys; they are left out");
                None
            }
            None => None,
        };
        let (positions, normals) = match &shapes {
            Some(shapes) => shapes.apply(&shapes.weights),
            None => (positions, normals),
        };
        let (positions, normals) = match &bones {
            Some(bones) => bones.apply_to(&self.model.rig.rest_worlds(), &positions, &normals),
            None => (positions, normals),
        };
        self.model.parts.push(Part {
            node: node.filter(|_| bones.is_none()),
            skin: bones,
            shapes,
            positions,
            normals,
            uvs,
            indices,
            surface,
        });
        Ok(())
    }
}

/// Reads a `.glb` or `.gltf` file. `open` is asked for the files a `.gltf` names beside itself,
/// by the relative name as written in it.
pub fn load(
    bytes: &[u8],
    open: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Model, GltfError> {
    if bytes.len() > MAX_BYTES {
        return Err(error("the model file is too large"));
    }
    let (json, bin) = if bytes.starts_with(GLB_MAGIC) {
        chunks(bytes)?
    } else {
        (bytes, None)
    };
    let doc: Value =
        serde_json::from_slice(json).map_err(|e| error(format!("not a glTF file: {e}")))?;
    let version = doc
        .get("asset")
        .and_then(|a| a.get("version"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if !version.starts_with("2.") {
        return Err(error("only glTF 2.0 is read"));
    }
    if let Some(required) = doc.get("extensionsRequired").and_then(Value::as_array) {
        for name in required.iter().filter_map(Value::as_str) {
            if !HARMLESS.contains(&name) {
                return Err(error(format!("the file needs {name}, which is not read")));
            }
        }
    }
    let mut buffers = Vec::new();
    let mut total = 0usize;
    if let Some(list) = doc.get("buffers").and_then(Value::as_array) {
        for (n, buffer) in list.iter().enumerate() {
            let mut data = match buffer.get("uri").and_then(Value::as_str) {
                Some(uri) => resolve(uri, open)?,
                None => match bin {
                    Some(bin) if n == 0 => bin.to_vec(),
                    _ => return Err(error("a buffer has no data")),
                },
            };
            let len = index(buffer, "byteLength").unwrap_or(0);
            if data.len() < len {
                return Err(error("a buffer is shorter than it says"));
            }
            data.truncate(len);
            total = total.saturating_add(len);
            if total > MAX_BYTES {
                return Err(error("the model is too large"));
            }
            buffers.push(data);
        }
    }
    let images = doc
        .get("images")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let mut reader = Reader {
        doc: &doc,
        buffers: &buffers,
        images: vec![None; images],
        model: Model::default(),
        vertices: 0,
    };
    let mut unread = Vec::new();
    reader.model.rig = crate::rig::read(&doc, &buffers, &mut |w| unread.push(w));
    for warning in unread {
        reader.warn(warning);
    }
    for (mesh, world, node) in placed(&doc)? {
        let primitives = item(&doc, "meshes", mesh)?
            .get("primitives")
            .and_then(Value::as_array)
            .ok_or_else(|| error("a mesh has no parts"))?;
        let skin = node
            .and_then(|n| doc.get("nodes")?.get(n))
            .and_then(|n| index(n, "skin"));
        // The node's own weights, or the mesh's.
        let weights: Vec<f32> = node
            .and_then(|n| doc.get("nodes")?.get(n)?.get("weights"))
            .or_else(|| item(&doc, "meshes", mesh).ok()?.get("weights"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .take(crate::MAX_SHAPES)
            .map(|w| w.as_f64().filter(|w| w.is_finite()).unwrap_or(0.0) as f32)
            .collect();
        for primitive in primitives {
            reader.part(primitive, &world, node, skin, &weights, open)?;
        }
    }
    if reader.model.parts.is_empty() {
        return Err(error("the model has nothing to draw"));
    }
    Ok(reader.model)
}
