// SPDX-License-Identifier: MIT
//! The inspector's curve and colour ramp: a graph whose points are dragged, and a strip that shows
//! the colours a list holds.

use egui::{pos2, Color32, CornerRadius, Id, Pos2, Rect, Sense, Shape, Stroke, Ui};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::{color, field_fill};
use orbe_core::{Curve, Knot, Variant};
use orbe_math::{Color, Vec2};

use crate::i18n::tr;

/// Most points a curve takes.
const MAX_POINTS: usize = 64;
/// How near the pointer has to be to a point to take it, in screen pixels.
const REACH: f32 = 9.0;

/// How long a handle is, in screen pixels.
const HANDLE: f32 = 30.0;

/// What of a curve is held.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Point(usize),
    /// The handle of a point on the side the curve comes in by.
    Into(usize),
    /// The handle on the side it goes out by.
    Out(usize),
}

/// A way for a point to be, or for a whole curve.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shaped {
    Smooth,
    Level,
    Corner,
}

/// Moves point `i` to `to`, kept between its neighbours and not under `low`, so that the order
/// never changes.
fn moved(all: &mut [Knot], i: usize, to: Vec2, low: f32) {
    let before = i
        .checked_sub(1)
        .and_then(|j| all.get(j))
        .map_or(0.0, |k| k.at.x);
    let after = all.get(i + 1).map_or(1.0, |k| k.at.x).max(before);
    if let Some(knot) = all.get_mut(i) {
        knot.at = Vec2::new(to.x.clamp(before, after), to.y.max(low));
    }
}

/// Puts a new point in its place along the curve: a corner among straight lines, and as steep as
/// the curve was there where it bends.
fn added(all: &mut Vec<Knot>, at: Vec2, low: f32) {
    if all.len() >= MAX_POINTS {
        return;
    }
    let at = Vec2::new(at.x.clamp(0.0, 1.0), at.y.max(low));
    let i = all.iter().position(|k| k.at.x > at.x);
    let i = i.unwrap_or(all.len());
    let bent = i.checked_sub(1).and_then(|j| all.get(j)?.out).is_some()
        || all.get(i).and_then(|k| k.into).is_some();
    let steep = bent.then(|| Curve::new(all.clone()).slope(at.x));
    all.insert(
        i,
        Knot {
            at,
            into: steep,
            out: steep,
        },
    );
}

/// Makes point `i` a corner, level, or as steep as its neighbours ask.
fn shaped(all: &mut [Knot], i: usize, shape: Shaped) {
    let steep = match shape {
        Shaped::Smooth => Some(Curve::new(all.to_vec()).smooth(i)),
        Shaped::Level => Some(0.0),
        Shaped::Corner => None,
    };
    if let Some(knot) = all.get_mut(i) {
        (knot.into, knot.out) = (steep, steep);
    }
}

/// How steep the curve is on one side of point `i`: as it was set, or as its straight line goes.
/// `None` where there is nothing on that side.
fn side(all: &[Knot], part: Part) -> Option<f32> {
    let line = |a: Option<&Knot>, b: Option<&Knot>| {
        let way = b?.at - a?.at;
        Some(way.y / way.x.max(1e-4))
    };
    match part {
        Part::Point(_) => None,
        Part::Into(i) => {
            let straight = line(all.get(i.checked_sub(1)?), all.get(i))?;
            Some(all.get(i)?.into.unwrap_or(straight))
        }
        Part::Out(i) => {
            let straight = line(all.get(i), all.get(i + 1))?;
            Some(all.get(i)?.out.unwrap_or(straight))
        }
    }
}

/// Turns the handle `part` to `steep`; the one across the point follows it unless it is `alone`.
fn turned(all: &mut [Knot], part: Part, steep: f32, alone: bool) {
    let i = match part {
        Part::Point(_) => return,
        Part::Into(i) | Part::Out(i) => i,
    };
    if let Some(knot) = all.get_mut(i) {
        if !alone || matches!(part, Part::Into(_)) {
            knot.into = Some(steep);
        }
        if !alone || matches!(part, Part::Out(_)) {
            knot.out = Some(steep);
        }
    }
}

/// Curves to start from, by name.
fn ready(name: &str) -> Vec<Knot> {
    let level = |x: f32, y: f32| Knot {
        at: Vec2::new(x, y),
        into: Some(0.0),
        out: Some(0.0),
    };
    match name {
        "Grows" => vec![level(0.0, 0.0), level(1.0, 1.0)],
        "Fades" => vec![level(0.0, 1.0), level(1.0, 0.0)],
        "Swells and fades" => vec![level(0.0, 0.0), level(0.3, 1.0), level(1.0, 0.0)],
        _ => vec![level(0.0, 1.0), level(1.0, 1.0)],
    }
}

/// Where the graph is drawn, and the heights it shows.
struct Sheet {
    area: Rect,
    low: f32,
    top: f32,
}

impl Sheet {
    fn screen(&self, v: Vec2) -> Pos2 {
        pos2(
            self.area.left() + v.x * self.area.width(),
            self.area.bottom() - (v.y - self.low) / (self.top - self.low) * self.area.height(),
        )
    }

    fn value(&self, at: Pos2) -> Vec2 {
        Vec2::new(
            (at.x - self.area.left()) / self.area.width().max(1.0),
            self.low
                + (self.area.bottom() - at.y) / self.area.height().max(1.0) * (self.top - self.low),
        )
    }

    /// Where the end of a handle is; closer to its point when it would leave the graph.
    fn handle(&self, all: &[Knot], part: Part) -> Option<Pos2> {
        let (i, way) = match part {
            Part::Point(_) => return None,
            Part::Into(i) => (i, -1.0),
            Part::Out(i) => (i, 1.0),
        };
        let from = all.get(i)?.at;
        let start = self.screen(from);
        let ahead = self.screen(Vec2::new(from.x + 1.0, from.y + side(all, part)?));
        let along = (ahead - start).normalized() * way;
        let room = |from: f32, along: f32, low: f32, high: f32| {
            if along > 1e-3 {
                (high - from) / along
            } else if along < -1e-3 {
                (low - from) / along
            } else {
                HANDLE
            }
        };
        let area = self.area.expand(3.0);
        let far = room(start.x, along.x, area.left(), area.right())
            .min(room(start.y, along.y, area.top(), area.bottom()))
            .clamp(REACH * 1.5, HANDLE);
        Some(start + along * far)
    }

    /// How steep a handle of the point at `from` is when its end is at `to`. It never goes past
    /// upright, to the other side.
    fn steep(&self, from: Vec2, part: Part, to: Pos2) -> f32 {
        let start = self.screen(from);
        let way = if matches!(part, Part::Into(_)) {
            -1.0
        } else {
            1.0
        };
        let across = ((to.x - start.x) * way).max(1.0);
        let up = (start.y - to.y) * way;
        (up / self.area.height().max(1.0) * (self.top - self.low))
            / (across / self.area.width().max(1.0))
    }

    /// The part nearest to `at` within reach. Only the handles of the point `picked` can be taken.
    fn near(&self, all: &[Knot], picked: Option<usize>, at: Pos2) -> Option<Part> {
        let points = (0..all.len()).map(|i| (Part::Point(i), all.get(i).map(|k| k.at)));
        let points = points.filter_map(|(part, v)| Some((part, self.screen(v?))));
        let handles = picked
            .into_iter()
            .flat_map(|i| [Part::Into(i), Part::Out(i)]);
        let handles = handles.filter_map(|part| Some((part, self.handle(all, part)?)));
        points
            .chain(handles)
            .map(|(part, spot)| (part, spot.distance(at)))
            .filter(|(_, far)| *far <= REACH)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(part, _)| part)
    }

    /// The curve as it is drawn, point by point.
    fn line(&self, curve: &Curve) -> Vec<Pos2> {
        const PARTS: u8 = 24;
        let all = curve.knots();
        let end = |k: Option<&Knot>| k.map_or(1.0, |k| k.at.y);
        let mut line = vec![self.screen(Vec2::new(0.0, end(all.first())))];
        for (i, knot) in all.iter().enumerate() {
            line.push(self.screen(knot.at));
            let Some(next) = all.get(i + 1) else { break };
            let long = next.at.x - knot.at.x;
            if long > 0.0 && (knot.out, next.into) != (None, None) {
                line.extend((1..PARTS).map(|part| {
                    let x = knot.at.x + long * f32::from(part) / f32::from(PARTS);
                    self.screen(Vec2::new(x, curve.at(x)))
                }));
            }
        }
        line.push(self.screen(Vec2::new(1.0, end(all.last()))));
        line
    }
}

/// The lowest and the highest a curve goes, 0 and 1 included.
fn reach(curve: &Curve) -> (f32, f32) {
    let along = (0..=64u8).map(|i| curve.at(f32::from(i) / 64.0));
    curve
        .knots()
        .iter()
        .map(|k| k.at.y)
        .chain(along)
        .fold((0.0, 1.0), |(low, top), y| (low.min(y), top.max(y)))
}

/// The graph of a curve over a life from 0 to 1. Dragging moves a point, or a handle of the one
/// that is picked, which bends the curve on both sides of it or, with Shift, on one. A double click
/// adds a point, or turns one between smooth and a corner, and the secondary button shows what
/// else can be done. Returns the new list and whether the change is over.
pub fn graph(
    ui: &mut Ui,
    look: &Look,
    items: &[Variant],
    rect: Rect,
    id: Id,
) -> (Option<Variant>, bool) {
    let p = &look.palette;
    let curve = Curve::from_items(items);
    let mut all = curve.knots().to_vec();
    let (held_id, top_id, picked_id) = (id.with("held"), id.with("top"), id.with("picked"));
    // The height of the graph stays still while a point is dragged. It goes under zero only for a
    // curve that does.
    let (low, top) = ui
        .data(|d| d.get_temp::<(f32, f32)>(top_id))
        .unwrap_or_else(|| {
            let (low, top) = reach(&curve);
            (low * 1.25, top * 1.25)
        });
    let area = rect.shrink(6.0);
    let sheet = Sheet { area, low, top };
    let mut picked = ui
        .data(|d| d.get_temp::<usize>(picked_id))
        .filter(|i| *i < all.len());

    let response = ui.interact(rect, id, Sense::click_and_drag());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, tr("Curve graph")));
    let pointer = response.interact_pointer_pos();
    let mut edited = false;
    let mut ended = false;
    if response.drag_started() {
        let start = ui.input(|i| i.pointer.press_origin()).or(pointer);
        if let Some(part) = start.and_then(|at| sheet.near(&all, picked, at)) {
            if let Part::Point(i) = part {
                picked = Some(i);
            }
            ui.data_mut(|d| {
                d.insert_temp(held_id, part);
                d.insert_temp(top_id, (low, top));
            });
        }
    }
    let held = ui.data(|d| d.get_temp::<Part>(held_id));
    if let (true, Some((part, at))) = (response.dragged(), held.zip(pointer)) {
        match part {
            Part::Point(i) => moved(&mut all, i, sheet.value(at), low),
            Part::Into(i) | Part::Out(i) => {
                let alone = ui.input(|i| i.modifiers.shift);
                if let Some(from) = all.get(i).map(|k| k.at) {
                    turned(&mut all, part, sheet.steep(from, part, at), alone);
                }
            }
        }
        edited = true;
    }
    if response.drag_stopped() {
        ui.data_mut(|d| {
            d.remove::<Part>(held_id);
            d.remove::<(f32, f32)>(top_id);
        });
        ended = true;
    }
    if let Some(at) = pointer {
        let part = sheet.near(&all, picked, at);
        if response.double_clicked() {
            match part {
                Some(Part::Point(i) | Part::Into(i) | Part::Out(i)) => {
                    let bent = all.get(i).is_some_and(|k| (k.into, k.out) != (None, None));
                    let shape = if bent { Shaped::Corner } else { Shaped::Smooth };
                    shaped(&mut all, i, shape);
                }
                None => {
                    let to = sheet.value(at);
                    added(&mut all, to, low);
                    picked = all.iter().rposition(|k| k.at.x <= to.x.clamp(0.0, 1.0));
                }
            }
            (edited, ended) = (true, true);
        } else if response.clicked() || response.secondary_clicked() {
            picked = match part {
                Some(Part::Point(i) | Part::Into(i) | Part::Out(i)) => Some(i),
                None => None,
            };
        }
    }
    response.context_menu(|ui| {
        if let Some(i) = picked {
            for (name, shape) in [
                ("Smooth", Shaped::Smooth),
                ("Level", Shaped::Level),
                ("Corner", Shaped::Corner),
            ] {
                if ui.button(tr(name)).clicked() {
                    shaped(&mut all, i, shape);
                    (edited, ended) = (true, true);
                    ui.close();
                }
            }
            ui.separator();
            if ui.button(tr("Remove")).clicked() && i < all.len() {
                all.remove(i);
                picked = None;
                (edited, ended) = (true, true);
                ui.close();
            }
        } else {
            for name in ["Always the same", "Grows", "Fades", "Swells and fades"] {
                if ui.button(tr(name)).clicked() {
                    all = ready(name);
                    (edited, ended) = (true, true);
                    ui.close();
                }
            }
        }
    });
    ui.data_mut(|d| match picked {
        Some(i) => {
            d.insert_temp(picked_id, i);
        }
        None => d.remove::<usize>(picked_id),
    });

    let painter = ui.painter_at(rect);
    painter.rect_filled(
        rect,
        CornerRadius::same(layout::FIELD_RADIUS),
        color(field_fill(p)),
    );
    // The line at 1, the size a particle has without a curve.
    let one = [0.0, 1.0].map(|x| sheet.screen(Vec2::new(x, 1.0)));
    painter.line_segment(one, Stroke::new(1.0, color(p.border_subtle)));
    let curve = Curve::new(all);
    let all = curve.knots();
    let accent = color(p.accent_default);
    painter.add(Shape::line(sheet.line(&curve), Stroke::new(1.6, accent)));
    let hover = response
        .hover_pos()
        .and_then(|at| sheet.near(all, picked, at));
    let size = |part: Part| if hover == Some(part) { 4.5 } else { 3.5 };
    if let Some(i) = picked {
        for part in [Part::Into(i), Part::Out(i)] {
            let ends = all.get(i).zip(sheet.handle(all, part));
            if let Some((knot, end)) = ends {
                let ink = color(p.text_secondary);
                painter.line_segment([sheet.screen(knot.at), end], Stroke::new(1.0, ink));
                painter.circle(
                    end,
                    size(part) - 0.5,
                    color(field_fill(p)),
                    Stroke::new(1.4, ink),
                );
            }
        }
    }
    for (i, knot) in all.iter().enumerate() {
        let ink = if picked == Some(i) {
            color(p.text_primary)
        } else {
            accent
        };
        painter.circle(
            sheet.screen(knot.at),
            size(Part::Point(i)),
            ink,
            Stroke::new(1.0, color(p.text_primary)),
        );
    }
    (edited.then(|| curve.write()), ended)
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

    fn corner(x: f32, y: f32) -> Knot {
        Knot::corner(Vec2::new(x, y))
    }

    #[test]
    fn a_point_stays_between_its_neighbours() {
        let mut all = vec![corner(0.0, 1.0), corner(0.5, 1.0), corner(0.8, 0.0)];
        moved(&mut all, 1, Vec2::new(0.9, -3.0), 0.0);
        assert_eq!(all.get(1), Some(&corner(0.8, 0.0)));
        moved(&mut all, 0, Vec2::new(-1.0, 2.0), 0.0);
        assert_eq!(all.first(), Some(&corner(0.0, 2.0)));
        moved(&mut all, 9, Vec2::new(0.5, 0.5), 0.0);
        moved(&mut all, 0, Vec2::new(0.0, -3.0), -2.0);
        assert_eq!(all.first(), Some(&corner(0.0, -2.0)));
    }

    #[test]
    fn a_new_point_goes_in_its_place_and_keeps_the_bend() {
        let mut all = vec![corner(0.0, 1.0), corner(1.0, 0.0)];
        added(&mut all, Vec2::new(0.5, 2.0), 0.0);
        assert_eq!(all.get(1), Some(&corner(0.5, 2.0)));
        // Level at both ends, it is one and a half times as steep in the middle.
        let mut all = ready("Grows");
        added(&mut all, Vec2::new(0.5, 0.5), 0.0);
        let steep = all.get(1).and_then(|k| k.out).unwrap();
        assert!((steep - 1.5).abs() < 0.01, "{steep}");
        assert_eq!(all.get(1).and_then(|k| k.into), Some(steep));
    }

    #[test]
    fn a_handle_bends_both_sides_or_one() {
        let mut all = vec![corner(0.0, 0.0), corner(0.5, 1.0), corner(1.0, 1.0)];
        assert_eq!(side(&all, Part::Into(1)), Some(2.0));
        assert_eq!(side(&all, Part::Out(1)), Some(0.0));
        assert_eq!(
            (side(&all, Part::Into(0)), side(&all, Part::Out(2))),
            (None, None)
        );
        turned(&mut all, Part::Out(1), -1.0, false);
        assert_eq!((all[1].into, all[1].out), (Some(-1.0), Some(-1.0)));
        turned(&mut all, Part::Into(1), 3.0, true);
        assert_eq!((all[1].into, all[1].out), (Some(3.0), Some(-1.0)));
        shaped(&mut all, 1, Shaped::Corner);
        assert_eq!(all[1], corner(0.5, 1.0));
        shaped(&mut all, 1, Shaped::Smooth);
        assert_eq!(all[1].into, Some(0.0));
    }

    #[test]
    fn a_handle_is_where_it_was_left() {
        let area = Rect::from_min_size(pos2(10.0, 20.0), egui::vec2(200.0, 100.0));
        let sheet = Sheet {
            area,
            low: 0.0,
            top: 1.25,
        };
        let mut all = vec![corner(0.0, 0.2), corner(0.5, 0.5), corner(1.0, 1.0)];
        for part in [Part::Into(1), Part::Out(1)] {
            for steep in [-6.0, 0.0, 0.7, 4.0] {
                turned(&mut all, part, steep, false);
                let end = sheet.handle(&all, part).unwrap();
                let back = sheet.steep(all[1].at, part, end);
                assert!((back - steep).abs() < 1e-2, "{part:?} {steep} {back}");
                assert!(area.expand(4.0).contains(end));
                assert_eq!(sheet.near(&all, Some(1), end), Some(part));
                assert_eq!(sheet.near(&all, None, end), None);
            }
        }
    }
}
