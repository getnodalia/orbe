// SPDX-License-Identifier: MIT
//! The project settings window: what the game is called, which scene it starts with, the dead zone
//! of its sticks and the actions the input can trigger.

use crate::app::files::{file_row, Files};
use crate::app::{Action, Studio};
use crate::dialogs::{row, section_title};
use crate::glyph;
use crate::i18n::tr;
use crate::inspector::toggle;
use egui::{TextEdit, Ui};
use nodalia_theme::creator::{self as cr, layout, Look};
use nodalia_theme::for_egui::color;
use orbe_input::Input;
use orbe_project::{Grows, Project, Screen, SCREEN_SIDES};
use std::path::PathBuf;

/// What the window edits: the project as text fields, kept until it is saved.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub name: String,
    pub main_scene: String,
    /// The CSV file of the game's words, empty for none.
    pub translations: String,
    /// The theme of all its controls, empty for none.
    pub theme: String,
    /// The theme files there are, to pick it from.
    pub themes: Vec<String>,
    /// The picture the game is known by, empty for none.
    pub icon: String,
    /// The project's images, to pick the icon from.
    pub pictures: Vec<String>,
    /// The project's folder, when it has one.
    pub root: Option<PathBuf>,
    pub dead_zone: f32,
    /// Each action with its inputs, separated by spaces (`Key:Space Pad:0`).
    pub actions: Vec<(String, String)>,
    /// The name typed for an action not added yet.
    pub new_action: String,
    /// Each autoload: its name and the scene it loads.
    pub autoload: Vec<(String, String)>,
    /// The sound buses, which the mixer changes.
    pub buses: Vec<orbe_speaker::Bus>,
    /// The screen the game is made for.
    pub screen: Screen,
}

impl Draft {
    /// The fields of `project`.
    pub fn of(project: &Project) -> Draft {
        Draft {
            name: project.name.clone(),
            main_scene: project.main_scene.clone().unwrap_or_default(),
            translations: project.translations.clone().unwrap_or_default(),
            theme: project.theme.clone().unwrap_or_default(),
            themes: Vec::new(),
            icon: project.icon.clone().unwrap_or_default(),
            pictures: Vec::new(),
            root: None,
            dead_zone: project.input.deadzone(),
            actions: project
                .input
                .actions()
                .map(|action| {
                    let inputs: Vec<String> = project
                        .input
                        .bindings(action)
                        .iter()
                        .filter_map(Input::to_text)
                        .collect();
                    (action.to_string(), inputs.join(" "))
                })
                .collect(),
            new_action: String::new(),
            autoload: project.autoload.clone(),
            buses: project.buses.clone(),
            screen: project.screen,
        }
    }

    /// The project the fields describe, or what is wrong with them.
    pub fn project(&self) -> Result<Project, orbe_project::ProjectError> {
        let mut project = Project::from_parts(
            &self.name,
            &self.main_scene,
            self.dead_zone,
            &self.actions,
            &self.autoload,
        )?;
        project.set_translations(&self.translations)?;
        project.set_theme(&self.theme)?;
        project.set_icon(&self.icon)?;
        project.set_buses(&self.buses)?;
        project.set_screen(self.screen)?;
        Ok(project)
    }

    /// Adds the action typed in `new_action`, empty, unless it is there already or has no name.
    pub fn add_action(&mut self) {
        let name = self.new_action.trim().to_string();
        if !name.is_empty() && !self.actions.iter().any(|(a, _)| *a == name) {
            self.actions.push((name, String::new()));
        }
        self.new_action.clear();
    }
}

/// The width of an action's name and of the field listing its inputs.
const NAME_WIDTH: f32 = 120.0;

/// The most height the list of actions takes before it scrolls.
const LIST_HEIGHT: f32 = 220.0;
/// The most height the autoloads take before they scroll.
const AUTOLOAD_HEIGHT: f32 = 96.0;

/// The size of the list the icon is picked from.
const PICTURES_WIDTH: f32 = 260.0;
const PICTURES_HEIGHT: f32 = 260.0;

impl Studio {
    pub(crate) fn project_page(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let draft = &mut self.draft;
        let files = &mut self.files;
        let mut mixer = false;
        // The button stays in sight: what is above it scrolls when the window is short.
        let most = (ui.ctx().content_rect().height() - 190.0).clamp(100.0, 440.0);
        let room = ui.available_width();
        ui.set_max_width(room + 14.0);
        egui::ScrollArea::vertical()
            .id_salt("project")
            .max_height(most)
            .min_scrolled_height(most)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // The bar goes in the margin, beside the fields.
                ui.set_max_width(room);
                section_title(ui, look, &tr("Project"));
                row(ui, look, &tr("Project name"), |ui| {
                    ui.add(
                        TextEdit::singleline(&mut draft.name)
                            .align(egui::Align2::LEFT_CENTER)
                            .desired_width(ui.available_width()),
                    );
                });
                row(ui, look, &tr("Main scene"), |ui| {
                    ui.add(
                        TextEdit::singleline(&mut draft.main_scene)
                            .align(egui::Align2::LEFT_CENTER)
                            .hint_text("res://level.orb")
                            .desired_width(ui.available_width()),
                    );
                });
                row(ui, look, &tr("Icon"), |ui| {
                    icon_controls(ui, look, draft, files)
                });
                row(ui, look, &tr("Translations"), |ui| {
                    ui.add(
                        TextEdit::singleline(&mut draft.translations)
                            .align(egui::Align2::LEFT_CENTER)
                            .hint_text("res://text.csv")
                            .desired_width(ui.available_width()),
                    );
                });
                row(ui, look, &tr("Theme"), |ui| {
                    let size = egui::vec2(ui.available_width(), layout::BUTTON_HEIGHT);
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    let mut rows = vec![(String::new(), tr("None"))];
                    let shown = |path: &str| path.strip_prefix("res://").unwrap_or(path).to_owned();
                    rows.extend(draft.themes.iter().map(|t| (t.clone(), shown(t))));
                    let id = ui.scope_id().with("theme");
                    let picked =
                        crate::inspector::pick_one(ui, look, &rows, &draft.theme, rect, id);
                    if let Some(theme) = picked {
                        draft.theme = theme;
                    }
                });
                row(ui, look, &tr("Screen"), |ui| {
                    let screen = &mut draft.screen;
                    let side = |value| egui::DragValue::new(value).range(SCREEN_SIDES);
                    ui.add(side(&mut screen.width));
                    ui.label("×");
                    ui.add(side(&mut screen.height));
                });
                row(ui, look, &tr("In other windows"), |ui| {
                    for grows in Grows::ALL {
                        let label = tr(match grows {
                            Grows::Expand => "Shows more",
                            Grows::Fit => "Adds bars",
                            Grows::Free => "Keeps its size",
                        });
                        if cr::tab(ui, look, &label, draft.screen.grows == grows).clicked() {
                            draft.screen.grows = grows;
                        }
                    }
                });
                row(ui, look, &tr("Fullscreen"), |ui| {
                    let id = ui.scope_id().with("full");
                    let (_, rect) = ui.allocate_space(egui::vec2(36.0, layout::BUTTON_HEIGHT));
                    toggle(ui, look, &mut draft.screen.full, rect, id);
                });
                row(ui, look, &tr("Dead zone"), |ui| {
                    ui.add(
                        egui::DragValue::new(&mut draft.dead_zone)
                            .range(0.0..=0.95)
                            .speed(0.01)
                            .fixed_decimals(2),
                    );
                });
                ui.add_space(layout::GAP);
                section_title(ui, look, &tr("Autoloads"));
                autoload_rows(ui, look, &mut draft.autoload);
                ui.add_space(layout::GAP);
                section_title(ui, look, &tr("Audio buses"));
                let names: Vec<&str> = draft.buses.iter().map(|b| b.name.as_str()).collect();
                let label = tr("Open the mixer");
                ui.horizontal(|ui| {
                    if glyph::button(ui, look, "slider", &label, "", true, false).clicked() {
                        mixer = true;
                    }
                    let words = egui::RichText::new(names.join(", "));
                    let words = words.color(color(look.palette.text_tertiary));
                    ui.add(egui::Label::new(words).truncate());
                });
                ui.add_space(layout::GAP);
                section_title(ui, look, &tr("Inputs"));
                let mut remove = None;
                egui::ScrollArea::vertical()
                    .max_height(LIST_HEIGHT)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (i, (name, inputs)) in draft.actions.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(NAME_WIDTH, layout::BUTTON_HEIGHT),
                                    egui::Sense::hover(),
                                );
                                ui.painter().with_clip_rect(rect).text(
                                    rect.left_center(),
                                    egui::Align2::LEFT_CENTER,
                                    name.as_str(),
                                    egui::TextStyle::Monospace.resolve(ui.style()),
                                    color(look.palette.text_secondary),
                                );
                                let room = ui.available_width() - layout::BUTTON_HEIGHT - 14.0;
                                ui.add(
                                    TextEdit::singleline(inputs)
                                        .align(egui::Align2::LEFT_CENTER)
                                        .hint_text("Key:Space Pad:0")
                                        .desired_width(room.max(80.0)),
                                );
                                if glyph::button(ui, look, "delete", "", &tr("Remove"), true, false)
                                    .clicked()
                                {
                                    remove = Some(i);
                                }
                            });
                            ui.add_space(2.0);
                        }
                    });
                if let Some(i) = remove {
                    draft.actions.remove(i);
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let field = ui.add(
                        TextEdit::singleline(&mut draft.new_action)
                            .align(egui::Align2::LEFT_CENTER)
                            .hint_text(tr("New action"))
                            .desired_width(NAME_WIDTH + 100.0),
                    );
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if glyph::button(ui, look, "plus", &tr("Add action"), "", true, false).clicked()
                        || enter
                    {
                        draft.add_action();
                    }
                });
            });
        if mixer {
            actions.push(Action::ShowDialog(None));
            if !self.mixer.open {
                actions.push(Action::Dock(crate::app::Dock::Mixer));
            }
        }
        ui.add_space(layout::GAP + 4.0);
        if cr::primary_button(ui, look, &tr("Save project"), true).clicked() {
            actions.push(Action::SaveProject);
        }
    }
}

/// The picture the game is known by: how it looks, its path, and the project's images to pick
/// another from.
fn icon_controls(ui: &mut Ui, look: &Look, draft: &mut Draft, files: &mut Files) {
    let side = layout::BUTTON_HEIGHT;
    let file = |icon: &str| {
        let root = draft.root.as_deref()?;
        crate::assets::locate(root, root, icon).ok()
    };
    let named = draft.icon.trim().to_string();
    let picture = file(&named).and_then(|file| files.thumbnail(ui.ctx(), &file));
    let (tile, _) = ui.allocate_exact_size(egui::Vec2::splat(side), egui::Sense::hover());
    ui.painter().rect_filled(
        tile,
        layout::CONTROL_RADIUS,
        color(look.palette.surface_sunken),
    );
    match picture {
        Some(picture) => {
            let size = picture.size_vec2();
            let size = size * ((side - 6.0) / size.x.max(size.y).max(1.0));
            egui::Image::new(&picture)
                .paint_at(ui, egui::Rect::from_center_size(tile.center(), size));
        }
        None => {
            let at = egui::Rect::from_center_size(tile.center(), egui::Vec2::splat(glyph::SIZE));
            glyph::paint(ui, at, "image", color(look.palette.text_tertiary));
        }
    }
    let room = ui.available_width() - layout::BUTTON_HEIGHT - ui.spacing().item_spacing.x;
    ui.add(
        TextEdit::singleline(&mut draft.icon)
            .align(egui::Align2::LEFT_CENTER)
            .hint_text("res://icon.png")
            .desired_width(room.max(80.0)),
    );
    let hint = tr("Choose an image of the project");
    let pick = glyph::button(ui, look, "folder", "", &hint, true, false);
    egui::Popup::menu(&pick)
        .align(egui::RectAlign::BOTTOM_END)
        .show(|ui| {
            ui.set_width(PICTURES_WIDTH);
            if draft.pictures.is_empty() {
                ui.label(tr("There are no images in the project"));
            }
            egui::ScrollArea::vertical()
                .max_height(PICTURES_HEIGHT)
                .show(ui, |ui| {
                    for name in &draft.pictures {
                        // Only rows that show ask for their picture.
                        let next = ui.available_rect_before_wrap().top();
                        let seen = next < ui.clip_rect().bottom()
                            && next + layout::NAV_ROW > ui.clip_rect().top();
                        let picture = file(name)
                            .filter(|_| seen)
                            .and_then(|file| files.thumbnail(ui.ctx(), &file));
                        let shown = name.strip_prefix("res://").unwrap_or(name);
                        if file_row(ui, look, "image", shown, true, picture).clicked() {
                            draft.icon.clone_from(name);
                            ui.close();
                        }
                    }
                });
        });
}

/// The autoloads, one a row, and the button that adds one.
fn autoload_rows(ui: &mut Ui, look: &Look, rows: &mut Vec<(String, String)>) {
    let mut remove = None;
    egui::ScrollArea::vertical()
        .id_salt("autoloads")
        .max_height(AUTOLOAD_HEIGHT)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (i, (name, path)) in rows.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add(
                        TextEdit::singleline(name)
                            .align(egui::Align2::LEFT_CENTER)
                            .desired_width(NAME_WIDTH - 10.0),
                    );
                    let room = ui.available_width() - layout::BUTTON_HEIGHT - 14.0;
                    ui.add(
                        TextEdit::singleline(path)
                            .align(egui::Align2::LEFT_CENTER)
                            .hint_text("res://music.orb")
                            .desired_width(room.max(80.0)),
                    );
                    if glyph::button(ui, look, "delete", "", &tr("Remove"), true, false).clicked() {
                        remove = Some(i);
                    }
                });
                ui.add_space(2.0);
            }
        });
    if let Some(i) = remove {
        rows.remove(i);
    }
    if glyph::button(ui, look, "plus", &tr("Add autoload"), "", true, false).clicked() {
        let name = (1..)
            .map(|n| format!("Global{n}"))
            .find(|name| !rows.iter().any(|(n, _)| n == name));
        rows.push((name.unwrap_or_default(), String::new()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fields_describe_the_project_and_come_back_the_same() {
        let mut project = Project {
            main_scene: Some("res://level.orbe".into()),
            translations: Some("res://words.csv".into()),
            icon: Some("res://art/icon.png".into()),
            theme: Some("res://night.theme".into()),
            screen: Screen {
                width: 640,
                height: 360,
                grows: Grows::Fit,
                full: true,
            },
            ..Project::default()
        };
        project.input.set_deadzone(0.4);
        let draft = Draft::of(&project);
        assert_eq!(draft.main_scene, "res://level.orbe");
        assert!(draft
            .actions
            .iter()
            .any(|(a, i)| a == "click" && i == "Mouse:0"));
        assert_eq!(draft.project().unwrap(), project);
    }

    #[test]
    fn a_new_action_is_added_once_and_a_bad_field_is_an_error() {
        let mut draft = Draft::of(&Project::default());
        let before = draft.actions.len();
        draft.new_action = "  jump ".into();
        draft.add_action();
        draft.new_action = "jump".into();
        draft.add_action();
        draft.new_action = "   ".into();
        draft.add_action();
        assert_eq!(draft.actions.len(), before + 1);
        assert!(draft.new_action.is_empty());
        draft.actions.push(("bad name".into(), "Key:A".into()));
        assert!(draft.project().is_err());
        draft.actions.pop();
        draft.dead_zone = 2.0;
        assert!(draft.project().is_err());
    }
}
