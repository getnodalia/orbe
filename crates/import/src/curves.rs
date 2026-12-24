// SPDX-License-Identifier: MIT
//! The Bézier curves of an imported path, as the run of straight pieces Orbe travels along.

use crate::import::SubResource;
use orbe_core::Variant;
use orbe_math::{Vec2, Vec3};

/// Pieces each curved stretch is cut into.
const PIECES: u8 = 16;
/// Most points a path is given.
const MOST: usize = 10_000;

/// The points of a `Curve2D` (`flat`) or a `Curve3D`. Its data holds three vectors for each of
/// its points: the handle that leads in, the one that leads out and the point itself.
pub(crate) fn points(curve: &SubResource, flat: bool) -> Option<Variant> {
    let Some(Variant::Dict(data)) = curve.properties.get("_data") else {
        return None;
    };
    let Some(Variant::Array(listed)) = data.get("points") else {
        return None;
    };
    let vectors: Vec<Vec3> = listed
        .iter()
        .map(|v| match v {
            Variant::Vec2(v) if flat => Some(Vec3::new(v.x, v.y, 0.0)),
            Variant::Vec3(v) if !flat => Some(*v),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let mut out: Vec<Vec3> = Vec::new();
    let mut before: Option<(Vec3, Vec3)> = None;
    for knot in vectors.chunks_exact(3) {
        let &[lead_in, lead_out, at] = knot else {
            return None;
        };
        match before {
            None => out.push(at),
            Some((from, leaving)) => {
                let bent = leaving != Vec3::ZERO || lead_in != Vec3::ZERO;
                let pieces = if bent { PIECES } else { 1 };
                for i in 1..=pieces {
                    let t = f32::from(i) / f32::from(pieces);
                    let s = 1.0 - t;
                    out.push(
                        from * (s * s * s)
                            + (from + leaving) * (3.0 * s * s * t)
                            + (at + lead_in) * (3.0 * s * t * t)
                            + at * (t * t * t),
                    );
                }
            }
        }
        if out.len() > MOST {
            return None;
        }
        before = Some((at, lead_out));
    }
    let point = |v: Vec3| {
        if flat {
            Variant::Vec2(Vec2::new(v.x, v.y))
        } else {
            Variant::Vec3(v)
        }
    };
    Some(Variant::Array(out.into_iter().map(point).collect()))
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
        let Some(Variant::Array(flat)) = read("Way", "points") else {
            panic!("no points")
        };
        // A straight stretch and then one that bulges, which is cut into pieces.
        assert_eq!(flat.len(), 2 + 16);
        assert_eq!(flat.last(), Some(&Variant::Vec2(Vec2::new(8.0, 8.0))));
        // Halfway along the bend: its handle pushes it down from the straight line.
        let Some(Variant::Vec2(middle)) = flat.get(9) else {
            panic!("not a point")
        };
        assert!(middle.y > 30.0, "{middle:?}");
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
