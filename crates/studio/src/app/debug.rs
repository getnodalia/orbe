// SPDX-License-Identifier: MIT
//! What shows while the running game is held at a breakpoint: the line reached and, one step at a
//! time, the lines that ran after it.

use super::Studio;
use crate::glyph;
use crate::i18n::{tr, tr_with};
use egui::{vec2, Align2, Context, FontId, Rect, RichText};
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;
use orbe_core::Variant;

/// The longest a value is shown.
const SHOWN: usize = 60;

/// A value as one short line.
fn said(value: &Variant) -> String {
    let text = value.to_text();
    match text.char_indices().nth(SHOWN) {
        Some((at, _)) => format!("{}…", text.get(..at).unwrap_or("")),
        None => text,
    }
}

impl Studio {
    /// The card over the running view: where it stopped, what the script saw and the way on.
    pub(super) fn debug_card(&mut self, ctx: &Context, look: &Look, view: Rect) {
        let Some((node, stop)) = &self.stopped else {
            return;
        };
        let p = &look.palette;
        let mut go = false;
        let at = self.stop_step.min(stop.after.len());
        let mut to = at;
        // What was seen at a step; the first one is the breakpoint itself.
        let seen = |i: usize| match i.checked_sub(1).and_then(|i| stop.after.get(i)) {
            Some(step) => (step.line, &step.variables),
            None => (stop.line, &stop.variables),
        };
        // The root's path is a lone dot, which says nothing: its name does.
        let tree = self.editor.tree();
        let root = tree.node(tree.root()).map(|n| n.name().to_string());
        let node = match root {
            Some(name) if node == "." => name,
            _ => node.clone(),
        };
        let (line, variables) = seen(at);
        let before = at.checked_sub(1).map(|i| seen(i).1);
        egui::Area::new(egui::Id::unique("debug-card"))
            .order(egui::Order::Foreground)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(view.right_top() + vec2(-12.0, 12.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(260.0);
                    let title = tr_with("Stopped at line {}", &line.to_string());
                    ui.label(RichText::new(title).font(FontId::new(14.0, look.strong.clone())));
                    ui.label(RichText::new(node).color(color(p.text_tertiary)));
                    if !stop.after.is_empty() {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            let back = tr("Previous step");
                            if glyph::button(ui, look, "undo", "", &back, at > 0, false).clicked() {
                                to = at.saturating_sub(1);
                            }
                            let on = tr("Next step");
                            let more = at < stop.after.len();
                            if glyph::button(ui, look, "redo", "", &on, more, false).clicked() {
                                to = at + 1;
                            }
                            let count = format!("{} / {}", at + 1, stop.after.len() + 1);
                            ui.label(RichText::new(count).color(color(p.text_tertiary)));
                        });
                    }
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .max_height((view.height() - 140.0).max(80.0))
                        .show(ui, |ui| {
                            egui::Grid::new("debug-variables")
                                .num_columns(2)
                                .spacing(vec2(12.0, 2.0))
                                .show(ui, |ui| {
                                    for (name, value) in variables {
                                        // What the last step changed stands out.
                                        let changed = before.is_some_and(|b| {
                                            !b.iter().any(|(n, v)| n == name && v == value)
                                        });
                                        let ink = if changed {
                                            p.accent_default
                                        } else {
                                            p.text_secondary
                                        };
                                        let name = RichText::new(name).monospace();
                                        ui.label(if changed {
                                            name.color(color(p.accent_default))
                                        } else {
                                            name
                                        });
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(said(value))
                                                    .monospace()
                                                    .color(color(ink)),
                                            )
                                            .truncate(),
                                        );
                                        ui.end_row();
                                    }
                                });
                            if variables.is_empty() {
                                ui.label(tr("No variables here"));
                            }
                        });
                    ui.add_space(6.0);
                    go = glyph::button(ui, look, "play", &tr("Continue"), "", true, true).clicked();
                });
            });
        self.stop_step = to;
        if go {
            self.stopped = None;
        }
    }
}
