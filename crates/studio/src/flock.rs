// SPDX-License-Identifier: MIT
//! Turning and stretching several picked nodes of the 2D view as one, about the middle of the box
//! around them all.
//!
//! As with one node, a drag starts from what the nodes were when it began, so nothing drifts.

use crate::gizmo::Kind;
use orbe_core::{Handle, Variant};
use orbe_math::{Transform2D, Vec2};
use orbe_scene::{Node, SceneTree};
use std::f32::consts::PI;

/// Smallest and largest factor one drag may scale by.
const MIN_FACTOR: f32 = 0.001;
const MAX_FACTOR: f32 = 1000.0;
/// A pointer closer than this to the middle (world units) gives no direction or ratio.
const MIN_DISTANCE: f32 = 1e-3;

/// The picked nodes that a handle takes: the ones with a place of their own in the view, none of
/// them inside another. A control in a container is where the container puts it, so it is left out.
/// Empty when fewer than two are left.
pub fn held(editor: &orbe_editor::Editor) -> Vec<Handle<Node>> {
    if editor.selected_count() < 2 {
        return Vec::new();
    }
    let tree = editor.tree();
    let is = |h: Handle<Node>, class: &str| {
        let node = tree.node(h);
        node.is_some_and(|n| orbe_classes::is_a(n.kind(), class))
    };
    let mut nodes = editor.picked();
    nodes.retain(|&h| {
        let parent = tree.node(h).and_then(Node::parent);
        let contained = parent.is_some_and(|p| is(p, "Container"));
        !contained && (is(h, "Node2D") || is(h, "Control"))
    });
    if nodes.len() < 2 {
        nodes.clear();
    }
    nodes
}

/// A node as it was when the drag began.
#[derive(Clone, Debug, PartialEq)]
struct Member {
    node: Handle<Node>,
    /// Its place as its parent sees it, and in the world.
    position: Vec2,
    place: Vec2,
    rotation: f32,
    scale: Vec2,
    parent_inverse: Transform2D,
    /// -1 when the parent mirrors the world, which turns a turn the other way round.
    flip: f32,
    /// A layer of tiles goes along but is not turned or stretched itself.
    fixed: bool,
}

/// A drag of several nodes by one handle.
#[derive(Clone, Debug, PartialEq)]
pub struct Flock {
    kind: Kind,
    middle: Vec2,
    start_distance: f32,
    last_angle: f32,
    turned: f32,
    members: Vec<Member>,
}

impl Flock {
    /// Starts dragging `nodes` about `middle` with the pointer at `pointer`, both in the world.
    /// `None` when the pointer is on the middle, something is not finite or no node can move.
    pub fn begin(
        kind: Kind,
        tree: &SceneTree,
        nodes: &[Handle<Node>],
        middle: Vec2,
        pointer: Vec2,
    ) -> Option<Flock> {
        let arm = pointer - middle;
        let start_distance = arm.length();
        if !start_distance.is_finite() || start_distance < MIN_DISTANCE {
            return None;
        }
        let vector = |h, key: &str, or: Vec2| match tree.property(h, key) {
            Some(Variant::Vec2(v)) if v.is_finite() => *v,
            _ => or,
        };
        let members: Vec<Member> = nodes
            .iter()
            .filter_map(|&node| {
                let parent = orbe_render::parent_world(tree, node);
                let place = orbe_render::world_transform(tree, node).apply(Vec2::ZERO);
                let rotation = match tree.property(node, "rotation") {
                    Some(Variant::Float(a)) if a.is_finite() => *a as f32,
                    Some(Variant::Int(a)) => *a as f32,
                    _ => 0.0,
                };
                place.is_finite().then_some(Member {
                    node,
                    position: vector(node, "position", Vec2::ZERO),
                    place,
                    rotation,
                    scale: vector(node, "scale", Vec2::ONE),
                    parent_inverse: parent.inverse()?,
                    flip: if parent.determinant() < 0.0 {
                        -1.0
                    } else {
                        1.0
                    },
                    fixed: orbe_tiles::is_layer(tree.node(node)?.kind()),
                })
            })
            .collect();
        (!members.is_empty()).then_some(Flock {
            kind,
            middle,
            start_distance,
            last_angle: arm.y.atan2(arm.x),
            turned: 0.0,
            members,
        })
    }

    /// The point everything turns and stretches about, in the world.
    pub fn middle(&self) -> Vec2 {
        self.middle
    }

    /// What every node gets with the pointer now at `pointer`, in steps of fifteen degrees or of a
    /// tenth when `stepped`. Nothing when the pointer gives no usable value.
    pub fn update(
        &mut self,
        pointer: Vec2,
        stepped: bool,
    ) -> Vec<(Handle<Node>, &'static str, Variant)> {
        let arm = pointer - self.middle;
        let distance = arm.length();
        if !distance.is_finite() || distance < MIN_DISTANCE {
            return Vec::new();
        }
        let (mut turn, mut factor) = (0.0, 1.0);
        match self.kind {
            Kind::Rotate => {
                let now = arm.y.atan2(arm.x);
                // By the short way, so crossing the half-turn does not jump.
                let step = now - self.last_angle;
                self.turned += step - 2.0 * PI * (step / (2.0 * PI)).round();
                self.last_angle = now;
                turn = self.turned;
                if stepped {
                    turn = (turn / (PI / 12.0)).round() * (PI / 12.0);
                }
            }
            Kind::Scale => {
                factor = (distance / self.start_distance).clamp(MIN_FACTOR, MAX_FACTOR);
                if stepped {
                    factor = ((factor * 10.0).round() / 10.0).max(0.1);
                }
            }
        }
        let (sin, cos) = turn.sin_cos();
        let mut out = Vec::with_capacity(self.members.len() * 2);
        for m in &self.members {
            let from = m.place - self.middle;
            let to = Vec2::new(from.x * cos - from.y * sin, from.x * sin + from.y * cos) * factor;
            let position = m.position + m.parent_inverse.apply_vector(to - from);
            if !position.is_finite() {
                continue;
            }
            out.push((m.node, "position", Variant::Vec2(position)));
            if m.fixed {
                continue;
            }
            match self.kind {
                Kind::Rotate => {
                    let now = f64::from(m.rotation + m.flip * turn);
                    out.push((m.node, "rotation", Variant::Float(now)));
                }
                Kind::Scale => {
                    let scale = m.scale * factor;
                    if scale.is_finite() {
                        out.push((m.node, "scale", Variant::Vec2(scale)));
                    }
                }
            }
        }
        out
    }
}

/// Where the handles of a group are, in screen points, from the corners of everything in it: the
/// box around it all, its middle, and the handle to turn it, `beyond` its upper edge. The handle
/// to stretch it is the lower right corner of the box.
pub fn handles(corners: &[Vec2], beyond: f32) -> Option<([Vec2; 2], Vec2, Vec2)> {
    let mut seen = corners.iter().copied().filter(|c| c.is_finite());
    let first = seen.next()?;
    let (low, high) = seen.fold((first, first), |(a, b), c| {
        (
            Vec2::new(a.x.min(c.x), a.y.min(c.y)),
            Vec2::new(b.x.max(c.x), b.y.max(c.y)),
        )
    });
    let middle = (low + high) * 0.5;
    let turn = Vec2::new(middle.x, low.y - beyond);
    Some(([low, high], middle, turn))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A at (-10, 0) and B at (10, 0) in the world, B inside a parent twice as big and mirrored.
    fn scene() -> (SceneTree, Vec<Handle<Node>>) {
        let tree = SceneTree::from_text(
            "orbe_scene 1\nnode \"Root\" \"Node2D\"\n\
             node \"A\" \"Sprite2D\" parent \".\"\nposition = vec2(-10, 0)\n\
             node \"P\" \"Node2D\" parent \".\"\nscale = vec2(-2, 2)\n\
             node \"B\" \"Sprite2D\" parent \"P\"\nposition = vec2(-5, 0)\nrotation = 0.25\n",
        )
        .unwrap();
        let find = |path| tree.find(tree.root(), path).unwrap();
        let nodes = vec![find("A"), find("P/B")];
        (tree, nodes)
    }

    fn moved(tree: &mut SceneTree, values: Vec<(Handle<Node>, &'static str, Variant)>) {
        for (h, key, value) in values {
            tree.set_property(h, key, value).unwrap();
        }
    }

    fn place(tree: &SceneTree, h: Handle<Node>) -> Vec2 {
        orbe_render::world_transform(tree, h).apply(Vec2::ZERO)
    }

    fn near(a: Vec2, b: Vec2) {
        assert!((a - b).length() < 1e-3, "{a:?} {b:?}");
    }

    #[test]
    fn a_quarter_turn_takes_everything_round_the_middle() {
        let (mut t, nodes) = scene();
        let arm = |h: Handle<Node>, t: &SceneTree| {
            orbe_render::world_transform(t, h).apply_vector(Vec2::new(1.0, 0.0))
        };
        let before = arm(nodes[1], &t);
        let mut f =
            Flock::begin(Kind::Rotate, &t, &nodes, Vec2::ZERO, Vec2::new(40.0, 0.0)).unwrap();
        let values = f.update(Vec2::new(0.0, 40.0), false);
        moved(&mut t, values);
        near(place(&t, nodes[0]), Vec2::new(0.0, -10.0));
        near(place(&t, nodes[1]), Vec2::new(0.0, 10.0));
        // Whatever mirrors it, what it shows has turned the same way as its place.
        near(arm(nodes[1], &t), Vec2::new(-before.y, before.x));
    }

    #[test]
    fn stretching_spreads_the_places_and_the_sizes() {
        let (mut t, nodes) = scene();
        let mut f =
            Flock::begin(Kind::Scale, &t, &nodes, Vec2::ZERO, Vec2::new(0.0, 10.0)).unwrap();
        let values = f.update(Vec2::new(0.0, 15.2), true);
        moved(&mut t, values);
        near(place(&t, nodes[0]), Vec2::new(-15.0, 0.0));
        near(place(&t, nodes[1]), Vec2::new(15.0, 0.0));
        assert_eq!(
            t.property(nodes[0], "scale"),
            Some(&Variant::Vec2(Vec2::new(1.5, 1.5)))
        );
    }

    #[test]
    fn turns_are_stepped_and_go_past_the_half_turn() {
        let (t, nodes) = scene();
        let at = |a: f32| Vec2::new(a.cos(), a.sin()) * 30.0;
        let mut f = Flock::begin(Kind::Rotate, &t, &nodes, Vec2::ZERO, at(0.0)).unwrap();
        let mut last = Vec::new();
        for i in 1..=20 {
            last = f.update(at(i as f32 * 0.2), true);
        }
        let turn = last
            .iter()
            .find(|(h, k, _)| *h == nodes[0] && *k == "rotation");
        let Some((_, _, Variant::Float(a))) = turn else {
            panic!("{last:?}")
        };
        // Four radians, to the nearest fifteen degrees.
        assert!((a - 225.0_f64.to_radians()).abs() < 1e-4, "{a}");
    }

    #[test]
    fn a_layer_of_tiles_goes_along_without_turning() {
        let tree = SceneTree::from_text(
            "orbe_scene 1\nnode \"Root\" \"Node2D\"\n\
             node \"T\" \"TileMapLayer\" parent \".\"\nposition = vec2(10, 0)\n",
        )
        .unwrap();
        let t = tree.find(tree.root(), "T").unwrap();
        let mut f =
            Flock::begin(Kind::Rotate, &tree, &[t], Vec2::ZERO, Vec2::new(5.0, 0.0)).unwrap();
        let values = f.update(Vec2::new(0.0, 5.0), false);
        assert!(values.iter().all(|(_, key, _)| *key == "position"));
        assert_eq!(values.len(), 1);
    }

    #[test]
    fn hostile_pointers_give_nothing() {
        let (t, nodes) = scene();
        let begin = |at| Flock::begin(Kind::Scale, &t, &nodes, Vec2::ZERO, at);
        assert!(begin(Vec2::ZERO).is_none());
        assert!(begin(Vec2::new(f32::NAN, 0.0)).is_none());
        let mut f = begin(Vec2::new(1.0, 0.0)).unwrap();
        assert!(f.update(Vec2::ZERO, false).is_empty());
        assert!(f.update(Vec2::new(f32::INFINITY, 0.0), true).is_empty());
        assert!(Flock::begin(Kind::Scale, &t, &[], Vec2::ZERO, Vec2::ONE).is_none());
    }

    #[test]
    fn the_handles_are_round_everything() {
        let corners = [
            Vec2::new(0.0, 10.0),
            Vec2::new(40.0, 0.0),
            Vec2::new(f32::NAN, 90.0),
        ];
        let ([low, high], middle, turn) = handles(&corners, 26.0).unwrap();
        assert_eq!((low, high), (Vec2::ZERO, Vec2::new(40.0, 10.0)));
        assert_eq!(middle, Vec2::new(20.0, 5.0));
        assert_eq!(turn, Vec2::new(20.0, -26.0));
        assert!(handles(&[], 26.0).is_none());
    }

    #[test]
    fn only_what_has_a_place_of_its_own_is_held() {
        let tree = SceneTree::from_text(
            "orbe_scene 1\nnode \"Root\" \"Node2D\"\n\
             node \"A\" \"Sprite2D\" parent \".\"\n\
             node \"Box\" \"VBoxContainer\" parent \".\"\n\
             node \"In\" \"Label\" parent \"Box\"\n\
             node \"T\" \"Timer\" parent \".\"\n\
             node \"L\" \"Label\" parent \".\"\n",
        )
        .unwrap();
        let find = |path| tree.find(tree.root(), path).unwrap();
        let (a, inside, timer, label) = (find("A"), find("Box/In"), find("T"), find("L"));
        let mut editor = orbe_editor::Editor::from_tree(tree);
        editor.select_all_of(&[a, inside, timer]);
        assert!(held(&editor).is_empty());
        editor.select_all_of(&[a, inside, timer, label]);
        let mut found = held(&editor);
        found.sort_by_key(|h| *h != a);
        assert_eq!(found, vec![a, label]);
    }
}
