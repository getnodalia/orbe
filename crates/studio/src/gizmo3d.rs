// SPDX-License-Identifier: MIT
//! Moving, turning and scaling the selected node along one of the three world axes by dragging
//! its handle in space.
//!
//! A drag keeps where the node was when it began, so the node follows the pointer exactly however
//! many frames the drag lasts. Moving and scaling find the point of the axis nearest to the
//! pointer's ray; turning finds where the ray meets the plane across the axis and follows the angle
//! of that point around the node.

use orbe_collision::space::{parent_transform, world_transform};
use orbe_core::{Handle, Variant};
use orbe_math::Vec3;
use orbe_render3d::{Camera3d, Ray};
use orbe_scene::{Node, SceneTree};

/// How far an arrow reaches, as a share of the distance from the camera to the node, so that it
/// looks the same size near and far.
const REACH: f32 = 0.18;
/// An axis this close to pointing along the ray (the sine of the angle between them) cannot be
/// dragged: the pointer says nothing about where along it to go.
const MIN_SINE: f32 = 0.02;
/// A scale drag cannot start closer to the node than this, in world units, because the ratio of
/// the distances would then be wild.
const MIN_REACH: f32 = 1e-3;
/// How far one drag can shrink or grow a scale.
const MIN_RATIO: f32 = 0.01;
const MAX_RATIO: f32 = 100.0;

/// What dragging a handle does to the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Slides the node along the axis.
    Move,
    /// Turns the node about the axis (the Euler angle of that axis).
    Rotate,
    /// Stretches the node along the axis (the scale of that axis).
    Scale,
}

impl Tool {
    /// All three, in the order the tool buttons are drawn.
    pub const ALL: [Tool; 3] = [Tool::Move, Tool::Rotate, Tool::Scale];

    /// The name of the mode's icon in NDL's set.
    pub fn icon(self) -> &'static str {
        match self {
            Tool::Move => "move",
            Tool::Rotate => "rotate",
            Tool::Scale => "scale",
        }
    }

    /// The property the mode edits.
    fn property(self) -> &'static str {
        match self {
            Tool::Move => "position",
            Tool::Rotate => "rotation",
            Tool::Scale => "scale",
        }
    }
}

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
    arrows_at(
        world_transform(tree, node).transform_point(Vec3::ZERO),
        camera,
    )
}

/// `origin` and the tips of the three arrows around it.
pub fn arrows_at(origin: Vec3, camera: &Camera3d) -> Option<(Vec3, [Vec3; 3])> {
    let eye = camera.world.transform_point(Vec3::ZERO);
    // A flat picture shows them as large from anywhere.
    let away = match camera.tall {
        Some(tall) => tall / 2.0 / (camera.fov_y / 2.0).tan(),
        None => (origin - eye).length(),
    };
    let reach = away * REACH;
    if !(origin.is_finite() && reach.is_finite() && reach > 0.0) {
        return None;
    }
    let tip = |axis: Axis| origin + axis.direction() * reach;
    Some((origin, [tip(Axis::X), tip(Axis::Y), tip(Axis::Z)]))
}

/// A handle held by the pointer: how far along or around its axis it has been taken.
#[derive(Clone, Debug, PartialEq)]
pub struct Grab {
    mode: Tool,
    axis: Vec3,
    origin: Vec3,
    /// Where along the axis (moving, scaling) or at which angle around it (turning) the pointer was
    /// when the drag began.
    start: f32,
    /// The angle the pointer was at the last time, to count whole turns.
    last: f32,
    /// How far the pointer has turned since the drag began.
    turned: f32,
}

impl Grab {
    /// Takes the `axis` handle of something at `origin`. `None` when the ray runs along the axis
    /// (moving, scaling) or along the plane across it (turning).
    pub fn begin(origin: Vec3, mode: Tool, axis: Axis, ray: &Ray) -> Option<Grab> {
        let direction = axis.direction();
        let start = match mode {
            Tool::Move => along(origin, direction, ray)?,
            Tool::Scale => {
                let d = along(origin, direction, ray)?;
                if d.abs() < MIN_REACH {
                    return None;
                }
                d
            }
            Tool::Rotate => angle_in_plane(origin, direction, across(origin, direction, ray)?)?,
        };
        origin.is_finite().then_some(Grab {
            mode,
            axis: direction,
            origin,
            start,
            last: start,
            turned: 0.0,
        })
    }

    /// What the handle does.
    pub fn mode(&self) -> Tool {
        self.mode
    }

    /// The distance moved, the ratio stretched or the angle turned since the drag began, with the
    /// pointer's ray now at `ray`.
    pub fn update(&mut self, ray: &Ray) -> Option<f32> {
        match self.mode {
            Tool::Move => Some(along(self.origin, self.axis, ray)? - self.start),
            Tool::Scale => {
                let now = along(self.origin, self.axis, ray)?;
                Some((now / self.start).clamp(MIN_RATIO, MAX_RATIO))
            }
            Tool::Rotate => {
                let hit = across(self.origin, self.axis, ray)?;
                let angle = angle_in_plane(self.origin, self.axis, hit)?;
                self.turned += wrap(angle - self.last);
                self.last = angle;
                Some(self.turned)
            }
        }
    }
}

/// A drag of one node in progress.
#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    grab: Grab,
    which: Axis,
    /// The property the drag edits, as it was when the drag began.
    from: Vec3,
    parent_inverse: orbe_math::Mat4,
}

/// The point where `ray` meets the plane through `origin` across `axis`; `None` when the ray runs
/// nearly along the plane.
pub(crate) fn across(origin: Vec3, axis: Vec3, ray: &Ray) -> Option<Vec3> {
    let facing = axis.dot(ray.direction);
    if facing.abs() < MIN_SINE {
        return None;
    }
    let t = axis.dot(origin - ray.origin) / facing;
    let hit = ray.origin + ray.direction * t;
    (t.is_finite() && hit.is_finite()).then_some(hit)
}

/// The angle of `hit` around `origin` in the plane across `axis`, counted anticlockwise as seen
/// from the tip of the axis.
fn angle_in_plane(origin: Vec3, axis: Vec3, hit: Vec3) -> Option<f32> {
    let reference = if axis.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let u = reference.cross(axis);
    let u = u * (1.0 / u.length());
    let v = axis.cross(u);
    let d = hit - origin;
    let angle = d.dot(v).atan2(d.dot(u));
    angle.is_finite().then_some(angle)
}

/// `value` brought into the half-open range of one turn centred on zero.
fn wrap(value: f32) -> f32 {
    let turn = std::f32::consts::TAU;
    value - turn * (value / turn).round()
}

/// How far along the line from `origin` in the direction `axis` (a unit vector) lies the point
/// nearest to `ray`; `None` when they are nearly parallel.
pub(crate) fn along(origin: Vec3, axis: Vec3, ray: &Ray) -> Option<f32> {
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
    /// Starts dragging `node` by its `axis` handle in `mode` with the pointer's ray at `ray`.
    /// `None` when the node cannot be edited from there: its parent cannot be inverted or the ray
    /// runs along the axis (moving, scaling) or along the plane across it (turning).
    pub fn begin(
        tree: &SceneTree,
        node: Handle<Node>,
        mode: Tool,
        axis: Axis,
        ray: &Ray,
    ) -> Option<Drag> {
        let origin = world_transform(tree, node).transform_point(Vec3::ZERO);
        let parent_inverse = parent_transform(tree, node).inverse()?;
        let from = match tree.property(node, mode.property()) {
            Some(Variant::Vec3(v)) if v.is_finite() => *v,
            _ if mode == Tool::Scale => Vec3::new(1.0, 1.0, 1.0),
            _ => Vec3::ZERO,
        };
        Some(Drag {
            grab: Grab::begin(origin, mode, axis, ray)?,
            which: axis,
            from,
            parent_inverse,
        })
    }

    /// The property and value the node has when the pointer's ray is now `ray`; `None` when that
    /// cannot be worked out (then the node stays as it was).
    pub fn update(&mut self, ray: &Ray) -> Option<(&'static str, Variant)> {
        let by = self.grab.update(ray)?;
        let mut v = self.from;
        let part = match self.which {
            Axis::X => &mut v.x,
            Axis::Y => &mut v.y,
            Axis::Z => &mut v.z,
        };
        match self.grab.mode {
            Tool::Move => {
                let world = self.grab.origin + self.grab.axis * by;
                v = self.parent_inverse.transform_point(world);
            }
            Tool::Scale => *part *= by,
            Tool::Rotate => *part += by,
        }
        let key = self.grab.mode.property();
        v.is_finite().then_some((key, Variant::Vec3(v)))
    }
}

/// What a press on a handle holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Held {
    /// One node.
    One(Handle<Node>, Drag),
    /// The shape of one node.
    Grip(crate::grips3d::Drag),
    /// All the picked ones.
    Several(crate::together::Group),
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
        let mut drag =
            Drag::begin(&t, child, Tool::Move, Axis::X, &ray_at(&camera, origin)).unwrap();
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
        assert!(Drag::begin(&t, child, Tool::Move, Axis::Z, &head_on).is_none());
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
        assert!(Drag::begin(&t, child, Tool::Move, Axis::X, &ray).is_none());
    }

    fn vec(v: Variant) -> Vec3 {
        match v {
            Variant::Vec3(v) => v,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn dragging_a_scale_handle_stretches_one_axis_by_the_ratio_of_the_distances() {
        let (t, child) = scene();
        let camera = camera();
        let origin = Vec3::new(12.0, 0.0, 0.0);
        let grab = Vec3::new(14.0, 0.0, 0.0);
        let mut drag =
            Drag::begin(&t, child, Tool::Scale, Axis::X, &ray_at(&camera, grab)).unwrap();
        // Twice as far from the node as it began: twice as big on x, the rest untouched.
        let (key, value) = drag
            .update(&ray_at(&camera, origin + Vec3::new(4.0, 0.0, 0.0)))
            .unwrap();
        assert_eq!(key, "scale");
        let v = vec(value);
        assert!((v - Vec3::new(2.0, 1.0, 1.0)).length() < 1e-3, "{v:?}");
        // Dragging through the node and far beyond never gives a scale of zero or a wild one.
        let (_, value) = drag
            .update(&ray_at(&camera, origin - Vec3::new(200.0, 0.0, 0.0)))
            .unwrap();
        assert!(vec(value).x.abs() <= MAX_RATIO);
        // A grab on the node itself has no distance to compare with.
        assert!(Drag::begin(&t, child, Tool::Scale, Axis::X, &ray_at(&camera, origin)).is_none());
    }

    #[test]
    fn dragging_a_rotate_handle_turns_the_euler_angle_of_that_axis_with_the_pointer() {
        let (t, child) = scene();
        let camera = camera();
        let origin = Vec3::new(12.0, 0.0, 0.0);
        // Looking down z, the plane across z faces the camera: x to the right, y up.
        let mut drag = Drag::begin(
            &t,
            child,
            Tool::Rotate,
            Axis::Z,
            &ray_at(&camera, origin + Vec3::new(3.0, 0.0, 0.0)),
        )
        .unwrap();
        let (key, value) = drag
            .update(&ray_at(&camera, origin + Vec3::new(0.0, 3.0, 0.0)))
            .unwrap();
        assert_eq!(key, "rotation");
        let v = vec(value);
        assert!((v.z - std::f32::consts::FRAC_PI_2).abs() < 1e-2, "{v:?}");
        assert!(v.x == 0.0 && v.y == 0.0);
        // Going round once more keeps counting rather than jumping back.
        for corner in [(-3.0, 0.0), (0.0, -3.0), (3.0, 0.0), (0.0, 3.0)] {
            drag.update(&ray_at(
                &camera,
                origin + Vec3::new(corner.0, corner.1, 0.0),
            ));
        }
        let (_, value) = drag
            .update(&ray_at(&camera, origin + Vec3::new(0.0, 3.0, 0.0)))
            .unwrap();
        let turned = vec(value).z;
        assert!(
            (turned - 2.5 * std::f32::consts::PI).abs() < 5e-2,
            "{turned}"
        );
    }

    #[test]
    fn a_plane_seen_edge_on_cannot_be_turned_in() {
        let (t, child) = scene();
        let along_x = Ray {
            origin: Vec3::new(40.0, 0.0, 0.0),
            direction: -Vec3::X,
        };
        // The plane across x is seen face on here, but the plane across y is edge on.
        assert!(Drag::begin(&t, child, Tool::Rotate, Axis::X, &along_x).is_some());
        assert!(Drag::begin(&t, child, Tool::Rotate, Axis::Y, &along_x).is_none());
    }
}
