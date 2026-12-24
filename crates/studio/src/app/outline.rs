// SPDX-License-Identifier: MIT
//! Moving nodes by dragging their rows in the scene tree: onto a node to hold them, or between
//! rows to order them. A flat node stays where it was on the screen.

use super::Studio;
use egui::{pos2, Rect, Response, Stroke, Ui};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::color;
use orbe_core::{Handle, Variant};
use orbe_math::{Transform2D, Vec2};
use orbe_scene::{Node, SceneTree};

/// Where a dragged node would go, relative to the row under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Drop {
    Before,
    Into,
    After,
}

/// What dropping at `part` of a row (0 its top, 1 its bottom) does.
fn part_of(part: f32) -> Drop {
    if part < 0.25 {
        Drop::Before
    } else if part > 0.75 {
        Drop::After
    } else {
        Drop::Into
    }
}

/// The parent and place `moved` takes when dropped on `target`, or `None` when it cannot go
/// there: the root stays put and nothing goes inside itself.
fn landing(
    tree: &SceneTree,
    moved: Handle<Node>,
    target: Handle<Node>,
    drop: Drop,
) -> Option<(Handle<Node>, usize)> {
    if moved == tree.root() || tree.subtree(moved).contains(&target) {
        return None;
    }
    let node = tree.node(target)?;
    let held = |parent: Handle<Node>| -> Vec<Handle<Node>> {
        tree.node(parent)
            .map(|p| {
                p.children()
                    .iter()
                    .copied()
                    .filter(|c| *c != moved)
                    .collect()
            })
            .unwrap_or_default()
    };
    match (drop, node.parent()) {
        // Below a row that shows what it holds, the next place is inside it.
        (Drop::After, _) if !node.children().is_empty() => Some((target, 0)),
        (Drop::Before | Drop::After, Some(parent)) => {
            let at = held(parent).iter().position(|c| *c == target)?;
            Some((parent, at + usize::from(drop == Drop::After)))
        }
        _ => Some((target, held(target).len())),
    }
}

/// The `position`, `rotation` and `scale` that keep a flat node where it is once `parent` holds
/// it: only those that change.
fn staying(tree: &SceneTree, node: Handle<Node>, parent: Handle<Node>) -> Vec<(String, Variant)> {
    let flat = tree
        .node(node)
        .is_some_and(|n| orbe_classes::family(n.kind()) == orbe_classes::Family::Flat);
    if !flat || tree.node(node).and_then(Node::parent) == Some(parent) {
        return Vec::new();
    }
    let world = |h| orbe_render::world_transform(tree, h);
    let Some(inverse) = world(parent).inverse() else {
        return Vec::new();
    };
    let (was, now) = (
        orbe_collision::local_transform(tree, node),
        inverse.then(world(node)),
    );
    let parts = |t: Transform2D| {
        let across = t.x.x.hypot(t.x.y);
        let down = if across > 0.0 {
            t.determinant() / across
        } else {
            0.0
        };
        (t.origin, t.x.y.atan2(t.x.x), Vec2::new(across, down))
    };
    let (place, turn, size) = parts(now);
    let (old_place, old_turn, old_size) = parts(was);
    let near = |a: Vec2, b: Vec2| (a.x - b.x).abs() < 1.0e-4 && (a.y - b.y).abs() < 1.0e-4;
    let mut out = Vec::new();
    if place.is_finite() && !near(place, old_place) {
        out.push(("position".to_string(), Variant::Vec2(place)));
    }
    if turn.is_finite() && (turn - old_turn).abs() > 1.0e-4 {
        out.push(("rotation".to_string(), Variant::Float(f64::from(turn))));
    }
    if size.is_finite() && !near(size, old_size) {
        out.push(("scale".to_string(), Variant::Vec2(size)));
    }
    out
}

impl Studio {
    /// Makes a row of the tree a place to drag from and drop on. `own` says whether the node is
    /// one of this scene's, not one a held scene brings.
    pub(crate) fn outline_drag(
        &self,
        ui: &Ui,
        look: &Look,
        row: &Response,
        h: Handle<Node>,
        own: bool,
    ) -> Option<(Handle<Node>, Handle<Node>, Drop)> {
        if !own || self.play.is_some() {
            return None;
        }
        if h != self.editor.tree().root() {
            row.dnd_set_drag_payload(h);
        }
        let moved = *row.dnd_hover_payload::<Handle<Node>>()?;
        let pointer = ui.input(|i| i.pointer.interact_pos())?;
        let drop = part_of((pointer.y - row.rect.top()) / row.rect.height().max(1.0));
        landing(self.editor.tree(), moved, h, drop)?;
        let ink = color(look.palette.accent_default);
        let line = |y: f32| {
            let ends = [
                pos2(row.rect.left() + 8.0, y),
                pos2(row.rect.right() - 8.0, y),
            ];
            ui.painter().line_segment(ends, Stroke::new(2.0, ink));
        };
        match drop {
            Drop::Before => line(row.rect.top()),
            Drop::After => line(row.rect.bottom()),
            Drop::Into => {
                let rect: Rect = row.rect.shrink(1.0);
                ui.painter().rect_stroke(
                    rect,
                    egui::CornerRadius::same(layout::CONTROL_RADIUS),
                    Stroke::new(2.0, ink),
                    egui::StrokeKind::Inside,
                );
            }
        }
        row.dnd_release_payload::<Handle<Node>>()
            .map(|_| (moved, h, drop))
    }

    /// Moves `moved` to where dropping it on `target` puts it.
    pub(crate) fn drop_node(
        &mut self,
        moved: Handle<Node>,
        target: Handle<Node>,
        drop: Drop,
    ) -> Result<(), orbe_editor::EditError> {
        let tree = self.editor.tree();
        let Some((parent, index)) = landing(tree, moved, target, drop) else {
            return Ok(());
        };
        let held = tree.node(moved).and_then(Node::parent);
        let at = tree
            .node(parent)
            .and_then(|p| p.children().iter().position(|c| *c == moved));
        if held == Some(parent) && at == Some(index) {
            return Ok(());
        }
        let values = staying(tree, moved, parent);
        self.editor.move_node(moved, parent, index, values)
    }
}

#[cfg(test)]
mod tests {
    use super::{landing, part_of, staying, Drop};
    use orbe_core::Variant;
    use orbe_math::Vec2;
    use orbe_scene::SceneTree;

    #[test]
    fn a_row_is_split_into_before_into_and_after() {
        assert_eq!(part_of(0.1), Drop::Before);
        assert_eq!(part_of(0.5), Drop::Into);
        assert_eq!(part_of(0.9), Drop::After);
    }

    #[test]
    fn a_node_lands_beside_or_inside_and_never_in_itself() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let a = t.add_child(root, "A", "Node2D").unwrap();
        let b = t.add_child(root, "B", "Node2D").unwrap();
        let c = t.add_child(root, "C", "Node2D").unwrap();
        let inner = t.add_child(a, "Inner", "Node2D").unwrap();
        assert_eq!(landing(&t, c, a, Drop::Before), Some((root, 0)));
        assert_eq!(landing(&t, a, b, Drop::After), Some((root, 1)));
        assert_eq!(landing(&t, b, a, Drop::After), Some((a, 0)));
        assert_eq!(landing(&t, c, b, Drop::Into), Some((b, 0)));
        assert_eq!(landing(&t, c, root, Drop::Before), Some((root, 2)));
        assert_eq!(landing(&t, a, inner, Drop::Into), None);
        assert_eq!(landing(&t, a, a, Drop::Into), None);
        assert_eq!(landing(&t, root, a, Drop::Into), None);
    }

    #[test]
    fn a_flat_node_stays_where_it_was() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let a = t.add_child(root, "A", "Node2D").unwrap();
        let b = t.add_child(root, "B", "Sprite2D").unwrap();
        t.set_property(a, "position", Variant::Vec2(Vec2::new(100.0, 40.0)))
            .unwrap();
        t.set_property(b, "position", Variant::Vec2(Vec2::new(130.0, 40.0)))
            .unwrap();
        assert_eq!(
            staying(&t, b, a),
            vec![("position".to_string(), Variant::Vec2(Vec2::new(30.0, 0.0)))]
        );
        assert!(staying(&t, b, root).is_empty());
    }
}
