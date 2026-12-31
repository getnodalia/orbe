// SPDX-License-Identifier: MIT
//! A camera that orbits a point and the scene drawn through it: what the editor looks at a 3D
//! scene with, and what a game falls back to when its scene has no camera of its own.

use crate::{build_scene3d_with, Camera3d, Light, Models, Scene3d};
use orbe_math::{Color, Mat4, Quat, Vec3};
use orbe_scene::SceneTree;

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

    /// Stands where `camera` stands and looks its way, turning around what is `reach` ahead of it.
    /// A camera that rolls to a side is taken level.
    pub fn stand_at(&mut self, camera: &Camera3d, reach: f32) {
        let eye = camera.world.transform_point(Vec3::ZERO);
        let ahead = camera
            .world
            .transform_vector(Vec3::new(0.0, 0.0, -1.0))
            .normalized();
        let Some(ahead) = ahead.filter(|_| eye.is_finite() && reach.is_finite()) else {
            return;
        };
        self.pitch = ahead.y.clamp(-1.0, 1.0).asin().clamp(-MAX_PITCH, MAX_PITCH);
        if ahead.x.hypot(ahead.z) > 1e-4 {
            self.yaw = (-ahead.x).atan2(-ahead.z);
        }
        self.distance = reach.clamp(MIN_DISTANCE, MAX_DISTANCE);
        let (sin, cos) = self.pitch.sin_cos();
        let flat = self.distance * cos;
        self.target = Vec3::new(
            eye.x - self.yaw.sin() * flat,
            eye.y + sin * self.distance,
            eye.z - self.yaw.cos() * flat,
        );
        self.stamp += 1;
    }

    /// Opens a scene: from where its own camera stands, which is the view its author chose, or
    /// else from far enough to see all of it and each of `more`.
    pub fn open(&mut self, scene: &Scene3d, more: impl IntoIterator<Item = Vec3>) {
        self.frame_with(scene, more);
        if let Some(camera) = &scene.camera {
            let eye = camera.world.transform_point(Vec3::ZERO);
            let ahead = camera.world.transform_vector(Vec3::new(0.0, 0.0, -1.0));
            // What it turns around is as far ahead as the middle of the scene.
            let reach = ahead.normalized().map_or(0.0, |ahead| {
                (self.target.x - eye.x) * ahead.x
                    + (self.target.y - eye.y) * ahead.y
                    + (self.target.z - eye.z) * ahead.z
            });
            self.stand_at(camera, reach.max(1.0));
        }
    }

    /// Looks at everything `scene` draws, from far enough to see all of it.
    pub fn frame(&mut self, scene: &Scene3d) {
        self.frame_with(scene, []);
    }

    /// Like [`Orbit::frame`], for a scene that also has something at each of `more`.
    pub fn frame_with(&mut self, scene: &Scene3d, more: impl IntoIterator<Item = Vec3>) {
        let meshes = scene.objects.iter().flat_map(|object| {
            let points = object.mesh.positions().iter();
            points.map(|p| object.world.transform_point(*p))
        });
        if !self.look_over(meshes.chain(more)) {
            self.target = Vec3::ZERO;
            self.distance = 8.0;
            self.stamp += 1;
        }
    }

    /// Looks at `points` from far enough to see them all, from the side it already looks from.
    /// Nothing changes, and it says so, when there are none.
    pub fn look_over(&mut self, points: impl IntoIterator<Item = Vec3>) -> bool {
        let mut low = Vec3::new(f32::MAX, f32::MAX, f32::MAX);
        let mut high = Vec3::new(f32::MIN, f32::MIN, f32::MIN);
        let mut any = false;
        for w in points.into_iter().filter(|w| w.is_finite()) {
            any = true;
            low = Vec3::new(low.x.min(w.x), low.y.min(w.y), low.z.min(w.z));
            high = Vec3::new(high.x.max(w.x), high.y.max(w.y), high.z.max(w.z));
        }
        if any {
            let middle = low.lerp(high, 0.5);
            let radius = Vec3::new(high.x - low.x, high.y - low.y, high.z - low.z).length() * 0.5;
            self.target = middle;
            self.distance = (radius * 1.9).clamp(MIN_DISTANCE, MAX_DISTANCE);
            self.stamp += 1;
        }
        any
    }
}

/// `tree` read into a 3D scene. A scene without a light gets one so its shapes can be seen. The
/// editor's `orbit` camera is used when `free` is set or when the scene has no camera of its own.
pub fn prepare(tree: &SceneTree, orbit: &Orbit, free: bool) -> Scene3d {
    prepare_with(tree, &Models::default(), orbit, free)
}

/// [`prepare`] with the model files the scene's meshes name.
pub fn prepare_with(tree: &SceneTree, models: &Models, orbit: &Orbit, free: bool) -> Scene3d {
    let mut scene = build_scene3d_with(tree, models);
    if scene.lights.is_empty() {
        let direction = Vec3::new(-0.4, -1.0, -0.6).normalized().unwrap_or(Vec3::Y);
        scene.lights.push(Light::directional(
            direction,
            Color::new(1.0, 1.0, 1.0, 1.0),
            3.0,
        ));
    }
    if free || scene.camera.is_none() {
        scene.camera = Some(orbit.camera());
    }
    if let Some(camera) = scene.camera {
        face_camera(&mut scene, &camera);
    }
    scene
}

/// Turns the objects of `scene` that ask for it (see [`crate::Facing`]) towards `camera`: fully,
/// or only about the vertical. Calling it again with another camera turns them anew.
pub fn face_camera(scene: &mut Scene3d, camera: &Camera3d) {
    for object in &mut scene.objects {
        let Some(facing) = object.facing else {
            continue;
        };
        let back = camera.world.transform_vector(Vec3::Z);
        let turned = if facing.along {
            let up = object.world.transform_vector(Vec3::Y);
            let side = up.cross(back).normalized();
            side.and_then(|side| Quat::from_axes(side, up.normalized()?))
        } else if facing.upright {
            let level = Vec3::new(back.x, 0.0, back.z);
            level
                .normalized()
                .and_then(|back| Quat::from_axes(Vec3::Y.cross(back), Vec3::Y))
        } else {
            let axis = |v| camera.world.transform_vector(v);
            Quat::from_axes(axis(Vec3::X), axis(Vec3::Y))
        };
        let Some(turned) = turned else { continue };
        let spin =
            Quat::from_axis_angle(Vec3::Z, facing.turn).map_or(Mat4::IDENTITY, Mat4::from_quat);
        let world = object.world;
        let size = |v| world.transform_vector(v).length();
        object.world = Mat4::from_translation(world.transform_point(Vec3::ZERO))
            * Mat4::from_quat(turned)
            * spin
            * Mat4::from_scale(Vec3::new(size(Vec3::X), size(Vec3::Y), size(Vec3::Z)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_scene3d;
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
    fn a_scene_opens_from_where_its_camera_stands() {
        let mut t = cube_scene();
        let bare = build_scene3d(&t);
        let (mut open, mut framed) = (Orbit::default(), Orbit::default());
        open.open(&bare, []);
        framed.frame(&bare);
        assert_eq!(open, framed, "without a camera all of it is shown");
        let c = t.add_child(t.root(), "Eye", "Camera3D").unwrap();
        for turn in [
            Vec3::new(-0.3, 0.8, 0.0),
            Vec3::new(0.4, -2.5, 0.0),
            Vec3::ZERO,
        ] {
            t.set_property(c, "position", Variant::Vec3(Vec3::new(4.0, 3.0, 9.0)))
                .unwrap();
            t.set_property(c, "rotation", Variant::Vec3(turn)).unwrap();
            let scene = build_scene3d(&t);
            let theirs = scene.camera.unwrap().world;
            open.open(&scene, []);
            let ours = open.camera().world;
            for point in [Vec3::ZERO, Vec3::new(1.0, 2.0, -3.0)] {
                let (a, b) = (theirs.transform_point(point), ours.transform_point(point));
                assert!(
                    Vec3::new(a.x - b.x, a.y - b.y, a.z - b.z).length() < 1e-2,
                    "{a:?} {b:?}"
                );
            }
            assert!(open.distance() >= 1.0);
        }
        let before = open;
        let broken = Camera3d {
            world: Mat4::from_translation(Vec3::X * f32::NAN),
            ..Camera3d::default()
        };
        open.stand_at(&broken, 2.0);
        assert_eq!(open, before, "a camera that is nowhere changes nothing");
    }

    #[test]
    fn the_camera_looks_at_its_target_from_its_distance() {
        let mut o = Orbit::default();
        o.frame(&build_scene3d(&cube_scene()));
        let mut wide = Orbit::default();
        wide.frame_with(&build_scene3d(&cube_scene()), [Vec3::X * 40.0]);
        assert!(wide.distance() > o.distance() && wide.target().x > o.target().x);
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
    fn a_billboard_turns_to_whoever_looks() {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let root = t.root();
        let l = t.add_child(root, "Name", "Label3D").unwrap();
        t.set_property(l, "text", Variant::Str("I".into())).unwrap();
        t.set_property(l, "billboard", Variant::Int(1)).unwrap();
        let mut orbit = Orbit::default();
        for _ in 0..2 {
            let scene = prepare(&t, &orbit, true);
            let camera = scene.camera.unwrap();
            let [words] = &scene.objects[..] else {
                panic!()
            };
            let faces = words.world.transform_vector(Vec3::Z).normalized().unwrap();
            let back = camera.world.transform_vector(Vec3::Z).normalized().unwrap();
            assert!((faces - back).length() < 1e-4, "{faces:?} {back:?}");
            orbit.orbit(1.0, 0.3);
        }
        t.set_property(l, "billboard", Variant::Int(2)).unwrap();
        let [words] = &prepare(&t, &orbit, true).objects[..] else {
            panic!()
        };
        assert!(words.world.transform_vector(Vec3::Z).y.abs() < 1e-4);
    }
}
