// SPDX-License-Identifier: MIT
//! What the pointer does in the 3D view while a scene is being edited: turn, slide and zoom the
//! camera, pick a mesh, and drag the handles that move, turn or scale the selection.

use super::{Action, Studio};
use crate::gizmo3d::{self, Axis, Tool};
use crate::glyph;
use crate::view3d;
use egui::{Ui, Vec2};
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;
use orbe_render3d::Ray;

/// How close, in points, a press must be to an arrow's tip or shaft to take it.
const GRAB: f32 = 10.0;
/// Within this many points of the node's place the arrows are not grabbed, so the node itself
/// can still be clicked or dragged past with the camera.
const HUB: f32 = 14.0;

/// The distance of `p` from the segment `a b`.
fn from_segment(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    let t = if len2 > 0.0 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + ab * t)).length()
}

impl Studio {
    /// Reads the pointer over the 3D picture `response`, which is `size` large.
    pub(super) fn space_input(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        response: &egui::Response,
        size: Vec2,
        actions: &mut Vec<Action>,
    ) {
        let p = &look.palette;
        let (shift, wheel) = ui.input(|i| (i.modifiers.shift, i.smooth_scroll_delta.y));
        let camera = self.orbit.camera();
        let aspect = size.x / size.y.max(1.0);
        let at = |pos: egui::Pos2| {
            let rel = pos - response.rect.min;
            (rel.x / size.x.max(1.0), rel.y / size.y.max(1.0))
        };
        let to_screen = |(u, v): (f32, f32)| response.rect.min + egui::vec2(u * size.x, v * size.y);
        let ray_at = |pos: egui::Pos2| -> Option<Ray> {
            let (u, v) = at(pos);
            camera.ray(u, v, aspect)
        };
        // The arrows of the selection, as screen points: its place and the three tips.
        let arrows = self.editor.selection().and_then(|sel| {
            let (origin, tips) = gizmo3d::arrows(self.editor.tree(), sel, &camera)?;
            let screen = |w| camera.project(w, aspect).map(to_screen);
            Some((
                screen(origin)?,
                [screen(tips[0])?, screen(tips[1])?, screen(tips[2])?],
            ))
        });
        let grabbed = |pos: egui::Pos2| -> Option<Axis> {
            let (origin, tips) = arrows?;
            if (pos - origin).length() < HUB {
                return None;
            }
            Axis::ALL
                .into_iter()
                .zip(tips)
                .map(|(axis, tip)| (axis, from_segment(pos, origin, tip)))
                .filter(|(_, d)| *d <= GRAB)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(axis, _)| axis)
        };
        if response.hover_pos().and_then(grabbed).is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        let key = |k: egui::Key| ui.input(|i| i.key_pressed(k) && !i.modifiers.any());
        if response.hovered() && !ui.ctx().egui_wants_keyboard_input() {
            for (k, mode) in [
                (egui::Key::W, Tool::Move),
                (egui::Key::E, Tool::Rotate),
                (egui::Key::R, Tool::Scale),
            ] {
                if key(k) && self.tool3 != mode {
                    actions.push(Action::Tool3(mode));
                }
            }
        }
        let mut on_arrow = self.gizmo3.is_some();
        if response.drag_started() {
            let press = ui.input(|i| i.pointer.press_origin());
            if let Some((axis, pos)) = press.and_then(|pos| Some((grabbed(pos)?, pos))) {
                if let Some(ray) = ray_at(pos) {
                    actions.push(Action::ArrowBegin(axis, ray));
                    on_arrow = true;
                }
            }
        } else if response.clicked() && response.interact_pointer_pos().and_then(grabbed).is_some()
        {
            on_arrow = true;
        }
        if response.dragged() {
            if on_arrow {
                if let Some(ray) = response.interact_pointer_pos().and_then(ray_at) {
                    actions.push(Action::ArrowTo(ray));
                }
            } else {
                let d = response.drag_delta();
                let slide = shift
                    || response.dragged_by(egui::PointerButton::Middle)
                    || response.dragged_by(egui::PointerButton::Secondary);
                if slide {
                    self.orbit.pan(d.x, d.y);
                } else {
                    self.orbit.orbit(d.x, d.y);
                }
            }
        }
        if response.drag_stopped() {
            actions.push(Action::EndDrag);
        }
        if response.hovered() && wheel != 0.0 {
            self.orbit.zoom(wheel / 40.0);
        }
        let Some((_, objects)) = &self.space_scene else {
            return;
        };
        if let (true, false, Some(pos)) = (
            response.clicked(),
            on_arrow,
            response.interact_pointer_pos(),
        ) {
            let (u, v) = at(pos);
            actions.push(match view3d::node_at(objects, &camera, u, v, aspect) {
                Some(node) => Action::Select(node),
                None => Action::Deselect,
            });
        }
        let painter = ui.painter();
        let step = view3d::grid_step(self.orbit.distance());
        let ground = view3d::ground_grid(objects, &camera, aspect, self.orbit.target(), step);
        let tints = [p.status_danger_fg, p.status_info_fg];
        for line in ground {
            let (base, weight) = match line.axis {
                Some(view3d::GridAxis::X) => (color(tints[0]), 0.55),
                Some(view3d::GridAxis::Z) => (color(tints[1]), 0.55),
                None => (color(p.text_tertiary), 0.30),
            };
            painter.line_segment(
                [to_screen(line.from), to_screen(line.to)],
                egui::Stroke::new(1.0, base.gamma_multiply(weight * line.strength)),
            );
        }
        if let Some(sel) = self.editor.selection() {
            let stroke = egui::Stroke::new(2.0, color(p.accent_default));
            for [a, b] in view3d::outline(objects, &camera, sel, aspect) {
                painter.line_segment([to_screen(a), to_screen(b)], stroke);
            }
        }
        if let Some((origin, tips)) = arrows {
            let rim = egui::Stroke::new(2.0, color(p.surface_window));
            let tints = [p.status_danger_fg, p.status_success_fg, p.status_info_fg];
            for (tip, tint) in tips.into_iter().zip(tints) {
                let tint = color(tint);
                painter.line_segment([origin, tip], egui::Stroke::new(2.5, tint));
                match self.tool3 {
                    Tool::Rotate => {
                        painter.circle(tip, 6.5, tint, rim);
                    }
                    mode => {
                        let side = if mode == Tool::Scale { 14.0 } else { 11.0 };
                        let square = egui::Rect::from_center_size(tip, egui::vec2(side, side));
                        painter.rect_filled(square, egui::CornerRadius::same(2), tint);
                        painter.rect_stroke(
                            square,
                            egui::CornerRadius::same(2),
                            rim,
                            egui::StrokeKind::Inside,
                        );
                    }
                }
            }
            painter.circle(origin, 3.5, color(p.accent_default), rim);
        }
        self.tool_buttons(ui, look, response.rect, actions);
    }

    /// The three buttons in the corner of the 3D picture that choose what a handle does.
    fn tool_buttons(&self, ui: &mut Ui, look: &Look, view: egui::Rect, actions: &mut Vec<Action>) {
        let p = &look.palette;
        let side = 30.0;
        for (i, mode) in Tool::ALL.into_iter().enumerate() {
            let rect = egui::Rect::from_min_size(
                view.min + egui::vec2(10.0 + i as f32 * (side + 4.0), 10.0),
                egui::vec2(side, side),
            );
            let response = ui.interact(
                rect,
                ui.make_persistent_id(("tool3", i)),
                egui::Sense::click(),
            );
            let on = self.tool3 == mode;
            let fill = if on {
                color(p.accent_default)
            } else if response.hovered() {
                color(p.control_bg_hover)
            } else {
                color(p.surface_panel)
            };
            let ink = if on {
                color(p.surface_panel)
            } else {
                color(p.text_primary)
            };
            let rounding = egui::CornerRadius::same(nodalia_theme::creator::layout::CONTROL_RADIUS);
            ui.painter().rect_filled(rect, rounding, fill);
            ui.painter().rect_stroke(
                rect,
                rounding,
                egui::Stroke::new(1.0, color(p.border_default)),
                egui::StrokeKind::Inside,
            );
            let icon =
                egui::Rect::from_center_size(rect.center(), egui::vec2(glyph::SIZE, glyph::SIZE));
            glyph::paint(ui, icon, mode.icon(), ink);
            if response.clicked() {
                actions.push(Action::Tool3(mode));
            }
        }
    }
}
