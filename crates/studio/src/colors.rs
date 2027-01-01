// SPDX-License-Identifier: MIT
//! Picking colours: the swatch of the inspector with its picker, opacity included, and the strip
//! where the colours of a gradient are placed.

use std::collections::BTreeMap;

use egui::ecolor::{hsv_from_rgb, rgb_from_hsv};
use egui::{pos2, vec2, Color32, CornerRadius, FontId, Id, Pos2, Rect, Sense, Stroke, Ui};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::color;
use orbe_core::{Ramp, Variant};
use orbe_math::Color;

use crate::i18n::tr;
use crate::inspector::{drag, row_button, text, Edit, FIELD_HEIGHT, ROW_HEIGHT};

/// The width of what the picker shows.
const WIDTH: f32 = 228.0;
/// How many colours picked before are kept at hand.
const RECENT: usize = 9;
/// Most colours a gradient takes here.
const MOST: usize = 64;
/// How near the pointer has to be to the mark of a colour to take it.
const REACH: f32 = 8.0;

const WHITE: Color = Color::new(1.0, 1.0, 1.0, 1.0);

/// Red, green, blue and opacity as they are on screen, from 0 to 1.
type Shade = [f32; 4];

/// A stored colour as the bytes of the screen, from 0 to 1.
pub fn on_screen(c: Color) -> Shade {
    let part = |v: f32| f32::from(orbe_render::srgb_byte(v)) / 255.0;
    [part(c.r), part(c.g), part(c.b), c.a]
}

/// What the scene stores for a colour picked on screen.
pub fn stored([r, g, b, a]: Shade) -> Color {
    Color::new(r, g, b, a).to_linear()
}

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn solid([r, g, b, _]: Shade) -> Color32 {
    Color32::from_rgb(byte(r), byte(g), byte(b))
}

fn seen([r, g, b, a]: Shade) -> Color32 {
    Color32::from_rgba_unmultiplied(byte(r), byte(g), byte(b), byte(a))
}

/// A colour as it is typed: `#RRGGBB`, with two digits more when it lets something through.
fn written(shade: Shade) -> String {
    let [r, g, b, a] = shade.map(byte);
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

/// Reads a colour that was typed, with one or two digits for each part and with or without `#`.
/// Without an opacity it keeps `a`.
fn typed(words: &str, a: f32) -> Option<Shade> {
    let digits: Option<Vec<u8>> = words
        .trim()
        .trim_start_matches('#')
        .chars()
        .map(|c| c.to_digit(16).and_then(|d| u8::try_from(d).ok()))
        .collect();
    let whole = |n: u8| f32::from(n) / 255.0;
    match *digits?.as_slice() {
        [r, g, b] => Some([whole(r * 17), whole(g * 17), whole(b * 17), a]),
        [r, g, b, a] => Some([r, g, b, a].map(|n| whole(n * 17))),
        [r, s, g, t, b, u] => Some([whole(r * 16 + s), whole(g * 16 + t), whole(b * 16 + u), a]),
        [r, s, g, t, b, u, a, v] => {
            Some([r * 16 + s, g * 16 + t, b * 16 + u, a * 16 + v].map(whole))
        }
        _ => None,
    }
}

/// Small squares behind what lets something through.
fn checkers(ui: &Ui, look: &Look, rect: Rect) {
    let p = &look.palette;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, color(p.surface_raised));
    let side = 5.0;
    let ink = color(p.text_tertiary).gamma_multiply(0.45);
    let (across, down) = (rect.width() / side, rect.height() / side);
    for y in 0..=down as u16 {
        for x in (y % 2..=across as u16).step_by(2) {
            let corner = rect.min + vec2(f32::from(x), f32::from(y)) * side;
            let square = Rect::from_min_size(corner, vec2(side, side)).intersect(rect);
            painter.rect_filled(square, CornerRadius::ZERO, ink);
        }
    }
}

/// Fills `rect` with a grid of colours, each told by where it is from 0 to 1.
fn shaded(ui: &Ui, rect: Rect, across: u16, down: u16, at: impl Fn(f32, f32) -> Color32) {
    let mut mesh = egui::Mesh::default();
    for y in 0..=down {
        for x in 0..=across {
            let (u, v) = (
                f32::from(x) / f32::from(across),
                f32::from(y) / f32::from(down),
            );
            mesh.colored_vertex(
                pos2(
                    rect.left() + rect.width() * u,
                    rect.top() + rect.height() * v,
                ),
                at(u, v),
            );
        }
    }
    let line = u32::from(across) + 1;
    for y in 0..u32::from(down) {
        for x in 0..u32::from(across) {
            let a = y * line + x;
            mesh.add_triangle(a, a + 1, a + line);
            mesh.add_triangle(a + line, a + 1, a + line + 1);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Where the pointer holds an area, from 0 to 1 on each side, and whether it let go.
fn held(ui: &Ui, rect: Rect, id: Id, name: &str) -> (Option<Pos2>, bool) {
    let response = ui.interact(rect, id, Sense::click_and_drag());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, tr(name)));
    let at = response.interact_pointer_pos().map(|at| {
        let at = at - rect.min;
        pos2(
            (at.x / rect.width().max(1.0)).clamp(0.0, 1.0),
            (at.y / rect.height().max(1.0)).clamp(0.0, 1.0),
        )
    });
    (at, response.drag_stopped() || response.clicked())
}

/// A ring at `at`, seen over any colour.
fn ring(ui: &Ui, at: Pos2, radius: f32, fill: Color32) {
    let painter = ui.painter();
    painter.circle(at, radius, fill, Stroke::new(2.0, Color32::WHITE));
    painter.circle_stroke(
        at,
        radius + 1.5,
        Stroke::new(1.0, Color32::from_black_alpha(110)),
    );
}

/// The tint, strength and brightness of a colour. Greys have no tint and black has no strength:
/// those stay as they were last set here.
fn split(ui: &Ui, id: Id, shade: Shade) -> [f32; 3] {
    let kept = ui.data(|d| d.get_temp::<[f32; 3]>(id));
    let [r, g, b, _] = shade;
    if let Some([h, s, v]) = kept {
        let [x, y, z] = rgb_from_hsv((h, s, v));
        if [x, y, z].map(byte) == [r, g, b].map(byte) {
            return [h, s, v];
        }
    }
    let (h, s, v) = hsv_from_rgb([r, g, b]);
    [h, s, v]
}

/// The picker: strength and brightness, tint, opacity, what it is written as and the colours
/// picked before. Returns whether the colour changed and whether that change is over.
fn picker(ui: &mut Ui, look: &Look, shade: &mut Shade, clear: bool, id: Id) -> (bool, bool) {
    let round = CornerRadius::same(4);
    let kept = id.with("split");
    let [mut h, mut s, mut v] = split(ui, kept, *shade);
    let (mut changed, mut ended) = (false, false);
    let place = |ui: &mut Ui, height: f32| {
        ui.allocate_exact_size(vec2(WIDTH, height), Sense::hover())
            .0
    };
    let whole = |h: f32, s: f32, v: f32| {
        let [r, g, b] = rgb_from_hsv((h, s, v));
        [r, g, b, 1.0]
    };

    let area = place(ui, 148.0);
    shaded(ui, area, 24, 24, |x, y| solid(whole(h, x, 1.0 - y)));
    let (at, over) = held(ui, area, id.with("square"), "Strength and brightness");
    if let Some(at) = at {
        (s, v) = (at.x, 1.0 - at.y);
        changed = true;
    }
    ended |= over;
    let spot = pos2(
        area.left() + area.width() * s,
        area.top() + area.height() * (1.0 - v),
    );
    ring(
        ui,
        spot.clamp(area.min + vec2(6.0, 6.0), area.max - vec2(6.0, 6.0)),
        6.0,
        solid(whole(h, s, v)),
    );
    ui.add_space(6.0);

    let along = |bar: Rect, t: f32| {
        let t = bar.left() + bar.width() * t;
        pos2(t.clamp(bar.left() + 6.0, bar.right() - 6.0), bar.center().y)
    };
    let bar = place(ui, 14.0);
    shaded(ui, bar.shrink2(vec2(0.0, 2.0)), 36, 1, |x, _| {
        solid(whole(x, 1.0, 1.0))
    });
    let (at, over) = held(ui, bar, id.with("tint"), "Tint");
    if let Some(at) = at {
        // The end of the bar is red again, and would jump back to its start.
        h = at.x.min(0.999);
        changed = true;
    }
    ended |= over;
    ring(ui, along(bar, h), 6.0, solid(whole(h, 1.0, 1.0)));

    if changed {
        let [r, g, b, _] = whole(h, s, v);
        *shade = [r, g, b, shade[3]];
        ui.data_mut(|d| d.insert_temp(kept, [h, s, v]));
    }

    if clear {
        ui.add_space(6.0);
        let bar = place(ui, 14.0);
        let strip = bar.shrink2(vec2(0.0, 2.0));
        checkers(ui, look, strip);
        let [r, g, b, _] = *shade;
        shaded(ui, strip, 16, 1, |x, _| seen([r, g, b, x]));
        let (at, over) = held(ui, bar, id.with("opacity"), "Opacity");
        if let Some(at) = at {
            shade[3] = at.x;
            changed = true;
        }
        ended |= over;
        ring(ui, along(bar, shade[3]), 6.0, solid(*shade));
    }
    ui.add_space(8.0);

    let line = place(ui, FIELD_HEIGHT);
    let share = if clear { 72.0 } else { 0.0 };
    let hex = Rect::from_min_max(line.min, pos2(line.right() - share, line.bottom()));
    let says = Variant::Str(written(*shade));
    if let (Some(Variant::Str(words)), _) = text(ui, look, &says, true, hex, id.with("hex")) {
        if let Some(read) = typed(&words, shade[3]) {
            *shade = if clear {
                read
            } else {
                [read[0], read[1], read[2], shade[3]]
            };
            (changed, ended) = (true, true);
        }
    }
    if clear {
        let cell = Rect::from_min_max(pos2(hex.right() + 6.0, line.top()), line.max);
        let mut share = f64::from(shade[3]) * 100.0;
        let (moved, over) = drag(
            ui,
            look,
            &mut share,
            0.5,
            (0.0, 100.0),
            cell,
            None,
            true,
            " %",
            true,
        );
        if moved {
            shade[3] = (share / 100.0) as f32;
            changed = true;
        }
        ended |= over;
    }

    let recent = Id::unique("colours picked before");
    let before: Vec<Shade> = ui.data(|d| d.get_temp(recent)).unwrap_or_default();
    if !before.is_empty() {
        ui.add_space(8.0);
        let line = place(ui, 20.0);
        let step = (WIDTH + 6.0) / RECENT as f32;
        for (i, old) in before.iter().take(RECENT).enumerate() {
            let cell = Rect::from_min_size(
                pos2(line.left() + step * i as f32, line.top()),
                vec2(step - 6.0, line.height()),
            );
            let response = ui.interact(cell, id.with(("recent", i)), Sense::click());
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, written(*old)));
            tile(ui, look, *old, cell, round, response.hovered());
            if response.clicked() {
                let a = if clear { old[3] } else { shade[3] };
                *shade = [old[0], old[1], old[2], a];
                (changed, ended) = (true, true);
            }
        }
    }
    (changed, ended)
}

/// A piece of a colour: whole on the left and, when it lets something through, as it is seen on
/// the right.
fn tile(ui: &Ui, look: &Look, shade: Shade, rect: Rect, round: CornerRadius, lit: bool) {
    let p = &look.palette;
    if shade[3] < 1.0 {
        let middle = rect.left() + rect.width() * 0.5;
        let right = Rect::from_min_max(pos2(middle, rect.top()), rect.max);
        let left = Rect::from_min_max(rect.min, pos2(middle, rect.bottom()));
        checkers(ui, look, right.shrink(1.0));
        let (west, east) = (
            CornerRadius {
                ne: 0,
                se: 0,
                ..round
            },
            CornerRadius {
                nw: 0,
                sw: 0,
                ..round
            },
        );
        ui.painter().rect_filled(left, west, solid(shade));
        ui.painter().rect_filled(right, east, seen(shade));
    } else {
        ui.painter().rect_filled(rect, round, solid(shade));
    }
    let edge = if lit {
        p.border_strong
    } else {
        p.border_subtle
    };
    let edge = Stroke::new(1.0, color(edge));
    ui.painter()
        .rect_stroke(rect, round, edge, egui::StrokeKind::Inside);
}

/// Puts a colour first among those picked before.
fn remember(ui: &Ui, shade: Shade) {
    ui.data_mut(|d| {
        let id = Id::unique("colours picked before");
        let mut all: Vec<Shade> = d.get_temp(id).unwrap_or_default();
        all.retain(|old| old.map(byte) != shade.map(byte));
        all.insert(0, shade);
        all.truncate(RECENT);
        d.insert_temp(id, all);
    });
}

/// A swatch that opens the picker; `clear` when the colour can let something through. Returns
/// whether it changed and whether that change is over.
pub fn swatch(
    ui: &mut Ui,
    look: &Look,
    shade: &mut Shade,
    clear: bool,
    rect: Rect,
    id: Id,
) -> (bool, bool) {
    let response = ui.interact(rect, id, Sense::click());
    let round = CornerRadius::same(layout::FIELD_RADIUS);
    let words = written(*shade);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, words.as_str()));
    let shown = if clear {
        *shade
    } else {
        [shade[0], shade[1], shade[2], 1.0]
    };
    tile(ui, look, shown, rect, round, response.hovered());
    let luma = 0.2126 * shade[0] + 0.7152 * shade[1] + 0.0722 * shade[2];
    let ink = if luma > 0.55 {
        Color32::from_rgb(20, 22, 26)
    } else {
        Color32::from_rgb(244, 245, 247)
    };
    // Only the part that is always whole carries the letters.
    let words = written([shade[0], shade[1], shade[2], 1.0]);
    let font = FontId::new(11.5, look.medium.clone());
    let galley = ui.painter().layout_no_wrap(words, font, ink);
    let room = if shown[3] < 1.0 { 0.5 } else { 1.0 };
    if galley.size().x + 12.0 <= rect.width() * room {
        let at = pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, ink);
    }
    let mut out = (false, false);
    egui::Popup::menu(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            egui::Frame::NONE.inner_margin(6.0).show(ui, |ui| {
                ui.set_width(WIDTH);
                out = picker(ui, look, shade, clear, id.with("picker"));
            });
        });
    if out.1 {
        remember(ui, *shade);
    }
    out
}

/// The colours of a gradient in order, each with where it is.
type Stops = Vec<(f32, Color)>;

/// What a gradient is stored as: a plain list when its colours are evenly spread, and the places
/// beside the colours when they are not.
fn kept(stops: &Stops) -> Variant {
    let last = stops.len().saturating_sub(1).max(1) as f32;
    let even = stops
        .iter()
        .enumerate()
        .all(|(i, (at, _))| (at - i as f32 / last).abs() < 1e-4);
    let colors = stops.iter().map(|(_, c)| Variant::Color(*c)).collect();
    if even {
        return Variant::Array(colors);
    }
    let places = stops.iter().map(|(at, _)| Variant::Float(f64::from(*at)));
    Variant::Dict(BTreeMap::from([
        ("offsets".to_string(), Variant::Array(places.collect())),
        ("colors".to_string(), Variant::Array(colors)),
    ]))
}

/// Moves colour `i` to `to`. It can go past the others; returns its new place among them.
fn placed(stops: &mut Stops, i: usize, to: f32) -> usize {
    if i >= stops.len() {
        return i;
    }
    let (_, c) = stops.remove(i);
    let to = to.clamp(0.0, 1.0);
    let after = stops.iter().position(|(at, _)| *at > to);
    let after = after.unwrap_or(stops.len());
    stops.insert(after, (to, c));
    after
}

/// Spreads the colours evenly from the start to the end.
fn spread(stops: &mut Stops) {
    let last = stops.len().saturating_sub(1).max(1) as f32;
    for (i, (at, _)) in stops.iter_mut().enumerate() {
        *at = i as f32 / last;
    }
}

/// Turns a gradient round, so that it starts by its end.
fn flipped(stops: &mut Stops) {
    stops.reverse();
    for (at, _) in stops.iter_mut() {
        *at = 1.0 - *at;
    }
}

/// How tall the field of a gradient is, in rows of the inspector.
pub fn rows(value: &Variant) -> f32 {
    if Ramp::read(Some(value)).is_empty() {
        1.0
    } else {
        2.0
    }
}

/// The colours of a gradient: a strip with a mark under each, and below the colour that is picked
/// and where it is. A mark is dragged along the strip, a click where there is none adds one, and
/// the secondary button shows what else can be done.
pub fn gradient(ui: &mut Ui, look: &Look, value: &Variant, rect: Rect, id: Id) -> (Edit, bool) {
    let p = &look.palette;
    let ramp = Ramp::read(Some(value));
    let first = Rect::from_min_size(rect.min, vec2(rect.width(), FIELD_HEIGHT));
    if ramp.is_empty() {
        let add = row_button(ui, look, &tr("Add colours"), first, id.with("add"));
        let fades = || vec![(0.0, WHITE), (1.0, Color::new(1.0, 1.0, 1.0, 0.0))];
        return (add.then(|| kept(&fades())), add);
    }
    let mut stops: Stops = ramp.stops().to_vec();
    let (picked_id, held_id) = (id.with("picked"), id.with("held"));
    let mut picked = ui
        .data(|d| d.get_temp::<usize>(picked_id))
        .unwrap_or(0)
        .min(stops.len() - 1);
    let (mut edited, mut ended) = (false, false);

    // Room for half a mark at each end.
    let bar = Rect::from_min_max(
        first.min + vec2(6.0, 0.0),
        pos2(first.right() - 6.0, first.bottom() - 9.0),
    );
    let x = |at: f32| bar.left() + bar.width() * at;
    let response = ui.interact(first, id.with("strip"), Sense::click_and_drag());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, tr("Gradient")));
    let near = |stops: &Stops, at: Pos2| {
        let far = stops.iter().map(|(place, _)| (x(*place) - at.x).abs());
        far.enumerate()
            .filter(|(_, far)| *far <= REACH)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    };
    let along = |at: Pos2| ((at.x - bar.left()) / bar.width().max(1.0)).clamp(0.0, 1.0);
    let pointer = response.interact_pointer_pos();
    if response.drag_started() {
        let start = ui.input(|i| i.pointer.press_origin()).or(pointer);
        if let Some(i) = start.and_then(|at| near(&stops, at)) {
            picked = i;
            ui.data_mut(|d| d.insert_temp(held_id, true));
        }
    }
    let holds = ui.data(|d| d.get_temp(held_id)) == Some(true);
    if let (true, true, Some(at)) = (holds, response.dragged(), pointer) {
        picked = placed(&mut stops, picked, along(at));
        edited = true;
    }
    if response.drag_stopped() && holds {
        ui.data_mut(|d| d.remove::<bool>(held_id));
        ended = true;
    }
    if let Some(at) = pointer.filter(|_| response.clicked() || response.secondary_clicked()) {
        match near(&stops, at) {
            Some(i) => picked = i,
            None if response.clicked() && stops.len() < MOST => {
                let to = along(at);
                stops.push((1.0, ramp.at(to)));
                let end = stops.len() - 1;
                picked = placed(&mut stops, end, to);
                (edited, ended) = (true, true);
            }
            None => {}
        }
    }
    response.context_menu(|ui| {
        let mut change = |ui: &mut Ui, name: &str, make: &mut dyn FnMut()| {
            if ui.button(tr(name)).clicked() {
                make();
                (edited, ended) = (true, true);
                ui.close();
            }
        };
        change(ui, "Spread evenly", &mut || spread(&mut stops));
        change(ui, "Turn round", &mut || {
            flipped(&mut stops);
            picked = stops.len() - 1 - picked;
        });
        ui.separator();
        change(ui, "Remove colour", &mut || {
            stops.remove(picked);
        });
    });
    if stops.is_empty() {
        return (Some(kept(&stops)), true);
    }
    picked = picked.min(stops.len() - 1);
    ui.data_mut(|d| d.insert_temp(picked_id, picked));

    let shown = Ramp::read(Some(&kept(&stops)));
    if stops.iter().any(|(_, c)| c.a < 1.0) {
        checkers(ui, look, bar);
    }
    shaded(ui, bar, 64, 1, |t, _| seen(on_screen(shown.at(t))));
    let edge = Stroke::new(1.0, color(p.border_subtle));
    ui.painter()
        .rect_stroke(bar, CornerRadius::ZERO, edge, egui::StrokeKind::Outside);
    for (i, (at, c)) in stops.iter().enumerate() {
        let tip = pos2(x(*at), bar.bottom() - 3.0);
        let base = first.bottom();
        let ink = if i == picked {
            p.accent_default
        } else {
            p.text_secondary
        };
        let house = vec![
            tip,
            pos2(tip.x + 5.0, tip.y + 5.0),
            pos2(tip.x + 5.0, base),
            pos2(tip.x - 5.0, base),
            pos2(tip.x - 5.0, tip.y + 5.0),
        ];
        ui.painter().add(egui::Shape::convex_polygon(
            house,
            solid(on_screen(*c)),
            Stroke::new(1.5, color(ink)),
        ));
    }

    let below = Rect::from_min_size(
        pos2(rect.left(), rect.top() + ROW_HEIGHT),
        vec2(rect.width(), FIELD_HEIGHT),
    );
    let share = 62.0_f32.min(below.width() * 0.45);
    let tint = Rect::from_min_max(below.min, pos2(below.right() - share - 4.0, below.bottom()));
    let place = Rect::from_min_max(pos2(below.right() - share, below.top()), below.max);
    if let Some((at, c)) = stops.get(picked).copied() {
        let mut shade = on_screen(c);
        let (changed, over) = swatch(ui, look, &mut shade, true, tint, id.with("colour"));
        if changed {
            if let Some(stop) = stops.get_mut(picked) {
                stop.1 = stored(shade);
            }
        }
        let mut part = f64::from(at) * 100.0;
        let (moved, done) = drag(
            ui,
            look,
            &mut part,
            0.5,
            (0.0, 100.0),
            place,
            None,
            true,
            " %",
            false,
        );
        if moved {
            let to = placed(&mut stops, picked, (part / 100.0) as f32);
            ui.data_mut(|d| d.insert_temp(picked_id, to));
        }
        edited |= changed || moved;
        ended |= over || done;
    }
    (edited.then(|| kept(&stops)), ended)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color = Color::new(1.0, 0.0, 0.0, 1.0);
    const BLUE: Color = Color::new(0.0, 0.0, 1.0, 0.5);

    #[test]
    fn a_typed_colour_reads_back_as_it_was_written() {
        let shade = [1.0, 128.0 / 255.0, 0.0, 1.0];
        assert_eq!(written(shade), "#FF8000");
        assert_eq!(typed("#FF8000", 1.0), Some(shade));
        assert_eq!(typed(" ff8000 ", 0.5), Some([shade[0], shade[1], 0.0, 0.5]));
        assert_eq!(written([1.0, 0.0, 0.0, 0.0]), "#FF000000");
        assert_eq!(typed("#FF000000", 1.0), Some([1.0, 0.0, 0.0, 0.0]));
        assert_eq!(typed("#f00", 1.0), Some([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(typed("#f008", 1.0).map(|c| byte(c[3])), Some(0x88));
        for wrong in ["", "#", "#12", "#ñandú", "#12345", "red"] {
            assert_eq!(typed(wrong, 1.0), None, "{wrong}");
        }
    }

    #[test]
    fn a_gradient_keeps_its_places_only_when_they_are_uneven() {
        let even = vec![(0.0, RED), (0.5, BLUE), (1.0, RED)];
        assert!(matches!(kept(&even), Variant::Array(_)));
        let uneven = vec![(0.0, RED), (0.8, BLUE), (1.0, RED)];
        let value = kept(&uneven);
        assert!(matches!(value, Variant::Dict(_)));
        for stops in [even, uneven] {
            assert_eq!(Ramp::read(Some(&kept(&stops))).stops(), stops);
        }
        // One colour that is not at the start keeps its place too.
        let one = vec![(0.4, RED)];
        assert_eq!(Ramp::read(Some(&kept(&one))).stops(), one);
    }

    #[test]
    fn a_colour_can_be_moved_past_another() {
        let mut stops = vec![(0.0, RED), (0.5, BLUE), (1.0, RED)];
        assert_eq!(placed(&mut stops, 0, 0.7), 1);
        assert_eq!(stops, [(0.5, BLUE), (0.7, RED), (1.0, RED)]);
        assert_eq!(placed(&mut stops, 0, 7.0), 2);
        assert_eq!(stops, [(0.7, RED), (1.0, RED), (1.0, BLUE)]);
        spread(&mut stops);
        assert_eq!(stops[1].0, 0.5);
        flipped(&mut stops);
        assert_eq!(stops[0], (0.0, BLUE));
    }
}
