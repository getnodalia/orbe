// SPDX-License-Identifier: MIT
//! Triangle meshes and the primitives the scene format can name.

use orbe_math::Vec3;
use std::fmt;

/// Most vertices one mesh may have.
pub const MAX_MESH_VERTICES: usize = 1 << 20;

/// Why a mesh could not be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshError {
    /// There are no vertices or no triangles.
    Empty,
    /// More than [`MAX_MESH_VERTICES`] vertices.
    TooLarge,
    /// Positions and normals differ in length, or the index count is not a multiple of three.
    Mismatch,
    /// An index points past the last vertex.
    IndexOutOfRange,
    /// A coordinate is NaN or infinite.
    NotFinite,
}

impl fmt::Display for MeshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            MeshError::Empty => "the mesh has no triangles",
            MeshError::TooLarge => "the mesh has too many vertices",
            MeshError::Mismatch => "the mesh arrays do not match",
            MeshError::IndexOutOfRange => "a triangle names a vertex that does not exist",
            MeshError::NotFinite => "a mesh coordinate is not a finite number",
        })
    }
}

impl std::error::Error for MeshError {}

/// An indexed triangle mesh. Triangles wind counter-clockwise when seen from outside.
#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    indices: Vec<u32>,
}

impl Mesh {
    /// Builds a mesh, checking that every array agrees and every number is finite.
    pub fn new(
        positions: Vec<Vec3>,
        normals: Vec<Vec3>,
        indices: Vec<u32>,
    ) -> Result<Mesh, MeshError> {
        if positions.is_empty() || indices.is_empty() {
            return Err(MeshError::Empty);
        }
        if positions.len() > MAX_MESH_VERTICES {
            return Err(MeshError::TooLarge);
        }
        if positions.len() != normals.len() || indices.len() % 3 != 0 {
            return Err(MeshError::Mismatch);
        }
        if indices.iter().any(|&i| i as usize >= positions.len()) {
            return Err(MeshError::IndexOutOfRange);
        }
        if !positions.iter().chain(&normals).all(|v| v.is_finite()) {
            return Err(MeshError::NotFinite);
        }
        Ok(Mesh {
            positions,
            normals,
            indices,
        })
    }

    /// Vertex positions.
    pub fn positions(&self) -> &[Vec3] {
        &self.positions
    }

    /// Vertex normals, one per position.
    pub fn normals(&self) -> &[Vec3] {
        &self.normals
    }

    /// Triangle corners, three indices per triangle.
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    /// An axis-aligned box centred on the origin with flat-shaded faces.
    pub fn cuboid(size: Vec3) -> Result<Mesh, MeshError> {
        if !size.is_finite() {
            return Err(MeshError::NotFinite);
        }
        let h = Vec3::new(size.x.abs() / 2.0, size.y.abs() / 2.0, size.z.abs() / 2.0);
        let scale = |a: Vec3, b: Vec3| Vec3::new(a.x * b.x, a.y * b.y, a.z * b.z);
        let faces = [
            (Vec3::X, Vec3::Y, Vec3::Z),
            (-Vec3::X, Vec3::Z, Vec3::Y),
            (Vec3::Y, Vec3::Z, Vec3::X),
            (-Vec3::Y, Vec3::X, Vec3::Z),
            (Vec3::Z, Vec3::X, Vec3::Y),
            (-Vec3::Z, Vec3::Y, Vec3::X),
        ];
        let mut positions = Vec::with_capacity(24);
        let mut normals = Vec::with_capacity(24);
        let mut indices = Vec::with_capacity(36);
        for (n, u, v) in faces {
            let base = positions.len() as u32;
            let (c, u, v) = (scale(n, h), scale(u, h), scale(v, h));
            for p in [c - u - v, c + u - v, c + u + v, c - u + v] {
                positions.push(p);
                normals.push(n);
            }
            indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        Mesh::new(positions, normals, indices)
    }

    /// A flat rectangle in the XZ plane facing +Y, `width` along X and `depth` along Z.
    pub fn plane(width: f32, depth: f32) -> Result<Mesh, MeshError> {
        if !width.is_finite() || !depth.is_finite() {
            return Err(MeshError::NotFinite);
        }
        let (u, v) = (Vec3::Z * (depth.abs() / 2.0), Vec3::X * (width.abs() / 2.0));
        let positions = vec![-u - v, u - v, u + v, -u + v];
        Mesh::new(positions, vec![Vec3::Y; 4], vec![0, 1, 2, 0, 2, 3])
    }

    /// A UV sphere centred on the origin. `segments` (around) and `rings` (pole to pole) are
    /// clamped to `3..=256` and `2..=256`.
    pub fn sphere(radius: f32, segments: u32, rings: u32) -> Result<Mesh, MeshError> {
        if !radius.is_finite() {
            return Err(MeshError::NotFinite);
        }
        let radius = radius.abs();
        let (s, r) = (segments.clamp(3, 256), rings.clamp(2, 256));
        let mut positions = Vec::with_capacity(((s + 1) * (r + 1)) as usize);
        let mut normals = Vec::with_capacity(positions.capacity());
        for i in 0..=r {
            let theta = std::f32::consts::PI * i as f32 / r as f32;
            for j in 0..=s {
                let phi = std::f32::consts::TAU * j as f32 / s as f32;
                let n = Vec3::new(
                    theta.sin() * phi.cos(),
                    theta.cos(),
                    theta.sin() * phi.sin(),
                );
                positions.push(n * radius);
                normals.push(n);
            }
        }
        let mut indices = Vec::with_capacity((s * r * 6) as usize);
        for i in 0..r {
            for j in 0..s {
                let a = i * (s + 1) + j;
                let b = a + s + 1;
                indices.extend([a, a + 1, b, a + 1, b + 1, b]);
            }
        }
        Mesh::new(positions, normals, indices)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outward(mesh: &Mesh, around: Vec3) -> bool {
        mesh.indices().chunks_exact(3).all(|t| {
            let p = |i: usize| mesh.positions()[t[i] as usize];
            let n = (p(1) - p(0)).cross(p(2) - p(0));
            let centre = (p(0) + p(1) + p(2)) / 3.0;
            // Zero-area triangles (sphere poles) have no direction.
            n.length_squared() < 1e-12 || n.dot(centre - around) > 0.0
        })
    }

    #[test]
    fn primitives_wind_outward() {
        let cube = Mesh::cuboid(Vec3::new(1.0, 2.0, 3.0)).unwrap();
        assert_eq!(cube.indices().len(), 36);
        assert!(outward(&cube, Vec3::ZERO));
        let ball = Mesh::sphere(1.5, 12, 8).unwrap();
        assert!(outward(&ball, Vec3::ZERO));
        let plane = Mesh::plane(2.0, 4.0).unwrap();
        // Faces +Y.
        let t = plane.indices();
        let p = |i: usize| plane.positions()[t[i] as usize];
        assert!((p(1) - p(0)).cross(p(2) - p(0)).y > 0.0);
    }

    #[test]
    fn bad_meshes_are_refused() {
        let v = vec![Vec3::ZERO; 3];
        assert_eq!(Mesh::new(vec![], vec![], vec![]), Err(MeshError::Empty));
        assert_eq!(
            Mesh::new(v.clone(), v.clone(), vec![0, 1]),
            Err(MeshError::Mismatch)
        );
        assert_eq!(
            Mesh::new(v.clone(), v.clone(), vec![0, 1, 3]),
            Err(MeshError::IndexOutOfRange)
        );
        let mut nan = v.clone();
        nan[0].x = f32::NAN;
        assert_eq!(
            Mesh::new(nan, v.clone(), vec![0, 1, 2]),
            Err(MeshError::NotFinite)
        );
        assert!(Mesh::cuboid(Vec3::new(f32::INFINITY, 1.0, 1.0)).is_err());
        assert!(Mesh::sphere(f32::NAN, 8, 8).is_err());
        // Absurd tessellation is clamped, not honoured.
        let big = Mesh::sphere(1.0, u32::MAX, u32::MAX).unwrap();
        assert!(big.positions().len() <= 257 * 257);
    }
}
