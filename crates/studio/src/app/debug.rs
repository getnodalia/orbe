// SPDX-License-Identifier: MIT
//! What shows while the running game is held at a breakpoint.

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
        egui::Area::new(egui::Id::unique("debug-card"))
            .order(egui::Order::Foreground)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(view.right_top() + vec2(-12.0, 12.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(260.0);
                    let title = tr_with("Stopped at line {}", &stop.line.to_string());
                    ui.label(RichText::new(title).font(FontId::new(14.0, look.strong.clone())));
                    ui.label(RichText::new(node).color(color(p.text_tertiary)));
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .max_height((view.height() - 140.0).max(80.0))
                        .show(ui, |ui| {
                            egui::Grid::new("debug-variables")
                                .num_columns(2)
                                .spacing(vec2(12.0, 2.0))
                                .show(ui, |ui| {
                                    for (name, value) in &stop.variables {
                                        ui.label(RichText::new(name).monospace());
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(said(value))
                                                    .monospace()
                                                    .color(color(p.text_secondary)),
                                            )
                                            .truncate(),
                                        );
                                        ui.end_row();
                                    }
                                });
                            if stop.variables.is_empty() {
                                ui.label(tr("No variables here"));
                            }
                        });
                    ui.add_space(6.0);
                    go = glyph::button(ui, look, "play", &tr("Continue"), "", true, true).clicked();
                });
            });
        if go {
            self.stopped = None;
        }
    }
}
