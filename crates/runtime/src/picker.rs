// SPDX-License-Identifier: MIT
//! An open `ColorPickerButton`: it takes the mouse and the keyboard until a press outside its
//! panel, `Escape` or `Tab` closes it. Reports `_color_changed(color)` and `_popup_closed`.
//! A `ColorPicker` is only held while it is being dragged.

use crate::controls::{Frame, Signal, CLICK};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use orbe_ui::{from_hsv, picker, picker_color, picker_hsv};

/// What is being dragged.
#[derive(Clone, Copy)]
enum Part {
    Square,
    Hue,
    Alpha,
}

/// An open panel.
pub(crate) struct Picking {
    /// The button it belongs to.
    pub node: Handle<Node>,
    drag: Option<Part>,
    /// Whether the panel is part of the scene rather than open over it.
    pub placed: bool,
}

fn inside(r: [f32; 4], p: Vec2) -> bool {
    let [x, y, w, h] = r;
    p.x >= x && p.y >= y && p.x < x + w && p.y < y + h
}

/// Closes the panel of `h`.
pub(crate) fn close(tree: &mut SceneTree, h: Handle<Node>, out: &mut Vec<Signal>) {
    let _ = tree.set_property(h, "popup_open", Variant::Bool(false));
    let _ = tree.remove_property(h, "popup_offset");
    out.push(Signal {
        node: h,
        name: "_popup_closed",
        arg: None,
    });
}

impl Picking {
    /// Opens the panel of `h`, moved so that it shows within `room` (least and most corners, from
    /// the button's).
    pub(crate) fn new(
        tree: &mut SceneTree,
        h: Handle<Node>,
        size: Vec2,
        room: Option<(Vec2, Vec2)>,
    ) -> Self {
        let _ = tree.remove_property(h, "popup_offset");
        let _ = tree.set_property(h, "popup_open", Variant::Bool(true));
        if let Some(((least, most), p)) = room.zip(picker(tree, h, size)) {
            let [x, y, width, height] = p.panel;
            // Over the button when it does not fit under it, and never past a side.
            let over = -height;
            let y_to = if y + height > most.y && over >= least.y {
                over
            } else {
                y
            };
            let x_to = x.min(most.x - width).max(least.x);
            let by = Vec2::new(x_to - x, y_to - y);
            if by != Vec2::ZERO {
                let _ = tree.set_property(h, "popup_offset", Variant::Vec2(by));
            }
        }
        Self {
            node: h,
            drag: None,
            placed: false,
        }
    }

    /// Takes hold of a `ColorPicker` that was pressed.
    pub(crate) fn placed(h: Handle<Node>) -> Self {
        Self {
            node: h,
            drag: None,
            placed: true,
        }
    }

    /// Takes the frame: `local` is the pointer from the button's corner. Whether it stays open.
    pub(crate) fn update(
        &mut self,
        tree: &mut SceneTree,
        frame: &Frame,
        local: Vec2,
        size: Vec2,
        keys: &[&'static str],
        out: &mut Vec<Signal>,
    ) -> bool {
        let h = self.node;
        let Some(p) = picker(tree, h, size) else {
            return false;
        };
        if !self.placed && (keys.contains(&"Escape") || keys.contains(&"Tab")) {
            close(tree, h, out);
            return false;
        }
        if frame.input.went_down(CLICK) {
            if !self.placed && !inside(p.panel, local) {
                close(tree, h, out);
                return false;
            }
            self.drag = if inside(p.square, local) {
                Some(Part::Square)
            } else if inside(p.hue, local) {
                Some(Part::Hue)
            } else if p.alpha.is_some_and(|r| inside(r, local)) {
                Some(Part::Alpha)
            } else {
                None
            };
        }
        if !frame.input.held(CLICK) && !frame.input.went_down(CLICK) {
            self.drag = None;
        }
        let Some(part) = self.drag else {
            // One in the scene lets go with the mouse.
            if self.placed {
                return false;
            }
            return true;
        };
        let [x, y, w, height] = match part {
            Part::Square => p.square,
            Part::Hue => p.hue,
            Part::Alpha => p.alpha.unwrap_or(p.hue),
        };
        let across = ((local.x - x) / w).clamp(0.0, 1.0);
        let down = ((local.y - y) / height).clamp(0.0, 1.0);
        let old = picker_color(tree, h);
        let (mut hue, mut saturation, mut value) = picker_hsv(tree, h);
        let mut alpha = old.a;
        match part {
            Part::Square => (saturation, value) = (across, 1.0 - down),
            Part::Hue => hue = down,
            Part::Alpha => alpha = 1.0 - down,
        }
        let _ = tree.set_property(h, "picker_hue", Variant::Float(f64::from(hue)));
        let _ = tree.set_property(
            h,
            "picker_saturation",
            Variant::Float(f64::from(saturation)),
        );
        let color = from_hsv(hue, saturation, value, alpha);
        if color != old {
            let _ = tree.set_property(h, "color", Variant::Color(color));
            out.push(Signal {
                node: h,
                name: "_color_changed",
                arg: Some(Variant::Color(color)),
            });
        }
        true
    }
}
