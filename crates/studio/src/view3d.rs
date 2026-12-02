// SPDX-License-Identifier: MIT
//! The 3D game view: an editor camera that orbits a point, and the scene drawn through it.

use orbe_core::Handle;
use orbe_math::{Color, Mat4, Quat, Vec3};
use orbe_render3d::{build_scene3d, pick, Camera3d, DirectionalLight, Scene3d};
use orbe_scene::{Node, SceneTree};

/// Radians of turn per pixel dragged.
const TURN_PER_PIXEL: f32 = 0.008;
/// Steepest the camera may look up or down, just short of straight.
const MAX_PITCH: f32 = 1.5;
/// Nearest and farthest the camera may be from its target.
const MIN_DISTANCE: f32 = 0.1;
const MAX_DISTANCE: f32 = 100_000.0;

/// Whether the scene has 3D nodes, so it is shown in space rather than on a plane.
pub fn is_space(tree: &SceneTree) -> bool {
    tree.subtree(tree.root())
        .into_iter()
        .filter_map(|h| tree.node(h))
        .any(|n| n.kind().ends_with("3D"))
}

/// A camera that looks at a point from a distance and can turn around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    target: Vec3,
    yaw: f32,
    pitch: f32,
    distance: f32,
    stamp: u64,
}

impl Default for Orbit {
    fn default() -> Orbit {
        Orbit {
            target: Vec3::ZERO,
            yaw: 0.6,
            pitch: -0.45,
            distance: 8.0,
            stamp: 0,
        }
    }
}

fn turn(axis: Vec3, angle: f32) -> Mat4 {
    Quat::from_axis_angle(axis, angle)
        .map(Mat4::from_quat)
        .unwrap_or(Mat4::IDENTITY)
}

impl Orbit {
    /// The point the camera looks at.
    pub fn target(&self) -> Vec3 {
        self.target
    }

    /// How far the camera is from that point.
    pub fn distance(&self) -> f32 {
        self.distance
    }

    /// A number that changes whenever the camera moves.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// The camera, looking at the target from `distance` away.
    pub fn camera(&self) -> Camera3d {
        Camera3d {
            world: Mat4::from_translation(self.target)
                * turn(Vec3::Y, self.yaw)
                * turn(Vec3::X, self.pitch)
                * Mat4::from_translation(Vec3::new(0.0, 0.0, self.distance)),
            near: (self.distance * 0.01).clamp(0.01, 1.0),
            far: (self.distance * 100.0).max(100.0) + 1000.0,
            ..Camera3d::default()
        }
    }

    /// Turns the camera around its target by a drag of `dx`, `dy` pixels.
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        if !(dx.is_finite() && dy.is_finite()) {
            return;
        }
        self.yaw -= dx * TURN_PER_PIXEL;
        self.pitch = (self.pitch - dy * TURN_PER_PIXEL).clamp(-MAX_PITCH, MAX_PITCH);
        self.stamp += 1;
    }

    /// Slides the target across the view by a drag of `dx`, `dy` pixels.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        if !(dx.is_finite() && dy.is_finite()) {
            return;
        }
        let world = self.camera().world;
        let right = Vec3::new(world.cols[0][0], world.cols[0][1], world.cols[0][2]);
        let up = Vec3::new(world.cols[1][0], world.cols[1][1], world.cols[1][2]);
        let per_pixel = self.distance * 0.0015;
        let moved = Vec3::new(
            self.target.x - (right.x * dx - up.x * dy) * per_pixel,
            self.target.y - (right.y * dx - up.y * dy) * per_pixel,
            self.target.z - (right.z * dx - up.z * dy) * per_pixel,
        );
        if moved.is_finite() {
            self.target = moved;
            self.stamp += 1;
        }
    }

    /// Moves the camera closer (`steps` above zero) or farther (below).
    pub fn zoom(&mut self, steps: f32) {
        if !steps.is_finite() || steps == 0.0 {
            return;
        }
        self.distance = (self.distance * 0.9f32.powf(steps)).clamp(MIN_DISTANCE, MAX_DISTANCE);
        self.stamp += 1;
    }

    /// Looks at everything `scene` draws, from far enough to see all of it.
    pub fn frame(&mut self, scene: &Scene3d) {
        let mut low = Vec3::new(f32::MAX, f32::MAX, f32::MAX);
        let mut high = Vec3::new(f32::MIN, f32::MIN, f32::MIN);
        let mut any = false;
        for object in &scene.objects {
            for p in object.mesh.positions() {
                let w = object.world.transform_point(*p);
                if !w.is_finite() {
                    continue;
                }
                any = true;
                low = Vec3::new(low.x.min(w.x), low.y.min(w.y), low.z.min(w.z));
                high = Vec3::new(high.x.max(w.x), high.y.max(w.y), high.z.max(w.z));
            }
        }
        if any {
            let middle = low.lerp(high, 0.5);
            let radius = Vec3::new(high.x - low.x, high.y - low.y, high.z - low.z).length() * 0.5;
            self.target = middle;
            self.distance = (radius * 1.9).clamp(MIN_DISTANCE, MAX_DISTANCE);
        } else {
            self.target = Vec3::ZERO;
            self.distance = 8.0;
        }
        self.stamp += 1;
    }
}

/// `tree` read into a 3D scene. A scene without a light gets one so its shapes can be seen. The
/// editor's `orbit` camera is used when `free` is set or when the scene has no camera of its own.
pub fn prepare(tree: &SceneTree, orbit: &Orbit, free: bool) -> Scene3d {
    let mut scene = build_scene3d(tree);
    if scene.lights.is_empty() {
        let direction = Vec3::new(-0.4, -1.0, -0.6).normalized().unwrap_or(Vec3::Y);
        scene.lights.push(DirectionalLight {
            direction,
            color: Color::new(1.0, 1.0, 1.0, 1.0),
            energy: 3.0,
        });
    }
    if free || scene.camera.is_none() {
        scene.camera = Some(orbit.camera());
    }
    scene
}

/// The node whose mesh is under the point `(u, v)` of a picture of the given `aspect` (see
/// [`Camera3d::ray`]), seen through `camera`.
pub fn node_at(
    scene: &Scene3d,
    camera: &Camera3d,
    u: f32,
    v: f32,
    aspect: f32,
) -> Option<Handle<Node>> {
    let ray = camera.ray(u, v, aspect)?;
    let hit = pick(scene, &ray)?;
    scene.objects.get(hit.object)?.source
}

/// The edges of the box around `node`'s mesh as pairs of `(u, v)` points of the picture. Edges
/// with an end behind the camera are left out.
pub fn outline(
    scene: &Scene3d,
    camera: &Camera3d,
    node: Handle<Node>,
    aspect: f32,
) -> Vec<[(f32, f32); 2]> {
    let mut edges = Vec::new();
    for object in scene.objects.iter().filter(|o| o.source == Some(node)) {
        let corners = object.box_corners();
        for from in 0..8usize {
            for bit in [1usize, 2, 4] {
                if from & bit != 0 {
                    continue;
                }
                let (Some(a), Some(b)) = (corners.get(from), corners.get(from | bit)) else {
                    continue;
                };
                if let (Some(a), Some(b)) = (camera.project(*a, aspect), camera.project(*b, aspect))
                {
                    edges.push([a, b]);
                }
            }
        }
    }
    edges
}

/// Which world axis a grid line lies along, when it is one of the two through the origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridAxis {
    /// The line `z = 0`: it runs along the X axis.
    X,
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
/// them and faded toward the edge. Pieces behind the camera are left out.
pub fn ground_grid(
    scene: &Scene3d,
    camera: &Camera3d,
    aspect: f32,
    centre: Vec3,
    step: f32,
) -> Vec<GridLine> {
    let mut out = Vec::new();
    if !(step.is_finite() && step > 0.0 && centre.is_finite()) {
        return out;
    }
    let eye = camera.world.transform_point(Vec3::ZERO);
    let test = scene.objects.len() <= GRID_OCCLUSION_LIMIT;
    let (cx, cz) = ((centre.x / step).round(), (centre.z / step).round());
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
        let to = Vec3::new(p.x - eye.x, p.y - eye.y, p.z - eye.z);
        let away = to.dot(to).sqrt();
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
            let axis = (fixed == 0.0).then_some(if along_x { GridAxis::X } else { GridAxis::Z });
            let start = (if along_x { cx } else { cz }) * step - reach;
            let at = |t: f32| {
                if along_x {
                    Vec3::new(start + t, 0.0, fixed)
                } else {
                    Vec3::new(fixed, 0.0, start + t)
                }
            };
            let piece = 2.0 * reach / GRID_PIECES as f32;
            for k in 0..GRID_PIECES {
                let (a, b) = (at(k as f32 * piece), at((k + 1) as f32 * piece));
                let mid = Vec3::new((a.x + b.x) / 2.0, 0.0, (a.z + b.z) / 2.0);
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
    fn only_scenes_with_3d_nodes_are_shown_in_space() {
        assert!(is_space(&cube_scene()));
        let flat = SceneTree::new("World", "Node2D").unwrap();
        assert!(!is_space(&flat));
    }

    #[test]
    fn the_camera_looks_at_its_target_from_its_distance() {
        let mut o = Orbit::default();
        o.frame(&build_scene3d(&cube_scene()));
        let c = o.camera();
        let eye = c.world.transform_point(Vec3::ZERO);
        let ahead = c.world.transform_point(Vec3::new(0.0, 0.0, -1.0));
        let look = Vec3::new(ahead.x - eye.x, ahead.y - eye.y, ahead.z - eye.z);
        let to_target = Vec3::new(10.0 - eye.x, 0.0 - eye.y, 0.0 - eye.z);
        let cosine = look.dot(to_target.normalized().unwrap());
        assert!(cosine > 0.999, "{cosine}");
        assert!(eye.y > 0.0, "the default camera looks down on the scene");
    }

    #[test]
    fn dragging_turns_pans_and_zooms_within_limits() {
        let mut o = Orbit::default();
        let before = o.camera();
        o.orbit(40.0, 0.0);
        assert_ne!(o.camera(), before);
        o.orbit(0.0, 1.0e9);
        assert!(o.pitch >= -MAX_PITCH && o.pitch <= MAX_PITCH);
        let at = o.target;
        o.pan(30.0, 10.0);
        assert_ne!(o.target, at);
        for _ in 0..500 {
            o.zoom(5.0);
        }
        assert_eq!(o.distance, MIN_DISTANCE);
        for _ in 0..500 {
            o.zoom(-5.0);
        }
        assert_eq!(o.distance, MAX_DISTANCE);
        let steady = o;
        o.orbit(f32::NAN, 1.0);
        o.pan(f32::INFINITY, 1.0);
        o.zoom(f32::NAN);
        assert_eq!(o, steady);
    }

    #[test]
    fn a_bare_scene_gets_a_light_and_the_editor_camera() {
        let scene = prepare(&cube_scene(), &Orbit::default(), false);
        assert_eq!(scene.lights.len(), 1);
        assert!(scene.camera.is_some());
    }

    #[test]
    fn the_scenes_own_camera_is_used_unless_the_editor_camera_is_asked_for() {
        let mut t = cube_scene();
        let root = t.root();
        let cam = t.add_child(root, "Cam", "Camera3D").unwrap();
        t.set_property(cam, "position", Variant::Vec3(Vec3::new(0.0, 0.0, 5.0)))
            .unwrap();
        let orbit = Orbit::default();
        let own = prepare(&t, &orbit, false).camera.unwrap();
        assert_ne!(own, orbit.camera());
        assert_eq!(prepare(&t, &orbit, true).camera, Some(orbit.camera()));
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
            assert_eq!(node_at(&scene, &camera, u, v, 1.5), Some(node));
            assert_eq!(outline(&scene, &camera, node, 1.5).len(), 12);
        }
        assert_eq!(node_at(&scene, &camera, 0.99, 0.01, 1.5), None);
        assert!(outline(&scene, &camera, root, 1.5).is_empty());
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
        let lines = ground_grid(&scene, &camera, 1.5, Vec3::ZERO, step);
        assert!(lines.iter().any(|l| l.axis == Some(GridAxis::X)));
        assert!(lines.iter().any(|l| l.axis == Some(GridAxis::Z)));
        assert!(lines.iter().all(|l| l.strength > 0.0 && l.strength <= 1.0));
        // With a mesh standing on the floor in front of the camera, some pieces are hidden.
        let bare = SceneTree::new("World", "Node3D").unwrap();
        let empty = ground_grid(&build_scene3d(&bare), &camera, 1.5, Vec3::ZERO, step);
        let mut blocked = SceneTree::new("World", "Node3D").unwrap();
        let root = blocked.root();
        let m = blocked.add_child(root, "Box", "MeshInstance3D").unwrap();
        blocked
            .set_property(m, "mesh", Variant::from("cube"))
            .unwrap();
        let hidden = ground_grid(&build_scene3d(&blocked), &camera, 1.5, Vec3::ZERO, step);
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
        assert!(ground_grid(&scene, &camera, 1.5, Vec3::new(f32::NAN, 0.0, 0.0), 1.0).is_empty());
        assert!(ground_grid(&scene, &camera, 1.5, Vec3::ZERO, f32::INFINITY).is_empty());
        assert!(ground_grid(&scene, &camera, 1.5, Vec3::ZERO, 0.0).is_empty());
    }
}
