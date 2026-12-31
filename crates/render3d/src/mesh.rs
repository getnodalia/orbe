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
    /// Picture coordinates, one per position, or empty.
    uvs: Vec<[f32; 2]>,
    /// The lowest and the highest corner of the box around it.
    bounds: (Vec3, Vec3),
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
        if positions.len() != normals.len() || !indices.len().is_multiple_of(3) {
            return Err(MeshError::Mismatch);
        }
        if indices.iter().any(|&i| i as usize >= positions.len()) {
            return Err(MeshError::IndexOutOfRange);
        }
        if !positions.iter().chain(&normals).all(|v| v.is_finite()) {
            return Err(MeshError::NotFinite);
        }
        let mut low = Vec3::new(f32::MAX, f32::MAX, f32::MAX);
        let mut high = Vec3::new(f32::MIN, f32::MIN, f32::MIN);
        for p in &positions {
            low = Vec3::new(low.x.min(p.x), low.y.min(p.y), low.z.min(p.z));
            high = Vec3::new(high.x.max(p.x), high.y.max(p.y), high.z.max(p.z));
        }
        Ok(Mesh {
            bounds: (low, high),
            positions,
            normals,
            indices,
            uvs: Vec::new(),
        })
    }

    /// The same mesh with picture coordinates, one per position.
    pub fn with_uvs(mut self, uvs: Vec<[f32; 2]>) -> Result<Mesh, MeshError> {
        if !uvs.is_empty() && uvs.len() != self.positions.len() {
            return Err(MeshError::Mismatch);
        }
        if !uvs.iter().flatten().all(|v| v.is_finite()) {
            return Err(MeshError::NotFinite);
        }
        self.uvs = uvs;
        Ok(self)
    }

    /// Picture coordinates, one per position, or empty when the mesh has none.
    pub fn uvs(&self) -> &[[f32; 2]] {
        &self.uvs
    }

    /// The lowest and the highest corner of the box around the mesh.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.bounds
    }

    /// How the picture coordinates change across the surface at each vertex: the way `u` grows and
    /// how fast, and the same for `v`. Empty when the mesh has none.
    pub fn uv_slopes(&self) -> Vec<(Vec3, Vec3)> {
        if self.uvs.is_empty() {
            return Vec::new();
        }
        let mut sums = vec![(Vec3::ZERO, Vec3::ZERO, 0.0f32); self.positions.len()];
        for tri in self.indices.as_chunks::<3>().0 {
            let corner = |i: u32| {
                let i = i as usize;
                Some((*self.positions.get(i)?, *self.uvs.get(i)?))
            };
            let [Some((a, uv)), Some((b, uv_b)), Some((c, uv_c))] = tri.map(corner) else {
                continue;
            };
            let (e1, e2) = (b - a, c - a);
            let across = e1.cross(e2);
            let size = across.dot(across);
            if size.is_nan() || size <= 1e-24 {
                continue;
            }
            // A slope that gives each edge its change, in the plane of the triangle.
            let slope =
                |d1: f32, d2: f32| (e2.cross(across) * d1 + across.cross(e1) * d2) * (1.0 / size);
            let of = |i: usize| {
                let at = |uv: &[f32; 2]| uv.get(i).copied().unwrap_or(0.0);
                slope(at(&uv_b) - at(&uv), at(&uv_c) - at(&uv))
            };
            let (u, v, weight) = (of(0), of(1), size.sqrt());
            for i in tri {
                if let Some(sum) = sums.get_mut(*i as usize) {
                    *sum = (sum.0 + u * weight, sum.1 + v * weight, sum.2 + weight);
                }
            }
        }
        let mean = |(u, v, weight): (Vec3, Vec3, f32)| {
            let part = if weight > 0.0 { 1.0 / weight } else { 0.0 };
            (u * part, v * part)
        };
        sums.into_iter().map(mean).collect()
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
        let mut uvs = Vec::with_capacity(24);
        for (n, u, v) in faces {
            // The picture stands upright on the sides; on top its upper edge is towards -Z.
            let up = if n.y == 0.0 { Vec3::Y } else { Vec3::Z * -n.y };
            let right = up.cross(n);
            for p in [n - u - v, n + u - v, n + u + v, n - u + v] {
                uvs.push([0.5 + p.dot(right) / 2.0, 0.5 - p.dot(up) / 2.0]);
            }
            let base = positions.len() as u32;
            let (c, u, v) = (scale(n, h), scale(u, h), scale(v, h));
            for p in [c - u - v, c + u - v, c + u + v, c - u + v] {
                positions.push(p);
                normals.push(n);
            }
            indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        Mesh::new(positions, normals, indices)?.with_uvs(uvs)
    }

    /// A flat rectangle in the XZ plane facing +Y, `width` along X and `depth` along Z.
    pub fn plane(width: f32, depth: f32) -> Result<Mesh, MeshError> {
        if !width.is_finite() || !depth.is_finite() {
            return Err(MeshError::NotFinite);
        }
        let (u, v) = (Vec3::Z * (depth.abs() / 2.0), Vec3::X * (width.abs() / 2.0));
        let positions = vec![-u - v, u - v, u + v, -u + v];
        Mesh::new(positions, vec![Vec3::Y; 4], vec![0, 1, 2, 0, 2, 3])?.with_uvs(vec![
            [0.0, 0.0],
            [0.0, 1.0],
            [1.0, 1.0],
            [1.0, 0.0],
        ])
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
        let mut uvs = Vec::with_capacity(positions.capacity());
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
                // Seen from outside, the picture reads from left to right.
                uvs.push([1.0 - j as f32 / s as f32, i as f32 / r as f32]);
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
        Mesh::new(positions, normals, indices)?.with_uvs(uvs)
    }

    /// A cylinder around Y, `height` tall and centred on the origin, or a cone when one of its
    /// ends has no radius. `segments` is clamped to `3..=256`.
    pub fn cylinder(top: f32, bottom: f32, height: f32, segments: u32) -> Result<Mesh, MeshError> {
        let (top, bottom, half) = (top.abs(), bottom.abs(), height.abs() / 2.0);
        // The side leans, and so does the way out of it.
        let lean = (bottom - top).atan2(half * 2.0);
        let up = Vec3::Y;
        Mesh::turned(
            &[
                [(0.0, half, up), (top, half, up)],
                [
                    (top, half, Vec3::new(lean.cos(), lean.sin(), 0.0)),
                    (bottom, -half, Vec3::new(lean.cos(), lean.sin(), 0.0)),
                ],
                [(bottom, -half, -up), (0.0, -half, -up)],
            ],
            segments,
        )
    }

    /// A capsule around Y, `height` tall with its round ends and centred on the origin. One that is
    /// no taller than it is wide is a sphere.
    pub fn capsule(radius: f32, height: f32, segments: u32) -> Result<Mesh, MeshError> {
        let radius = radius.abs();
        let half = (height.abs() / 2.0 - radius).max(0.0);
        let steps = 8;
        let ring = |i: i32, end: f32| {
            let angle = std::f32::consts::FRAC_PI_2 * i as f32 / steps as f32;
            let out = Vec3::new(angle.sin(), angle.cos(), 0.0);
            (radius * out.x, end + radius * out.y, out)
        };
        let mut bands = Vec::new();
        for i in 0..steps {
            bands.push([ring(i, half), ring(i + 1, half)]);
        }
        bands.push([ring(steps, half), ring(steps, -half)]);
        for i in steps..2 * steps {
            bands.push([ring(i, -half), ring(i + 1, -half)]);
        }
        Mesh::turned(&bands, segments)
    }

    /// A ring lying around Y, centred on the origin: its hole is `inner` wide from the centre and it
    /// reaches `outer`. Pictures go round it and round its thickness once.
    pub fn ring(inner: f32, outer: f32, segments: u32) -> Result<Mesh, MeshError> {
        let (a, b) = (inner.abs(), outer.abs());
        let (middle, thick) = ((a + b) / 2.0, (a - b).abs() / 2.0);
        let steps = (segments / 2).clamp(3, 128);
        let around = |i: u32| {
            let (sin, cos) = (std::f32::consts::TAU * i as f32 / steps as f32).sin_cos();
            (middle + thick * sin, thick * cos, Vec3::new(sin, cos, 0.0))
        };
        let bands: Vec<_> = (0..steps).map(|i| [around(i), around(i + 1)]).collect();
        let segments = segments.clamp(3, 256);
        let mesh = Mesh::turned(&bands, segments)?;
        let uvs = (0..steps * 2).flat_map(|row| {
            let down = (row / 2 + row % 2) as f32 / steps as f32;
            (0..=segments).map(move |j| [1.0 - j as f32 / segments as f32, down])
        });
        mesh.with_uvs(uvs.collect())
    }

    /// A roof: a block whose top is only an edge along Z, `ridge` of the way from its left side to
    /// its right one.
    pub fn prism(size: Vec3, ridge: f32) -> Result<Mesh, MeshError> {
        if !size.is_finite() || !ridge.is_finite() {
            return Err(MeshError::NotFinite);
        }
        let (x, y, z) = (size.x.abs() / 2.0, size.y.abs() / 2.0, size.z.abs() / 2.0);
        let top = size.x.abs() * (ridge.clamp(0.0, 1.0) - 0.5);
        let at = Vec3::new;
        let peak = ridge.clamp(0.0, 1.0);
        let whole = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        // Each face as seen from outside, from its lower left corner.
        let front = [at(-x, -y, z), at(x, -y, z), at(top, y, z)];
        let back = [at(x, -y, -z), at(-x, -y, -z), at(top, y, -z)];
        let right = [at(x, -y, z), at(x, -y, -z), at(top, y, -z), at(top, y, z)];
        let left = [at(-x, -y, -z), at(-x, -y, z), at(top, y, z), at(top, y, -z)];
        let under = [at(-x, -y, -z), at(x, -y, -z), at(x, -y, z), at(-x, -y, z)];
        type Corners = [[f32; 2]; 4];
        let faces: [(&[Vec3], Vec3, Corners); 5] = [
            (
                &front,
                Vec3::Z,
                [[0.0, 1.0], [1.0, 1.0], [peak, 0.0], [0.0; 2]],
            ),
            (
                &back,
                -Vec3::Z,
                [[0.0, 1.0], [1.0, 1.0], [1.0 - peak, 0.0], [0.0; 2]],
            ),
            (&right, at(2.0 * y, x - top, 0.0), whole),
            (&left, at(-2.0 * y, x + top, 0.0), whole),
            (&under, -Vec3::Y, whole),
        ];
        let (mut positions, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::new());
        let mut uvs = Vec::new();
        for (corners, out, picture) in faces {
            // A roof with no size has no slope either.
            let out = out.normalized().unwrap_or(Vec3::Y);
            let first = positions.len() as u32;
            for (corner, uv) in corners.iter().zip(picture) {
                positions.push(*corner);
                normals.push(out);
                uvs.push(uv);
            }
            indices.extend([first, first + 1, first + 2]);
            if corners.len() > 3 {
                indices.extend([first, first + 2, first + 3]);
            }
        }
        Mesh::new(positions, normals, indices)?.with_uvs(uvs)
    }

    /// What bands leave behind when they turn around Y. Each goes from one ring to the one below
    /// it, a ring being its radius, its height and the way out there, with x away from the axis.
    fn turned(bands: &[[(f32, f32, Vec3); 2]], segments: u32) -> Result<Mesh, MeshError> {
        let s = segments.clamp(3, 256);
        let (mut positions, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::new());
        let mut uvs = Vec::new();
        let heights = bands.iter().flatten().map(|(_, y, _)| *y);
        let top = heights.clone().fold(f32::MIN, f32::max);
        let tall = (top - heights.fold(f32::MAX, f32::min)).max(f32::EPSILON);
        for band in bands {
            // A flat end shows the picture as seen from outside; the rest wraps it around.
            let flat = band.iter().all(|(_, _, out)| out.x == 0.0);
            let wide = band.iter().map(|(r, _, _)| *r).fold(f32::EPSILON, f32::max) * 2.0;
            let first = positions.len() as u32;
            for (radius, y, out) in band {
                for j in 0..=s {
                    let (sin, cos) = (std::f32::consts::TAU * j as f32 / s as f32).sin_cos();
                    positions.push(Vec3::new(radius * cos, *y, radius * sin));
                    normals.push(Vec3::new(out.x * cos, out.y, out.x * sin));
                    uvs.push(if flat {
                        let (x, z) = (radius * cos, radius * sin);
                        [0.5 + x / wide, 0.5 + z * out.y.signum() / wide]
                    } else {
                        [1.0 - j as f32 / s as f32, (top - y) / tall]
                    });
                }
            }
            for a in first..first + s {
                let b = a + s + 1;
                indices.extend([a, a + 1, b, a + 1, b + 1, b]);
            }
        }
        Mesh::new(positions, normals, indices)?.with_uvs(uvs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_has_a_picture_coordinate_at_each_corner() {
        let shapes = [
            Mesh::cuboid(Vec3::ONE).unwrap(),
            Mesh::plane(2.0, 3.0).unwrap(),
            Mesh::sphere(1.0, 12, 6).unwrap(),
            Mesh::cylinder(0.5, 1.0, 2.0, 12).unwrap(),
            Mesh::capsule(0.5, 2.0, 12).unwrap(),
            Mesh::ring(0.5, 1.0, 12).unwrap(),
            Mesh::prism(Vec3::ONE, 0.3).unwrap(),
        ];
        for mesh in shapes {
            assert_eq!(mesh.uvs().len(), mesh.positions().len());
            let inside = |v: f32| (-0.001..=1.001).contains(&v);
            assert!(mesh.uvs().iter().all(|[u, v]| inside(*u) && inside(*v)));
        }
        // The front of a box stands upright and reads left to right.
        let cube = Mesh::cuboid(Vec3::ONE).unwrap();
        for ((p, n), [u, v]) in cube.positions().iter().zip(cube.normals()).zip(cube.uvs()) {
            if *n == Vec3::Z {
                assert_eq!([*u, *v], [p.x + 0.5, 0.5 - p.y]);
            }
        }
    }

    fn outward(mesh: &Mesh, around: Vec3) -> bool {
        mesh.indices().as_chunks::<3>().0.iter().all(|t| {
            let p = |i: usize| mesh.positions()[t[i] as usize];
            let n = (p(1) - p(0)).cross(p(2) - p(0));
            let centre = (p(0) + p(1) + p(2)) / 3.0;
            // Zero-area triangles (sphere poles) have no direction.
            n.length_squared() < 1e-12 || n.dot(centre - around) > 0.0
        })
    }

    #[test]
    fn a_ring_has_a_hole_and_every_triangle_faces_the_way_its_corners_do() {
        let mesh = Mesh::ring(0.5, 1.5, 24).unwrap();
        let far = |p: &Vec3| p.x.hypot(p.z);
        let of = |at: &u32| (mesh.positions()[*at as usize], mesh.normals()[*at as usize]);
        assert!(mesh
            .positions()
            .iter()
            .all(|p| (0.499..1.501).contains(&far(p)) && p.y.abs() < 0.501));
        for three in mesh.indices().as_chunks::<3>().0 {
            let [(a, n), (b, _), (c, _)] = [of(&three[0]), of(&three[1]), of(&three[2])];
            assert!((b - a).cross(c - a).dot(n) > -1e-6);
        }
        assert!(Mesh::ring(0.5, f32::NAN, 8).is_err());
        assert!(Mesh::prism(Vec3::ONE, f32::NAN).is_err());
        assert!(Mesh::prism(Vec3::ZERO, 0.5).is_ok());
    }

    #[test]
    fn turned_solids_wind_outward_and_have_their_measures() {
        for (mesh, wide, tall) in [
            (Mesh::cylinder(1.0, 1.0, 3.0, 24), 1.0, 1.5),
            (Mesh::cylinder(0.0, 2.0, 3.0, 24), 2.0, 1.5),
            (Mesh::capsule(0.5, 2.0, 24), 0.5, 1.0),
            (Mesh::capsule(0.5, 0.2, 24), 0.5, 0.5),
            (Mesh::prism(Vec3::new(2.0, 3.0, 4.0), 0.5), 1.0, 1.5),
            (Mesh::prism(Vec3::new(2.0, 3.0, 4.0), 0.2), 1.0, 1.5),
            (Mesh::prism(Vec3::new(2.0, 3.0, 4.0), 0.8), 1.0, 1.5),
        ] {
            let mesh = mesh.unwrap();
            assert!(outward(&mesh, Vec3::ZERO));
            let most = |f: fn(&Vec3) -> f32| mesh.positions().iter().map(f).fold(0.0, f32::max);
            assert!((most(|p| p.x) - wide).abs() < 1e-5);
            assert!((most(|p| p.y) - tall).abs() < 1e-5);
            assert!(mesh
                .normals()
                .iter()
                .all(|n| (n.length() - 1.0).abs() < 1e-5));
        }
        assert!(Mesh::cylinder(f32::NAN, 1.0, 1.0, 8).is_err());
        assert!(Mesh::capsule(1.0, f32::INFINITY, 8).is_err());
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
