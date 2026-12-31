// SPDX-License-Identifier: MIT
//! The inspector's curve and colour ramp: a graph whose points are dragged, and a strip that shows
//! the colours a list holds.

use egui::{pos2, Color32, CornerRadius, Id, Pos2, Rect, Sense, Shape, Stroke, Ui};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::{color, field_fill};
use orbe_core::Variant;
use orbe_math::{Color, Vec2};

use crate::i18n::tr;

/// Most points a curve takes.
const MAX_POINTS: usize = 64;
/// How near the pointer has to be to a point to take it, in screen pixels.
const REACH: f32 = 9.0;

/// The points of a curve, in order along it.
pub fn points(items: &[Variant]) -> Vec<Vec2> {
    let mut all: Vec<Vec2> = items
        .iter()
        .take(MAX_POINTS)
        .filter_map(|v| match v {
            Variant::Vec2(p) if p.is_finite() => Some(*p),
            _ => None,
        })
        .collect();
    all.sort_by(|a, b| a.x.total_cmp(&b.x));
    all
}

/// Moves point `i` to `to`, kept between its neighbours and not under `low`, so that the order
/// never changes.
pub fn moved(all: &mut [Vec2], i: usize, to: Vec2, low: f32) {
    let before = i
        .checked_sub(1)
        .and_then(|j| all.get(j))
        .map_or(0.0, |p| p.x);
    let after = all.get(i + 1).map_or(1.0, |p| p.x).max(before);
    if let Some(point) = all.get_mut(i) {
        *point = Vec2::new(to.x.clamp(before, after), to.y.max(low));
    }
}

/// Puts a new point in its place along the curve.
pub fn added(all: &mut Vec<Vec2>, at: Vec2, low: f32) {
    if all.len() >= MAX_POINTS {
        return;
    }
    let at = Vec2::new(at.x.clamp(0.0, 1.0), at.y.max(low));
    let i = all.iter().position(|p| p.x > at.x).unwrap_or(all.len());
    all.insert(i, at);
}

fn array(all: &[Vec2]) -> Variant {
    Variant::Array(all.iter().map(|p| Variant::Vec2(*p)).collect())
}

/// The graph of a curve over a life from 0 to 1. Dragging moves a point, a double click adds one
/// and the secondary button takes one out. Returns the new list and whether the change is over.
pub fn graph(
    ui: &mut Ui,
    look: &Look,
    items: &[Variant],
    rect: Rect,
    id: Id,
) -> (Option<Variant>, bool) {
    let p = &look.palette;
    let mut all = points(items);
    let held_id = id.with("held");
    let top_id = id.with("top");
    // The height of the graph stays still while a point is dragged. It goes under zero only for a
    // curve that does.
    let (low, top) = ui
        .data(|d| d.get_temp::<(f32, f32)>(top_id))
        .unwrap_or_else(|| {
            let reach = |(low, top): (f32, f32), p: &Vec2| (low.min(p.y), top.max(p.y));
            let (low, top) = all.iter().fold((0.0, 1.0), reach);
            (low * 1.25, top * 1.25)
        });
    let area = rect.shrink(6.0);
    let screen = |v: Vec2| {
        pos2(
            area.left() + v.x * area.width(),
            area.bottom() - (v.y - low) / (top - low) * area.height(),
        )
    };
    let value = |at: Pos2| {
        Vec2::new(
            (at.x - area.left()) / area.width().max(1.0),
            low + (area.bottom() - at.y) / area.height().max(1.0) * (top - low),
        )
    };
    let near = |all: &[Vec2], at: Pos2| all.iter().position(|v| screen(*v).distance(at) <= REACH);

    let response = ui.interact(rect, id, Sense::click_and_drag());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, tr("Curve graph")));
    let pointer = response.interact_pointer_pos();
    let mut edit = None;
    let mut ended = false;
    if response.drag_started() {
        let start = ui.input(|i| i.pointer.press_origin()).or(pointer);
        if let Some(i) = start.and_then(|at| near(&all, at)) {
            ui.data_mut(|d| {
                d.insert_temp(held_id, i);
                d.insert_temp(top_id, (low, top));
            });
        }
    }
    if response.dragged() {
        if let Some((i, at)) = ui.data(|d| d.get_temp::<usize>(held_id)).zip(pointer) {
            moved(&mut all, i, value(at), low);
            edit = Some(array(&all));
        }
    }
    if response.drag_stopped() {
        ui.data_mut(|d| {
            d.remove::<usize>(held_id);
            d.remove::<(f32, f32)>(top_id);
        });
        ended = true;
    }
    if let Some(at) = pointer {
        if response.double_clicked() && near(&all, at).is_none() {
            added(&mut all, value(at), low);
            edit = Some(array(&all));
            ended = true;
        } else if response.secondary_clicked() {
            if let Some(i) = near(&all, at) {
                all.remove(i);
                edit = Some(array(&all));
                ended = true;
            }
        }
    }

    let painter = ui.painter_at(rect);
    painter.rect_filled(
        rect,
        CornerRadius::same(layout::FIELD_RADIUS),
        color(field_fill(p)),
    );
    let faint = Stroke::new(1.0, color(p.border_subtle));
    // The line at 1, the size a particle has without a curve.
    painter.line_segment(
        [screen(Vec2::new(0.0, 1.0)), screen(Vec2::new(1.0, 1.0))],
        faint,
    );
    let first = all.first().map_or(1.0, |v| v.y);
    let last = all.last().map_or(1.0, |v| v.y);
    let mut line = vec![screen(Vec2::new(0.0, first))];
    line.extend(all.iter().map(|v| screen(*v)));
    line.push(screen(Vec2::new(1.0, last)));
    painter.add(Shape::line(line, Stroke::new(1.6, color(p.accent_default))));
    let hover = response.hover_pos().and_then(|at| near(&all, at));
    for (i, v) in all.iter().enumerate() {
        let big = hover == Some(i);
        painter.circle(
            screen(*v),
            if big { 4.5 } else { 3.5 },
            color(p.accent_default),
            Stroke::new(1.0, color(p.text_primary)),
        );
    }
    (edit, ended)
}

fn srgb(c: Color) -> Color32 {
    let part = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(part(c.r), part(c.g), part(c.b), part(c.a))
}

/// A strip showing colours spread evenly from the start of a life to its end.
pub fn strip(ui: &Ui, items: &[Variant], rect: Rect) {
    let colors: Vec<Color32> = items
        .iter()
        .take(MAX_POINTS)
        .filter_map(|v| match v {
            Variant::Color(c) => Some(srgb(*c)),
            _ => None,
        })
        .collect();
    let mut mesh = egui::Mesh::default();
    let columns: Vec<(f32, Color32)> = match *colors.as_slice() {
        [] => return,
        // One colour fills the strip.
        [only] => vec![(rect.left(), only), (rect.right(), only)],
        _ => colors
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let t = i as f32 / (colors.len() - 1) as f32;
                (rect.left() + rect.width() * t, *c)
            })
            .collect(),
    };
    for (x, c) in &columns {
        mesh.colored_vertex(pos2(*x, rect.top()), *c);
        mesh.colored_vertex(pos2(*x, rect.bottom()), *c);
    }
    for i in 0..columns.len().saturating_sub(1) {
        let a = (i * 2) as u32;
        mesh.add_triangle(a, a + 1, a + 2);
        mesh.add_triangle(a + 2, a + 1, a + 3);
    }
    ui.painter().add(Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_stays_between_its_neighbours() {
        let mut all = vec![
            Vec2::new(0.0, 1.0),
            Vec2::new(0.5, 1.0),
            Vec2::new(0.8, 0.0),
        ];
        moved(&mut all, 1, Vec2::new(0.9, -3.0), 0.0);
        assert_eq!(all.get(1), Some(&Vec2::new(0.8, 0.0)));
        moved(&mut all, 0, Vec2::new(-1.0, 2.0), 0.0);
        assert_eq!(all.first(), Some(&Vec2::new(0.0, 2.0)));
        moved(&mut all, 9, Vec2::new(0.5, 0.5), 0.0);
        moved(&mut all, 0, Vec2::new(0.0, -3.0), -2.0);
        assert_eq!(all.first(), Some(&Vec2::new(0.0, -2.0)));
    }

    #[test]
    fn a_new_point_goes_in_its_place() {
        let mut all = points(&[
            Variant::Vec2(Vec2::new(1.0, 0.0)),
            Variant::Vec2(Vec2::new(0.0, 1.0)),
            Variant::Int(3),
        ]);
        assert_eq!(all.len(), 2);
        added(&mut all, Vec2::new(0.5, 2.0), 0.0);
        assert_eq!(all.get(1), Some(&Vec2::new(0.5, 2.0)));
    }
}
