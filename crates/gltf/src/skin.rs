// SPDX-License-Identifier: MIT
//! Skinning: vertices carried by the joints of a skeleton.

use crate::access::{error, index, numbers};
use crate::GltfError;
use orbe_math::{Mat4, Vec3};
use serde_json::Value;

/// Most joints one skin may have.
pub const MAX_JOINTS: usize = 1024;

/// How one part follows its skeleton.
#[derive(Clone, Debug, PartialEq)]
pub struct Skinning {
    /// The node of each joint.
    joints: Vec<usize>,
    /// Takes a vertex into the space of each joint.
    inverse_bind: Vec<Mat4>,
    /// Positions and normals as the file gives them, before any joint moves them.
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    /// Up to four joints for each vertex, with weights that add up to one.
    influences: Vec<([u16; 4], [f32; 4])>,
}

impl Skinning {
    /// Where the vertices and their normals are when the nodes are at `worlds`. A normal that the
    /// joints flatten to nothing points up.
    pub fn apply(&self, worlds: &[Mat4]) -> (Vec<Vec3>, Vec<Vec3>) {
        self.apply_to(worlds, &self.positions, &self.normals)
    }

    /// [`Skinning::apply`] to vertices that have already been reshaped, in the same order as the
    /// ones of the file.
    pub fn apply_to(
        &self,
        worlds: &[Mat4],
        positions: &[Vec3],
        normals: &[Vec3],
    ) -> (Vec<Vec3>, Vec<Vec3>) {
        let matrices: Vec<Mat4> = self
            .joints
            .iter()
            .zip(&self.inverse_bind)
            .map(|(&node, bind)| worlds.get(node).map_or(Mat4::IDENTITY, |w| *w * *bind))
            .collect();
        positions
            .iter()
            .zip(normals)
            .zip(&self.influences)
            .map(|((p, n), (joints, weights))| {
                let mut blend = Mat4 {
                    cols: [[0.0; 4]; 4],
                };
                for (&joint, &weight) in joints.iter().zip(weights) {
                    let Some(m) = matrices.get(usize::from(joint)) else {
                        continue;
                    };
                    for (to, from) in blend.cols.iter_mut().zip(&m.cols) {
                        for (to, from) in to.iter_mut().zip(from) {
                            *to += from * weight;
                        }
                    }
                }
                let [x, y, z, _] = blend.axes();
                let turned = y.cross(z) * n.x + z.cross(x) * n.y + x.cross(y) * n.z;
                let sign = if x.cross(y).dot(z) < 0.0 { -1.0 } else { 1.0 };
                let position = blend.transform_point(*p);
                (
                    if position.is_finite() { position } else { *p },
                    (turned * sign).normalized().unwrap_or(Vec3::Y),
                )
            })
            .unzip()
    }
}

/// The joints of the skin `i` and their inverse bind matrices.
fn skeleton(
    doc: &Value,
    buffers: &[Vec<u8>],
    i: usize,
) -> Result<(Vec<usize>, Vec<Mat4>), GltfError> {
    let skin = doc
        .get("skins")
        .and_then(|s| s.get(i))
        .ok_or_else(|| error("a node names a missing skin"))?;
    let nodes = doc
        .get("nodes")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let joints: Vec<usize> = skin
        .get("joints")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .filter_map(|n| usize::try_from(n).ok())
        .filter(|&n| n < nodes)
        .collect();
    let listed = skin
        .get("joints")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    if joints.is_empty() || joints.len() != listed || joints.len() > MAX_JOINTS {
        return Err(error("a skin has joints that cannot be used"));
    }
    let inverse_bind = match index(skin, "inverseBindMatrices") {
        Some(a) => numbers(doc, buffers, a, 16)?
            .as_chunks::<16>()
            .0
            .iter()
            .map(|c| {
                let mut m = Mat4::IDENTITY;
                for (col, from) in m.cols.iter_mut().zip(c.as_chunks::<4>().0) {
                    for (to, v) in col.iter_mut().zip(from) {
                        *to = *v as f32;
                    }
                }
                m
            })
            .collect(),
        None => vec![Mat4::IDENTITY; joints.len()],
    };
    if inverse_bind.len() < joints.len()
        || !inverse_bind
            .iter()
            .all(|m| m.cols.iter().flatten().all(|v| v.is_finite()))
    {
        return Err(error("a skin has bind matrices that cannot be used"));
    }
    Ok((joints, inverse_bind))
}

/// The skinning of one primitive drawn with skin `skin`; `positions` and `normals` are as the file
/// gives them, and `order` names the file vertex each of them came from.
pub(crate) fn read(
    doc: &Value,
    buffers: &[Vec<u8>],
    skin: usize,
    attributes: &Value,
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    order: &[u32],
) -> Result<Option<Skinning>, GltfError> {
    let (Some(j), Some(w)) = (
        index(attributes, "JOINTS_0"),
        index(attributes, "WEIGHTS_0"),
    ) else {
        return Ok(None);
    };
    let (joints, inverse_bind) = skeleton(doc, buffers, skin)?;
    let joint_values = numbers(doc, buffers, j, 4)?;
    let weight_values = numbers(doc, buffers, w, 4)?;
    let mut all = Vec::with_capacity(joint_values.len() / 4);
    for (j, w) in joint_values
        .as_chunks::<4>()
        .0
        .iter()
        .zip(weight_values.as_chunks::<4>().0)
    {
        let mut ids = [0u16; 4];
        let mut weights = [0.0f32; 4];
        for ((id, weight), (j, w)) in ids.iter_mut().zip(&mut weights).zip(j.iter().zip(w)) {
            if *w > 0.0 && w.is_finite() {
                if *j < 0.0 || *j >= joints.len() as f64 {
                    return Err(error("a vertex names a joint that does not exist"));
                }
                *id = *j as u16;
                *weight = *w as f32;
            }
        }
        let total: f32 = weights.iter().sum();
        if total > 0.0 && total.is_finite() {
            weights = weights.map(|w| w / total);
        } else {
            weights = [1.0, 0.0, 0.0, 0.0];
        }
        all.push((ids, weights));
    }
    let influences: Option<Vec<_>> = order
        .iter()
        .map(|&i| all.get(i as usize).copied())
        .collect();
    let influences = influences.ok_or_else(|| error("the vertex arrays have different lengths"))?;
    if influences.len() != positions.len() {
        return Err(error("the vertex arrays have different lengths"));
    }
    Ok(Some(Skinning {
        joints,
        inverse_bind,
        positions,
        normals,
        influences,
    }))
}
