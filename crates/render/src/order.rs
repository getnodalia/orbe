// SPDX-License-Identifier: MIT
//! Which of the shapes at the same height is painted first. It is the order of the tree unless a
//! node asks for another: `y_sort_enabled` paints what is lower on the screen later, so that who
//! stands in front covers who is behind, and `show_behind_parent` paints a child before its parent.

use crate::draw::{DrawItem, Shape};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use std::collections::HashMap;

type Painted = (DrawItem, Handle<Node>);

/// Notes, while the shapes are made, whether any node asks for another order.
#[derive(Default)]
pub(crate) struct Order {
    asked: bool,
    /// How low on the screen each node inside a sorted one is.
    low: HashMap<Handle<Node>, f32>,
}

fn on(tree: &SceneTree, h: Handle<Node>, key: &str) -> bool {
    matches!(tree.property(h, key), Some(Variant::Bool(true)))
}

/// What is painted next.
enum Step {
    /// A node and all it holds.
    Whole(Handle<Node>),
    /// The shapes of the node alone.
    Own(Handle<Node>),
    /// One shape.
    One(usize),
}

impl Order {
    /// Takes note of `h`, whose origin is at `low` on the screen. Parents come before children.
    pub(crate) fn note(&mut self, tree: &SceneTree, h: Handle<Node>, low: f32) {
        self.asked |= on(tree, h, "y_sort_enabled") || on(tree, h, "show_behind_parent");
        if self.asked {
            self.low.insert(h, low);
        }
    }

    /// `items` in the order they are painted in, for those at the same height.
    pub(crate) fn sorted(&self, tree: &SceneTree, items: Vec<Painted>) -> Vec<Painted> {
        if !self.asked {
            return items;
        }
        let mut own: HashMap<Handle<Node>, Vec<usize>> = HashMap::new();
        for (i, (_, node)) in items.iter().enumerate() {
            own.entry(*node).or_default().push(i);
        }
        let mut place = vec![usize::MAX; items.len()];
        let mut next = 0;
        let mut put = |i: usize| {
            if let Some(p) = place.get_mut(i).filter(|p| **p == usize::MAX) {
                *p = next;
                next += 1;
            }
        };
        let mut todo = vec![Step::Whole(tree.root())];
        while let Some(step) = todo.pop() {
            match step {
                Step::One(i) => put(i),
                Step::Own(h) => own.get(&h).into_iter().flatten().for_each(|i| put(*i)),
                Step::Whole(h) if on(tree, h, "y_sort_enabled") => {
                    let mut inside = self.inside(tree, h, &items, &own);
                    // What is at the same height stays in the order of the tree.
                    inside.sort_by(|a, b| a.0.total_cmp(&b.0));
                    todo.extend(inside.into_iter().rev().map(|(_, step)| step));
                }
                Step::Whole(h) => {
                    let children = tree.node(h).map_or(&[][..], Node::children);
                    let (behind, before): (Vec<Handle<Node>>, Vec<_>) = children
                        .iter()
                        .copied()
                        .partition(|c| on(tree, *c, "show_behind_parent"));
                    todo.extend(before.into_iter().rev().map(Step::Whole));
                    todo.push(Step::Own(h));
                    todo.extend(behind.into_iter().rev().map(Step::Whole));
                }
            }
        }
        // What no node of the tree painted stays last, as it came.
        let mut both: Vec<(usize, Painted)> = place.into_iter().zip(items).collect();
        both.sort_by_key(|(place, _)| *place);
        both.into_iter().map(|(_, item)| item).collect()
    }

    /// What is sorted together with `h`: itself, its children and those of the sorted ones.
    fn inside(
        &self,
        tree: &SceneTree,
        h: Handle<Node>,
        items: &[Painted],
        own: &HashMap<Handle<Node>, Vec<usize>>,
    ) -> Vec<(f32, Step)> {
        let low = |h: Handle<Node>| self.low.get(&h).copied().unwrap_or(0.0);
        let mut out = Vec::new();
        let mut nodes = vec![h];
        while let Some(n) = nodes.pop() {
            if n != h && !on(tree, n, "y_sort_enabled") {
                out.push((low(n), Step::Whole(n)));
                continue;
            }
            if tree.node(n).is_some_and(|n| orbe_tiles::is_layer(n.kind())) {
                // Every tile stands on its own.
                let origin = match tree.property(n, "y_sort_origin") {
                    Some(Variant::Int(i)) => *i as f32,
                    Some(Variant::Float(f)) => *f as f32,
                    _ => 0.0,
                };
                for i in own.get(&n).into_iter().flatten() {
                    let middle = items.get(*i).map_or(0.0, |(item, _)| middle(item));
                    out.push((middle + origin, Step::One(*i)));
                }
            } else {
                out.push((low(n), Step::Own(n)));
            }
            let children = tree.node(n).map_or(&[][..], Node::children);
            nodes.extend(children.iter().rev());
        }
        out
    }
}

/// How low the middle of a tile is.
fn middle(item: &DrawItem) -> f32 {
    let half = match &item.shape {
        Shape::Rect(size) | Shape::Sprite { size, .. } => Vec2::new(size.x / 2.0, size.y / 2.0),
        Shape::Polygon(_) | Shape::Faces(_) => Vec2::ZERO,
    };
    item.world.apply(half).y
}

#[cfg(test)]
mod tests {
    use crate::draw::{build_draw_list, build_with_nodes};
    use crate::Textures;
    use orbe_core::{Handle, Variant};
    use orbe_math::{Color, Vec2};
    use orbe_scene::{Node, SceneTree};

    fn square(tree: &mut SceneTree, parent: Handle<Node>, name: &str, y: f32) -> Handle<Node> {
        let h = tree.add_child(parent, name, "ColorRect").unwrap();
        for (key, value) in [
            ("position", Variant::Vec2(Vec2::new(0.0, y))),
            ("size", Variant::Vec2(Vec2::new(10.0, 10.0))),
        ] {
            tree.set_property(h, key, value).unwrap();
        }
        h
    }

    fn painted(tree: &SceneTree) -> Vec<String> {
        let (_, nodes) = build_with_nodes(tree, &Textures::new());
        nodes
            .into_iter()
            .map(|h| tree.node(h).unwrap().name().to_string())
            .collect()
    }

    fn turn_on(tree: &mut SceneTree, h: Handle<Node>, key: &str) {
        tree.set_property(h, key, Variant::Bool(true)).unwrap();
    }

    #[test]
    fn who_stands_lower_is_painted_over_who_is_behind() {
        let mut t = SceneTree::new("World", "Node2D").unwrap();
        let root = t.root();
        let low = square(&mut t, root, "Low", 50.0);
        square(&mut t, root, "High", 10.0);
        square(&mut t, low, "Hat", -90.0);
        assert_eq!(painted(&t), ["Low", "Hat", "High"]);
        turn_on(&mut t, root, "y_sort_enabled");
        // The hat goes with who wears it, wherever it is.
        assert_eq!(painted(&t), ["High", "Low", "Hat"]);
        // A group that is sorted too mixes what it holds with the others.
        let group = t.add_child(root, "Group", "Node2D").unwrap();
        square(&mut t, group, "Between", 30.0);
        square(&mut t, group, "Last", 70.0);
        assert_eq!(painted(&t), ["Between", "Last", "High", "Low", "Hat"]);
        turn_on(&mut t, group, "y_sort_enabled");
        assert_eq!(painted(&t), ["High", "Between", "Low", "Hat", "Last"]);
        // Height still wins.
        t.set_property(low, "z_index", Variant::Int(-1)).unwrap();
        assert_eq!(painted(&t), ["Low", "Hat", "High", "Between", "Last"]);
    }

    #[test]
    fn the_tiles_of_a_sorted_layer_stand_on_their_own() {
        let mut t = SceneTree::new("World", "Node2D").unwrap();
        let root = t.root();
        let layer = t.add_child(root, "Walls", "TileMapLayer").unwrap();
        for (key, value) in [
            ("color", Variant::Color(Color::new(1.0, 1.0, 1.0, 1.0))),
            ("tile_size", Variant::Vec2(Vec2::new(10.0, 10.0))),
        ] {
            t.set_property(layer, key, value).unwrap();
        }
        let cells = [((0, 0), (0, 0)), ((0, 4), (0, 0))].into_iter().collect();
        t.set_property(layer, orbe_tiles::CELLS, orbe_tiles::encode(&cells))
            .unwrap();
        square(&mut t, root, "Hero", 20.0);
        turn_on(&mut t, root, "y_sort_enabled");
        assert_eq!(painted(&t), ["Walls", "Walls", "Hero"]);
        turn_on(&mut t, layer, "y_sort_enabled");
        assert_eq!(painted(&t), ["Walls", "Hero", "Walls"]);
        t.set_property(layer, "y_sort_origin", Variant::Int(-30))
            .unwrap();
        assert_eq!(painted(&t), ["Walls", "Walls", "Hero"]);
    }

    #[test]
    fn a_child_is_painted_behind_its_parent() {
        let mut t = SceneTree::new("World", "Node2D").unwrap();
        let root = t.root();
        let body = square(&mut t, root, "Body", 0.0);
        square(&mut t, body, "Face", 0.0);
        let cape = square(&mut t, body, "Cape", 0.0);
        square(&mut t, cape, "Seam", 0.0);
        square(&mut t, root, "Next", 0.0);
        turn_on(&mut t, cape, "show_behind_parent");
        assert_eq!(painted(&t), ["Cape", "Seam", "Body", "Face", "Next"]);
    }

    #[test]
    fn a_tint_of_its_own_is_not_passed_on_and_a_height_can_be_counted_from_the_ground() {
        let mut t = SceneTree::new("World", "Node2D").unwrap();
        let root = t.root();
        let body = square(&mut t, root, "Body", 0.0);
        let face = square(&mut t, body, "Face", 0.0);
        let half = |r, a| Variant::Color(Color::new(r, 1.0, 1.0, a));
        t.set_property(body, "modulate", half(1.0, 0.5)).unwrap();
        t.set_property(body, "self_modulate", half(0.5, 1.0))
            .unwrap();
        t.set_property(body, "z_index", Variant::Int(7)).unwrap();
        t.set_property(face, "z_index", Variant::Int(1)).unwrap();
        let seen = |t: &SceneTree| -> Vec<(i64, f32, f32)> {
            let list = build_draw_list(t);
            let items = list.items.iter();
            items.map(|i| (i.z, i.color.r, i.color.a)).collect()
        };
        assert_eq!(seen(&t), [(7, 0.5, 0.5), (8, 1.0, 0.5)]);
        t.set_property(face, "z_as_relative", Variant::Bool(false))
            .unwrap();
        assert_eq!(seen(&t), [(1, 1.0, 0.5), (7, 0.5, 0.5)]);
    }

    #[test]
    fn a_control_cuts_what_it_holds() {
        let mut t = SceneTree::new("World", "Control").unwrap();
        let root = t.root();
        let frame = square(&mut t, root, "Frame", 0.0);
        square(&mut t, frame, "Inside", 6.0);
        let tall = |t: &SceneTree| match build_draw_list(t).items.last().map(|i| i.shape.clone()) {
            Some(crate::Shape::Rect(size)) => size.y,
            other => panic!("{other:?}"),
        };
        assert_eq!(tall(&t), 10.0);
        turn_on(&mut t, frame, "clip_contents");
        assert_eq!(tall(&t), 4.0);
    }
}
