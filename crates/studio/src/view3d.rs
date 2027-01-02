// SPDX-License-Identifier: MIT
//! The 3D game view: an editor camera that orbits a point, and the scene drawn through it.

use orbe_core::Handle;
use orbe_math::Vec3;
pub use orbe_render3d::{face_camera, is_space, prepare, prepare_with, Orbit, Side};
use orbe_render3d::{left_from, pick, pick_of, Camera3d, Ray, Scene3d};
use orbe_scene::{Node, SceneTree};

/// The node whose mesh is under the point `(u, v)` of a picture of the given `aspect` (see
/// [`Camera3d::ray`]), seen through `camera`.
pub fn node_at(
    tree: &SceneTree,
    scene: &Scene3d,
    camera: &Camera3d,
    u: f32,
    v: f32,
    aspect: f32,
) -> Option<Handle<Node>> {
    node_under(tree, scene, camera, &camera.ray(u, v, aspect)?)
}

/// The node of the surface `ray` meets first, of those of `tree` that `camera` is near enough to see.
pub fn node_under(
    tree: &SceneTree,
    scene: &Scene3d,
    camera: &Camera3d,
    ray: &Ray,
) -> Option<Handle<Node>> {
    let eye = camera.stand();
    let hit = pick_of(scene, ray, |o| left_from(tree, o, eye) > 0.0)?;
    scene.objects.get(hit.object)?.source
}

/// Most boxes drawn around the pieces of one node; with more, one goes around them all.
const MOST_BOXES: usize = 8;

/// The corners of the upright box that holds all of `boxes`.
fn around(boxes: &[[Vec3; 8]]) -> [Vec3; 8] {
    let ends = |of: fn(&Vec3) -> f32| {
        let all = boxes.iter().flatten().map(of);
        all.fold((f32::MAX, f32::MIN), |(low, high), n| {
            (low.min(n), high.max(n))
        })
    };
    let (x, y, z) = (ends(|p| p.x), ends(|p| p.y), ends(|p| p.z));
    std::array::from_fn(|i| {
        let side = |bit: usize, (low, high): (f32, f32)| if i & bit == 0 { low } else { high };
        Vec3::new(side(1, x), side(2, y), side(4, z))
    })
}

/// The edges of the box around `node`'s mesh as pairs of `(u, v)` points of the picture. What
/// is behind the camera is left out.
pub fn outline(
    scene: &Scene3d,
    camera: &Camera3d,
    node: Handle<Node>,
    aspect: f32,
) -> Vec<[(f32, f32); 2]> {
    let mut edges = Vec::new();
    let Some(view) = camera.view(aspect) else {
        return edges;
    };
    let boxes: Vec<[Vec3; 8]> = scene
        .objects
        .iter()
        .filter(|o| o.source == Some(node))
        .map(|o| o.box_corners())
        .collect();
    let boxes = if boxes.len() > MOST_BOXES {
        vec![around(&boxes)]
    } else {
        boxes
    };
    for corners in &boxes {
        for from in 0..8usize {
            for bit in [1usize, 2, 4] {
                if from & bit != 0 {
                    continue;
                }
                let (Some(a), Some(b)) = (corners.get(from), corners.get(from | bit)) else {
                    continue;
                };
                edges.extend(view.segment(*a, *b));
            }
        }
    }
    edges
}

/// How much of what is seen of a node must be in a box dragged over the picture to be picked, so
/// that the floor under a few things is not.
const ENOUGH: f32 = 0.5;

/// Whether enough of the rectangle around `points` of the picture is inside `area`.
pub fn mostly_in(area: egui::Rect, points: impl IntoIterator<Item = (f32, f32)>) -> bool {
    let mut seen = egui::Rect::NOTHING;
    for (u, v) in points {
        seen.extend_with(egui::pos2(u, v));
    }
    if !seen.is_finite() || seen.is_negative() {
        return false;
    }
    // Something flat seen from its side still has a middle.
    if seen.area() < 1.0e-9 {
        return area.contains(seen.center());
    }
    let common = area.intersect(seen);
    common.is_positive() && common.area() >= seen.area() * ENOUGH
}

/// The nodes with a mesh mostly inside `area`, a rectangle of the picture whose sides go from 0
/// to 1. What reaches behind the camera is left out.
pub fn inside(
    scene: &Scene3d,
    camera: &Camera3d,
    area: egui::Rect,
    aspect: f32,
) -> Vec<Handle<Node>> {
    let Some(view) = camera.view(aspect) else {
        return Vec::new();
    };
    let mut order: Vec<Handle<Node>> = Vec::new();
    let mut points: std::collections::HashMap<Handle<Node>, Option<Vec<(f32, f32)>>> =
        Default::default();
    for object in &scene.objects {
        let Some(node) = object.source else { continue };
        let all = points.entry(node).or_insert_with(|| {
            order.push(node);
            Some(Vec::new())
        });
        for corner in object.box_corners() {
            match (view.point(corner), all.as_mut()) {
                (Some(at), Some(all)) => all.push(at),
                _ => *all = None,
            }
        }
    }
    order.retain(|h| {
        let seen = points.remove(h).flatten();
        seen.is_some_and(|all| mostly_in(area, all))
    });
    order
}

/// Which world axis a grid line lies along, when it is one of the two through the origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridAxis {
    /// The line `z = 0`: it runs along the X axis.
    X,
    /// The one that goes up, on the plane of a straight look.
    Y,
    /// The line `x = 0`: it runs along the Z axis.
    Z,
}

/// One piece of the ground grid, as two `(u, v)` points of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridLine {
    /// Where the piece starts.
    pub from: (f32, f32),
    /// Where it ends.
    pub to: (f32, f32),
    /// The axis it belongs to, if any.
    pub axis: Option<GridAxis>,
    /// How strongly to draw it, from `0.0` at the edge of the grid to `1.0` in the middle.
    pub strength: f32,
}

/// Lines on each side of the middle of the grid.
const GRID_HALF: i32 = 10;
/// Pieces each line is cut into, so that a line goes behind a mesh and comes out the other side.
const GRID_PIECES: i32 = 24;
/// With more objects than this the pieces are not tested against them, to keep turning smooth.
const GRID_OCCLUSION_LIMIT: usize = 24;

/// The size of one grid square for a camera `distance` from what it looks at: 1, 2 or 5 times a
/// power of ten, the biggest that keeps the whole grid in front of the camera, so it keeps its look
/// as the camera comes closer or goes away.
pub fn grid_step(distance: f32) -> f32 {
    if !distance.is_finite() || distance <= 0.0 {
        return 1.0;
    }
    let target = distance * 0.7 / GRID_HALF as f32;
    let base = 10f32.powf(target.log10().floor());
    let times = if target >= 5.0 * base {
        5.0
    } else if target >= 2.0 * base {
        2.0
    } else {
        1.0
    };
    (base * times).clamp(0.001, 100_000.0)
}

/// The floor of the scene: lines on `y = 0` around `centre`, cut where a mesh stands in front of
/// them and faded toward the edge. Pieces behind the camera are left out. For a camera that looks
/// level and straight at a `side`, they are on the plane it faces instead, which does not hide.
pub fn ground_grid(
    scene: &Scene3d,
    camera: &Camera3d,
    aspect: f32,
    centre: Vec3,
    step: f32,
    side: Option<Side>,
) -> Vec<GridLine> {
    let mut out = Vec::new();
    if !(step.is_finite() && step > 0.0 && centre.is_finite()) {
        return out;
    }
    let test = scene.objects.len() <= GRID_OCCLUSION_LIMIT;
    // The plane: what runs along it, across it, and their colours.
    let (along, over, colours) = match side {
        Some(Side::Front | Side::Back) => (Vec3::X, Vec3::Y, [GridAxis::X, GridAxis::Y]),
        Some(Side::Left | Side::Right) => (Vec3::Z, Vec3::Y, [GridAxis::Z, GridAxis::Y]),
        _ => (Vec3::X, Vec3::Z, [GridAxis::X, GridAxis::Z]),
    };
    let on = |a: f32, b: f32| along * a + over * b;
    let (cx, cz) = (
        (centre.dot(along) / step).round(),
        (centre.dot(over) / step).round(),
    );
    let reach = GRID_HALF as f32 * step;
    let seen = |p: Vec3| -> bool {
        if !test {
            return true;
        }
        let Some((u, v)) = camera.project(p, aspect) else {
            return false;
        };
        let Some(ray) = camera.ray(u, v, aspect) else {
            return false;
        };
        let away = (p - ray.origin).length();
        pick(scene, &ray).is_none_or(|hit| hit.distance >= away * 0.995 - 1.0e-3)
    };
    for along_x in [true, false] {
        for i in -GRID_HALF..=GRID_HALF {
            let fixed = if along_x {
                cz + i as f32
            } else {
                cx + i as f32
            } * step;
            let strength = 1.0 - (i.abs() as f32 / (GRID_HALF as f32 + 1.0));
            let axis = (fixed == 0.0).then_some(if along_x { colours[0] } else { colours[1] });
            let start = (if along_x { cx } else { cz }) * step - reach;
            let at = |t: f32| {
                if along_x {
                    on(start + t, fixed)
                } else {
                    on(fixed, start + t)
                }
            };
            let piece = 2.0 * reach / GRID_PIECES as f32;
            for k in 0..GRID_PIECES {
                let (a, b) = (at(k as f32 * piece), at((k + 1) as f32 * piece));
                let mid = (a + b) * 0.5;
                if let (Some(from), Some(to)) =
                    (camera.project(a, aspect), camera.project(b, aspect))
                {
                    if seen(mid) {
                        out.push(GridLine {
                            from,
                            to,
                            axis,
                            strength,
                        });
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_core::Variant;
    use orbe_render3d::build_scene3d;
    use orbe_scene::SceneTree;

    fn cube_scene() -> SceneTree {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let root = t.root();
        let m = t.add_child(root, "Box", "MeshInstance3D").unwrap();
        t.set_property(m, "mesh", Variant::from("cube")).unwrap();
        t.set_property(m, "position", Variant::Vec3(Vec3::new(10.0, 0.0, 0.0)))
            .unwrap();
        t
    }

    #[test]
    fn a_click_picks_the_mesh_under_it_and_the_outline_has_twelve_edges() {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let root = t.root();
        let near = t.add_child(root, "Near", "MeshInstance3D").unwrap();
        t.set_property(near, "mesh", Variant::from("cube")).unwrap();
        let far = t.add_child(root, "Far", "MeshInstance3D").unwrap();
        t.set_property(far, "mesh", Variant::from("cube")).unwrap();
        t.set_property(far, "position", Variant::Vec3(Vec3::new(30.0, 0.0, 0.0)))
            .unwrap();
        let scene = build_scene3d(&t);
        let mut orbit = Orbit::default();
        orbit.frame(&scene);
        let camera = orbit.camera();
        // Both cubes are seen: aim at each one through the projection of its centre.
        for (node, at) in [(near, Vec3::ZERO), (far, Vec3::new(30.0, 0.0, 0.0))] {
            let (u, v) = camera.project(at, 1.5).unwrap();
            assert_eq!(node_at(&t, &scene, &camera, u, v, 1.5), Some(node));
            assert_eq!(outline(&scene, &camera, node, 1.5).len(), 12);
        }
        assert_eq!(node_at(&t, &scene, &camera, 0.99, 0.01, 1.5), None);
        // What is too far to be seen is not picked either.
        t.set_property(near, "visibility_range_end", Variant::Float(0.5))
            .unwrap();
        let (u, v) = camera.project(Vec3::ZERO, 1.5).unwrap();
        assert_eq!(node_at(&t, &scene, &camera, u, v, 1.5), None);
        assert!(outline(&scene, &camera, root, 1.5).is_empty());
    }

    #[test]
    fn a_box_takes_what_is_mostly_in_it_and_not_the_floor_under_it() {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let mut add = |name: &str, x: f32, scale: f32| {
            let h = t.add_child(t.root(), name, "MeshInstance3D").unwrap();
            t.set_property(h, "mesh", Variant::from("cube")).unwrap();
            let at = Variant::Vec3(Vec3::new(x, 0.0, 0.0));
            t.set_property(h, "position", at).unwrap();
            let size = Variant::Vec3(Vec3::new(scale, 0.1, scale));
            t.set_property(h, "scale", size).unwrap();
            h
        };
        let (a, b) = (add("A", -2.0, 1.0), add("B", 0.0, 1.0));
        let (_, _) = (add("C", 4.0, 1.0), add("Floor", 0.0, 12.0));
        let scene = build_scene3d(&t);
        let mut orbit = Orbit::default();
        orbit.frame(&scene);
        let camera = orbit.camera();
        let seen = |x: f32| camera.project(Vec3::new(x, 0.0, 0.0), 1.5).unwrap();
        let (from, to) = (seen(-2.0), seen(0.0));
        let area = egui::Rect::from_two_pos(from.into(), to.into()).expand(0.1);
        assert_eq!(inside(&scene, &camera, area, 1.5), [a, b]);
        let nothing = egui::Rect::from_two_pos(egui::pos2(0.0, 0.0), egui::pos2(0.01, 0.01));
        assert!(inside(&scene, &camera, nothing, 1.5).is_empty());
    }

    #[test]
    fn a_node_of_many_pieces_has_one_box_around_them_all() {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let grid = t.add_child(t.root(), "Floor", "GridMap").unwrap();
        let cells = (0..20).map(|x| Variant::Vec3(Vec3::new(x as f32, 0.0, 0.0)));
        t.set_property(grid, "cells", Variant::Array(cells.collect()))
            .unwrap();
        let scene = build_scene3d(&t);
        let mut orbit = Orbit::default();
        orbit.frame(&scene);
        assert_eq!(outline(&scene, &orbit.camera(), grid, 1.5).len(), 12);
    }

    #[test]
    fn a_straight_look_has_its_grid_on_the_plane_it_faces() {
        let scene = build_scene3d(&SceneTree::new("World", "Node3D").unwrap());
        let mut orbit = Orbit::default();
        for (side, axes) in [
            (Side::Front, [GridAxis::X, GridAxis::Y]),
            (Side::Left, [GridAxis::Z, GridAxis::Y]),
            (Side::Top, [GridAxis::X, GridAxis::Z]),
        ] {
            orbit.look_at_side(side);
            let lines = ground_grid(&scene, &orbit.camera(), 1.5, Vec3::ZERO, 0.5, orbit.side());
            for axis in axes {
                let line = lines.iter().find(|l| l.axis == Some(axis)).unwrap();
                let (dx, dy) = (line.to.0 - line.from.0, line.to.1 - line.from.1);
                assert!(
                    dx.hypot(dy) > 0.01,
                    "{side:?} {axis:?} is seen from its end"
                );
            }
        }
    }

    #[test]
    fn the_ground_grid_has_two_axes_fades_and_goes_behind_meshes() {
        let t = cube_scene();
        let scene = build_scene3d(&t);
        let mut orbit = Orbit::default();
        orbit.frame(&scene);
        let camera = orbit.camera();
        let step = grid_step(8.0);
        assert_eq!(step, 0.5);
        let lines = ground_grid(&scene, &camera, 1.5, Vec3::ZERO, step, None);
        assert!(lines.iter().any(|l| l.axis == Some(GridAxis::X)));
        assert!(lines.iter().any(|l| l.axis == Some(GridAxis::Z)));
        assert!(lines.iter().all(|l| l.strength > 0.0 && l.strength <= 1.0));
        // With a mesh standing on the floor in front of the camera, some pieces are hidden.
        let bare = SceneTree::new("World", "Node3D").unwrap();
        let empty = ground_grid(&build_scene3d(&bare), &camera, 1.5, Vec3::ZERO, step, None);
        let mut blocked = SceneTree::new("World", "Node3D").unwrap();
        let root = blocked.root();
        let m = blocked.add_child(root, "Box", "MeshInstance3D").unwrap();
        blocked
            .set_property(m, "mesh", Variant::from("cube"))
            .unwrap();
        let hidden = ground_grid(
            &build_scene3d(&blocked),
            &camera,
            1.5,
            Vec3::ZERO,
            step,
            None,
        );
        assert!(
            hidden.len() < empty.len(),
            "{} {}",
            hidden.len(),
            empty.len()
        );
    }

    #[test]
    fn the_grid_step_is_one_two_or_five_times_a_power_of_ten_and_hostile_numbers_give_no_grid() {
        assert_eq!(grid_step(16.0), 1.0);
        assert_eq!(grid_step(30.0), 2.0);
        assert_eq!(grid_step(80.0), 5.0);
        assert_eq!(grid_step(f32::NAN), 1.0);
        assert_eq!(grid_step(-3.0), 1.0);
        let scene = build_scene3d(&SceneTree::new("World", "Node3D").unwrap());
        let camera = Orbit::default().camera();
        assert!(ground_grid(
            &scene,
            &camera,
            1.5,
            Vec3::new(f32::NAN, 0.0, 0.0),
            1.0,
            None
        )
        .is_empty());
        assert!(ground_grid(&scene, &camera, 1.5, Vec3::ZERO, f32::INFINITY, None).is_empty());
        assert!(ground_grid(&scene, &camera, 1.5, Vec3::ZERO, 0.0, None).is_empty());
    }
}
