// SPDX-License-Identifier: MIT
//! Shape keys (glTF morph targets): vertices moved by weighted differences.

use crate::access::{error, numbers};
use crate::GltfError;
use orbe_math::Vec3;
use serde_json::Value;

/// Most shape keys one mesh may have.
pub const MAX_SHAPES: usize = 256;

/// One shape key: how far it moves each vertex and turns its normal, when its weight is one.
#[derive(Clone, Debug, PartialEq)]
struct Shape {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
}

/// The shape keys of one part.
#[derive(Clone, Debug, PartialEq)]
pub struct Morph {
    /// The node whose weights drive the keys.
    pub node: Option<usize>,
    /// The vertices with every weight at zero.
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    shapes: Vec<Shape>,
    /// The weights the file gives.
    pub weights: Vec<f32>,
}

impl Morph {
    /// The vertices and normals with the keys at `weights`. A weight that is missing is zero.
    pub fn apply(&self, weights: &[f32]) -> (Vec<Vec3>, Vec<Vec3>) {
        let mut positions = self.positions.clone();
        let mut normals = self.normals.clone();
        for (shape, &weight) in self.shapes.iter().zip(weights) {
            if weight == 0.0 || !weight.is_finite() {
                continue;
            }
            for (p, d) in positions.iter_mut().zip(&shape.positions) {
                *p = *p + *d * weight;
            }
            for (n, d) in normals.iter_mut().zip(&shape.normals) {
                *n = *n + *d * weight;
            }
        }
        let normals = normals
            .into_iter()
            .map(|n| n.normalized().unwrap_or(Vec3::Y))
            .collect();
        let finite = positions.iter().all(|p| p.is_finite());
        (
            if finite {
                positions
            } else {
                self.positions.clone()
            },
            normals,
        )
    }
}

/// What [`read`] needs about the part.
pub(crate) struct Placed<'a> {
    pub node: Option<usize>,
    /// The vertices as they are kept, with no key applied.
    pub positions: &'a [Vec3],
    pub normals: &'a [Vec3],
    /// The file vertex behind each one kept.
    pub from: &'a [u32],
    /// How the node tree turns a move and a normal; the identity for a skinned part.
    pub turn: &'a dyn Fn(Vec3) -> Vec3,
    pub turn_normal: &'a dyn Fn(Vec3) -> Vec3,
}

fn differences(
    doc: &Value,
    buffers: &[Vec<u8>],
    target: &Value,
    key: &str,
) -> Result<Option<Vec<Vec3>>, GltfError> {
    let Some(i) = crate::access::index(target, key) else {
        return Ok(None);
    };
    Ok(Some(
        numbers(doc, buffers, i, 3)?
            .chunks_exact(3)
            .filter_map(|c| match c {
                [x, y, z] => Some(Vec3::new(*x as f32, *y as f32, *z as f32)),
                _ => None,
            })
            .collect(),
    ))
}

/// The shape keys of a primitive: `targets` as the file lists them, `weights` as the node or the
/// mesh gives them.
pub(crate) fn read(
    doc: &Value,
    buffers: &[Vec<u8>],
    targets: &[Value],
    weights: Vec<f32>,
    part: &Placed<'_>,
) -> Result<Morph, GltfError> {
    let short = || error("a shape key has the wrong number of vertices");
    let mut shapes = Vec::with_capacity(targets.len());
    for target in targets {
        let pick = |all: &[Vec3], turn: &dyn Fn(Vec3) -> Vec3| {
            part.from
                .iter()
                .map(|&i| all.get(i as usize).copied().map(turn).ok_or_else(short))
                .collect::<Result<Vec<_>, _>>()
        };
        let positions = match differences(doc, buffers, target, "POSITION")? {
            Some(all) => pick(&all, part.turn)?,
            None => vec![Vec3::ZERO; part.positions.len()],
        };
        let normals = match differences(doc, buffers, target, "NORMAL")? {
            Some(all) => pick(&all, part.turn_normal)?,
            None => vec![Vec3::ZERO; part.positions.len()],
        };
        if !positions.iter().chain(&normals).all(|v| v.is_finite()) {
            return Err(error("a shape key moves a vertex nowhere"));
        }
        shapes.push(Shape { positions, normals });
    }
    Ok(Morph {
        node: part.node,
        positions: part.positions.to_vec(),
        normals: part.normals.to_vec(),
        shapes,
        weights,
    })
}
