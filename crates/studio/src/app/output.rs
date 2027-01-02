// SPDX-License-Identifier: MIT
//! The bar under the game view: what the editor has to say, and what the game printed.

use super::*;

/// How long a success stays in the bar, in seconds.
const SHOWN: f64 = 4.0;

impl Studio {
    /// The output panel: the last status message, and the game's printed lines when open.
    pub(super) fn output(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let p = &look.palette;
        let lines = match &self.play {
            Some(play) => play.log(),
            None => &self.last_log,
        };
        let now = ui.input(|i| i.time);
        let current = self.status.as_ref().map(|(m, _)| m.clone());
        let known = self.status_seen.as_ref().map(|(m, _)| m.clone());
        if current != known {
            self.status_seen = current.map(|m| (m, now));
        }
        let mut toggle = false;
        ui.horizontal(|ui| {
            let chevron = if self.output_open {
                "chevron-down"
            } else {
                "chevron-up"
            };
            let title = if lines.is_empty() {
                tr("Output")
            } else {
                format!("{} ({})", tr("Output"), lines.len())
            };
            toggle = glyph::button(ui, look, chevron, &title, "", true, false).clicked();
            if glyph::button(ui, look, "slider", &tr("Mixer"), "", true, false).clicked() {
                actions.push(Action::Dock(Dock::Mixer));
            }
            // A success fades after a few seconds; a problem stays until the next action.
            if let Some((message, is_error)) = &self.status {
                let since = self.status_seen.as_ref().map_or(now, |(_, t)| *t);
                if *is_error || now - since < SHOWN {
                    let ink = if *is_error {
                        color(p.status_danger_fg)
                    } else {
                        color(p.text_secondary)
                    };
                    ui.add(egui::Label::new(RichText::new(message).color(ink)).truncate());
                    if !*is_error {
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_secs_f64(
                                (SHOWN - (now - since)).max(0.05),
                            ));
                    }
                }
            }
        });
        if self.output_open {
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt("output")
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    if lines.is_empty() {
                        ui.label(
                            RichText::new(tr("What the game prints appears here"))
                                .color(color(p.text_tertiary)),
                        );
                    }
                    for line in lines {
                        ui.label(
                            RichText::new(line)
                                .monospace()
                                .color(color(p.text_secondary)),
                        );
                    }
                });
        }
        if toggle {
            self.output_open = !self.output_open;
        }
    }
}
