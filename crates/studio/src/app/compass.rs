// SPDX-License-Identifier: MIT
//! The little compass over the 3D view: which way the axes go from where it is looked at, a click
//! to look at one side of the scene straight, and whether the picture has perspective.

use super::tr;
use crate::view3d::{Orbit, Side};
use egui::{pos2, vec2, Align2, CornerRadius, FontId, Id, Key, Rect, Sense, Stroke, Ui};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::color;

/// From the middle of the compass to the middle of its balls, in points.
const ARM: f32 = 30.0;
/// Half the side of the square it is in.
const HALF: f32 = 44.0;
/// How far it is from the corner of the view.
const MARGIN: f32 = 10.0;
/// The size of the word below it.
const WORD: egui::Vec2 = vec2(HALF * 2.0, 26.0);

/// The name of a side, as it is said to people.
fn name(side: Side) -> &'static str {
    match side {
        Side::Front => "Front",
        Side::Back => "Back",
        Side::Left => "Left",
        Side::Right => "Right",
        Side::Top => "Top",
        Side::Bottom => "Bottom",
    }
}

/// Looks at a side with the keys of the number pad of other editors: `1`, `3` and `7`, with Shift
/// for the one it faces, and `5` for the perspective.
pub(super) fn keys(ui: &Ui, orbit: &mut Orbit) {
    let (pressed, shift) = ui.input(|i| {
        let held = i.modifiers;
        let all = [Key::Num1, Key::Num3, Key::Num7, Key::Num5];
        let free = !(held.ctrl || held.command || held.alt);
        let key = all.into_iter().find(|k| free && i.key_pressed(*k));
        (key, held.shift)
    });
    let side = match (pressed, shift) {
        (Some(Key::Num1), false) => Side::Front,
        (Some(Key::Num1), true) => Side::Back,
        (Some(Key::Num3), false) => Side::Right,
        (Some(Key::Num3), true) => Side::Left,
        (Some(Key::Num7), false) => Side::Top,
        (Some(Key::Num7), true) => Side::Bottom,
        (Some(_), _) => return orbit.set_flat(!orbit.is_flat()),
        (None, _) => return,
    };
    orbit.look_at_side(side);
}

/// Draws the compass in the corner of `view` and does what is clicked. Dragging it turns the view.
pub(super) fn show(ui: &mut Ui, look: &Look, view: Rect, orbit: &mut Orbit) {
    if view.width() < 260.0 || view.height() < 220.0 {
        return;
    }
    let p = &look.palette;
    let middle = pos2(view.max.x - MARGIN - HALF, view.min.y + MARGIN + HALF);
    let id = Id::unique("compass");
    let whole = Rect::from_center_size(middle, egui::Vec2::splat(HALF * 2.0));
    let back = ui.interact(whole, id, Sense::drag());
    if back.dragged() {
        let d = back.drag_delta();
        orbit.orbit(d.x * 1.5, d.y * 1.5);
    }
    let painter = ui.painter_at(view);
    // Something behind it, so that it is read over any picture.
    let solid = match back.contains_pointer() || back.dragged() {
        true => 0.95,
        false => 0.7,
    };
    painter.circle_filled(middle, HALF, color(p.surface_panel).gamma_multiply(solid));
    let camera = orbit.camera().world;
    let axis = |v| camera.transform_vector(v);
    let (right, up, near) = (
        axis(orbe_math::Vec3::X),
        axis(orbe_math::Vec3::Y),
        axis(orbe_math::Vec3::Z),
    );
    let mut balls = Side::ALL.map(|side| {
        let out = side.outward();
        let at = middle + vec2(out.dot(right), -out.dot(up)) * ARM;
        (side, at, out.dot(near))
    });
    balls.sort_by(|a, b| a.2.total_cmp(&b.2));
    for (side, at, depth) in balls {
        let (ink, letter) = match side {
            Side::Right | Side::Left => (p.status_danger_fg, "X"),
            Side::Top | Side::Bottom => (p.status_success_fg, "Y"),
            Side::Front | Side::Back => (p.status_info_fg, "Z"),
        };
        let first = matches!(side, Side::Right | Side::Top | Side::Front);
        // What points away from whoever looks is fainter.
        let ink = color(ink).gamma_multiply(0.75 + 0.25 * depth.clamp(-1.0, 1.0));
        let radius = if first { 9.0 } else { 6.5 };
        let place = Rect::from_center_size(at, egui::Vec2::splat(radius * 2.0 + 2.0));
        let hit = ui
            .interact(place, id.with(name(side)), Sense::click())
            .on_hover_text(tr(name(side)));
        hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(name(side))));
        let radius = radius + if hit.hovered() { 1.5 } else { 0.0 };
        if first {
            painter.line_segment([middle, at], Stroke::new(2.0, ink));
            painter.circle_filled(at, radius, ink);
            let font = FontId::new(11.0, egui::FontFamily::Proportional);
            let text = color(p.surface_window);
            painter.text(at, Align2::CENTER_CENTER, letter, font, text);
        } else {
            let inside = color(p.surface_window);
            painter.circle(at, radius, inside, Stroke::new(1.5, ink));
        }
        if hit.clicked() {
            orbit.look_at_side(side);
        }
    }
    let chip = Rect::from_center_size(pos2(middle.x, whole.max.y + 4.0 + WORD.y / 2.0), WORD);
    let (word, font) = (
        match (orbit.side(), orbit.is_flat()) {
            (Some(side), _) => name(side),
            (None, true) => "Flat",
            (None, false) => "Perspective",
        },
        FontId::proportional(12.0),
    );
    let hit = ui.interact(chip, id.with("perspective"), Sense::click());
    hit.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            true,
            !orbit.is_flat(),
            tr("Perspective"),
        )
    });
    let fill = match hit.hovered() {
        true => color(p.control_bg_hover),
        false => color(p.surface_panel),
    };
    painter.rect_filled(chip, CornerRadius::same(layout::CONTROL_RADIUS), fill);
    let ink = color(p.text_primary);
    painter.text(chip.center(), Align2::CENTER_CENTER, tr(word), font, ink);
    if hit
        .on_hover_text(tr("With or without perspective"))
        .clicked()
    {
        orbit.set_flat(!orbit.is_flat());
    }
}
