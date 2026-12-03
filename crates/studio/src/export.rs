// SPDX-License-Identifier: MIT
//! Exporting the open game: its project folder packed and carried by a copy of the player that
//! sits beside the editor, written as one file for the platform the editor runs on.

use crate::i18n::{tr, tr_with};
use egui::Context;
use orbe_export::{Pack, Target};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

/// How an export ended: the file written and how many files it carries, or why it failed.
pub type Outcome = Result<(PathBuf, usize), String>;

/// The player program that came with the editor, beside it.
pub fn player_beside_editor() -> Result<PathBuf, String> {
    let target = Target::host().ok_or_else(|| tr("This platform has no player to export with"))?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let folder = exe
        .parent()
        .ok_or_else(|| tr("Cannot find the editor's folder"))?;
    let player = folder.join(target.player_file());
    if player.is_file() {
        Ok(player)
    } else {
        Err(tr_with(
            "The player is missing: {}",
            &player.display().to_string(),
        ))
    }
}

/// The name suggested for the game file: the project's name made safe for a file name, or `game`.
pub fn suggested_name(root: &Path) -> String {
    let name = orbe_project::Project::load(root)
        .ok()
        .flatten()
        .map(|p| p.name)
        .unwrap_or_default();
    Target::host().unwrap_or(Target::Linux).game_file(&name)
}

/// Packs the game in `root` and writes it to `out` carried by `player`; returns how many files it
/// holds.
pub fn run(root: &Path, player: &Path, out: &Path) -> Result<usize, String> {
    let pack = Pack::from_folder(root).map_err(|e| e.to_string())?;
    orbe_export::export_executable(player, &pack, out).map_err(|e| e.to_string())?;
    Ok(pack.len())
}

/// Runs [`run`] on its own thread so a large game does not freeze the editor, and wakes `ctx`
/// when it is done.
pub fn start(root: PathBuf, player: PathBuf, out: PathBuf, ctx: &Context) -> Receiver<Outcome> {
    let (sender, receiver) = channel();
    let ctx = ctx.clone();
    let spawned = std::thread::Builder::new()
        .name("orbe-export".into())
        .spawn({
            let sender = sender.clone();
            move || {
                let outcome = run(&root, &player, &out).map(|files| (out, files));
                let _ = sender.send(outcome);
                ctx.request_repaint();
            }
        });
    if spawned.is_err() {
        let _ = sender.send(Err(tr("Could not start the export")));
    }
    receiver
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game_folder(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("orbe-studio-export-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("project.orbe"),
            "orbe_project 1\nname = \"My Game\"\nmain_scene = \"res://level.orbe\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("level.orbe"),
            "orbe_scene 1\n\nnode \"World\" \"Node2D\"\n",
        )
        .unwrap();
        dir
    }

    #[test]
    fn a_game_is_exported_and_its_name_comes_from_the_project() {
        let dir = game_folder("ok");
        let player =
            std::env::temp_dir().join(format!("orbe-studio-export-player-{}", std::process::id()));
        std::fs::write(&player, b"player").unwrap();
        let out =
            std::env::temp_dir().join(format!("orbe-studio-export-out-{}", std::process::id()));
        let _ = std::fs::remove_file(&out);
        let files = run(&dir, &player, &out).unwrap();
        assert_eq!(files, 2);
        let carried = orbe_export::embedded_pack(&out).unwrap().unwrap();
        assert!(carried.get("res://level.orbe").is_some());
        assert!(suggested_name(&dir).starts_with("My Game"));
        let _ = std::fs::remove_file(&out);
        let _ = std::fs::remove_file(&player);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failures_say_why_and_leave_no_file() {
        let dir =
            std::env::temp_dir().join(format!("orbe-studio-export-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("game");
        // No project in the folder.
        let player = dir.join("player");
        std::fs::write(&player, b"p").unwrap();
        assert!(run(&dir, &player, &out)
            .unwrap_err()
            .contains("project.orbe"));
        // A missing player.
        let game = game_folder("noplayer");
        assert!(run(&game, &dir.join("nope"), &out).is_err());
        assert!(!out.exists());
        assert_eq!(suggested_name(&dir), "game");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&game);
    }
}
