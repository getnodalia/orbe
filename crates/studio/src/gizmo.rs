// SPDX-License-Identifier: MIT
//! Rotating and scaling the selected node by dragging handles in the game view.
//!
//! A drag keeps what the node was when it began and works out the new value from where the pointer
//! is now, so nothing drifts however many frames it lasts.

use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use std::f32::consts::PI;

/// Smallest and largest factor one drag may scale by.
const MIN_FACTOR: f32 = 0.001;
const MAX_FACTOR: f32 = 1000.0;
/// A pointer closer than this to the node's origin (world units) gives no direction or ratio.
const MIN_DISTANCE: f32 = 1e-3;

/// What a handle does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Rotate,
    Scale,
}

/// A drag in progress.
#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    kind: Kind,
    origin: Vec2,
    start_distance: f32,
    start_rotation: f32,
    start_scale: Vec2,
    /// -1 when the parent mirrors the world, which turns a turn the other way round.
    flip: f32,
    last_angle: f32,
    turned: f32,
}

fn angle(from: Vec2, to: Vec2) -> f32 {
    (to.y - from.y).atan2(to.x - from.x)
}

fn distance(a: Vec2, b: Vec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

fn number(tree: &SceneTree, node: Handle<Node>, key: &str) -> Option<f32> {
    match tree.property(node, key)? {
        Variant::Float(f) => Some(*f as f32),
        Variant::Int(i) => Some(*i as f32),
        _ => None,
    }
    .filter(|v| v.is_finite())
}

impl Drag {
    /// Starts dragging a handle of `node` with the pointer at `pointer` (world coordinates).
    /// `None` when the node cannot be turned or scaled from there: the pointer sits on its origin
    /// or something is not a finite number.
    pub fn begin(kind: Kind, tree: &SceneTree, node: Handle<Node>, pointer: Vec2) -> Option<Drag> {
        let world = orbe_render::world_transform(tree, node);
        let origin = world.apply(Vec2::ZERO);
        let start_distance = distance(origin, pointer);
        if !origin.is_finite() || !pointer.is_finite() || start_distance < MIN_DISTANCE {
            return None;
        }
        let start_scale = match tree.property(node, "scale") {
            Some(Variant::Vec2(v)) if v.is_finite() => *v,
            Some(_) => return None,
            None => Vec2::ONE,
        };
        let parent = orbe_render::parent_world(tree, node);
        Some(Drag {
            kind,
            origin,
            start_distance,
            start_rotation: number(tree, node, "rotation").unwrap_or(0.0),
            start_scale,
            flip: if parent.determinant() < 0.0 {
                -1.0
            } else {
                1.0
            },
            last_angle: angle(origin, pointer),
            turned: 0.0,
        })
    }

    /// The property to set, and its value, with the pointer now at `pointer`. `None` when the
    /// pointer gives no usable value (it is not finite, or it is on the origin).
    pub fn update(&mut self, pointer: Vec2) -> Option<(&'static str, Variant)> {
        let now_distance = distance(self.origin, pointer);
        if !pointer.is_finite() || now_distance < MIN_DISTANCE {
            return None;
        }
        match self.kind {
            Kind::Rotate => {
                let now = angle(self.origin, pointer);
                // Follow the pointer by the short way, so crossing the half-turn does not jump.
                let mut step = now - self.last_angle;
                if step > PI {
                    step -= 2.0 * PI;
                } else if step <= -PI {
                    step += 2.0 * PI;
                }
                self.turned += step;
                self.last_angle = now;
                let value = self.start_rotation + self.flip * self.turned;
                value
                    .is_finite()
                    .then(|| ("rotation", Variant::Float(f64::from(value))))
            }
            Kind::Scale => {
                let factor = (now_distance / self.start_distance).clamp(MIN_FACTOR, MAX_FACTOR);
                let scale = Vec2::new(self.start_scale.x * factor, self.start_scale.y * factor);
                scale.is_finite().then_some(("scale", Variant::Vec2(scale)))
            }
        }
    }
}

/// Where the two handles of a node are, in screen points: the scale handle at the corner of its
/// outline farthest from its origin, the rotate handle just past the outline along the node's
/// own upward direction. `None` when there is nothing to hold on to.
pub fn handles(
    origin: Vec2,
    up: Vec2,
    corners: &[Vec2],
    reach_beyond: f32,
) -> Option<(Vec2, Vec2)> {
    let far = corners
        .iter()
        .copied()
        .filter(|c| c.is_finite())
        .max_by(|a, b| distance(origin, *a).total_cmp(&distance(origin, *b)))?;
    let length = (up.x * up.x + up.y * up.y).sqrt();
    if !origin.is_finite() || !length.is_finite() || length < 1e-6 {
        return None;
    }
    let (x, y) = (up.x / length, up.y / length);
    let above = corners
        .iter()
        .map(|c| (c.x - origin.x) * x + (c.y - origin.y) * y)
        .filter(|d| d.is_finite())
        .fold(0.0, f32::max);
    let reach = above + reach_beyond;
    let rotate = Vec2::new(origin.x + x * reach, origin.y + y * reach);
    Some((far, rotate))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree_with(rotation: f32, scale: f32) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let n = t.add_child(root, "N", "ColorRect").unwrap();
        t.set_property(n, "position", Variant::Vec2(Vec2::new(100.0, 50.0)))
            .unwrap();
        t.set_property(n, "rotation", Variant::Float(f64::from(rotation)))
            .unwrap();
        t.set_property(n, "scale", Variant::Vec2(Vec2::new(scale, scale)))
            .unwrap();
        (t, n)
    }

    fn rotation_of(v: Option<(&'static str, Variant)>) -> f32 {
        match v {
            Some(("rotation", Variant::Float(f))) => f as f32,
            other => panic!("not a rotation: {other:?}"),
        }
    }

    #[test]
    fn a_quarter_turn_of_the_pointer_turns_the_node_a_quarter() {
        let (t, n) = tree_with(0.5, 1.0);
        let at = Vec2::new(100.0, 50.0);
        let mut d = Drag::begin(Kind::Rotate, &t, n, Vec2::new(at.x + 40.0, at.y)).unwrap();
        let r = rotation_of(d.update(Vec2::new(at.x, at.y + 40.0)));
        assert!((r - (0.5 + PI / 2.0)).abs() < 1e-4, "{r}");
    }

    #[test]
    fn crossing_the_half_turn_does_not_jump() {
        let (t, n) = tree_with(0.0, 1.0);
        let at = Vec2::new(100.0, 50.0);
        let mut d = Drag::begin(Kind::Rotate, &t, n, Vec2::new(at.x - 40.0, at.y - 1.0)).unwrap();
        // Just above the left, then just below it: a small turn, not a whole one.
        let r = rotation_of(d.update(Vec2::new(at.x - 40.0, at.y + 1.0)));
        assert!(r.abs() < 0.1, "{r}");
        // And all the way round, one full turn is counted.
        for i in 1..=8 {
            let a = PI + i as f32 * PI / 4.0;
            d.update(Vec2::new(at.x + 40.0 * a.cos(), at.y + 40.0 * a.sin()));
        }
        let r = rotation_of(d.update(Vec2::new(at.x - 40.0, at.y + 1.0)));
        assert!((r - 2.0 * PI).abs() < 0.2, "{r}");
    }

    #[test]
    fn a_mirrored_parent_turns_the_other_way() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        t.set_property(root, "scale", Variant::Vec2(Vec2::new(-1.0, 1.0)))
            .unwrap();
        let n = t.add_child(root, "N", "ColorRect").unwrap();
        t.set_property(n, "position", Variant::Vec2(Vec2::new(10.0, 0.0)))
            .unwrap();
        let at = Vec2::new(-10.0, 0.0);
        let mut d = Drag::begin(Kind::Rotate, &t, n, Vec2::new(at.x + 30.0, at.y)).unwrap();
        let r = rotation_of(d.update(Vec2::new(at.x, at.y + 30.0)));
        assert!((r + PI / 2.0).abs() < 1e-4, "{r}");
    }

    #[test]
    fn doubling_the_distance_doubles_the_scale() {
        let (t, n) = tree_with(0.0, 1.5);
        let at = Vec2::new(100.0, 50.0);
        let mut d = Drag::begin(Kind::Scale, &t, n, Vec2::new(at.x + 10.0, at.y)).unwrap();
        match d.update(Vec2::new(at.x, at.y + 20.0)) {
            Some(("scale", Variant::Vec2(v))) => assert_eq!(v, Vec2::new(3.0, 3.0)),
            other => panic!("{other:?}"),
        }
        match d.update(Vec2::new(at.x, at.y + 1e9)) {
            Some(("scale", Variant::Vec2(v))) => assert_eq!(v, Vec2::new(1500.0, 1500.0)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn hostile_pointers_give_nothing() {
        let (t, n) = tree_with(0.0, 1.0);
        let at = Vec2::new(100.0, 50.0);
        assert!(Drag::begin(Kind::Scale, &t, n, at).is_none());
        assert!(Drag::begin(Kind::Rotate, &t, n, Vec2::new(f32::NAN, 0.0)).is_none());
        let mut d = Drag::begin(Kind::Scale, &t, n, Vec2::new(at.x + 5.0, at.y)).unwrap();
        assert!(d.update(at).is_none());
        assert!(d.update(Vec2::new(f32::INFINITY, 0.0)).is_none());
        assert!(d.update(Vec2::new(f32::NAN, 1.0)).is_none());
    }

    #[test]
    fn the_scale_handle_takes_the_far_corner_and_the_turn_one_sits_above() {
        let o = Vec2::new(0.0, 0.0);
        let corners = [
            Vec2::new(0.0, 0.0),
            Vec2::new(30.0, 40.0),
            Vec2::new(10.0, 0.0),
        ];
        let (far, turn) = handles(o, Vec2::new(0.0, -1.0), &corners, 20.0).unwrap();
        assert_eq!(far, Vec2::new(30.0, 40.0));
        // Nothing of the outline is above the origin, so the turn handle stays close to it.
        assert_eq!(turn, Vec2::new(0.0, -20.0));
        assert!(handles(o, Vec2::ZERO, &corners, 20.0).is_none());
        assert!(handles(o, Vec2::new(0.0, -1.0), &[], 20.0).is_none());
    }
}
