// SPDX-License-Identifier: MIT
//! The editor's menus as data: what the desktop's global menu shows on Linux and what a choice in
//! it does.

use crate::app::{Action, Dialog, Dock};
use crate::i18n::{tr, tr_with};
use crate::picker::Browse;

/// Something the menus can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuCommand {
    About,
    Preferences,
    Shortcuts,
    Open,
    Save,
    SaveAs,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Duplicate,
    Delete,
    Play,
    Stop,
    ProjectSettings,
    Export,
    SceneDock,
    Inspector,
    SwapDocks,
    OnlyView,
    /// The speed of the running game.
    Performance,
    /// The sound buses.
    Mixer,
}

impl MenuCommand {
    /// What choosing the item does.
    pub fn action(self) -> Action {
        match self {
            MenuCommand::About => Action::ShowDialog(Some(Dialog::About)),
            MenuCommand::Preferences => Action::ShowDialog(Some(Dialog::Preferences)),
            MenuCommand::Shortcuts => Action::ShowDialog(Some(Dialog::Shortcuts)),
            MenuCommand::Open => Action::Browse(Browse::Open),
            MenuCommand::Save => Action::SaveOrAsk,
            MenuCommand::SaveAs => Action::Browse(Browse::Save),
            MenuCommand::Undo => Action::Undo,
            MenuCommand::Redo => Action::Redo,
            MenuCommand::Cut => Action::CutNode,
            MenuCommand::Copy => Action::CopyNode,
            MenuCommand::Paste => Action::PasteNode(None),
            MenuCommand::Duplicate => Action::Duplicate,
            MenuCommand::Delete => Action::Delete,
            MenuCommand::Play => Action::Play,
            MenuCommand::Stop => Action::Stop,
            MenuCommand::ProjectSettings => Action::ShowDialog(Some(Dialog::Project)),
            MenuCommand::Export => Action::ExportGame,
            MenuCommand::SceneDock => Action::Dock(Dock::Scene),
            MenuCommand::Inspector => Action::Dock(Dock::Inspector),
            MenuCommand::SwapDocks => Action::Dock(Dock::Swap),
            MenuCommand::OnlyView => Action::Dock(Dock::OnlyView),
            MenuCommand::Performance => Action::Dock(Dock::Performance),
            MenuCommand::Mixer => Action::Dock(Dock::Mixer),
        }
    }
}

/// One row of a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuEntry {
    Separator,
    Item(String, MenuCommand),
}

/// The menus, in the order the top bar shows them, each with its title.
pub fn tree() -> Vec<(String, Vec<MenuEntry>)> {
    let item = |label: String, command| MenuEntry::Item(label, command);
    vec![
        (
            "Orbe".to_string(),
            vec![
                item(tr_with("About {}", "Orbe"), MenuCommand::About),
                MenuEntry::Separator,
                item(tr("Preferences"), MenuCommand::Preferences),
                item(tr("Keyboard shortcuts"), MenuCommand::Shortcuts),
            ],
        ),
        (
            tr("File"),
            vec![
                item(tr("Open"), MenuCommand::Open),
                item(tr("Save"), MenuCommand::Save),
                item(tr("Save as"), MenuCommand::SaveAs),
            ],
        ),
        (
            tr("Edit"),
            vec![
                item(tr("Undo"), MenuCommand::Undo),
                item(tr("Redo"), MenuCommand::Redo),
                MenuEntry::Separator,
                item(tr("Cut"), MenuCommand::Cut),
                item(tr("Copy"), MenuCommand::Copy),
                item(tr("Paste inside"), MenuCommand::Paste),
                item(tr("Duplicate"), MenuCommand::Duplicate),
                item(tr("Delete"), MenuCommand::Delete),
            ],
        ),
        (
            tr("View"),
            vec![
                item(tr("Scene dock"), MenuCommand::SceneDock),
                item(tr("Inspector"), MenuCommand::Inspector),
                item(tr("Swap the docks"), MenuCommand::SwapDocks),
                MenuEntry::Separator,
                item(tr("Only the view"), MenuCommand::OnlyView),
                item(tr("Performance"), MenuCommand::Performance),
                item(tr("Mixer"), MenuCommand::Mixer),
            ],
        ),
        (
            tr("Game"),
            vec![
                item(tr("Play"), MenuCommand::Play),
                item(tr("Stop"), MenuCommand::Stop),
                MenuEntry::Separator,
                item(tr("Project settings"), MenuCommand::ProjectSettings),
                item(tr("Export game"), MenuCommand::Export),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_is_in_the_menus_once_and_means_something() {
        let commands: Vec<MenuCommand> = tree()
            .into_iter()
            .flat_map(|(_, entries)| entries)
            .filter_map(|e| match e {
                MenuEntry::Item(_, c) => Some(c),
                MenuEntry::Separator => None,
            })
            .collect();
        assert_eq!(commands.len(), 23);
        for (i, c) in commands.iter().enumerate() {
            assert!(!commands[i + 1..].contains(c), "{c:?} twice");
        }
        assert_eq!(MenuCommand::Play.action(), Action::Play);
        assert_eq!(MenuCommand::SaveAs.action(), Action::Browse(Browse::Save));
    }
}
