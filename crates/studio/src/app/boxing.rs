// SPDX-License-Identifier: MIT
//! Picking nodes in the 2D view by dragging a box over them.

use super::snap::PIXELS;
use egui::{Pos2, Rect};
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;
use orbe_core::Handle;
use orbe_math::Vec2;
use orbe_render::Textures;
use orbe_scene::{Node, SceneTree};

/// The nodes of `tree`, but the root, with any part inside `area`, a rectangle of the view.
/// `to_view` places a corner of a node in the view. Hidden nodes and tile layers, which would
/// take every box drawn over a map, are left alone.
pub(crate) fn inside(
    tree: &SceneTree,
    textures: &Textures,
    area: Rect,
    to_view: &dyn Fn(Handle<Node>, Vec2) -> Pos2,
) -> Vec<Handle<Node>> {
    let root = tree.root();
    let shown = |mut h: Handle<Node>| loop {
        if matches!(
            tree.property(h, "visible"),
            Some(orbe_core::Variant::Bool(false))
        ) {
            break false;
        }
        match tree.node(h).and_then(Node::parent) {
            Some(p) => h = p,
            None => break true,
        }
    };
    tree.subtree(root)
        .into_iter()
        .filter(|&h| h != root && shown(h))
        .filter(|&h| !tree.node(h).is_some_and(|n| orbe_tiles::is_layer(n.kind())))
        .filter(|&h| {
            let Some(corners) = orbe_render::outline(tree, textures, h) else {
                return false;
            };
            let mut covered = Rect::NOTHING;
            for corner in corners {
                covered.extend_with(to_view(h, corner));
            }
            covered.is_finite() && area.intersects(covered)
        })
        .collect()
}

/// The box being dragged.
pub(crate) fn paint(painter: &egui::Painter, area: Rect, look: &Look) {
    let accent = color(look.palette.accent_default);
    painter.rect(
        area,
        egui::CornerRadius::same(2),
        accent.gamma_multiply(0.12),
        egui::Stroke::new(1.0, accent),
        egui::StrokeKind::Inside,
    );
}

/// The lines of the grid things snap to, over the view. Where they would crowd each other only
/// every second, fourth and so on is drawn.
pub(crate) fn grid(
    painter: &egui::Painter,
    look: &Look,
    to_world: &dyn Fn(Pos2) -> Vec2,
    to_view: &dyn Fn(Vec2) -> Pos2,
) {
    let view = painter.clip_rect();
    let (from, to) = (to_world(view.min), to_world(view.max));
    let unit = (to_view(Vec2::new(PIXELS, 0.0)) - to_view(Vec2::ZERO))
        .x
        .abs();
    if !(from.is_finite() && to.is_finite() && unit.is_finite() && unit > 0.0) {
        return;
    }
    let mut step = PIXELS;
    while step / PIXELS * unit < 12.0 {
        step *= 2.0;
    }
    let ink = color(look.palette.text_secondary).gamma_multiply(0.25);
    let line = egui::Stroke::new(1.0, ink);
    let marks = |a: f32, b: f32| {
        let first = (a.min(b) / step).ceil();
        let count = ((a - b).abs() / step).min(512.0) as usize;
        (0..=count).map(move |i| (first + i as f32) * step)
    };
    for x in marks(from.x, to.x) {
        painter.vline(to_view(Vec2::new(x, from.y)).x, view.y_range(), line);
    }
    for y in marks(from.y, to.y) {
        painter.hline(view.x_range(), to_view(Vec2::new(from.x, y)).y, line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn a_box_takes_what_it_touches_and_leaves_what_is_hidden() {
        let tree = SceneTree::from_text(
            "orbe_scene 1\nnode \"Root\" \"Node2D\"\n\
             node \"A\" \"ColorRect\" parent \".\"\nsize = vec2(10, 10)\n\
             node \"B\" \"ColorRect\" parent \".\"\nposition = vec2(100, 0)\nsize = vec2(10, 10)\n\
             node \"C\" \"ColorRect\" parent \".\"\nsize = vec2(10, 10)\nvisible = false\n",
        )
        .unwrap();
        let area = Rect::from_min_max(pos2(5.0, 5.0), pos2(50.0, 50.0));
        let found = inside(&tree, &Textures::default(), area, &|_, p| pos2(p.x, p.y));
        let a = tree.find(tree.root(), "A").unwrap();
        assert_eq!(found, vec![a]);
    }
}
