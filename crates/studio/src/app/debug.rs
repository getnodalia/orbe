// SPDX-License-Identifier: MIT
//! What shows while the running game is held, at a breakpoint or where a script failed: its code
//! with the line reached and, one step at a time, the lines that ran after it, the functions
//! under way, what each one knew and the expressions being watched.

use super::script::{describe, laid_out, line_marks, word_at, CODE_SIZE, SCRIPT_KEY};
use super::Studio;
use crate::glyph;
use crate::i18n::{tr, tr_with};
use egui::{pos2, vec2, Align2, Context, CornerRadius, FontId, Rect, RichText, Ui};
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;
use orbe_core::Variant;
use orbe_script::{Step, Stop};
use std::collections::BTreeSet;

/// The longest a value is shown.
const SHOWN: usize = 60;
/// How wide what is known shows beside the code.
const WIDE: f32 = 320.0;
/// The deepest a value inside others opens.
const DEEP: usize = 6;

/// A way on from where the game is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Go {
    /// To the line that ran before.
    Back,
    /// To the next line that ran, inside a function if one was called.
    Into,
    /// To the next line of this function, or of the one that called it.
    Over,
    /// To the function that called this one.
    Out,
    /// Lets the game run.
    On,
}

/// Where the running game is held.
#[derive(Clone, Debug)]
pub(crate) struct Held {
    /// The path of the node whose script it is.
    pub(crate) node: String,
    pub(crate) stop: Stop,
    /// The step being looked at; the first one is where it stopped.
    pub(crate) step: usize,
    /// The function being looked at, counted out from the innermost.
    pub(crate) call: usize,
    /// Whether its code shows and not the game.
    pub(crate) code: bool,
}

impl Held {
    /// The step that way leads to.
    fn after(&self, go: Go) -> Option<usize> {
        match go {
            Go::Back => self.step.checked_sub(1),
            Go::Into => Some(self.step + 1).filter(|n| *n < self.stop.steps.len()),
            Go::Over => self.stop.over(self.step),
            Go::Out => self.stop.out(self.step),
            Go::On => None,
        }
    }

    fn seen(&self) -> Option<&Step> {
        self.stop.steps.get(self.step)
    }

    /// The line to show, when it is of this script.
    fn line(&self) -> Option<u32> {
        let call = self.seen()?.calls.get(self.call)?;
        call.own.then_some(call.line)
    }

    /// What went wrong at this step.
    fn error(&self) -> Option<&str> {
        let last = self.step + 1 == self.stop.steps.len();
        self.stop.error.as_deref().filter(|_| last)
    }
}

/// What the editor remembers to look into a running game.
#[derive(Default)]
pub(crate) struct Debugger {
    pub(crate) held: Option<Held>,
    /// The expressions whose value shows at each step.
    pub(crate) watched: Vec<String>,
    draft: String,
    /// The failures already shown since the game started, so that a hundred enemies that fail
    /// alike hold it once.
    told: BTreeSet<(u32, String)>,
    /// The step and function whose line was last brought into view.
    followed: Option<(usize, usize)>,
}

impl Debugger {
    /// Forgets what is of one run of the game.
    pub(crate) fn begin(&mut self) {
        self.held = None;
        self.told.clear();
        self.followed = None;
    }

    /// Holds the game at `stop`, unless it is a failure that was shown before.
    pub(crate) fn hold(&mut self, node: String, stop: Stop, asked: bool) {
        if let Some(error) = &stop.error {
            let line = stop.steps.last().map_or(0, Step::line);
            if !self.told.insert((line, error.clone())) && !asked {
                return;
            }
        }
        self.followed = None;
        self.held = Some(Held {
            node,
            // A failure is looked at where it happened.
            step: match asked {
                true => 0,
                false => stop.steps.len().saturating_sub(1),
            },
            stop,
            call: 0,
            code: true,
        });
    }

    /// Goes that way, if there is one.
    pub(crate) fn go(&mut self, go: Go) {
        let Some(held) = &mut self.held else { return };
        if go == Go::On {
            self.held = None;
        } else if let Some(step) = held.after(go) {
            held.step = step;
            held.call = 0;
        }
    }
}

/// A value as one short line.
fn said(value: &Variant) -> String {
    let text = value.to_text();
    match text.char_indices().nth(SHOWN) {
        Some((at, _)) => format!("{}…", text.get(..at).unwrap_or("")),
        None => text,
    }
}

/// What a value holds inside, with how each part is named.
fn inside(value: &Variant) -> Vec<(String, &Variant)> {
    match value {
        Variant::Array(items) => items
            .iter()
            .enumerate()
            .map(|(i, v)| (format!("[{i}]"), v))
            .collect(),
        Variant::Dict(items) => items.iter().map(|(k, v)| (k.to_string(), v)).collect(),
        _ => Vec::new(),
    }
}

/// A name and its value; one that holds others opens with a click.
fn value_row(
    ui: &mut Ui,
    look: &Look,
    (id, deep): (egui::Id, usize),
    name: &str,
    value: &Variant,
    changed: bool,
) {
    let p = &look.palette;
    let parts = if deep < DEEP {
        inside(value)
    } else {
        Vec::new()
    };
    let mut open = !parts.is_empty() && ui.data(|d| d.get_temp(id).unwrap_or(false));
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), 20.0),
        if parts.is_empty() {
            egui::Sense::hover()
        } else {
            egui::Sense::click()
        },
    );
    if response.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    if response.hovered() && !parts.is_empty() {
        let fill = color(p.surface_sunken);
        ui.painter().rect_filled(rect, CornerRadius::same(5), fill);
    }
    let left = rect.left() + 14.0 * deep as f32;
    if !parts.is_empty() {
        let mark = Rect::from_center_size(pos2(left + 6.0, rect.center().y), vec2(12.0, 12.0));
        let icon = if open {
            "chevron-down"
        } else {
            "chevron-right"
        };
        glyph::paint(ui, mark, icon, color(p.text_tertiary));
    }
    let (name_ink, ink) = if changed {
        (p.accent_text, p.accent_text)
    } else {
        (p.text_primary, p.text_secondary)
    };
    let half = left + 16.0 + (rect.right() - left - 16.0) * 0.42;
    let cut = |text: &str, ink, from: f32, to: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.to_string(),
            FontId::monospace(12.5),
            color(ink),
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width((to - from).max(8.0));
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let at = pos2(from, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, color(ink));
    };
    cut(name, name_ink, left + 16.0, half - 6.0);
    cut(&said(value), ink, half, rect.right());
    if open {
        for (part, value) in parts {
            value_row(ui, look, (id.with(&part), deep + 1), &part, value, false);
        }
    }
}

/// The values of a group under its title, if it has any.
fn values(
    ui: &mut Ui,
    look: &Look,
    title: &str,
    known: &[(String, Variant)],
    before: Option<&[(String, Variant)]>,
) {
    if known.is_empty() {
        return;
    }
    heading(ui, look, title);
    for (name, value) in known {
        // What the last step changed stands out.
        let changed = before.is_some_and(|b| !b.iter().any(|(n, v)| n == name && v == value));
        let id = egui::Id::unique(("debug-value", title, name));
        value_row(ui, look, (id, 0), name, value, changed);
    }
}

fn heading(ui: &mut Ui, look: &Look, title: &str) {
    ui.add_space(8.0);
    ui.label(
        RichText::new(title)
            .font(FontId::new(12.5, look.strong.clone()))
            .color(color(look.palette.text_tertiary)),
    );
}

impl Studio {
    /// The script of the node the game is held at, as the game runs it.
    pub(super) fn held_code(&self) -> Option<String> {
        let held = self.debugger.held.as_ref()?;
        let tree = self.play.as_ref()?.tree();
        let node = tree.find(tree.root(), &held.node)?;
        match tree.property(node, SCRIPT_KEY)? {
            Variant::Str(code) => Some(code.clone()),
            _ => None,
        }
    }

    /// The card over the running view: where it stopped, what the script saw and the way on.
    pub(super) fn debug_card(&mut self, ctx: &Context, look: &Look, view: Rect) {
        if self.debugger.held.is_none() {
            return;
        }
        egui::Area::new(egui::Id::unique("debug-card"))
            .order(egui::Order::Foreground)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(view.right_top() + vec2(-12.0, 12.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(WIDE - 20.0);
                    self.held_panel(ui, look, (view.height() - 170.0).max(80.0));
                });
            });
    }

    /// The code the game is held in, and what is known there beside it.
    pub(super) fn held_view(&mut self, ui: &mut Ui, look: &Look, code: &str) {
        let whole = ui.available_rect_before_wrap();
        let edge = (whole.right() - WIDE).max(whole.center().x);
        let left = Rect::from_min_max(whole.min, pos2(edge - 12.0, whole.bottom()));
        let right = Rect::from_min_max(pos2(edge, whole.top()), whole.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
            egui::Frame::NONE
                .fill(color(look.palette.surface_sunken))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| self.held_lines(ui, look, code));
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
            let room = (right.height() - 110.0).max(80.0);
            self.held_panel(ui, look, room);
        });
    }

    /// The code, not to be written in, with the line reached marked.
    fn held_lines(&mut self, ui: &mut Ui, look: &Look, code: &str) {
        let Some(held) = &self.debugger.held else {
            return;
        };
        let p = &look.palette;
        let line = held.line();
        let fresh = self.debugger.followed != Some((held.step, held.call));
        self.debugger.followed = Some((held.step, held.call));
        let galley = laid_out(ui, look, code);
        let digits = galley.rows.len().max(10).to_string().len();
        let digit = ui.fonts_mut(|f| f.glyph_width(&FontId::monospace(CODE_SIZE), '0'));
        let gutter = digit * digits as f32 + 24.0;
        egui::ScrollArea::both()
            .id_salt("held-code")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let size = vec2(gutter + galley.size().x, galley.size().y);
                let size = size.max(ui.available_size());
                let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
                let origin = rect.min + vec2(gutter, 0.0);
                for (i, row) in galley.rows.iter().enumerate() {
                    let band = Rect::from_min_max(
                        pos2(rect.left(), origin.y + row.rect().top()),
                        pos2(rect.right(), origin.y + row.rect().bottom()),
                    );
                    if line == Some(i as u32 + 1) {
                        let fill = if held.error().is_some() {
                            p.status_danger_bg
                        } else {
                            p.status_warning_bg
                        };
                        ui.painter().rect_filled(band, 4.0, color(fill));
                        if fresh {
                            ui.scroll_to_rect(band.expand2(vec2(0.0, 60.0)), None);
                        }
                    }
                }
                let margin = Rect::from_min_size(rect.min, vec2(gutter, rect.height()));
                let lines = &mut self.script.breakpoints;
                line_marks(
                    ui,
                    look,
                    &response,
                    margin,
                    &galley,
                    Some((&held.node, lines)),
                    line,
                );
                ui.painter()
                    .galley(origin, galley.clone(), color(p.text_primary));
                // What the pointer rests on, with its value.
                let over = response.hover_pos().filter(|pos| pos.x > origin.x);
                let known = over.and_then(|pos| {
                    let at = pos - origin;
                    let row = galley.rows.iter().find(|r| r.rect().contains(at.to_pos2()));
                    row?;
                    let word = word_at(code, galley.cursor_from_pos(at).index.0)?;
                    let value = held.seen()?.evaluate(held.call, &word).ok()?;
                    Some(format!("{word} = {}", said(&value)))
                });
                if let Some(text) = known {
                    response.on_hover_text_at_pointer(RichText::new(text).monospace());
                }
            });
    }

    /// Where the game is held, the ways on, the functions under way and what was known.
    fn held_panel(&mut self, ui: &mut Ui, look: &Look, room: f32) {
        let Some(held) = &self.debugger.held else {
            return;
        };
        let Some(step) = held.seen() else { return };
        let p = &look.palette;
        let mut go = None;
        let mut call = held.call;
        // The root's path is a lone dot, which says nothing: its name does.
        let tree = self.editor.tree();
        let root = tree.node(tree.root()).map(|n| n.name().to_string());
        let node = match root {
            Some(name) if held.node == "." => name,
            _ => held.node.clone(),
        };
        let title = tr_with("Stopped at line {}", &step.line().to_string());
        ui.label(RichText::new(title).font(FontId::new(14.0, look.strong.clone())));
        ui.label(RichText::new(node).color(color(p.text_tertiary)));
        if let Some(error) = held.error() {
            ui.label(RichText::new(describe(error)).color(color(p.status_danger_fg)));
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (way, icon, label, keys) in [
                (Go::Back, "skip-previous", "Previous step", "Shift+F10"),
                (Go::Over, "skip-next", "Step over", "F10"),
                (Go::Into, "step-into", "Step into", "F11"),
                (Go::Out, "arrow-up", "Step out", "Shift+F11"),
            ] {
                let hint = format!("{} ({keys})", tr(label));
                let usable = held.after(way).is_some();
                if glyph::button(ui, look, icon, "", &hint, usable, false).clicked() {
                    go = Some(way);
                }
            }
            if glyph::button(ui, look, "play", &tr("Continue"), "F8", true, true).clicked() {
                go = Some(Go::On);
            }
            let count = format!("{} / {}", held.step + 1, held.stop.steps.len());
            ui.label(RichText::new(count).color(color(p.text_tertiary)));
        });
        egui::ScrollArea::vertical()
            .max_height(room)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if step.calls.len() > 1 {
                    heading(ui, look, &tr("Functions under way"));
                    for (i, c) in step.calls.iter().enumerate() {
                        let name = match c.name.as_str() {
                            "" => tr("Script"),
                            name => name.to_string(),
                        };
                        let text = format!("{name} · {}", c.line);
                        let text = RichText::new(text).monospace().size(12.5);
                        // The script itself is only a place while it runs outside functions.
                        let place = c.line > 0;
                        let row = egui::Button::selectable(i == held.call, text);
                        let row = row.min_size(vec2(ui.available_width(), 0.0));
                        if place && ui.add(row).clicked() {
                            call = i;
                        }
                    }
                }
                let last = step.calls.len().saturating_sub(1);
                let earlier = held.step.checked_sub(1);
                let earlier = earlier.and_then(|i| held.stop.steps.get(i));
                let was = earlier.filter(|e| e.depth == step.depth);
                if let Some(here) = step.calls.get(held.call).filter(|_| held.call < last) {
                    let was = was.and_then(|e| e.calls.get(held.call));
                    let was = was.filter(|c| c.name == here.name);
                    let was = was.map(|c| c.variables.as_slice());
                    values(ui, look, &tr("Variables"), &here.variables, was);
                }
                if let Some(script) = step.calls.last() {
                    let was = earlier.and_then(|e| e.calls.last());
                    let was = was.map(|c| c.variables.as_slice());
                    values(ui, look, &tr("Script"), &script.variables, was);
                }
                let was = earlier.map(|e| e.properties.as_slice());
                values(ui, look, &tr("Node"), &step.properties, was);
                heading(ui, look, &tr("Watched"));
                let mut gone = None;
                for (i, text) in self.debugger.watched.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let away = egui::Layout::right_to_left(egui::Align::Center);
                        ui.with_layout(away, |ui| {
                            let remove = tr("Remove");
                            if glyph::button(ui, look, "close", "", &remove, true, false).clicked()
                            {
                                gone = Some(i);
                            }
                            ui.vertical(|ui| match step.evaluate(held.call, text) {
                                Ok(value) => {
                                    let id = egui::Id::unique(("debug-watch", text));
                                    // Level with the button beside it.
                                    ui.add_space(6.0);
                                    value_row(ui, look, (id, 0), text, &value, false);
                                }
                                Err(e) => {
                                    let text = RichText::new(text).monospace().size(12.5);
                                    ui.add(egui::Label::new(text).truncate());
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(describe(&e.message))
                                                .size(12.0)
                                                .color(color(p.text_tertiary)),
                                        )
                                        .truncate(),
                                    );
                                }
                            });
                        });
                    });
                }
                if let Some(i) = gone {
                    self.debugger.watched.remove(i);
                }
                let draft = &mut self.debugger.draft;
                let field = ui.add(
                    egui::TextEdit::singleline(draft)
                        .id(egui::Id::unique("debug-watch-draft"))
                        .hint_text(tr("An expression, such as life * 2"))
                        .align(Align2::LEFT_CENTER)
                        .desired_width(f32::INFINITY),
                );
                let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if entered && !draft.trim().is_empty() {
                    let text = std::mem::take(draft).trim().to_string();
                    if !self.debugger.watched.contains(&text) {
                        self.debugger.watched.push(text);
                    }
                    field.request_focus();
                }
            });
        if let Some(held) = &mut self.debugger.held {
            held.call = call;
        }
        if let Some(go) = go {
            self.debugger.go(go);
        }
    }
}
