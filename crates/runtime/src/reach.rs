// SPDX-License-Identifier: MIT
//! Which control the pointer reaches and which one the arrows go to.

use crate::controls::{hidden, in_view, Frame};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use orbe_ui::Layout;

/// How long the pointer rests on a control before its hint shows.
const HINT_AFTER: f64 = 0.5;
/// How far under the pointer a hint is.
const HINT_BELOW: f32 = 20.0;
/// How strongly a step to the side counts when the arrows look for the next control.
const ASIDE: f32 = 3.0;

/// The names of the shapes a pointer takes, as the web calls them, by `mouse_default_cursor_shape`.
pub const CURSORS: [&str; 17] = [
    "default",
    "text",
    "pointer",
    "crosshair",
    "wait",
    "progress",
    "grab",
    "copy",
    "not-allowed",
    "ns-resize",
    "ew-resize",
    "nesw-resize",
    "nwse-resize",
    "move",
    "row-resize",
    "col-resize",
    "help",
];

/// Whether the mouse goes through `h` to what is behind.
pub(crate) fn lets_through(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.property(h, "mouse_filter") == Some(&Variant::Int(2))
}

/// Whether `h` answers nothing itself and still keeps the mouse from what is behind it.
pub(crate) fn is_wall(tree: &SceneTree, h: Handle<Node>) -> bool {
    let Some(node) = tree.node(h) else {
        return false;
    };
    match tree.property(h, "mouse_filter") {
        Some(Variant::Int(0)) => orbe_classes::is_a(node.kind(), "Control"),
        Some(Variant::Int(1 | 2)) => false,
        _ => matches!(node.kind(), "Panel" | "PanelContainer"),
    }
}

/// Whether `h` is `holder` or something in it.
pub(crate) fn holds(tree: &SceneTree, holder: Handle<Node>, h: Handle<Node>) -> bool {
    let mut at = Some(h);
    let mut guard = 0;
    while let Some(n) = at.filter(|_| guard < 4096) {
        if n == holder {
            return true;
        }
        at = tree.node(n).and_then(Node::parent);
        guard += 1;
    }
    false
}

/// The height `h` is painted at, as the renderer counts it.
pub(crate) fn height(tree: &SceneTree, h: Handle<Node>) -> i64 {
    let mut sum = 0i64;
    let mut counting = true;
    let mut at = Some(h);
    let mut guard = 0;
    while let Some(n) = at.filter(|_| guard < 4096) {
        let Some(node) = tree.node(n) else { break };
        if counting {
            if let Some(Variant::Int(z)) = tree.property(n, "z_index") {
                sum = sum.saturating_add((*z).clamp(-4096, 4096));
            }
            counting = tree.property(n, "z_as_relative") != Some(&Variant::Bool(false));
        }
        if orbe_ui::is_canvas_layer(node.kind()) {
            let above = match tree.property(n, "layer") {
                Some(Variant::Int(i)) => (*i).clamp(-128, 128),
                _ if node.kind() == "ParallaxBackground" => -100,
                _ => 1,
            };
            return sum.saturating_add(above << 32);
        }
        at = node.parent();
        guard += 1;
    }
    sum
}

/// What the pointer finds on the controls that say something about it.
pub(crate) struct Search<'a> {
    pub layout: &'a Layout,
    pub frame: &'a Frame<'a>,
    /// The control that answers there, if any: it covers what is behind it.
    pub top: Option<Handle<Node>>,
    /// The dialog that shows, if any: nothing outside it counts.
    pub within: Option<Handle<Node>>,
}

impl Search<'_> {
    /// The topmost control under the pointer for which `says`.
    pub(crate) fn find(
        &self,
        tree: &SceneTree,
        says: &dyn Fn(Handle<Node>) -> bool,
    ) -> Option<Handle<Node>> {
        let all = tree.subtree(self.within.unwrap_or(tree.root()));
        let place = |h: Handle<Node>| (height(tree, h), all.iter().position(|n| *n == h));
        let found = all
            .iter()
            .copied()
            .filter(|h| says(*h) && !self.frame.still.contains(h) && !lets_through(tree, *h))
            .filter(|h| {
                !hidden(tree, *h)
                    && self.frame.over(tree, self.layout, *h)
                    && in_view(tree, self.layout, *h, self.frame)
            })
            .max_by_key(|h| height(tree, *h))?;
        let free = self.top.is_none_or(|top| {
            holds(tree, found, top) || holds(tree, top, found) || place(found) > place(top)
        });
        free.then_some(found)
    }
}

/// The hint of the control the pointer rests on.
#[derive(Default)]
pub(crate) struct Hint {
    node: Option<Handle<Node>>,
    pointer: Vec2,
    age: f64,
    shown: bool,
}

impl Hint {
    /// Takes away the hint, if there is one.
    pub(crate) fn drop(&mut self, tree: &mut SceneTree) {
        if let Some(h) = self.node.take() {
            let _ = tree.remove_property(h, orbe_ui::TIP_AT);
        }
        (self.age, self.shown) = (0.0, false);
    }

    /// Takes the frame, with the control under the pointer that has a hint.
    pub(crate) fn rest(&mut self, tree: &mut SceneTree, frame: &Frame, on: Option<Handle<Node>>) {
        if self.node != on {
            self.drop(tree);
            self.node = on;
            self.pointer = frame.screen;
        }
        let Some(h) = on.filter(|_| !self.shown) else {
            return;
        };
        // It waits until the pointer stops.
        if self.pointer != frame.screen {
            (self.pointer, self.age) = (frame.screen, 0.0);
            return;
        }
        self.age += frame.dt;
        if self.age < HINT_AFTER {
            return;
        }
        self.shown = true;
        // It stands straight whatever turns or stretches the control.
        let p = frame.at(tree, h);
        let mut at = Vec2::new(p.x, p.y + HINT_BELOW);
        if let Some((least, most)) = frame.shows(tree, h) {
            let size = orbe_ui::tip_size(tree, h);
            if at.y + size.y > most.y {
                // Over the pointer when there is no room under it.
                at.y = p.y - size.y - HINT_BELOW / 4.0;
            }
            at.x = at.x.min(most.x - size.x).max(least.x);
            at.y = at.y.max(least.y);
        }
        let _ = tree.set_property(h, orbe_ui::TIP_AT, Variant::Vec2(at));
    }
}

/// The least and greatest corners of a control where it is drawn.
fn bounds(tree: &SceneTree, layout: &Layout, h: Handle<Node>) -> Option<(Vec2, Vec2)> {
    let size = layout.get(h)?.size;
    let world = orbe_ui::world_transform(tree, layout, h);
    let mut corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
        .into_iter()
        .map(|(x, y)| world.apply(Vec2::new(x * size.x, y * size.y)));
    let first = corners.next()?;
    Some(corners.fold((first, first), |(least, most), p| {
        (
            Vec2::new(least.x.min(p.x), least.y.min(p.y)),
            Vec2::new(most.x.max(p.x), most.y.max(p.y)),
        )
    }))
}

/// The control that `key` names in `h`, when it is one of `order`.
pub(crate) fn named(
    tree: &SceneTree,
    order: &[Handle<Node>],
    h: Handle<Node>,
    key: &str,
) -> Option<Handle<Node>> {
    let Some(Variant::Str(path)) = tree.property(h, key) else {
        return None;
    };
    let to = Some(path).filter(|p| !p.is_empty())?;
    tree.find(h, to).filter(|h| order.contains(h))
}

/// The control of `order` that an arrow key goes to from `from`: the one it names, the nearest on
/// that side, or the first on the other side when there is none. `None` with nothing in line.
pub(crate) fn beside(
    tree: &SceneTree,
    order: &[Handle<Node>],
    from: Handle<Node>,
    arrow: &str,
) -> Option<Handle<Node>> {
    let (key, upright, sign) = match arrow {
        "ArrowLeft" => ("focus_neighbor_left", false, -1.0),
        "ArrowRight" => ("focus_neighbor_right", false, 1.0),
        "ArrowUp" => ("focus_neighbor_top", true, -1.0),
        _ => ("focus_neighbor_bottom", true, 1.0),
    };
    if let Some(h) = named(tree, order, from, key) {
        return Some(h);
    }
    let layout = orbe_ui::layout(tree);
    // Each one from its near to its far side along the arrow, and from side to side across it.
    let span = |h: Handle<Node>| {
        let (least, most) = bounds(tree, &layout, h)?;
        let (along, across) = if upright {
            ((least.y, most.y), (least.x, most.x))
        } else {
            ((least.x, most.x), (least.y, most.y))
        };
        let along = if sign > 0.0 {
            along
        } else {
            (-along.1, -along.0)
        };
        Some((along, across))
    };
    let middle = |(a, b): (f32, f32)| (a + b) / 2.0;
    let (along, across) = span(from)?;
    let mut best: Option<(f32, Handle<Node>)> = None;
    let mut round: Option<(f32, Handle<Node>)> = None;
    for h in order.iter().copied().filter(|h| *h != from) {
        let Some((to, side)) = span(h) else { continue };
        let ahead = middle(to) - middle(along);
        let aside = (side.0 - across.1).max(across.0 - side.1).max(0.0);
        // The middles break ties between those that are in line.
        let lean = (middle(side) - middle(across)).abs() * 0.01;
        if ahead > 0.5 && ahead >= aside {
            let cost = (to.0 - along.1).max(0.0) + aside * ASIDE + lean;
            if best.is_none_or(|(least, _)| cost < least) {
                best = Some((cost, h));
            }
        } else if ahead < -0.5 && aside == 0.0 {
            let cost = middle(to) + lean;
            if round.is_none_or(|(least, _)| cost < least) {
                round = Some((cost, h));
            }
        }
    }
    best.or(round).map(|(_, h)| h)
}
