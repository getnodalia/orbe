// SPDX-License-Identifier: MIT
//! The project settings window: what the game is called, which scene it starts with, the dead zone
//! of its sticks and the actions the input can trigger.

use crate::app::{Action, Studio};
use crate::dialogs::{row, section_title};
use crate::glyph;
use crate::i18n::tr;
use egui::{TextEdit, Ui};
use nodalia_theme::creator::{self as cr, layout, Look};
use nodalia_theme::for_egui::color;
use orbe_input::Input;
use orbe_project::Project;

/// What the window edits: the project as text fields, kept until it is saved.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub name: String,
    pub main_scene: String,
    /// The CSV file of the game's words, empty for none.
    pub translations: String,
    pub dead_zone: f32,
    /// Each action with its inputs, separated by spaces (`Key:Space Pad:0`).
    pub actions: Vec<(String, String)>,
    /// The name typed for an action not added yet.
    pub new_action: String,
    /// Each autoload: its name and the scene it loads.
    pub autoload: Vec<(String, String)>,
    /// Each sound bus and the volume it starts at.
    pub buses: Vec<(String, f32)>,
}

impl Draft {
    /// The fields of `project`.
    pub fn of(project: &Project) -> Draft {
        Draft {
            name: project.name.clone(),
            main_scene: project.main_scene.clone().unwrap_or_default(),
            translations: project.translations.clone().unwrap_or_default(),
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
        project.set_buses(&self.buses)?;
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

impl Studio {
    pub(crate) fn project_page(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let draft = &mut self.draft;
        // The button stays in sight: what is above it scrolls when the window is short.
        let most = (ui.ctx().content_rect().height() - 170.0).max(200.0);
        egui::ScrollArea::vertical()
            .id_salt("project")
            .max_height(most)
            .show(ui, |ui| {
                section_title(ui, look, &tr("Project"));
                row(ui, look, &tr("Project name"), |ui| {
                    ui.add(
                        TextEdit::singleline(&mut draft.name).desired_width(ui.available_width()),
                    );
                });
                row(ui, look, &tr("Main scene"), |ui| {
                    ui.add(
                        TextEdit::singleline(&mut draft.main_scene)
                            .hint_text("res://level.orbe")
                            .desired_width(ui.available_width()),
                    );
                });
                row(ui, look, &tr("Translations"), |ui| {
                    ui.add(
                        TextEdit::singleline(&mut draft.translations)
                            .hint_text("res://text.csv")
                            .desired_width(ui.available_width()),
                    );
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
                bus_rows(ui, look, &mut draft.buses);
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
        ui.add_space(layout::GAP + 4.0);
        if cr::primary_button(ui, look, &tr("Save project"), true).clicked() {
            actions.push(Action::SaveProject);
        }
    }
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
                    ui.add(TextEdit::singleline(name).desired_width(NAME_WIDTH - 10.0));
                    let room = ui.available_width() - layout::BUTTON_HEIGHT - 14.0;
                    ui.add(
                        TextEdit::singleline(path)
                            .hint_text("res://music.orbe")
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

/// The sound buses, one a row with the volume it starts at, and the button that adds one.
fn bus_rows(ui: &mut Ui, look: &Look, rows: &mut Vec<(String, f32)>) {
    let mut remove = None;
    egui::ScrollArea::vertical()
        .id_salt("buses")
        .max_height(AUTOLOAD_HEIGHT)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (i, (name, volume)) in rows.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add(TextEdit::singleline(name).desired_width(NAME_WIDTH - 10.0));
                    ui.add(
                        egui::Slider::new(volume, 0.0..=orbe_project::MAX_BUS_VOLUME)
                            .fixed_decimals(2),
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
    let room = rows.len() < orbe_project::MAX_BUSES;
    if glyph::button(ui, look, "plus", &tr("Add bus"), "", room, false).clicked() {
        // The names sounds use most come first.
        let name = ["Master", "Music", "Effects"]
            .into_iter()
            .map(str::to_string)
            .chain((1..).map(|n| format!("Bus{n}")))
            .find(|name| !rows.iter().any(|(n, _)| n == name));
        rows.push((name.unwrap_or_default(), 1.0));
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
