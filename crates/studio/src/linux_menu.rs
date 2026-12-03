// SPDX-License-Identifier: MIT
//! The Linux desktop's global menu: the editor's menus (`crate::menu`) handed to the shared
//! `nodalia-global-menu` exporter, which puts them in the desktop's top bar (Nodalia's). The
//! hamburger menu stays in the window either way: the global menu only adds to it.
//!
//! A window on Wayland has no global id, so only a registrar that pairs a menu with its window by
//! process can show it: Nodalix's. With any other registrar, or none, nothing is registered and
//! the window draws its own menus.

use std::collections::HashMap;
use std::sync::Arc;

use crate::menu::{self, MenuCommand, MenuEntry};
use nodalia_global_menu::{Entry, Menu};

/// Wakes the editor when an item was chosen, so the next frame runs it.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// What a command is called to the exporter.
fn id_of(command: MenuCommand) -> String {
    format!("{command:?}")
}

/// `tree` as the exporter's menus, and its commands by id.
fn menus(tree: &[(String, Vec<MenuEntry>)]) -> (Vec<Menu>, HashMap<String, MenuCommand>) {
    let mut commands = HashMap::new();
    let menus = tree
        .iter()
        .map(|(title, entries)| {
            let entries = entries
                .iter()
                .map(|entry| match entry {
                    MenuEntry::Separator => Entry::Separator,
                    MenuEntry::Item(label, command) => {
                        let id = id_of(*command);
                        commands.insert(id.clone(), *command);
                        Entry::action(id, label.clone())
                    }
                })
                .collect();
            Menu::new(title.clone(), entries)
        })
        .collect();
    (menus, commands)
}

/// The exported menu, kept alive with the editor.
pub struct GlobalMenu {
    exporter: nodalia_global_menu::GlobalMenu,
    commands: HashMap<String, MenuCommand>,
}

impl GlobalMenu {
    /// Whether the desktop's top bar took the menus. When it did not, the window shows its own.
    pub fn is_shown(&self) -> bool {
        self.exporter.shown()
    }

    /// The items chosen in the desktop's top bar since the last call.
    pub fn take(&self) -> Vec<MenuCommand> {
        self.exporter
            .take()
            .into_iter()
            .filter_map(|id| self.commands.get(&id).copied())
            .collect()
    }
}

/// Export the menus and register them with the desktop's registrar, now and whenever a registrar
/// appears. `None` off Wayland, or without a session bus.
pub fn install(wake: Wake, wayland: bool) -> Option<GlobalMenu> {
    if !wayland {
        return None;
    }
    let (menus, commands) = menus(&menu::tree());
    let exporter = nodalia_global_menu::GlobalMenu::start(&menus, move || wake())?;
    Some(GlobalMenu { exporter, commands })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbe_comes_first_with_its_separator() {
        let (out, commands) = menus(&menu::tree());
        assert_eq!(out.first().map(|m| m.title.as_str()), Some("Orbe"));
        let entries = out
            .first()
            .map(|m| m.entries.as_slice())
            .unwrap_or_default();
        assert!(
            matches!(entries.first(), Some(Entry::Action(a)) if a.id == id_of(MenuCommand::About))
        );
        assert!(matches!(entries.get(1), Some(Entry::Separator)));
        assert_eq!(
            commands.get(&id_of(MenuCommand::About)),
            Some(&MenuCommand::About)
        );
    }

    #[test]
    fn every_command_in_the_menu_is_found_again_by_its_id() {
        let (out, commands) = menus(&menu::tree());
        for entry in out.iter().flat_map(|m| &m.entries) {
            if let Entry::Action(a) = entry {
                assert!(commands.contains_key(&a.id), "{} has a command", a.id);
            }
        }
    }
}
