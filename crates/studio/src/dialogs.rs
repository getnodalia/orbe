// SPDX-License-Identifier: MIT
//! The windows the hamburger menu opens: Preferences, Keyboard shortcuts and About.

use crate::app::{Action, Dialog, Studio};
use crate::chrome;
use crate::i18n::{tr, tr_with};
use egui::{Context, Margin, RichText, Ui};
use nodalia_theme::about::{self, Info, Link};
use nodalia_theme::creator::{self as cr, layout, Look};
use nodalia_theme::for_egui::color;

/// Where the project lives on the web.
pub const WEBSITE: &str = "https://getnodalia.com/orbe";
/// Orbe's source.
pub const SOURCE: &str = "https://github.com/getnodalia/orbe";

/// The shortcuts the editor answers to, as (keys, what they do).
pub fn shortcuts() -> [(&'static str, &'static str); 33] {
    [
        ("Ctrl+O", "Open"),
        ("Ctrl+S", "Save"),
        ("Ctrl+Shift+S", "Save as"),
        ("Ctrl+Z", "Undo"),
        ("Ctrl+Shift+Z", "Redo"),
        ("Ctrl+Y", "Redo"),
        ("Ctrl+X", "Cut"),
        ("Ctrl+C", "Copy"),
        ("Ctrl+V", "Paste inside"),
        ("Ctrl+D", "Duplicate"),
        ("Del", "Delete"),
        ("F2", "Rename"),
        ("F5", "Play or stop"),
        ("F8", "Let a held game go on"),
        ("F10", "Step over"),
        ("Shift+F10", "Previous step"),
        ("F11", "Step into"),
        ("Shift+F11", "Step out"),
        ("Ctrl+1", "Scene dock"),
        ("Ctrl+2", "Inspector"),
        ("Ctrl+Shift+F", "Only the view"),
        ("Ctrl", "Snap to the grid while dragging"),
        ("Ctrl+click", "Pick one more"),
        ("Ctrl+drag", "Pick with a box in 3D"),
        ("F", "Look at what is picked"),
        ("Wheel", "Go nearer or further"),
        ("1 / 3 / 7", "Look from the front, the right or above"),
        ("Shift+1 / 3 / 7", "Look from the other side"),
        ("5", "With or without perspective"),
        ("Space+drag", "Move the 2D view"),
        ("V", "Move a tile layer"),
        ("B", "Paint tiles"),
        ("Right click", "Remove a point"),
    ]
}

impl Studio {
    /// Draws the open window, if any, over the editor.
    pub(crate) fn dialogs(&mut self, ctx: &Context, look: &Look, actions: &mut Vec<Action>) {
        let Some(dialog) = self.dialog else { return };
        let frame = cr::island(look)
            .inner_margin(Margin::same(18))
            .outer_margin(Margin::ZERO);
        let id = egui::Id::unique(("orbe-dialog", std::mem::discriminant(&dialog)));
        let response = egui::Modal::new(id).frame(frame).show(ctx, |ui| {
            let width = match dialog {
                Dialog::Preferences => 780.0,
                Dialog::Export | Dialog::Project | Dialog::Shortcuts => WIDE,
                Dialog::About => about::measures::WIDTH,
            };
            ui.set_width(width.min((ctx.content_rect().width() - 60.0).max(1.0)));
            let close_id = id.with("close");
            let title = match dialog {
                Dialog::About => tr_with("About {}", "Orbe"),
                Dialog::Preferences => tr("Preferences"),
                Dialog::Shortcuts => tr("Keyboard shortcuts"),
                Dialog::Project => tr("Project settings"),
                Dialog::Export => tr("Export game"),
            };
            let closed = about::heading(ui, look, &title, close_id).closed;
            ui.add_space(8.0);
            match dialog {
                Dialog::About => self.about_page(ui, look),
                Dialog::Preferences => self.preferences_page(ui, look, actions),
                Dialog::Shortcuts => shortcuts_page(ui, look),
                Dialog::Project => self.project_page(ui, look, actions),
                Dialog::Export => scrolling(ui, |ui| self.export_page(ui, look, actions)),
            }
            closed
        });
        if response.inner || response.should_close() {
            actions.push(Action::ShowDialog(None));
        }
    }

    fn about_page(&mut self, ui: &mut Ui, look: &Look) {
        let version = tr_with("Version {}", orbe_core::VERSION);
        let tagline = tr("Game engine and editor for 2D and 3D games.");
        let suite = tr("Part of Nodalia · Creator");
        let (website, source) = (tr("Website"), tr("Source code"));
        let links = [
            Link {
                label: &website,
                url: WEBSITE,
            },
            Link {
                label: &source,
                url: SOURCE,
            },
        ];
        let info = Info {
            name: "Orbe",
            version: &version,
            tagline: &tagline,
            suite: &suite,
            links: &links,
            footer: "MIT",
        };
        let page = about::page(ui, look, &info, |ui, rect| {
            if let Some(texture) = Self::logo(ui.ctx(), rect.width()) {
                ui.painter().image(
                    texture.id(),
                    rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
        });
        if let Some(link) = page.picked.and_then(|i| links.get(i)) {
            ui.ctx().open_url(egui::OpenUrl::new_tab(link.url));
        }
    }

    fn preferences_page(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let height = body_height(ui);
        let assistant = self.assistant_rt.assistant.is_some();
        let pages = [
            ("palette", tr("Appearance")),
            ("window", tr("Loading banner")),
            ("sparkle", crate::assistant::name()),
        ];
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(184.0);
                for (i, (icon, name)) in pages.iter().enumerate() {
                    if i == 2 && !assistant {
                        continue;
                    }
                    if cr::home_row(ui, look, icon, name, self.preferences_page == i).clicked() {
                        self.preferences_page = i;
                    }
                }
            });
            ui.add_space(12.0);
            let page = self.preferences_page;
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.set_height(height);
                egui::ScrollArea::both()
                    .id_salt(("orbe_preferences", page))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width((ui.available_width() - 16.0).max(500.0));
                        match page {
                            1 => self.banner_page(ui, look, actions),
                            2 if assistant => {
                                section_title(ui, look, &crate::assistant::name());
                                self.assistant_preferences(ui, look);
                            }
                            _ => self.appearance_page(ui, look, actions),
                        }
                    });
            });
        });
    }

    fn appearance_page(&self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        section_title(ui, look, &tr("Appearance"));
        let current = ui.ctx().options(|o| o.theme_preference);
        row(ui, look, &tr("Theme"), |ui| {
            for (preference, label) in [
                (egui::ThemePreference::System, "System"),
                (egui::ThemePreference::Light, "Light"),
                (egui::ThemePreference::Dark, "Dark"),
            ] {
                if cr::tab(ui, look, &tr(label), current == preference).clicked() {
                    actions.push(Action::SetTheme(preference));
                }
            }
        });
        if chrome::NDL_CONTROLS_POSSIBLE {
            row(ui, look, &tr("Window controls"), |ui| {
                for (ndl, label) in [(true, "Nodalia"), (false, "Desktop")] {
                    if cr::tab(ui, look, &tr(label), self.ndl_controls == ndl).clicked() {
                        actions.push(Action::SetNdlControls(ndl));
                    }
                }
            });
        }
        if nodalia_app_icon::installed(ui.ctx()) {
            let language = crate::i18n::language();
            row(ui, look, nodalia_app_icon::texts(language).title, |ui| {
                ui.vertical(|ui| nodalia_app_icon::preferences(ui, language));
            });
        }
    }

    fn banner_page(&self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        section_title(ui, look, &tr("Loading banner"));
        row(ui, look, &tr("Loading banner"), |ui| {
            for (on, label) in [(true, "Show"), (false, "Hide")] {
                if cr::tab(ui, look, &tr(label), self.loading_banner == on).clicked() {
                    actions.push(Action::SetLoadingBanner(on));
                }
            }
        });
        if self.loading_banner {
            row(ui, look, &tr("Keep the banner on screen"), |ui| {
                for seconds in nodalia_splash::preference::STAYS {
                    let label = if seconds == 0 {
                        tr("Until ready")
                    } else {
                        format!("{seconds} s")
                    };
                    if cr::tab(ui, look, &label, self.banner_stay == seconds).clicked() {
                        actions.push(Action::SetBannerStay(seconds));
                    }
                }
            });
        }
    }
}

/// Width of the project, export and keyboard shortcut pages.
const WIDE: f32 = 540.0;

/// The width of the label column of a settings row.
pub const LABEL_WIDTH: f32 = 170.0;

/// A heading that opens a group of settings.
pub fn section_title(ui: &mut Ui, look: &Look, text: &str) {
    ui.label(RichText::new(text).font(egui::FontId::new(13.5, look.strong.clone())));
    ui.add_space(6.0);
}

/// One setting: its name in a column of its own, then the controls, all on a row as tall as a
/// button so that every row of a window lines up.
pub fn row(ui: &mut Ui, look: &Look, label: &str, controls: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(LABEL_WIDTH, layout::BUTTON_HEIGHT),
            egui::Sense::hover(),
        );
        ui.painter().text(
            rect.left_center(),
            egui::Align2::LEFT_CENTER,
            label,
            egui::TextStyle::Body.resolve(ui.style()),
            color(look.palette.text_secondary),
        );
        controls(ui);
    });
    ui.add_space(4.0);
}

/// `keys` ("Ctrl+Shift+S") drawn as one small key cap per key.
pub fn keycaps(ui: &mut Ui, look: &Look, keys: &str) {
    let p = &look.palette;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for key in keys.split('+') {
            egui::Frame::NONE
                .fill(color(p.control_field_bg))
                .stroke(egui::Stroke::new(1.0, color(p.border_default)))
                .corner_radius(egui::CornerRadius::same(7))
                .inner_margin(Margin::symmetric(8, 2))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(tr(key))
                            .monospace()
                            .size(12.0)
                            .color(color(p.text_primary)),
                    );
                });
        }
    });
}

fn body_height(ui: &Ui) -> f32 {
    (ui.ctx().content_rect().height() - 150.0).clamp(100.0, 480.0)
}

/// Content and progress messages scroll inside a stable viewport.
fn scrolling(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let room = body_height(ui);
    egui::ScrollArea::vertical()
        .max_height(room)
        .min_scrolled_height(room)
        .auto_shrink([false, false])
        .show(ui, add);
}

fn shortcuts_page(ui: &mut Ui, look: &Look) {
    scrolling(ui, |ui| {
        egui::Grid::new("shortcuts")
            .num_columns(2)
            .spacing([24.0, 10.0])
            .min_col_width(150.0)
            .show(ui, |ui| {
                for (keys, what) in shortcuts() {
                    ui.label(RichText::new(tr(what)).color(color(look.palette.text_secondary)));
                    keycaps(ui, look, keys);
                    ui.end_row();
                }
            });
    });
}
