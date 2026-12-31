// SPDX-License-Identifier: MIT
//! The window that exports the game: a row for each system, with what comes out of it.

use crate::app::{Action, Studio};
use crate::export::{player_for, Player};
use crate::glyph;
use crate::i18n::{tr, tr_with};
use egui::{pos2, vec2, FontId, Rect, RichText, Sense, Ui};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::color;
use orbe_export::Target;

/// How tall a system's row is, and the square its icon is on.
const ROW: f32 = 56.0;
const TILE: f32 = 36.0;
/// How tall the bar that fills as a player comes is.
const BAR: f32 = 4.0;

/// How the last export of this session went: for which system, what to say and whether it failed.
pub type Note = (Target, String, bool);

/// The icon and the name of a system. The names are the systems' own.
fn face(target: Target) -> (&'static str, String) {
    match target {
        Target::Linux => ("terminal", "Linux".into()),
        Target::MacOs => ("window", "macOS".into()),
        Target::Windows => ("monitor", "Windows".into()),
        Target::Web => ("globe", tr("Web")),
    }
}

/// What a game for `target` is written as.
fn makes(target: Target) -> String {
    match target {
        Target::Web => tr("One page for any browser"),
        Target::MacOs => tr("An app, in a zip"),
        _ if target.zipped() => tr("A program, in a zip"),
        _ => tr("A single program"),
    }
}

impl Studio {
    pub(crate) fn export_page(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let soft = color(look.palette.text_secondary);
        ui.label(
            RichText::new(tr(
                "The whole game goes in one file; nobody needs Orbe to play it.",
            ))
            .color(soft),
        );
        ui.add_space(8.0);
        let mut to_bring = false;
        for target in Target::ALL {
            let player = player_for(target, self.settings_folder());
            to_bring |= matches!(player, Ok(Player::ToBring(_)));
            self.system_row(ui, look, target, &player, actions);
        }
        if to_bring {
            ui.add_space(6.0);
            let first = tr("The first game for another system downloads what it needs.");
            ui.label(RichText::new(first).size(12.0).color(soft));
        }
    }

    fn system_row(
        &self,
        ui: &mut Ui,
        look: &Look,
        target: Target,
        player: &Result<Player, String>,
        actions: &mut Vec<Action>,
    ) {
        let p = &look.palette;
        let (icon, name) = face(target);
        let going = self.exporting.as_ref().filter(|e| e.target == target);
        let note = self
            .export_note
            .as_ref()
            .filter(|(of, ..)| *of == target && going.is_none());
        let share = going.and_then(|e| e.bringing());
        let (says, ink) = match (going, note, player) {
            (Some(_), ..) => match share {
                Some(part) => (
                    tr_with("Bringing the player: {} %", &part.to_string()),
                    p.text_secondary,
                ),
                None => (tr("Exporting the game"), p.text_secondary),
            },
            (_, Some((_, text, failed)), _) => (
                text.clone(),
                if *failed {
                    p.status_danger_fg
                } else {
                    p.text_secondary
                },
            ),
            (.., Ok(_)) => (makes(target), p.text_secondary),
            (.., Err(why)) => (why.clone(), p.status_danger_fg),
        };
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
        let tile = Rect::from_center_size(
            pos2(row.left() + TILE / 2.0, row.center().y),
            vec2(TILE, TILE),
        );
        ui.painter()
            .rect_filled(tile, layout::CONTROL_RADIUS, color(p.surface_sunken));
        glyph::paint(
            ui,
            Rect::from_center_size(tile.center(), vec2(20.0, 20.0)),
            icon,
            color(p.text_primary),
        );
        // The button first, so that the words know how much room is left.
        let mut side = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("export", target.id()))
                .max_rect(row)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        let hint = tr_with("Export for {}", &name);
        let free = self.exporting.is_none() && self.waiting.is_none() && player.is_ok();
        let button = glyph::button(&mut side, look, "export", &tr("Export"), &hint, free, false);
        button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, free, &hint));
        if button.clicked() {
            actions.push(Action::ExportFor(target));
        }
        let left = tile.right() + 12.0;
        let room = (button.rect.left() - 12.0 - left).max(40.0);
        let painter = ui.painter();
        painter.text(
            pos2(left, row.center().y - 2.0),
            egui::Align2::LEFT_BOTTOM,
            name,
            FontId::new(13.5, look.strong.clone()),
            color(p.text_primary),
        );
        let mut job = egui::text::LayoutJob::simple_singleline(
            says.clone(),
            FontId::proportional(12.0),
            color(ink),
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(room);
        let words = painter.layout_job(job);
        let cut = words.elided;
        let at = pos2(left, row.center().y + 2.0);
        let area = Rect::from_min_size(at, words.size());
        painter.galley(at, words, color(ink));
        if let Some(part) = share {
            let bar = Rect::from_min_size(pos2(left, row.bottom() - BAR - 2.0), vec2(room, BAR));
            painter.rect_filled(bar, BAR / 2.0, color(p.surface_sunken));
            let done = Rect::from_min_size(bar.min, vec2(room * f32::from(part) / 100.0, BAR));
            painter.rect_filled(done, BAR / 2.0, color(p.text_primary));
        }
        if cut {
            let id = ui.scope_id().with(("export-words", target.id()));
            ui.interact(area, id, Sense::hover()).on_hover_text(says);
        }
    }
}
