// SPDX-License-Identifier: MIT
//! The curves of the timeline: how the numbers of one row change over time, one line each, with
//! keys that are dragged in time and value and handles that bend the way in and out of them.

use super::timeline::{row_name, Timeline, NAMES_WIDTH, ROW};
use crate::i18n::tr;
use crate::inspector::{self, Field};
use egui::{pos2, vec2, Color32, CornerRadius, Id, Pos2, Rangef, Rect, Sense, Shape, Stroke, Ui};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::{color, field_fill};
use orbe_anim::{numbers, with_number, Bend, Clip, Lane, Side, Track};
use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneTree};

/// How near the pointer has to be to a point to take it, in screen pixels.
const REACH: f32 = 9.0;
/// How long a handle is, in screen pixels.
const HANDLE: f32 = 40.0;
/// How far a key goes sideways before its time changes, in screen pixels.
const STICKS: f32 = 6.0;
/// The nearest a key comes to the one beside it, in seconds.
const APART: f32 = 0.01;
/// How far apart the points of a drawn curve are, in screen pixels.
const FINE: f32 = 2.0;

/// What the curves are showing.
#[derive(Default)]
pub(crate) struct Graph {
    pub(crate) open: bool,
    /// The row on show.
    row: usize,
    /// The numbers of a value that are not on show, a bit each.
    hidden: u8,
    held: Option<Held>,
    /// What the menu of the secondary button is about: a key, or else a moment.
    asked: (Option<usize>, f32),
}

impl Graph {
    /// As open as this one, with nothing picked.
    pub(super) fn emptied(&self) -> Graph {
        Graph {
            open: self.open,
            ..Graph::default()
        }
    }
}

/// A point of the graph.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    key: usize,
    /// Which number of the value.
    number: usize,
    /// The handle on one side of the key, or the key itself.
    side: Option<Side>,
}

/// What is being dragged.
struct Held {
    row: usize,
    part: Part,
    /// Where it was taken, and the time its key had.
    from: Pos2,
    time: f32,
    /// The values on show, which stay still meanwhile.
    range: (f64, f64),
}

/// Where a graph is drawn, and what it shows.
struct Sheet {
    area: Rect,
    length: f32,
    range: (f64, f64),
    /// What a value is shown times.
    unit: f64,
}

impl Sheet {
    fn x(&self, time: f32) -> f32 {
        self.area.left() + self.area.width() * (time / self.length)
    }

    fn tall(&self) -> f64 {
        f64::from(self.area.height().max(1.0)) / (self.range.1 - self.range.0)
    }

    fn y(&self, value: f64) -> f32 {
        self.area.bottom() - ((value - self.range.0) * self.tall()) as f32
    }

    fn time(&self, x: f32) -> f32 {
        ((x - self.area.left()) / self.area.width().max(1.0)).clamp(0.0, 1.0) * self.length
    }

    /// The value at a height, as round as a pixel lets it be.
    fn value(&self, y: f32) -> f64 {
        let unit = self.unit;
        let value = self.range.0 + f64::from(self.area.bottom() - y) / self.tall();
        let fine = 10.0_f64.powf((unit / self.tall()).log10().floor());
        (value * unit / fine).round() * fine / unit
    }

    /// Where the end of a handle is, for a curve that goes `steep` through `at`.
    fn handle(&self, at: Pos2, side: Side, steep: f64) -> Pos2 {
        let across = f64::from(self.area.width()) / f64::from(self.length);
        let way = vec2(across as f32, -(steep * self.tall()) as f32).normalized();
        match side {
            Side::Into => at - way * HANDLE,
            Side::Out => at + way * HANDLE,
        }
    }

    /// How steep the curve is when the end of a handle of the point `at` is at `to`. It never goes
    /// past upright, to the other side.
    fn steep(&self, at: Pos2, side: Side, to: Pos2) -> f64 {
        let way = if side == Side::Into { -1.0 } else { 1.0 };
        let across = ((to.x - at.x) * way).max(2.0);
        let seconds = f64::from(across / self.area.width().max(1.0) * self.length);
        f64::from((at.y - to.y) * way) / self.tall() / seconds
    }
}

/// The parts on show, with where each is. Only the key `chosen` has handles.
fn parts(
    sheet: &Sheet,
    lane: &Lane,
    track: &Track,
    chosen: Option<usize>,
    hidden: u8,
) -> Vec<(Part, Pos2)> {
    let mut out = Vec::new();
    for (key, time) in lane.times().enumerate() {
        let all = lane.value(key).and_then(numbers).unwrap_or_default();
        for (number, value) in all.into_iter().enumerate() {
            if hidden & (1 << number) != 0 {
                continue;
            }
            let at = pos2(sheet.x(time), sheet.y(value));
            let part = |side| Part { key, number, side };
            out.push((part(None), at));
            for side in Side::BOTH {
                let slope = track.slope(key, side).filter(|_| chosen == Some(key));
                let steep = slope.and_then(|s| numbers(&s)?.get(number).copied());
                if let Some(steep) = steep {
                    out.push((part(Some(side)), sheet.handle(at, side, steep)));
                }
            }
        }
    }
    out
}

/// The part nearest to `at` within reach.
fn near(all: &[(Part, Pos2)], at: Pos2) -> Option<Part> {
    all.iter()
        .map(|(part, spot)| (*part, spot.distance(at)))
        .filter(|(_, far)| *far <= REACH)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(part, _)| part)
}

/// The numbers of the row at even moments, from the start to the end.
fn sampled(track: &Track, length: f32, count: u16) -> Vec<(f32, Vec<f64>)> {
    (0..=count)
        .filter_map(|i| {
            let time = length * f32::from(i) / f32::from(count.max(1));
            Some((time, numbers(&track.sample(time)?)?))
        })
        .collect()
}

/// The values to show so that every line on show fits, with some room around.
fn fitting(lines: &[(f32, Vec<f64>)], keys: &[Vec<f64>], hidden: u8) -> (f64, f64) {
    let all = lines.iter().map(|(_, v)| v).chain(keys);
    let (low, top) = all
        .flat_map(|v| v.iter().enumerate())
        .filter(|(i, _)| hidden & (1 << i) == 0)
        .fold((f64::MAX, f64::MIN), |(low, top), (_, v)| {
            (low.min(*v), top.max(*v))
        });
    if low > top {
        return (0.0, 1.0);
    }
    // A line that never changes still has room to be pulled.
    let room = ((top - low) * 0.15).max(low.abs().max(top.abs()) * 1e-3);
    let room = if top - low < 1e-9 {
        (low.abs() * 0.5).max(0.5)
    } else {
        room
    };
    (low - room, top + room)
}

/// The least of 1, 2 or 5 times a power of ten that is no less than `least`.
fn round_step(least: f64) -> f64 {
    let ten = 10.0_f64.powf(least.max(1e-9).log10().floor());
    [1.0, 2.0, 5.0]
        .into_iter()
        .map(|n| n * ten)
        .find(|s| *s >= least)
        .unwrap_or(10.0 * ten)
}

/// A number with no more decimals than it needs.
fn written(value: f64) -> String {
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_string()
}

/// Whether the inspector shows what the row moves in degrees.
fn in_degrees(tree: &SceneTree, player: Option<Handle<Node>>, lane: &Lane) -> bool {
    let find = || {
        let player = player?;
        let root = tree.node(player).and_then(Node::parent).unwrap_or(player);
        let node = tree.find(root, lane.node())?;
        let kind = tree.node(node)?.kind();
        inspector::sections(kind, node == tree.root())
            .into_iter()
            .flat_map(|s| s.specs)
            .find(|s| Some(s.key) == lane.property())
            .map(|s| matches!(s.field, Field::Angle | Field::Euler))
    };
    find().unwrap_or(false)
}

impl Timeline {
    /// The rows by name, and beside them the curves of the one picked. `across` is where its
    /// moments are. Returns whether something is being dragged.
    pub(super) fn curves(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        clip: &mut Clip,
        tree: &SceneTree,
        area: Rect,
        across: Rangef,
    ) -> bool {
        let p = &look.palette;
        if let Some((row, _)) = self.chosen {
            self.graph.row = row;
        }
        self.graph.row = self.graph.row.min(clip.lanes().len().saturating_sub(1));
        self.names(ui, look, clip, tree, area);
        let rect = Rect::from_x_y_ranges(across, area.y_range());
        ui.painter().rect_filled(
            rect.expand2(vec2(8.0, 0.0)),
            CornerRadius::same(layout::FIELD_RADIUS),
            color(field_fill(p)),
        );
        let lane = clip.lanes().get(self.graph.row);
        let track = lane.and_then(|l| Some((l.clone(), l.track()?)));
        let shown = track.filter(|(l, _)| l.value(0).and_then(numbers).is_some());
        let Some((lane, track)) = shown else {
            let hint = if clip.lanes().is_empty() {
                "Select a node, put the playhead on a moment and press Add key"
            } else {
                "Only rows of numbers have curves"
            };
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                tr(hint),
                egui::FontId::new(12.0, look.medium.clone()),
                color(p.text_tertiary),
            );
            return false;
        };
        let degrees = in_degrees(tree, self.player(), &lane);
        self.graph_of(ui, look, clip, (&lane, &track), rect, degrees)
    }

    /// The names of the rows, to pick the one on show.
    fn names(&mut self, ui: &mut Ui, look: &Look, clip: &Clip, tree: &SceneTree, area: Rect) {
        let p = &look.palette;
        let side = Rect::from_min_size(area.min, vec2(NAMES_WIDTH - 8.0, area.height()));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(side));
        egui::ScrollArea::vertical()
            .id_salt("timeline-curve-rows")
            .auto_shrink([false, false])
            .show(&mut ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (index, lane) in clip.lanes().iter().enumerate() {
                    let size = vec2(ui.available_width(), ROW);
                    let (row, r) = ui.allocate_exact_size(size, Sense::click());
                    let name = row_name(tree, self.player(), lane);
                    let on = index == self.graph.row;
                    r.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, on, &name)
                    });
                    if on || r.hovered() {
                        ui.painter().rect_filled(
                            row,
                            CornerRadius::same(layout::CONTROL_RADIUS),
                            color(p.control_bg_hover).gamma_multiply(if on { 1.0 } else { 0.5 }),
                        );
                    }
                    ui.painter()
                        .with_clip_rect(row.shrink(4.0).intersect(ui.clip_rect()))
                        .text(
                            pos2(row.left() + 8.0, row.center().y),
                            egui::Align2::LEFT_CENTER,
                            name,
                            egui::FontId::new(12.0, look.medium.clone()),
                            color(if on { p.text_primary } else { p.text_secondary }),
                        );
                    if r.clicked() && !on {
                        self.graph.row = index;
                        self.graph.hidden = 0;
                        self.chosen = None;
                    }
                }
            });
    }

    fn graph_of(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        clip: &mut Clip,
        (lane, track): (&Lane, &Track),
        rect: Rect,
        degrees: bool,
    ) -> bool {
        let p = &look.palette;
        let row = self.graph.row;
        let unit = if degrees { 1.0_f64.to_degrees() } else { 1.0 };
        let keys: Vec<Vec<f64>> = (0..lane.times().count())
            .map(|i| lane.value(i).and_then(numbers).unwrap_or_default())
            .collect();
        let count = keys.iter().map(Vec::len).max().unwrap_or(0);
        let inks: Vec<Color32> = match count {
            1 => vec![color(p.accent_default)],
            _ => [
                p.status_danger_fg,
                p.status_success_fg,
                p.status_info_fg,
                p.text_secondary,
            ]
            .map(color)
            .to_vec(),
        };
        // The graph takes the pointer first, so that what lies over it takes it back.
        let id = Id::unique("timeline-curves");
        let response = ui.interact(rect.expand(6.0), id, Sense::click_and_drag());
        let name = tr("Curves");
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &name));
        self.chips(ui, look, lane, &inks, rect);
        let hidden = self.graph.hidden;

        let length = clip.length();
        let lines = sampled(
            track,
            length,
            (rect.width() / FINE).clamp(1.0, 4000.0) as u16,
        );
        let sheet = Sheet {
            area: rect.shrink2(vec2(0.0, 6.0)),
            length,
            range: match &self.graph.held {
                Some(held) => held.range,
                None => fitting(&lines, &keys, hidden),
            },
            unit,
        };
        let chosen = self.chosen.filter(|c| c.0 == row).map(|c| c.1);
        let all = parts(&sheet, lane, track, chosen, hidden);
        let pointer = response.interact_pointer_pos();

        if response.drag_started() {
            let from = ui.input(|i| i.pointer.press_origin()).or(pointer);
            let part = from.and_then(|at| near(&all, at));
            self.graph.held = part.zip(from).and_then(|(part, from)| {
                Some(Held {
                    row,
                    part,
                    from,
                    time: lane.times().nth(part.key)?,
                    range: sheet.range,
                })
            });
            if let Some(part) = part {
                self.choose(lane, row, part.key);
            }
        } else if response.clicked() {
            match pointer.map(|at| (near(&all, at), at)) {
                Some((Some(part), _)) => self.choose(lane, row, part.key),
                Some((None, at)) => {
                    self.time = round(sheet.time(at.x));
                    (self.chosen, self.preview, self.running) = (None, true, false);
                }
                None => {}
            }
        }
        if response.double_clicked() {
            match pointer.map(|at| (near(&all, at), at)) {
                Some((Some(part), _)) => {
                    let straight = lane.interpolation() == "linear";
                    let bent = Side::BOTH
                        .iter()
                        .any(|s| lane.slope(part.key, *s).is_some());
                    let bend = if straight || bent {
                        Bend::Smooth
                    } else {
                        Bend::Corner
                    };
                    clip.set_bend(row, part.key, bend);
                }
                Some((None, at)) => self.key_along(clip, lane, track, sheet.time(at.x)),
                None => {}
            }
        }
        let mut dragging = false;
        if let (true, Some(at)) = (response.dragged(), pointer) {
            if let Some(held) = &self.graph.held {
                dragging = true;
                let alone = ui.input(|i| i.modifiers.shift);
                let time = pull(clip, (lane, track), &sheet, held, at, alone);
                if let Some(time) = time {
                    self.time = time;
                }
            }
        }
        if response.drag_stopped() {
            self.graph.held = None;
        }
        if response.secondary_clicked() {
            if let Some(at) = pointer {
                let part = near(&all, at);
                self.graph.asked = (part.map(|part| part.key), sheet.time(at.x));
                if let Some(part) = part {
                    self.choose(lane, row, part.key);
                }
            }
        }
        response.context_menu(|ui| self.ask(ui, clip, lane, track));

        let painter = ui.painter_at(rect.expand2(vec2(8.0, 0.0)));
        grid(&painter, look, &sheet, degrees);
        for (number, ink) in inks.iter().enumerate().take(count) {
            if hidden & (1 << number) != 0 {
                continue;
            }
            let line: Vec<Pos2> = lines
                .iter()
                .filter_map(|(time, v)| Some(pos2(sheet.x(*time), sheet.y(*v.get(number)?))))
                .collect();
            painter.add(Shape::line(line, Stroke::new(1.8, *ink)));
        }
        let held = self.graph.held.as_ref().map(|h| h.part);
        let hover = held.or(response.hover_pos().and_then(|at| near(&all, at)));
        for (part, at) in &all {
            let ink = inks.get(part.number).copied().unwrap_or_default();
            let big = if hover == Some(*part) { 1.0 } else { 0.0 };
            if part.side.is_some() {
                let own = Part {
                    side: None,
                    ..*part
                };
                if let Some((_, key)) = all.iter().find(|(p, _)| *p == own) {
                    painter.line_segment([*key, *at], Stroke::new(1.0, color(p.text_secondary)));
                }
                let fill = color(field_fill(p));
                painter.circle(
                    *at,
                    3.5 + big,
                    fill,
                    Stroke::new(1.4, color(p.text_secondary)),
                );
            } else {
                let edge = if chosen == Some(part.key) {
                    Stroke::new(2.0, color(p.text_primary))
                } else {
                    Stroke::NONE
                };
                painter.circle(*at, 4.0 + big, ink, edge);
            }
        }
        // What the point under the pointer says.
        let says = hover.filter(|part| part.side.is_none()).and_then(|part| {
            let (_, at) = all.iter().find(|(p, _)| *p == part)?;
            let value = keys.get(part.key)?.get(part.number)?;
            let mark = if degrees { "°" } else { "" };
            let time = lane.times().nth(part.key)?;
            let text = format!(
                "{} s  {}{mark}",
                written(f64::from(time)),
                written(value * unit)
            );
            Some((*at, text))
        });
        if let Some((at, text)) = says {
            let font = egui::FontId::new(11.0, look.medium.clone());
            let text = painter.layout_no_wrap(text, font, color(p.text_primary));
            let size = text.size() + vec2(12.0, 6.0);
            // Over the point or under it, clear of the handles and of the playhead.
            let left = (at.x + 8.0).min(rect.right() - size.x);
            let top = if at.y - size.y - 14.0 > rect.top() {
                at.y - size.y - 14.0
            } else {
                at.y + 14.0
            };
            let bubble = Rect::from_min_size(pos2(left, top), size);
            painter.rect_filled(bubble, CornerRadius::same(6), color(p.surface_panel));
            painter.galley(bubble.min + vec2(6.0, 3.0), text, Color32::WHITE);
        }
        dragging
    }

    /// Picks a key, and shows the scene at it.
    fn choose(&mut self, lane: &Lane, row: usize, key: usize) {
        self.chosen = Some((row, key));
        if let Some(time) = lane.times().nth(key) {
            self.time = time;
        }
        (self.preview, self.running) = (true, false);
    }

    /// Adds a key where the curve is at `time`, and picks it.
    fn key_along(&mut self, clip: &mut Clip, lane: &Lane, track: &Track, time: f32) {
        let time = round(time);
        let (Some(value), Some(property)) = (track.sample(time), lane.property()) else {
            return;
        };
        clip.set_key(lane.node(), property, time, value);
        let row = self.graph.row;
        let Some(lane) = clip.lanes().get(row) else {
            return;
        };
        if let Some(key) = lane.times().position(|t| (t - time).abs() < APART / 2.0) {
            self.choose(lane, row, key);
        }
    }

    /// What the secondary button offers.
    fn ask(&mut self, ui: &mut Ui, clip: &mut Clip, lane: &Lane, track: &Track) {
        let (key, time) = self.graph.asked;
        let row = self.graph.row;
        let Some(key) = key else {
            if ui.button(tr("Add key")).clicked() {
                self.key_along(clip, lane, track, time);
                ui.close();
            }
            return;
        };
        for (name, bend) in [
            ("Smooth", Bend::Smooth),
            ("Level", Bend::Level),
            ("Corner", Bend::Corner),
        ] {
            if ui.button(tr(name)).clicked() {
                clip.set_bend(row, key, bend);
                ui.close();
            }
        }
        ui.separator();
        if ui.button(tr("Remove")).clicked() {
            clip.remove_key(row, key);
            self.chosen = None;
            ui.close();
        }
    }

    /// The names of the numbers, over the graph: a click hides one or shows it again.
    fn chips(&mut self, ui: &mut Ui, look: &Look, lane: &Lane, inks: &[Color32], rect: Rect) {
        let names: &[&str] = match lane.value(0) {
            Some(Variant::Vec2(_)) => &["X", "Y"],
            Some(Variant::Vec3(_)) => &["X", "Y", "Z"],
            Some(Variant::Color(_)) => &["R", "G", "B", "A"],
            _ => return,
        };
        let size = vec2(24.0, 20.0);
        let left = rect.right() - (size.x + 4.0) * names.len() as f32;
        for (i, (name, ink)) in names.iter().zip(inks).enumerate() {
            let at = pos2(left + (size.x + 4.0) * i as f32, rect.top() + 4.0);
            let chip = Rect::from_min_size(at, size);
            let r = ui.interact(chip, Id::unique(("timeline-number", i)), Sense::click());
            let on = self.graph.hidden & (1 << i) == 0;
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, *name));
            let p = &look.palette;
            let fill = color(if r.hovered() {
                p.control_bg_hover
            } else {
                p.surface_panel
            });
            ui.painter().rect_filled(chip, CornerRadius::same(6), fill);
            ui.painter().text(
                chip.center(),
                egui::Align2::CENTER_CENTER,
                name,
                egui::FontId::new(11.5, look.strong.clone()),
                if on { *ink } else { color(p.text_disabled) },
            );
            if r.clicked() {
                self.graph.hidden ^= 1 << i;
            }
        }
    }
}

fn round(time: f32) -> f32 {
    (time * 100.0).round() / 100.0
}

/// Moves what is held to `at`. A handle takes the one across its key with it unless it is `alone`.
/// Returns the time of the key.
fn pull(
    clip: &mut Clip,
    (lane, track): (&Lane, &Track),
    sheet: &Sheet,
    held: &Held,
    at: Pos2,
    alone: bool,
) -> Option<f32> {
    let Part { key, number, side } = held.part;
    let row = held.row;
    let was = lane.value(key)?;
    let time = lane.times().nth(key)?;
    let Some(side) = side else {
        clip.set_value(row, key, with_number(was, number, sheet.value(at.y)));
        // Straight up or down, it keeps its time.
        let to = if (at.x - held.from.x).abs() < STICKS {
            held.time
        } else {
            round(sheet.time(at.x))
        };
        let around = |i: Option<usize>| i.and_then(|i| lane.times().nth(i));
        let low = around(key.checked_sub(1)).map_or(0.0, |t| t + APART);
        let high = around(Some(key + 1)).map_or(sheet.length, |t| t - APART);
        let to = to.min(high).max(low);
        if (to - time).abs() > 1e-4 {
            clip.move_key(row, key, to);
            return Some(to);
        }
        return Some(time);
    };
    let value = *numbers(was)?.get(number)?;
    let from = pos2(sheet.x(time), sheet.y(value));
    let steep = sheet.steep(from, side, at);
    for each in Side::BOTH {
        if each == side || !alone {
            if let Some(slope) = track.slope(key, each) {
                clip.set_slope(row, key, each, Some(with_number(&slope, number, steep)));
            }
        }
    }
    Some(time)
}

/// The lines of the values behind the curves, with what each is.
fn grid(painter: &egui::Painter, look: &Look, sheet: &Sheet, degrees: bool) {
    let unit = sheet.unit;
    let p = &look.palette;
    let (low, top) = (sheet.range.0 * unit, sheet.range.1 * unit);
    let step = round_step((top - low) * 30.0 / f64::from(sheet.area.height().max(1.0)));
    let first = (low / step).ceil();
    let mark = if degrees { "°" } else { "" };
    for i in 0..64 {
        let value = (first + f64::from(i)) * step;
        if value > top {
            break;
        }
        let y = sheet.y(value / unit);
        let zero = value.abs() < step * 1e-6;
        let ink = color(p.border_subtle).gamma_multiply(if zero { 1.0 } else { 0.55 });
        painter.hline(sheet.area.x_range(), y, Stroke::new(1.0, ink));
        painter.text(
            pos2(sheet.area.left() + 6.0, y - 1.0),
            egui::Align2::LEFT_BOTTOM,
            format!("{}{mark}", written(value)),
            egui::FontId::new(10.0, look.medium.clone()),
            color(p.text_tertiary),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_math::Vec2;

    fn sheet() -> Sheet {
        Sheet {
            area: Rect::from_min_size(pos2(100.0, 50.0), vec2(200.0, 100.0)),
            length: 2.0,
            range: (0.0, 10.0),
            unit: 1.0,
        }
    }

    fn clip() -> Clip {
        let mut clip = Clip::new(2.0);
        for (time, x, y) in [(0.0, 0.0, 5.0), (1.0, 5.0, 5.0), (2.0, 10.0, 5.0)] {
            clip.set_key("A", "position", time, Variant::Vec2(Vec2::new(x, y)));
        }
        clip
    }

    fn pulled(clip: &mut Clip, part: Part, at: Pos2, alone: bool) {
        let lane = clip.lanes()[0].clone();
        let track = lane.track().unwrap();
        let held = Held {
            row: 0,
            part,
            from: pos2(200.0, 100.0),
            time: lane.times().nth(part.key).unwrap(),
            range: (0.0, 10.0),
        };
        pull(clip, (&lane, &track), &sheet(), &held, at, alone);
    }

    #[test]
    fn a_key_is_dragged_in_value_and_past_a_little_in_time() {
        let mut clip = clip();
        let part = Part {
            key: 1,
            number: 0,
            side: None,
        };
        pulled(&mut clip, part, pos2(203.0, 70.0), false);
        let lane = &clip.lanes()[0];
        assert_eq!(lane.times().nth(1), Some(1.0));
        assert_eq!(lane.value(1), Some(&Variant::Vec2(Vec2::new(8.0, 5.0))));
        // Never past the key after it.
        pulled(&mut clip, part, pos2(400.0, 70.0), false);
        let times: Vec<f32> = clip.lanes()[0].times().collect();
        assert_eq!(times.len(), 3);
        assert!((times[1] - 1.99).abs() < 1e-4, "{times:?}");
    }

    #[test]
    fn a_handle_bends_one_number_on_both_sides_or_one() {
        let mut clip = clip();
        let part = Part {
            key: 1,
            number: 0,
            side: Some(Side::Out),
        };
        // 20 pixels are 0.2 s across and 2 up.
        pulled(&mut clip, part, pos2(220.0, 80.0), true);
        let slope = |clip: &Clip, side| match clip.lanes()[0].slope(1, side) {
            Some(Variant::Vec2(v)) => *v,
            other => panic!("{other:?}"),
        };
        assert!((slope(&clip, Side::Out).x - 10.0).abs() < 1e-3);
        assert!((slope(&clip, Side::Into).x - 5.0).abs() < 1e-3);
        assert_eq!(slope(&clip, Side::Out).y, 0.0);
        pulled(&mut clip, part, pos2(220.0, 100.0), false);
        assert_eq!(slope(&clip, Side::Out).x, 0.0);
        assert_eq!(slope(&clip, Side::Into).x, 0.0);
    }

    #[test]
    fn what_is_near_is_what_is_on_show() {
        let clip = clip();
        let lane = &clip.lanes()[0];
        let track = lane.track().unwrap();
        let at = pos2(200.0, 100.0);
        let both = parts(&sheet(), lane, &track, Some(1), 0);
        // Three keys of two numbers, and four handles.
        assert_eq!(both.len(), 10);
        let second = parts(&sheet(), lane, &track, None, 0b01);
        assert_eq!(second.len(), 3);
        assert_eq!(near(&second, at).map(|p| p.number), Some(1));
        assert_eq!(near(&second, pos2(150.0, 60.0)), None);
    }

    #[test]
    fn the_graph_fits_its_lines_and_is_numbered_roundly() {
        assert_eq!(fitting(&[], &[], 0), (0.0, 1.0));
        let (low, top) = fitting(&[], &[vec![3.0]], 0);
        assert!(low < 3.0 && top > 3.0);
        let (low, top) = fitting(&[(0.0, vec![0.0, 900.0])], &[vec![10.0, 0.0]], 0b10);
        assert!(low < 0.0 && low > -5.0 && top > 10.0 && top < 15.0);
        assert_eq!(round_step(0.3), 0.5);
        assert_eq!(round_step(7.0), 10.0);
        assert_eq!(written(-0.0001), "0");
        assert_eq!(written(2.5), "2.5");
    }
}
