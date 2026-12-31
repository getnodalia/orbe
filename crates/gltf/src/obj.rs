// SPDX-License-Identifier: MIT
//! Wavefront `.obj` models with their `.mtl` materials, read into the same [`Model`] as glTF.
//!
//! Faces with more than three corners are fanned. A face without normals is shaded flat. The
//! file is untrusted: numbers must be finite, references must exist and the sizes are limited.

use crate::access::error;
use crate::{GltfError, Model, Part, Surface, MAX_BYTES, MAX_PARTS, MAX_VERTICES};
use orbe_math::Vec3;
use std::collections::HashMap;

/// Most corners one face may have.
const MAX_CORNERS: usize = 1024;

/// A material of an `.mtl` file.
#[derive(Default)]
struct Material {
    surface: Surface,
}

/// One corner of a face: position, picture coordinate and normal, counted from zero.
type Corner = (usize, Option<usize>, Option<usize>);

/// The triangles of one material, being gathered.
#[derive(Default)]
struct Group {
    material: String,
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
    seen: HashMap<Corner, u32>,
    textured: bool,
}

fn numbers<const N: usize>(words: &mut std::str::SplitWhitespace<'_>) -> Option<[f32; N]> {
    let mut out = [0.0; N];
    for slot in &mut out {
        *slot = words.next()?.parse().ok().filter(|v: &f32| v.is_finite())?;
    }
    Some(out)
}

/// An index of a face: counted from one, or from the end when negative.
fn at(word: &str, len: usize) -> Option<usize> {
    let n: i64 = word.parse().ok()?;
    let n = if n < 0 {
        i64::try_from(len).ok()?.checked_add(n)?
    } else {
        n - 1
    };
    usize::try_from(n).ok().filter(|&n| n < len)
}

/// The words after the first, joined back: names may hold spaces.
fn rest_of(line: &str) -> &str {
    line.split_once(char::is_whitespace)
        .map_or("", |(_, rest)| rest.trim())
}

/// The lines of a file, those ending in `\` joined to the next.
fn lines(text: &str) -> impl Iterator<Item = String> + '_ {
    let mut pending = String::new();
    text.lines().filter_map(move |line| {
        let line = line.trim();
        if let Some(start) = line.strip_suffix('\\') {
            pending.push_str(start);
            pending.push(' ');
            return None;
        }
        let mut whole = std::mem::take(&mut pending);
        whole.push_str(line);
        Some(whole)
    })
}

fn unit(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// Reads the materials of an `.mtl` file into `materials`, and their pictures into the model.
fn materials_of(
    text: &str,
    materials: &mut HashMap<String, Material>,
    model: &mut Model,
    pictures: &mut HashMap<String, usize>,
    open: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) {
    let mut current = None;
    for line in lines(text) {
        let mut words = line.split_whitespace();
        let Some(key) = words.next() else { continue };
        if key == "newmtl" {
            let name = rest_of(&line).to_string();
            if materials.len() < MAX_PARTS {
                materials.insert(name.clone(), Material { surface: matte() });
                current = Some(name);
            }
            continue;
        }
        let Some(material) = current.as_ref().and_then(|n| materials.get_mut(n)) else {
            continue;
        };
        let surface = &mut material.surface;
        match key {
            "Kd" => {
                if let Some([r, g, b]) = numbers::<3>(&mut words) {
                    let linear = |v: f32| unit(v).powf(2.2);
                    let alpha = surface.base_color[3];
                    surface.base_color = [linear(r), linear(g), linear(b), alpha];
                }
            }
            "d" => {
                if let Some([d]) = numbers::<1>(&mut words) {
                    surface.base_color[3] = unit(d);
                    surface.blend = surface.base_color[3] < 1.0;
                }
            }
            "Tr" => {
                if let Some([t]) = numbers::<1>(&mut words) {
                    surface.base_color[3] = unit(1.0 - t);
                    surface.blend = surface.base_color[3] < 1.0;
                }
            }
            "Ns" => {
                if let Some([shine]) = numbers::<1>(&mut words) {
                    surface.roughness = unit(1.0 - (shine.max(0.0) / 1000.0).sqrt());
                }
            }
            "Pr" => {
                if let Some([r]) = numbers::<1>(&mut words) {
                    surface.roughness = unit(r);
                }
            }
            "Pm" => {
                if let Some([m]) = numbers::<1>(&mut words) {
                    surface.metallic = unit(m);
                }
            }
            "map_Kd" => {
                // Options such as `-s 1 1 1` come before the name, which is then the last word.
                let rest = rest_of(&line);
                let name = if rest.starts_with('-') {
                    rest.split_whitespace().last().unwrap_or("")
                } else {
                    rest
                };
                surface.image = picture(&name.replace('\\', "/"), model, pictures, open);
            }
            _ => {}
        }
    }
}

fn matte() -> Surface {
    Surface {
        metallic: 0.0,
        roughness: 0.8,
        ..Surface::default()
    }
}

fn picture(
    name: &str,
    model: &mut Model,
    pictures: &mut HashMap<String, usize>,
    open: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Option<usize> {
    if let Some(&at) = pictures.get(name) {
        return Some(at);
    }
    match open(name) {
        Ok(bytes) if bytes.len() <= MAX_BYTES && pictures.len() < MAX_PARTS => {
            model.images.push(bytes);
            pictures.insert(name.to_string(), model.images.len() - 1);
            Some(model.images.len() - 1)
        }
        Ok(_) => {
            model
                .warnings
                .push(format!("{name}: the picture is too large"));
            None
        }
        Err(e) => {
            model.warnings.push(format!("{name}: {e}"));
            None
        }
    }
}

/// What the file has named so far.
#[derive(Default)]
struct Seen {
    positions: Vec<Vec3>,
    uvs: Vec<[f32; 2]>,
    normals: Vec<Vec3>,
}

impl Seen {
    fn corner(&self, word: &str) -> Option<Corner> {
        let mut parts = word.split('/');
        let position = at(parts.next()?, self.positions.len())?;
        let uv = match parts.next() {
            Some("") | None => None,
            Some(t) => Some(at(t, self.uvs.len())?),
        };
        let normal = match parts.next() {
            Some("") | None => None,
            Some(n) => Some(at(n, self.normals.len())?),
        };
        Some((position, uv, normal))
    }
}

impl Group {
    /// The vertex of `corner`, shared with the faces that use the same one. A flat face gets
    /// its own, with its normal.
    fn vertex(&mut self, seen: &Seen, corner: Corner, flat: Option<Vec3>) -> u32 {
        if flat.is_none() {
            if let Some(&index) = self.seen.get(&corner) {
                return index;
            }
        }
        let (position, uv, normal) = corner;
        let index = self.positions.len() as u32;
        self.positions
            .push(seen.positions.get(position).copied().unwrap_or(Vec3::ZERO));
        self.normals.push(
            flat.or_else(|| normal.and_then(|n| seen.normals.get(n).copied()))
                .unwrap_or(Vec3::Y),
        );
        self.textured |= uv.is_some();
        self.uvs.push(
            uv.and_then(|t| seen.uvs.get(t).copied())
                .unwrap_or([0.0; 2]),
        );
        if flat.is_none() {
            self.seen.insert(corner, index);
        }
        index
    }

    fn face(&mut self, seen: &Seen, corners: &[Corner]) {
        let place = |c: &Corner| seen.positions.get(c.0).copied().unwrap_or(Vec3::ZERO);
        let flat = corners.iter().any(|c| c.2.is_none()).then(|| {
            // Newell's method, which also holds when the first corners are in a line.
            let mut sum = Vec3::ZERO;
            for (i, c) in corners.iter().enumerate() {
                let next = corners.get((i + 1) % corners.len()).unwrap_or(c);
                sum = sum + place(c).cross(place(next));
            }
            sum.normalized().unwrap_or(Vec3::Y)
        });
        let ids: Vec<u32> = corners
            .iter()
            .map(|&c| self.vertex(seen, c, flat))
            .collect();
        if let Some((&first, others)) = ids.split_first() {
            for pair in others.windows(2) {
                if let [b, c] = pair {
                    self.indices.extend([first, *b, *c]);
                }
            }
        }
    }
}

/// Reads an `.obj` file. `open` is asked for the `.mtl` files and pictures it names, by the
/// relative name as written in them.
pub fn load_obj(
    bytes: &[u8],
    open: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Model, GltfError> {
    if bytes.len() > MAX_BYTES {
        return Err(error("the model file is too large"));
    }
    let text = String::from_utf8_lossy(bytes);
    let mut model = Model::default();
    let mut seen = Seen::default();
    let mut materials: HashMap<String, Material> = HashMap::new();
    let mut pictures = HashMap::new();
    let mut groups: Vec<Group> = vec![Group::default()];
    let mut current = 0;
    let mut vertices = 0usize;
    let mut skipped = 0usize;
    for line in lines(&text) {
        let mut words = line.split_whitespace();
        let Some(key) = words.next() else { continue };
        let full = || error("the model is too large");
        match key {
            "v" => {
                let [x, y, z] = numbers::<3>(&mut words)
                    .ok_or_else(|| error("a vertex is not three numbers"))?;
                if seen.positions.len() >= MAX_VERTICES {
                    return Err(full());
                }
                seen.positions.push(Vec3::new(x, y, z));
            }
            "vn" => {
                let [x, y, z] = numbers::<3>(&mut words)
                    .ok_or_else(|| error("a normal is not three numbers"))?;
                if seen.normals.len() >= MAX_VERTICES {
                    return Err(full());
                }
                seen.normals
                    .push(Vec3::new(x, y, z).normalized().unwrap_or(Vec3::Y));
            }
            "vt" => {
                let [u] = numbers::<1>(&mut words)
                    .ok_or_else(|| error("a picture coordinate is not a number"))?;
                let v = numbers::<1>(&mut words).map_or(0.0, |[v]| v);
                if seen.uvs.len() >= MAX_VERTICES {
                    return Err(full());
                }
                // The picture's origin is its bottom left corner here, and its top left in glTF.
                seen.uvs.push([u, 1.0 - v]);
            }
            "f" => {
                let corners: Option<Vec<Corner>> = words
                    .take(MAX_CORNERS + 1)
                    .map(|w| seen.corner(w))
                    .collect();
                let corners =
                    corners.ok_or_else(|| error("a face names a vertex that does not exist"))?;
                if corners.len() < 3 || corners.len() > MAX_CORNERS {
                    skipped += 1;
                    continue;
                }
                vertices = vertices.saturating_add(corners.len());
                if vertices > MAX_VERTICES {
                    return Err(full());
                }
                if let Some(group) = groups.get_mut(current) {
                    group.face(&seen, &corners);
                }
            }
            "usemtl" => {
                let name = rest_of(&line);
                current = match groups.iter().position(|g| g.material == name) {
                    Some(i) => i,
                    None => {
                        if groups.len() >= MAX_PARTS {
                            return Err(full());
                        }
                        groups.push(Group {
                            material: name.to_string(),
                            ..Group::default()
                        });
                        groups.len() - 1
                    }
                };
            }
            "mtllib" => {
                let name = rest_of(&line).replace('\\', "/");
                match open(&name) {
                    Ok(bytes) if bytes.len() <= MAX_BYTES => materials_of(
                        &String::from_utf8_lossy(&bytes),
                        &mut materials,
                        &mut model,
                        &mut pictures,
                        open,
                    ),
                    Ok(_) => return Err(full()),
                    Err(e) => model.warnings.push(format!("{name}: {e}")),
                }
            }
            "l" | "p" | "curv" | "surf" => skipped += 1,
            _ => {}
        }
    }
    if skipped > 0 {
        model
            .warnings
            .push("lines, points, curves and broken faces are not drawn".to_string());
    }
    for group in groups.into_iter().filter(|g| !g.indices.is_empty()) {
        let surface = materials
            .get(&group.material)
            .map_or_else(matte, |m| m.surface);
        model.parts.push(Part {
            node: None,
            skin: None,
            shapes: None,
            positions: group.positions,
            normals: group.normals,
            uvs: if group.textured {
                group.uvs
            } else {
                Vec::new()
            },
            indices: group.indices,
            surface,
        });
    }
    if model.parts.is_empty() {
        return Err(error("the model has nothing to draw"));
    }
    Ok(model)
}
