// SPDX-License-Identifier: MIT
//! Exporting the open game: its project folder packed and carried by a copy of the player that
//! sits beside the editor, written as one file: a program for the platform the editor runs on, or a
//! web page.

use crate::i18n::{tr, tr_with};
use egui::Context;
use orbe_export::{Pack, Target};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

/// How an export ended: the file written and how many files it carries, or why it failed.
pub type Outcome = Result<(PathBuf, usize), String>;

/// The platform the editor runs on, when games can be exported for it.
pub fn host() -> Result<Target, String> {
    Target::host().ok_or_else(|| tr("This platform has no player to export with"))
}

/// The player for `target` that came with the editor, beside it.
pub fn player_beside_editor(target: Target) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let folder = exe
        .parent()
        .ok_or_else(|| tr("Cannot find the editor's folder"))?;
    target.player_in(folder).ok_or_else(|| {
        let player = folder.join(target.player_file());
        tr_with("The player is missing: {}", &player.display().to_string())
    })
}

/// The project's own name, empty when it has none.
fn project_name(root: &Path) -> String {
    orbe_project::Project::load(root)
        .ok()
        .flatten()
        .map(|p| p.name)
        .unwrap_or_default()
}

/// The name suggested for the game file: the project's name made safe for a file name, or `game`.
pub fn suggested_name(root: &Path, target: Target) -> String {
    target.game_file(&project_name(root))
}

/// `out`, or the same with `.html` when it is for a web page and has no extension: a browser would
/// not open it otherwise.
pub fn with_extension(target: Target, out: PathBuf) -> PathBuf {
    if target == Target::Web && out.extension().is_none() {
        out.with_extension("html")
    } else {
        out
    }
}

/// Packs the game in `root` and writes it to `out` carried by `player`, the one for `target`;
/// returns how many files it holds.
pub fn run(target: Target, root: &Path, player: &Path, out: &Path) -> Result<usize, String> {
    let pack = Pack::from_folder(root).map_err(|e| e.to_string())?;
    match target {
        Target::Web => orbe_export::export_page(player, &pack, &project_name(root), out),
        _ => orbe_export::export_executable(player, &pack, out),
    }
    .map_err(|e| e.to_string())?;
    Ok(pack.len())
}

/// Runs [`run`] on its own thread so a large game does not freeze the editor, and wakes `ctx`
/// when it is done.
pub fn start(
    target: Target,
    root: PathBuf,
    player: PathBuf,
    out: PathBuf,
    ctx: &Context,
) -> Receiver<Outcome> {
    let (sender, receiver) = channel();
    let ctx = ctx.clone();
    let spawned = std::thread::Builder::new()
        .name("orbe-export".into())
        .spawn({
            let sender = sender.clone();
            move || {
                let outcome = run(target, &root, &player, &out).map(|files| (out, files));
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

    #[test]
    fn a_web_page_gets_the_extension_browsers_open() {
        let named = |target, name: &str| with_extension(target, PathBuf::from(name));
        assert_eq!(named(Target::Web, "a/game"), PathBuf::from("a/game.html"));
        assert_eq!(
            named(Target::Web, "a/game.htm"),
            PathBuf::from("a/game.htm")
        );
        assert_eq!(named(Target::Linux, "a/game"), PathBuf::from("a/game"));
    }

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
        let files = run(Target::Linux, &dir, &player, &out).unwrap();
        assert_eq!(files, 2);
        let carried = orbe_export::embedded_pack(&out).unwrap().unwrap();
        assert!(carried.get("res://level.orbe").is_some());
        assert!(suggested_name(&dir, Target::Linux) == "My Game");
        let _ = std::fs::remove_file(&out);
        let _ = std::fs::remove_file(&player);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_web_export_is_one_page_with_the_game_and_its_name() {
        use orbe_export::page::{GAME_MARK, NAME_MARK};
        let dir = game_folder("web");
        let player = dir.join("../orbe-studio-export-page.html");
        std::fs::write(&player, format!("<title>{NAME_MARK}</title>{GAME_MARK}")).unwrap();
        let out = dir.join("../orbe-studio-export-game.html");
        assert_eq!(run(Target::Web, &dir, &player, &out).unwrap(), 2);
        let page = std::fs::read_to_string(&out).unwrap();
        assert!(page.starts_with("<title>My Game</title><script"));
        // It is not what a program carries, and the page is not a program.
        assert!(run(Target::Web, &dir, &out, &player).is_err());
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
        assert!(run(Target::Linux, &dir, &player, &out)
            .unwrap_err()
            .contains("project.orb"));
        // A missing player.
        let game = game_folder("noplayer");
        assert!(run(Target::Linux, &game, &dir.join("nope"), &out).is_err());
        assert!(run(Target::Web, &game, &dir.join("nope"), &out).is_err());
        assert!(!out.exists());
        assert_eq!(suggested_name(&dir, Target::Web), "game.html");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&game);
    }
}
