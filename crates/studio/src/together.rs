// SPDX-License-Identifier: MIT
//! Editing several picked nodes as one: a field changed in the inspector reaches every node that
//! has it, and the handles of the 3D view move, turn and stretch them all about their middle.

use crate::gizmo3d::{Axis, Grab, Tool};
use crate::inspector::{self, Field};
use orbe_collision::space::{parent_transform, vector, world_transform, Pose};
use orbe_core::{Handle, Variant};
use orbe_math::{Mat4, Quat, Vec2, Vec3};
use orbe_render3d::Ray;
use orbe_scene::{Node, SceneTree};

/// Whether two numbers are the same but for what turning degrees into radians and back loses.
fn same(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1.0e-6 * a.abs().max(1.0)
}

/// What a node that has `theirs` gets when the field shown goes from `old` to `new`: only the part
/// that changed, so typing a height leaves every node its own width.
pub fn merged(field: Field, old: &Variant, new: &Variant, theirs: &Variant) -> Variant {
    let part = |o: f32, n: f32, t: f32| if same(o, n) { t } else { n };
    match (old, new, theirs) {
        (Variant::Vec2(o), Variant::Vec2(n), Variant::Vec2(t)) => {
            Variant::Vec2(Vec2::new(part(o.x, n.x, t.x), part(o.y, n.y, t.y)))
        }
        (Variant::Vec3(o), Variant::Vec3(n), Variant::Vec3(t)) => Variant::Vec3(Vec3::new(
            part(o.x, n.x, t.x),
            part(o.y, n.y, t.y),
            part(o.z, n.z, t.z),
        )),
        (Variant::Int(o), Variant::Int(n), Variant::Int(t)) if field == Field::Layers => {
            // Only the boxes that were ticked or cleared.
            let changed = o ^ n;
            Variant::Int((t & !changed) | (n & changed))
        }
        _ if field == Field::Rect => match (old.as_rect(), new.as_rect(), theirs.as_rect()) {
            (Some(o), Some(n), Some(t)) => {
                let mut out = t;
                for ((out, o), n) in out.iter_mut().zip(o).zip(n) {
                    *out = part(o, n, *out);
                }
                Variant::rect(out)
            }
            _ => new.clone(),
        },
        _ => new.clone(),
    }
}

/// Which parts of a value differ between two nodes, a bit for each; the first one for a value that
/// has no parts.
pub fn unlike(field: Field, a: &Variant, b: &Variant) -> u8 {
    let bits = |pairs: &[(f32, f32)]| {
        let differ = pairs.iter().enumerate().filter(|(_, (a, b))| !same(*a, *b));
        differ.fold(0, |all, (i, _)| all | 1 << i)
    };
    match (a, b) {
        (Variant::Vec2(a), Variant::Vec2(b)) => bits(&[(a.x, b.x), (a.y, b.y)]),
        (Variant::Vec3(a), Variant::Vec3(b)) => bits(&[(a.x, b.x), (a.y, b.y), (a.z, b.z)]),
        _ if field == Field::Rect => match (a.as_rect(), b.as_rect()) {
            (Some([ax, ay, aw, ah]), Some([bx, by, bw, bh])) => {
                bits(&[(ax, bx), (ay, by), (aw, bw), (ah, bh)])
            }
            _ => u8::from(a != b),
        },
        _ => u8::from(a != b),
    }
}

/// What the other picked nodes get when the inspector sets `key` of `node` to `value`.
pub fn spread(
    tree: &SceneTree,
    node: Handle<Node>,
    others: &[Handle<Node>],
    key: &str,
    value: &Variant,
) -> Vec<(Handle<Node>, Variant)> {
    let root = tree.root();
    let has = |h: Handle<Node>| {
        let (field, default) = inspector::field_of(tree.node(h)?.kind(), h == root, key)?;
        let now = tree.property(h, key).unwrap_or(&default);
        Some((field, inspector::shown(field, now, &default)))
    };
    if key == orbe_render3d::PAINT_VALUES {
        // Those that wear the same paint get what changed of its settings.
        let Variant::Dict(new) = value else {
            return Vec::new();
        };
        let old = crate::coats::set_of(tree, node);
        let worn = tree.property(node, orbe_render3d::PAINT);
        let same = |h: &&Handle<Node>| tree.property(**h, orbe_render3d::PAINT) == worn;
        let all = others.iter().filter(same);
        return all
            .map(|&h| {
                let theirs = crate::coats::set_of(tree, h);
                (h, Variant::Dict(crate::coats::merged(&old, new, &theirs)))
            })
            .collect();
    }
    let Some((field, old)) = has(node) else {
        return Vec::new();
    };
    others
        .iter()
        .filter_map(|&h| {
            // A property of the same name that holds something else is another property.
            let (theirs, now) = has(h).filter(|(f, _)| f.alike(field))?;
            Some((h, merged(theirs, &old, value, &now)))
        })
        .collect()
}

/// The nodes that a handle of the 3D view takes: the picked ones that have a place in space, but
/// those that go along with another; the selected one when that leaves none.
pub fn held(editor: &orbe_editor::Editor) -> Vec<Handle<Node>> {
    let tree = editor.tree();
    let mut nodes = Vec::new();
    if editor.selected_count() > 1 {
        nodes = editor.picked();
        nodes.retain(|h| {
            let kind = tree.node(*h).map(Node::kind);
            kind.is_some_and(|k| orbe_classes::is_a(k, "Node3D"))
        });
    }
    if nodes.is_empty() {
        nodes.extend(editor.selection());
    }
    nodes
}

/// The point in the middle of the places of `nodes`.
pub fn middle(tree: &SceneTree, nodes: &[Handle<Node>]) -> Option<Vec3> {
    let places: Vec<Vec3> = nodes
        .iter()
        .map(|&h| world_transform(tree, h).transform_point(Vec3::ZERO))
        .filter(|p| p.is_finite())
        .collect();
    let sum = places.iter().fold(Vec3::ZERO, |a, b| a + *b);
    (!places.is_empty()).then(|| sum * (1.0 / places.len() as f32))
}

/// A node as it was when the drag began.
#[derive(Clone, Debug, PartialEq)]
struct Member {
    node: Handle<Node>,
    place: Vec3,
    turn: Quat,
    scale: Vec3,
    parent_inverse: Mat4,
}

/// A drag of several nodes by one handle.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    grab: Grab,
    axis: Vec3,
    middle: Vec3,
    members: Vec<Member>,
}

impl Group {
    /// Starts dragging `nodes`, none of them inside another, by the `axis` handle at their middle.
    pub fn begin(
        tree: &SceneTree,
        nodes: &[Handle<Node>],
        mode: Tool,
        axis: Axis,
        ray: &Ray,
    ) -> Option<Group> {
        let middle = middle(tree, nodes)?;
        let members: Vec<Member> = nodes
            .iter()
            .filter_map(|&node| {
                let pose = Pose::of(tree, node)?;
                Some(Member {
                    node,
                    place: pose.position,
                    turn: pose.rotation,
                    scale: vector(tree, node, "scale").unwrap_or(Vec3::ONE),
                    parent_inverse: parent_transform(tree, node).inverse()?,
                })
            })
            .collect();
        let grab = Grab::begin(middle, mode, axis, ray)?;
        (!members.is_empty()).then_some(Group {
            grab,
            axis: axis.direction(),
            middle,
            members,
        })
    }

    /// What every node gets when the pointer's ray is now `ray`, in round steps when `stepped`.
    pub fn update(
        &mut self,
        ray: &Ray,
        stepped: bool,
    ) -> Vec<(Handle<Node>, &'static str, Variant)> {
        let Some(mut by) = self.grab.update(ray) else {
            return Vec::new();
        };
        let mode = self.grab.mode();
        if stepped {
            by = crate::app::snap::snapped(mode, by);
        }
        let mut out = Vec::new();
        for m in &self.members {
            let from = m.place - self.middle;
            let mut put = |key, v: Vec3| {
                if v.is_finite() {
                    out.push((m.node, key, Variant::Vec3(v)));
                }
            };
            let place = |world: Vec3| m.parent_inverse.transform_point(world);
            match mode {
                Tool::Move => put("position", place(m.place + self.axis * by)),
                Tool::Scale => {
                    let along = self.axis * (from.dot(self.axis) * (by - 1.0));
                    put("position", place(m.place + along));
                    // A node turned to a side stretches along its own nearest axis: it cannot be
                    // slanted.
                    let own = m.turn.conjugate().rotate(self.axis);
                    let (x, y, z) = (own.x.abs(), own.y.abs(), own.z.abs());
                    let mut scale = m.scale;
                    if x >= y && x >= z {
                        scale.x *= by;
                    } else if y >= z {
                        scale.y *= by;
                    } else {
                        scale.z *= by;
                    }
                    put("scale", scale);
                }
                Tool::Rotate => {
                    let Some(turn) = Quat::from_axis_angle(self.axis, by) else {
                        continue;
                    };
                    put("position", place(self.middle + turn.rotate(from)));
                    let now = turn * m.turn;
                    let local = Quat::from_axes(
                        m.parent_inverse.transform_vector(now.rotate(Vec3::X)),
                        m.parent_inverse.transform_vector(now.rotate(Vec3::Y)),
                    );
                    if let Some(local) = local {
                        put("rotation", local.to_euler());
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32, z: f32) -> Variant {
        Variant::Vec3(Vec3::new(x, y, z))
    }

    /// Two boxes, the second inside a parent that is twice as big and turned a quarter.
    fn scene() -> (SceneTree, Vec<Handle<Node>>) {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let a = t.add_child(t.root(), "A", "MeshInstance3D").unwrap();
        t.set_property(a, "position", at(-2.0, 0.0, 0.0)).unwrap();
        let holder = t.add_child(t.root(), "Holder", "Node3D").unwrap();
        t.set_property(holder, "scale", at(2.0, 2.0, 2.0)).unwrap();
        t.set_property(
            holder,
            "rotation",
            at(0.0, std::f32::consts::FRAC_PI_2, 0.0),
        )
        .unwrap();
        let b = t.add_child(holder, "B", "MeshInstance3D").unwrap();
        t.set_property(b, "position", at(0.0, 0.0, 1.0)).unwrap();
        (t, vec![a, b])
    }

    /// The pointer looking down at `x`, `z` from above.
    fn over(x: f32, z: f32) -> Ray {
        Ray {
            origin: Vec3::new(x, 20.0, z),
            direction: -Vec3::Y,
        }
    }

    fn apply(t: &mut SceneTree, values: Vec<(Handle<Node>, &'static str, Variant)>) {
        for (h, key, v) in values {
            t.set_property(h, key, v).unwrap();
        }
    }

    fn close(a: Vec3, b: Vec3) {
        assert!((a - b).length() < 1.0e-3, "{a:?} {b:?}");
    }

    fn place(t: &SceneTree, h: Handle<Node>) -> Vec3 {
        Pose::of(t, h).unwrap().position
    }

    #[test]
    fn several_nodes_slide_together_whatever_holds_them() {
        let (mut t, nodes) = scene();
        close(place(&t, nodes[1]), Vec3::new(2.0, 0.0, 0.0));
        close(middle(&t, &nodes).unwrap(), Vec3::ZERO);
        let mut g = Group::begin(&t, &nodes, Tool::Move, Axis::Z, &over(0.0, 1.0)).unwrap();
        apply(&mut t, g.update(&over(0.0, 4.2), false));
        close(place(&t, nodes[0]), Vec3::new(-2.0, 0.0, 3.2));
        close(place(&t, nodes[1]), Vec3::new(2.0, 0.0, 3.2));
        // In steps the distance is round, not each place.
        apply(&mut t, g.update(&over(0.0, 4.2), true));
        close(place(&t, nodes[0]), Vec3::new(-2.0, 0.0, 3.0));
    }

    #[test]
    fn several_nodes_turn_about_their_middle() {
        let (mut t, nodes) = scene();
        let before = Pose::of(&t, nodes[1]).unwrap().rotation.rotate(Vec3::X);
        let mut g = Group::begin(&t, &nodes, Tool::Rotate, Axis::Y, &over(3.0, 0.0)).unwrap();
        // A quarter turn about up takes x to minus z.
        apply(&mut t, g.update(&over(0.0, -3.0), false));
        close(place(&t, nodes[0]), Vec3::new(0.0, 0.0, 2.0));
        close(place(&t, nodes[1]), Vec3::new(0.0, 0.0, -2.0));
        let after = Pose::of(&t, nodes[1]).unwrap().rotation.rotate(Vec3::X);
        close(after, Vec3::new(before.z, before.y, -before.x));
    }

    #[test]
    fn several_nodes_spread_and_grow_along_the_axis_that_is_pulled() {
        let (mut t, nodes) = scene();
        let mut g = Group::begin(&t, &nodes, Tool::Scale, Axis::X, &over(1.0, 0.0)).unwrap();
        apply(&mut t, g.update(&over(2.0, 0.0), false));
        close(place(&t, nodes[0]), Vec3::new(-4.0, 0.0, 0.0));
        close(place(&t, nodes[1]), Vec3::new(4.0, 0.0, 0.0));
        // The second is turned a quarter, so what lies along the world's x is its own z.
        assert_eq!(t.property(nodes[0], "scale"), Some(&at(2.0, 1.0, 1.0)));
        assert_eq!(t.property(nodes[1], "scale"), Some(&at(1.0, 1.0, 2.0)));
    }

    #[test]
    fn a_change_reaches_the_others_without_what_did_not_change() {
        let (mut t, nodes) = scene();
        let light = t.add_child(t.root(), "Sun", "DirectionalLight3D").unwrap();
        let plain = t.add_child(t.root(), "Plain", "Node").unwrap();
        let others = [nodes[1], light, plain];
        let got = spread(&t, nodes[0], &others, "position", &at(-2.0, 5.0, 0.0));
        // A plain node has no place, and the light had none written.
        assert_eq!(
            got,
            vec![(nodes[1], at(0.0, 5.0, 1.0)), (light, at(0.0, 5.0, 0.0))]
        );
        let layers = merged(
            Field::Layers,
            &Variant::Int(0b0011),
            &Variant::Int(0b0110),
            &Variant::Int(0b1001),
        );
        assert_eq!(layers, Variant::Int(0b1100));
        assert_eq!(
            unlike(Field::Vec3, &at(1.0, 2.0, 3.0), &at(1.0, 0.0, 4.0)),
            0b110
        );
    }
}
