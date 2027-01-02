// SPDX-License-Identifier: MIT
//! The windows the hamburger menu opens: Preferences, Keyboard shortcuts and About.

use crate::app::{Action, Dialog, Studio};
use crate::chrome;
use crate::i18n::{tr, tr_with};
use egui::{Context, Margin, RichText, Ui};
use nodalia_theme::about::{self, Info, Link};
use nodalia_theme::creator::{self as cr, layout, Look};
use nodalia_theme::engineering::preferences::{self, pictures, Card, Cx, Labels, Page};
use nodalia_theme::for_egui::color;
use nodalia_theme::{engineering, Accent, Mode};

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

/// Measure the outer frame before any page runs. In small windows the minimum
/// layout scrolls as a unit and never displaces the title or the close button.
fn preference_view(ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
    let height = (ui.ctx().content_rect().height() - 150.0).clamp(72.0, 550.0);
    let extent = egui::vec2(ui.available_width(), height);
    let (rect, _) = ui.allocate_exact_size(extent, egui::Sense::hover());
    let mut body = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    body.shrink_clip_rect(rect);
    body.spacing_mut().scroll.floating_allocated_width = 12.0;
    if extent.x < 560.0 || extent.y < 240.0 {
        egui::ScrollArea::both()
            .id_salt("compact-preferences")
            .auto_shrink([false, false])
            .show(&mut body, |ui| {
                ui.set_width(extent.x.max(560.0));
                ui.set_height(extent.y.max(240.0));
                draw(ui);
            });
    } else {
        draw(&mut body);
    }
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
                Dialog::Preferences => 860.0,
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
            if matches!(dialog, Dialog::Preferences) {
                self.preference_state.query.clear();
            }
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
        let appearance = tr("Appearance");
        let layout = tr("Layout");
        let banner = tr("Loading banner");
        let assistant = crate::assistant::name();
        let mut pages = vec![
            Page::new("look", &appearance, "Orbe").icon("palette"),
            Page::new("layout", &layout, "Orbe").icon("layout"),
            Page::new("banner", &banner, "Orbe").icon("window"),
        ];
        if self.assistant_rt.assistant.is_some() {
            pages.push(Page::new("assistant", &assistant, "Orbe").icon("sparkle"));
        }
        let labels = Labels {
            search: &tr("Search"),
            no_match: &tr("No setting matches"),
        };
        let mut state = std::mem::take(&mut self.preference_state);
        let style = engineering::Look::new(look.palette);
        preference_view(ui, |ui| {
            preferences::show(
                ui,
                &style,
                &pages,
                &mut state,
                &labels,
                |ui, cx, page| match page {
                    "layout" => self.layout_page(ui, cx, actions),
                    "banner" => self.banner_page(ui, cx, look, actions),
                    "assistant" => cx.block(ui, &assistant, |ui| {
                        self.assistant_preferences(ui, look);
                    }),
                    _ => self.appearance_page(ui, cx, actions),
                },
            );
        });
        self.preference_state = state;
    }

    fn layout_page(&self, ui: &mut Ui, cx: &Cx, actions: &mut Vec<Action>) {
        use crate::app::Dock;
        let s = self.settings();
        for (name, value, dock) in [
            ("Scene dock", s.scene_dock, Dock::Scene),
            ("Inspector", s.inspector, Dock::Inspector),
            ("Swap the docks", s.docks_swapped, Dock::Swap),
            ("Performance", s.performance, Dock::Performance),
        ] {
            let mut shown = value;
            cx.switch(ui, &tr(name), "", &mut shown);
            if value != shown {
                actions.push(Action::Dock(dock));
            }
        }
    }

    fn appearance_page(&self, ui: &mut Ui, cx: &Cx, actions: &mut Vec<Action>) {
        use egui::ThemePreference::{Dark, Light, System};

        let current = ui.ctx().options(|o| o.theme_preference);
        let system = pictures::theme_system(Accent::Orbe);
        let light = pictures::theme(Mode::Light, Accent::Orbe);
        let dark = pictures::theme(Mode::Dark, Accent::Orbe);
        let names = ["System", "Light", "Dark"].map(tr);
        let cards = [
            Card::new(&names[0], &system),
            Card::new(&names[1], &light),
            Card::new(&names[2], &dark),
        ];
        let choices = [System, Light, Dark];
        let index = choices.iter().position(|v| *v == current).unwrap_or(0);
        let selected = cx.cards(ui, &tr("Theme"), "", &cards, index);
        if let Some(&theme) = selected.and_then(|i| choices.get(i)) {
            actions.push(Action::SetTheme(theme));
        }
        let sizes = crate::settings::SCALES;
        let captions = sizes.map(|n| format!("{n} %"));
        let samples = sizes.map(|n| pictures::interface_size(f32::from(n) / 100.0));
        let cards: Vec<_> = captions
            .iter()
            .zip(&samples)
            .map(|(name, sample)| Card::new(name, sample))
            .collect();
        let scale = self.settings().scale;
        let selected = sizes.iter().position(|n| *n == scale).unwrap_or(1);
        let pick = cx.cards(ui, &tr("Interface size"), "", &cards, selected);
        if let Some(&n) = pick.and_then(|i| sizes.get(i)) {
            actions.push(Action::SetInterfaceScale(n));
        }
        if chrome::NDL_CONTROLS_POSSIBLE {
            let names = [tr("Nodalia"), tr("Desktop")];
            let own = pictures::window_buttons(true);
            let native = pictures::window_buttons(false);
            let cards = [Card::new(&names[0], &own), Card::new(&names[1], &native)];
            let index = usize::from(!self.ndl_controls);
            if let Some(i) = cx.cards(ui, &tr("Window controls"), "", &cards, index) {
                actions.push(Action::SetNdlControls(i == 0));
            }
        }
        if nodalia_app_icon::installed(ui.ctx()) {
            let language = crate::i18n::language();
            let title = nodalia_app_icon::texts(language).title;
            cx.section(ui, title, |ui| {
                cx.block(ui, title, |ui| {
                    nodalia_app_icon::preferences(ui, language);
                });
            });
        }
    }

    fn banner_page(&self, ui: &mut Ui, cx: &Cx, look: &Look, actions: &mut Vec<Action>) {
        let show = |s: &pictures::Sheet| {
            s.rect(14.0, 7.0, 92.0, 50.0, 5.0, s.soft());
            s.rect(25.0, 14.0, 70.0, 36.0, 4.0, s.accent());
            s.text(60.0, 28.0, 12.0, "Orbe", egui::Color32::WHITE);
            s.rect(41.0, 40.0, 38.0, 2.0, 1.0, egui::Color32::WHITE);
        };
        let hide = pictures::theme_system(Accent::Orbe);
        let names = [tr("Show"), tr("Hide")];
        let cards = [Card::new(&names[0], &show), Card::new(&names[1], &hide)];
        let current = usize::from(!self.loading_banner);
        if let Some(i) = cx.cards(ui, &tr("Loading banner"), "", &cards, current) {
            actions.push(Action::SetLoadingBanner(i == 0));
        }
        let title = tr("Keep the banner on screen");
        cx.block(ui, &title, |ui| {
            ui.add_enabled_ui(self.loading_banner, |ui| {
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
            });
        });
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
    egui::ScrollArea::both()
        .max_height(room)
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
