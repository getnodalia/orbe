// SPDX-License-Identifier: MIT
//! Exporting the open game: its project folder packed and carried by a copy of the player of the
//! system it is for, written as one file: a program, a Mac app in a zip or a web page.

use crate::i18n::{tr, tr_with};
use crate::players;
use egui::Context;
use orbe_export::{Pack, Target};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// How an export ended: the file written and how many files it carries, or why it failed.
pub type Outcome = Result<(PathBuf, usize), String>;

/// An export that has not ended.
pub struct Exporting {
    pub target: Target,
    pub outcome: Receiver<Outcome>,
    /// How much of the player has come, from 0 to 100; [`HERE`] once there is one.
    share: Arc<AtomicU8>,
}

/// What an export's share says when its player is not on its way.
const HERE: u8 = u8::MAX;

impl Exporting {
    /// How much of the player has come, while it is being brought.
    pub fn bringing(&self) -> Option<u8> {
        Some(self.share.load(Ordering::Relaxed)).filter(|s| *s != HERE)
    }
}

/// The player a game is exported with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Player {
    /// It is on this computer.
    Here(PathBuf),
    /// It is brought from Orbe's release, to be kept here.
    ToBring(PathBuf),
}

/// The player for `target`: the one that came with the editor, or for another system the one kept
/// in `folder`, where the editor's settings are.
pub fn player_for(target: Target, folder: Option<&Path>) -> Result<Player, String> {
    if target == Target::Web || Some(target) == Target::host() {
        return player_beside_editor(target).map(Player::Here);
    }
    let folder = folder.ok_or_else(|| tr("There is no folder to keep the player in"))?;
    let file = players::kept(folder, target);
    Ok(match file.is_file() {
        true => Player::Here(file),
        false => Player::ToBring(file),
    })
}

/// The player for `target` that came with the editor, beside it.
fn player_beside_editor(target: Target) -> Result<PathBuf, String> {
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

/// Packs the game in `root` and writes it to `out` carried by `player`, the one for `target`;
/// returns how many files it holds.
pub fn run(target: Target, root: &Path, player: &Path, out: &Path) -> Result<usize, String> {
    let pack = Pack::from_folder(root).map_err(|e| e.to_string())?;
    orbe_export::export(target, player, &pack, &project_name(root), out)
        .map_err(|e| e.to_string())?;
    Ok(pack.len())
}

/// Brings the player if it has to and does [`run`], on a thread of their own so that neither the
/// network nor a large game freezes the editor, and wakes `ctx` as it goes.
pub fn start(
    target: Target,
    root: PathBuf,
    player: Player,
    out: PathBuf,
    ctx: &Context,
) -> Exporting {
    let (sender, outcome) = channel();
    let share = Arc::new(AtomicU8::new(match player {
        Player::Here(_) => HERE,
        Player::ToBring(_) => 0,
    }));
    let ctx = ctx.clone();
    let spawned = std::thread::Builder::new()
        .name("orbe-export".into())
        .spawn({
            let sender = sender.clone();
            let share = share.clone();
            move || {
                let outcome = with_player(target, &player, &share, &ctx)
                    .and_then(|player| run(target, &root, player, &out))
                    .map(|files| (out, files));
                let _ = sender.send(outcome);
                ctx.request_repaint();
            }
        });
    if spawned.is_err() {
        let _ = sender.send(Err(tr("Could not start the export")));
    }
    Exporting {
        target,
        outcome,
        share,
    }
}

/// Where the player is, once it is on this computer.
fn with_player<'a>(
    target: Target,
    player: &'a Player,
    share: &AtomicU8,
    ctx: &Context,
) -> Result<&'a Path, String> {
    let file = match player {
        Player::Here(file) => file,
        Player::ToBring(file) => {
            players::bring(target, file, &players::from_network, &|part| {
                share.store(part.min(100), Ordering::Relaxed);
                ctx.request_repaint();
            })?;
            share.store(HERE, Ordering::Relaxed);
            file
        }
    };
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_of_another_system_is_brought_once() {
        let folder =
            std::env::temp_dir().join(format!("orbe-studio-players-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let other = Target::ALL
            .into_iter()
            .find(|t| *t != Target::Web && Some(*t) != Target::host())
            .unwrap();
        let Player::ToBring(file) = player_for(other, Some(&folder)).unwrap() else {
            panic!("there is none yet");
        };
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"player").unwrap();
        assert_eq!(player_for(other, Some(&folder)), Ok(Player::Here(file)));
        assert!(player_for(other, None).is_err());
        // The web's comes with the editor: it is never brought.
        assert!(player_for(Target::Web, Some(&folder)).is_err());
        let _ = std::fs::remove_dir_all(&folder);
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
