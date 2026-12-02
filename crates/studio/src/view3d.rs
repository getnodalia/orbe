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
}
