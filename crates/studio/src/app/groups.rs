// SPDX-License-Identifier: MIT
//! The inspector's groups: the names scripts gather nodes by with `group("…")`.

use super::Action;
use crate::glyph;
use crate::i18n::tr;
use egui::{RichText, Ui};
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;
use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneTree};

/// Most groups one node may be put in here, and the longest name of one.
const MAX_GROUPS: usize = 64;
const MAX_NAME: usize = 64;

/// The properties that hold groups: Orbe's own, and the one imported scenes use.
pub(super) const KEYS: [&str; 2] = ["groups", "meta/groups"];

/// Where the node's groups are kept and what they are.
fn groups(tree: &SceneTree, h: Handle<Node>) -> (&'static str, Vec<String>) {
    for key in KEYS {
        if let Some(Variant::Array(list)) = tree.property(h, key) {
            let names = list
                .iter()
                .filter_map(|v| match v {
                    Variant::Str(s) => Some(s.clone()),
                    _ => None,
                })
                .collect();
            return (key, names);
        }
    }
    (KEYS[0], Vec::new())
}

/// `list` with `name` added, or `None` when there is nothing to add.
fn with(list: &[String], name: &str) -> Option<Vec<String>> {
    let name: String = name.trim().chars().take(MAX_NAME).collect();
    if name.is_empty() || list.len() >= MAX_GROUPS || list.contains(&name) {
        return None;
    }
    let mut list = list.to_vec();
    list.push(name);
    Some(list)
}

fn value(list: Vec<String>) -> Variant {
    Variant::Array(list.into_iter().map(Variant::Str).collect())
}

/// The section of the inspector about the groups of `h`; `draft` is the name being typed.
pub(super) fn show(
    ui: &mut Ui,
    look: &Look,
    tree: &SceneTree,
    h: Handle<Node>,
    draft: &mut String,
    editable: bool,
    actions: &mut Vec<Action>,
) {
    ui.scope(|ui| {
        let p = &look.palette;
        let (key, list) = groups(tree, h);
        ui.set_max_width(ui.available_width() - 10.0);
        ui.add_space(8.0);
        ui.label(RichText::new(tr("Groups")).font(egui::FontId::new(13.0, look.strong.clone())));
        ui.add_space(4.0);
        if list.is_empty() {
            ui.label(
                RichText::new(tr("This node is in no group"))
                    .size(12.0)
                    .color(color(p.text_tertiary)),
            );
        }
        for (index, name) in list.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if glyph::button(ui, look, "close", "", &tr("Remove"), editable, false)
                        .clicked()
                    {
                        let mut left = list.clone();
                        left.remove(index);
                        actions.push(Action::SetValue(key.to_string(), value(left)));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(name.as_str()).truncate());
                    });
                });
            });
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let pressed =
                    glyph::button(ui, look, "plus", "", &tr("Add to group"), editable, false)
                        .clicked();
                let field = ui.add_enabled(
                    editable,
                    egui::TextEdit::singleline(draft)
                        .hint_text(tr("Group name"))
                        .align(egui::Align2::LEFT_CENTER)
                        .desired_width(ui.available_width()),
                );
                let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if pressed || entered {
                    if let Some(more) = with(&list, draft) {
                        actions.push(Action::SetValue(key.to_string(), value(more)));
                        draft.clear();
                    }
                }
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_are_read_from_either_key_and_added_once() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        assert_eq!(groups(&t, root), ("groups", Vec::new()));
        t.set_property(root, "meta/groups", value(vec!["enemies".into()]))
            .unwrap();
        let (key, list) = groups(&t, root);
        assert_eq!(
            (key, list.as_slice()),
            ("meta/groups", &["enemies".to_string()][..])
        );
        assert_eq!(with(&list, "  "), None);
        assert_eq!(with(&list, " enemies "), None);
        assert_eq!(
            with(&list, " coins"),
            Some(vec!["enemies".to_string(), "coins".to_string()])
        );
    }
}
