// SPDX-License-Identifier: MIT
//! The Bézier curves of an imported path, as the points and the handles Orbe keeps.

use crate::import::SubResource;
use orbe_core::Variant;
use orbe_math::{Vec2, Vec3};

/// Most points a path is given.
const MOST: usize = 10_000;

/// The `points` and the `handles` of a `Curve2D` (`flat`) or a `Curve3D`; there are no handles
/// when none of them bends it. Its data holds three vectors for each of its points: the handle
/// that leads in, the one that leads out and the point itself.
pub(crate) fn points(curve: &SubResource, flat: bool) -> Option<(Variant, Option<Variant>)> {
    let Some(Variant::Dict(data)) = curve.properties.get("_data") else {
        return None;
    };
    let Some(Variant::Array(listed)) = data.get("points") else {
        return None;
    };
    if listed.len() > MOST * 3 {
        return None;
    }
    let vectors: Vec<Vec3> = listed
        .iter()
        .map(|v| match v {
            Variant::Vec2(v) if flat => Some(Vec3::new(v.x, v.y, 0.0)),
            Variant::Vec3(v) if !flat => Some(*v),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let point = |v: Vec3| {
        if flat {
            Variant::Vec2(Vec2::new(v.x, v.y))
        } else {
            Variant::Vec3(v)
        }
    };
    let list = |all: Vec<Vec3>| Variant::Array(all.into_iter().map(point).collect());
    let threes = vectors.as_chunks::<3>().0;
    let handles: Vec<Vec3> = threes.iter().flat_map(|&[a, b, _]| [a, b]).collect();
    let bent = handles.iter().any(|v| *v != Vec3::ZERO);
    let points = threes.iter().map(|&[_, _, at]| at).collect();
    Some((list(points), bent.then(|| list(handles))))
}

#[cfg(test)]
mod tests {
    use crate::{import_scene, resources_to_properties};
    use orbe_core::Variant;
    use orbe_math::{Vec2, Vec3};

    #[test]
    fn the_curve_of_a_path_becomes_its_points() {
        let mut s = import_scene(
            "[gd_scene format=3]\n\
             [sub_resource type=\"Curve2D\" id=\"flat\"]\n\
             _data = {\"points\": PackedVector2Array(0, 0, 0, 0, 0, 0, 0, 0, 0, 100, 8, 0, 0, 0, 0, 0, 8, 8)}\n\
             [sub_resource type=\"Curve3D\" id=\"deep\"]\n\
             _data = {\"points\": PackedVector3Array(0, 0, 0, 0, 0, 0, 1, 2, 3, 0, 0, 0, 0, 0, 0, 4, 5, 6)}\n\
             [node name=\"Root\" type=\"Node\"]\n\
             [node name=\"Way\" type=\"Path2D\" parent=\".\"]\n\
             curve = SubResource(\"flat\")\n\
             [node name=\"Rail\" type=\"Path3D\" parent=\".\"]\n\
             curve = SubResource(\"deep\")\n",
        )
        .unwrap();
        resources_to_properties(&mut s.tree, &s.sub_resources);
        let t = s.tree;
        let read = |path: &str, key: &str| {
            let h = t.find(t.root(), path).unwrap();
            t.property(h, key).cloned()
        };
        let flat = |all: &[(f32, f32)]| {
            let all = all.iter().map(|(x, y)| Variant::Vec2(Vec2::new(*x, *y)));
            Some(Variant::Array(all.collect()))
        };
        assert_eq!(
            read("Way", "points"),
            flat(&[(0.0, 0.0), (8.0, 0.0), (8.0, 8.0)])
        );
        assert_eq!(
            read("Way", "handles"),
            flat(&[
                (0.0, 0.0),
                (0.0, 0.0),
                (0.0, 0.0),
                (0.0, 100.0),
                (0.0, 0.0),
                (0.0, 0.0)
            ])
        );
        assert_eq!(read("Rail", "handles"), None);
        assert_eq!(read("Way", "curve"), None);
        assert_eq!(
            read("Rail", "points"),
            Some(Variant::Array(vec![
                Variant::Vec3(Vec3::new(1.0, 2.0, 3.0)),
                Variant::Vec3(Vec3::new(4.0, 5.0, 6.0)),
            ]))
        );
    }
}
