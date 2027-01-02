// SPDX-License-Identifier: MIT
//! The marks a `VehicleWheel3D` left on the ground, from its `skid_trail`: three vectors for each
//! place, which are the left and the right edge of the mark and how dark it is.

use crate::mesh::Mesh;
use crate::model::{Blend, Skin};
use crate::scene::{Material, Object};
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Mat4, Vec3};
use orbe_render::Texture;
use orbe_scene::{Node, SceneTree};
use std::sync::{Arc, OnceLock};

/// The node that leaves them.
pub(crate) const KIND: &str = "VehicleWheel3D";
/// Most places drawn for a wheel.
const MAX_PLACES: usize = 1024;
const SIDE: u8 = 16;

/// Darkness that grows from the first row to the last and ends softly at both sides.
fn rubber() -> Option<Arc<Texture>> {
    static MADE: OnceLock<Option<Arc<Texture>>> = OnceLock::new();
    MADE.get_or_init(|| {
        let mut bytes = Vec::new();
        for y in 0..SIDE {
            for x in 0..SIDE {
                let dark = f32::from(y) / f32::from(SIDE - 1);
                let edge = f32::from(x.min(SIDE - 1 - x)) / 3.0;
                let alpha = dark * edge.min(1.0) * 255.0;
                bytes.extend([255, 255, 255, alpha as u8]);
            }
        }
        let side = u32::from(SIDE);
        Texture::from_rgba8(side, side, &bytes).ok().map(Arc::new)
    })
    .clone()
}

/// The marks of the wheel `h`, in the world.
pub(crate) fn marks(tree: &SceneTree, h: Handle<Node>) -> Option<Object> {
    let Some(Variant::Array(trail)) = tree.property(h, "skid_trail") else {
        return None;
    };
    let places: Vec<(Vec3, Vec3, f32)> = trail
        .as_chunks::<3>()
        .0
        .iter()
        .take(MAX_PLACES)
        .filter_map(|place| match place {
            [Variant::Vec3(l), Variant::Vec3(r), Variant::Vec3(d)]
                if l.is_finite() && r.is_finite() && d.is_finite() =>
            {
                Some((*l, *r, d.x.clamp(0.0, 1.0)))
            }
            _ => None,
        })
        .collect();
    let (mut positions, mut normals) = (Vec::new(), Vec::new());
    let (mut uvs, mut indices) = (Vec::new(), Vec::new());
    for (a, b) in places.iter().zip(places.iter().skip(1)) {
        // From nothing to nothing goes from one mark to the next.
        if a.2 <= 0.0 && b.2 <= 0.0 {
            continue;
        }
        let along = (b.0 + b.1) - (a.0 + a.1);
        let normal = along.cross(a.0 - a.1).normalized().unwrap_or(Vec3::Y);
        let first = u32::try_from(positions.len()).ok()?;
        for (left, right, dark) in [a, b] {
            // Its ends are half a texel in, where the picture does not start over.
            let v = (0.5 + dark * f32::from(SIDE - 1)) / f32::from(SIDE);
            positions.extend([*left, *right]);
            uvs.extend([[0.03, v], [0.97, v]]);
            normals.extend([normal; 2]);
        }
        indices.extend([0, 1, 2, 2, 1, 3].map(|i| first + i));
    }
    let mesh = Mesh::new(positions, normals, indices).ok()?;
    Some(Object {
        mesh: Arc::new(mesh.with_uvs(uvs).ok()?),
        world: Mat4::IDENTITY,
        material: Material {
            albedo: Color::new(0.006, 0.006, 0.007, 0.8),
            roughness: 0.9,
            ..Material::default()
        },
        skin: Skin {
            texture: Some(rubber()?),
            double_sided: true,
            blend: Blend::Mix,
            ..Skin::default()
        },
        // A press on them picks what lies under.
        source: None,
        facing: None,
        showing: crate::Showing::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_scene3d;

    #[test]
    fn a_mark_is_drawn_between_its_places_and_not_from_one_to_the_next() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let w = t.add_child(t.root(), "W", KIND).unwrap();
        t.set_property(w, "position", Variant::Vec3(Vec3::Y * 5.0))
            .unwrap();
        assert!(build_scene3d(&t).objects.is_empty());
        let mut trail = Vec::new();
        for (z, dark) in [(0.0, 0.0), (1.0, 1.0), (2.0, 0.0), (8.0, 0.0), (9.0, 1.0)] {
            trail.extend([
                Vec3::new(0.1, 0.0, z),
                Vec3::new(-0.1, 0.0, z),
                Vec3::X * dark,
            ]);
        }
        trail.push(Vec3::ZERO);
        let set = |t: &mut SceneTree, v: &[Vec3]| {
            let all = v.iter().map(|v| Variant::Vec3(*v)).collect();
            t.set_property(w, "skid_trail", Variant::Array(all))
                .unwrap();
        };
        set(&mut t, &trail);
        let scene = build_scene3d(&t);
        let [mark] = &scene.objects[..] else {
            panic!("{}", scene.objects.len())
        };
        assert_eq!(mark.mesh.indices().len(), 3 * 6);
        assert_eq!(mark.mesh.bounds().1.y, 0.0, "it stays where it was left");
        assert!(mark.mesh.normals().iter().all(|n| n.y > 0.99));
        assert_eq!(mark.source, None);
        set(&mut t, &[Vec3::new(f32::NAN, 0.0, 0.0); 9]);
        assert!(build_scene3d(&t).objects.is_empty());
    }
}
