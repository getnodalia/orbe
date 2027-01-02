// SPDX-License-Identifier: MIT
//! The built-in shapes, made once and shared by everything that draws them: a scene is read
//! again for every picture, and the graphics card draws what shares a mesh in one go.

use crate::mesh::{Mesh, MeshError};
use crate::model::picture_mesh;
use orbe_math::Vec3;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// Most meshes kept while nothing draws them.
const MAX_KEPT: usize = 512;

/// How the pictures of a mesh are repeated, and by how much they are moved.
pub(crate) type Tiling = ([f32; 2], [f32; 2]);

/// A built-in shape and its measures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Shape {
    Block(Vec3),
    Plane(f32, f32),
    /// Its width, its height and the part of a picture it shows.
    Rectangle(f32, f32, [f32; 4]),
    Ball(f32),
    /// Its radius and height.
    Capsule(f32, f32),
    /// Its radius at the top and at the bottom, and its height.
    Cylinder(f32, f32, f32),
    /// How far its hole and its rim are from its middle.
    Ring(f32, f32),
    /// Its size and where its ridge is, from left to right.
    Prism(Vec3, f32),
}

/// Which shape, its measures and its tiling, bit by bit.
type Key = [u32; 11];

impl Shape {
    fn make(self) -> Result<Mesh, MeshError> {
        match self {
            Shape::Block(size) => Mesh::cuboid(size),
            Shape::Plane(x, z) => Mesh::plane(x, z),
            Shape::Rectangle(x, y, part) => picture_mesh(x, y, part),
            Shape::Ball(radius) => Mesh::sphere(radius, 32, 16),
            Shape::Capsule(radius, height) => Mesh::capsule(radius, height, 32),
            Shape::Cylinder(top, bottom, height) => Mesh::cylinder(top, bottom, height, 32),
            Shape::Ring(inner, outer) => Mesh::ring(inner, outer, 48),
            Shape::Prism(size, ridge) => Mesh::prism(size, ridge),
        }
    }

    fn key(self, tiling: Option<Tiling>) -> Key {
        let (kind, [a, b, c, d, e, f]) = match self {
            Shape::Block(s) => (0, [s.x, s.y, s.z, 0.0, 0.0, 0.0]),
            Shape::Plane(x, z) => (1, [x, z, 0.0, 0.0, 0.0, 0.0]),
            Shape::Rectangle(x, y, [l, t, r, b]) => (2, [x, y, l, t, r, b]),
            Shape::Ball(r) => (3, [r, 0.0, 0.0, 0.0, 0.0, 0.0]),
            Shape::Capsule(r, h) => (4, [r, h, 0.0, 0.0, 0.0, 0.0]),
            Shape::Cylinder(t, b, h) => (5, [t, b, h, 0.0, 0.0, 0.0]),
            Shape::Ring(a, b) => (6, [a, b, 0.0, 0.0, 0.0, 0.0]),
            Shape::Prism(s, ridge) => (7, [s.x, s.y, s.z, ridge, 0.0, 0.0]),
        };
        let ([u, v], [x, y]) = tiling.unwrap_or(([1.0, 1.0], [0.0, 0.0]));
        let [a, b, c, d, e, f, u, v, x, y] = [a, b, c, d, e, f, u, v, x, y].map(f32::to_bits);
        [kind, a, b, c, d, e, f, u, v, x, y]
    }

    /// The shape's mesh, or `None` when its measures make none.
    pub(crate) fn mesh(self) -> Option<Arc<Mesh>> {
        self.tiled(None)
    }

    /// The shape's mesh with its pictures laid out as `tiling` says.
    pub(crate) fn tiled(self, tiling: Option<Tiling>) -> Option<Arc<Mesh>> {
        static KEPT: OnceLock<Mutex<HashMap<Key, Arc<Mesh>>>> = OnceLock::new();
        let key = self.key(tiling);
        let mut kept = KEPT
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(mesh) = kept.get(&key) {
            return Some(Arc::clone(mesh));
        }
        let mesh = self.make().ok()?;
        let mesh = Arc::new(match tiling {
            Some(tiling) => laid_out(mesh, tiling),
            None => mesh,
        });
        if kept.len() >= MAX_KEPT {
            // One whose measures change all the time leaves a trail of them.
            kept.retain(|_, m| Arc::strong_count(m) > 1);
        }
        if kept.len() < MAX_KEPT * 8 {
            kept.insert(key, Arc::clone(&mesh));
        }
        Some(mesh)
    }
}

/// `mesh` with its pictures repeated and moved.
pub(crate) fn laid_out(mesh: Mesh, ([sx, sy], [ox, oy]): Tiling) -> Mesh {
    let uvs = mesh
        .uvs()
        .iter()
        .map(|[u, v]| [u * sx + ox, v * sy + oy])
        .collect();
    mesh.clone().with_uvs(uvs).unwrap_or(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_shape_is_made_once() {
        let ball = Shape::Ball(0.37).mesh().unwrap();
        assert!(Arc::ptr_eq(&ball, &Shape::Ball(0.37).mesh().unwrap()));
        assert!(!Arc::ptr_eq(&ball, &Shape::Ball(0.38).mesh().unwrap()));
        let tiling = Some(([2.0, 1.0], [0.0, 0.5]));
        let twice = Shape::Ball(0.37).tiled(tiling).unwrap();
        assert!(!Arc::ptr_eq(&ball, &twice));
        assert_eq!(twice.positions(), ball.positions());
        assert_ne!(twice.uvs(), ball.uvs());
        assert!(Shape::Ball(f32::NAN).mesh().is_none());
        // A shape that changes all the time does not fill the memory.
        for i in 0..MAX_KEPT * 3 {
            Shape::Plane(1.0 + i as f32, 9.25).mesh().unwrap();
        }
        assert!(Arc::ptr_eq(&ball, &Shape::Ball(0.37).mesh().unwrap()));
    }
}
