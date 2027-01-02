// SPDX-License-Identifier: MIT
//! Startup and a reversible trip back from the editor.

use super::{Action, Browse, Dialog, Studio};
use crate::chrome;
use crate::glyph;
use crate::i18n::tr;
use egui::{Color32, Frame, Key, Modifiers, Painter, Pos2, Rect, Ui};
use nodalia_theme::creator::home::{self, Link, Pick, Rail, RecentLabels, RecentPick};
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;

impl Studio {
    pub(super) fn home_frame(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let ctx = ui.ctx().clone();
        // Drain the desktop menu while Home is visible. Editing shortcuts must not
        // run against the hidden scene, even after returning to the editor.
        #[cfg(target_os = "linux")]
        if let Some(menu) = &self.global_menu {
            use crate::menu::MenuCommand::{About, Open, Preferences, Shortcuts};
            for command in menu.take() {
                if self.dialog.is_none()
                    && self.waiting.is_none()
                    && matches!(command, About | Open | Preferences | Shortcuts)
                {
                    actions.push(command.action());
                }
            }
        }
        if self.dialog.is_none() && self.waiting.is_none() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
                actions.push(Action::Browse(Browse::Open));
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Comma)) {
                actions.push(Action::ShowDialog(Some(Dialog::Preferences)));
            }
            if let Some(path) = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .first()
                    .map(|file| file.path().to_path_buf())
            }) {
                if crate::models::is_model(&path) {
                    self.at_home = false;
                    actions.push(Action::AddModel(path));
                } else {
                    actions.push(Action::OpenFile(path));
                }
            }
        }
        self.top_bar(ui, look, actions);
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(color(look.palette.surface_window)))
            .show(ui, |ui| self.home(ui, look, actions));
        self.dialogs(&ctx, look, actions);
        if self.ndl_controls || nodalia_caption::WANTED {
            chrome::resize_edges(ui, ui.max_rect());
        }
    }

    fn home(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let fresh = self.opened.is_empty() && !self.editor.is_modified();
        let start = if fresh {
            tr("New scene")
        } else {
            tr("Back to scene")
        };
        let links = [
            Link {
                icon: "globe",
                label: &tr("Website"),
                url: crate::dialogs::WEBSITE,
            },
            Link {
                icon: "code",
                label: &tr("Source code"),
                url: crate::dialogs::SOURCE,
            },
        ];
        let rail = Rail {
            new_file: &start,
            open: &tr("Open"),
            home: &tr("Home"),
            learn: None,
            links: &links,
        };
        let logo = Self::logo(ui.ctx(), 28.0);
        let mark = |p: &Painter, rect: Rect| {
            if let Some(texture) = &logo {
                let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
                p.image(texture.id(), rect, uv, Color32::WHITE);
            }
        };
        let labels = RecentLabels {
            heading: &tr("Recent scenes"),
            grid: &tr("Grid"),
            list: &tr("List"),
            remove: &tr("Remove from recent scenes"),
            clear: &tr("Clear recent scenes"),
            no_folder: &tr("On this computer"),
            drop: &tr("Drop a scene or project here."),
            drop_icon: "cube",
        };
        let mut recent = None;
        let rect = ui.max_rect().shrink(8.0);
        let pick = home::view(ui, look, rect, "Orbe", &mark, &rail, |ui| {
            if fresh {
                ui.horizontal_wrapped(|ui| {
                    for (icon, label, node) in [
                        ("layers", tr("2D scene"), "Node2D"),
                        ("cube", tr("3D scene"), "Node3D"),
                    ] {
                        if glyph::button(ui, look, icon, &label, "", true, false).clicked() {
                            self.at_home = false;
                            actions.push(Action::Add(node));
                        }
                    }
                });
            } else {
                ui.label(self.document_title());
            }
            if let Some((message, true)) = &self.status {
                let ink = color(look.palette.status_danger_fg);
                ui.colored_label(ink, message.as_str());
            }
            ui.add_space(24.0);
            recent = self
                .history
                .show(|files, grid| home::recents(ui, look, &labels, files, grid));
        });
        match pick {
            Some(Pick::NewFile) => self.at_home = false,
            Some(Pick::Open) => actions.push(Action::Browse(Browse::Open)),
            Some(Pick::Link(i)) => {
                if let Some(link) = links.get(i) {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(link.url));
                }
            }
            _ => {}
        }
        match recent {
            Some(RecentPick::Open(i)) => {
                if let Some(path) = self.history.path(i) {
                    actions.push(Action::OpenFile(path));
                }
            }
            Some(RecentPick::OpenDialog) => actions.push(Action::Browse(Browse::Open)),
            _ => {}
        }
    }
}
