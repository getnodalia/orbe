// SPDX-License-Identifier: MIT
//! Moving the selected node along one of the three world axes by dragging its arrow in space.
//!
//! A drag keeps where the node was when it began and finds the point of the axis nearest to the
//! pointer's ray, so the node follows the pointer exactly however many frames the drag lasts.

use orbe_core::{Handle, Variant};
use orbe_math::Vec3;
use orbe_render3d::{parent_world, world_transform, Camera3d, Ray};
use orbe_scene::{Node, SceneTree};

/// How far an arrow reaches, as a share of the distance from the camera to the node, so that it
/// looks the same size near and far.
const REACH: f32 = 0.18;
/// An axis this close to pointing along the ray (the sine of the angle between them) cannot be
/// dragged: the pointer says nothing about where along it to go.
const MIN_SINE: f32 = 0.02;

/// One of the world's three axes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    /// All three, in the order they are drawn.
    pub const ALL: [Axis; 3] = [Axis::X, Axis::Y, Axis::Z];

    /// The unit vector the axis runs along.
    pub fn direction(self) -> Vec3 {
        match self {
            Axis::X => Vec3::X,
            Axis::Y => Vec3::Y,
            Axis::Z => Vec3::Z,
        }
    }
}

/// Where the node is in the world, and where the tips of its three arrows are, or `None` when the
/// node has no usable place or is not in front of `camera`.
pub fn arrows(
    tree: &SceneTree,
    node: Handle<Node>,
    camera: &Camera3d,
) -> Option<(Vec3, [Vec3; 3])> {
    let origin = world_transform(tree, node).transform_point(Vec3::ZERO);
    let eye = camera.world.transform_point(Vec3::ZERO);
    let reach = (origin - eye).length() * REACH;
    if !(origin.is_finite() && reach.is_finite() && reach > 0.0) {
        return None;
    }
    let tip = |axis: Axis| origin + axis.direction() * reach;
    Some((origin, [tip(Axis::X), tip(Axis::Y), tip(Axis::Z)]))
}

/// A drag in progress.
#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    axis: Vec3,
    origin: Vec3,
    /// Where along the axis the pointer was when the drag began.
    start: f32,
    parent_inverse: orbe_math::Mat4,
}

/// How far along the line from `origin` in the direction `axis` (a unit vector) lies the point
/// nearest to `ray`; `None` when they are nearly parallel.
fn along(origin: Vec3, axis: Vec3, ray: &Ray) -> Option<f32> {
    let b = axis.dot(ray.direction);
    let denominator = 1.0 - b * b;
    if denominator < MIN_SINE * MIN_SINE {
        return None;
    }
    let w = origin - ray.origin;
    let t = (b * ray.direction.dot(w) - axis.dot(w)) / denominator;
    t.is_finite().then_some(t)
}

impl Drag {
    /// Starts dragging `node` along `axis` with the pointer's ray at `ray`. `None` when the node
    /// cannot be moved from there: its parent cannot be inverted or the ray runs along the axis.
    pub fn begin(tree: &SceneTree, node: Handle<Node>, axis: Axis, ray: &Ray) -> Option<Drag> {
        let origin = world_transform(tree, node).transform_point(Vec3::ZERO);
        let parent_inverse = parent_world(tree, node).inverse()?;
        let direction = axis.direction();
        let start = along(origin, direction, ray)?;
        origin.is_finite().then_some(Drag {
            axis: direction,
            origin,
            start,
            parent_inverse,
        })
    }

    /// The `position` the node has when the pointer's ray is now `ray`; `None` when that cannot be
    /// worked out (then the node stays where it was).
    pub fn update(&self, ray: &Ray) -> Option<(&'static str, Variant)> {
        let now = along(self.origin, self.axis, ray)?;
        let world = self.origin + self.axis * (now - self.start);
        let local = self.parent_inverse.transform_point(world);
        local
            .is_finite()
            .then_some(("position", Variant::Vec3(local)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_math::Mat4;

    fn scene() -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let root = t.root();
        let parent = t.add_child(root, "Parent", "Node3D").unwrap();
        t.set_property(parent, "position", Variant::Vec3(Vec3::new(10.0, 0.0, 0.0)))
            .unwrap();
        t.set_property(parent, "scale", Variant::Vec3(Vec3::new(2.0, 2.0, 2.0)))
            .unwrap();
        let child = t.add_child(parent, "Child", "Node3D").unwrap();
        t.set_property(child, "position", Variant::Vec3(Vec3::new(1.0, 0.0, 0.0)))
            .unwrap();
        (t, child)
    }

    fn camera() -> Camera3d {
        Camera3d {
            world: Mat4::from_translation(Vec3::new(0.0, 0.0, 30.0)),
            ..Camera3d::default()
        }
    }

    fn ray_at(camera: &Camera3d, point: Vec3) -> Ray {
        let (u, v) = camera.project(point, 1.0).unwrap();
        camera.ray(u, v, 1.0).unwrap()
    }

    #[test]
    fn the_arrows_start_at_the_node_and_look_the_same_size_at_any_distance() {
        let (t, child) = scene();
        let (origin, tips) = arrows(&t, child, &camera()).unwrap();
        assert_eq!(origin, Vec3::new(12.0, 0.0, 0.0));
        let near = (tips[0] - origin).length();
        let far_camera = Camera3d {
            world: Mat4::from_translation(Vec3::new(0.0, 0.0, 60.0)),
            ..Camera3d::default()
        };
        let (o2, tips2) = arrows(&t, child, &far_camera).unwrap();
        let far = (tips2[0] - o2).length();
        assert!(far > near * 1.8, "{near} {far}");
    }

    #[test]
    fn dragging_an_arrow_moves_the_node_along_that_axis_in_its_parents_space() {
        let (t, child) = scene();
        let camera = camera();
        let origin = Vec3::new(12.0, 0.0, 0.0);
        let drag = Drag::begin(&t, child, Axis::X, &ray_at(&camera, origin)).unwrap();
        // The pointer goes to where the node would be six world units along x: that is three in
        // the parent's space, which is twice as big.
        let (key, value) = drag
            .update(&ray_at(&camera, Vec3::new(18.0, 0.0, 0.0)))
            .unwrap();
        assert_eq!(key, "position");
        match value {
            Variant::Vec3(v) => assert!((v - Vec3::new(4.0, 0.0, 0.0)).length() < 1e-3, "{v:?}"),
            other => panic!("{other:?}"),
        }
        // Moving the pointer off the axis changes nothing across it.
        let (_, value) = drag
            .update(&ray_at(&camera, Vec3::new(18.0, 5.0, 0.0)))
            .unwrap();
        match value {
            Variant::Vec3(v) => assert!(v.y.abs() < 1e-3 && v.z.abs() < 1e-3, "{v:?}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_axis_along_the_view_cannot_be_dragged() {
        let (t, child) = scene();
        let head_on = Ray {
            origin: Vec3::new(12.0, 0.0, 30.0),
            direction: -Vec3::Z,
        };
        assert!(Drag::begin(&t, child, Axis::Z, &head_on).is_none());
    }

    #[test]
    fn a_node_behind_the_camera_or_a_flat_parent_gives_no_gizmo() {
        let (mut t, child) = scene();
        let behind = Camera3d {
            world: Mat4::from_translation(Vec3::new(12.0, 0.0, -30.0)),
            ..Camera3d::default()
        };
        // Behind the camera there is still a place for the arrows; they are simply not drawn.
        assert!(arrows(&t, child, &behind).is_some());
        let parent = t.node(child).and_then(Node::parent).unwrap();
        t.set_property(parent, "scale", Variant::Vec3(Vec3::ZERO))
            .unwrap();
        let ray = ray_at(&camera(), Vec3::new(10.0, 0.0, 0.0));
        assert!(Drag::begin(&t, child, Axis::X, &ray).is_none());
    }
}
