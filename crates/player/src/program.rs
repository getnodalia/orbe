// SPDX-License-Identifier: MIT
//! The player as a program of its own: its command line, and where the game comes from.

use eframe::egui;
use orbe_export::{Icon, Pack, Target};
use orbe_gpu::Renderer;
use orbe_player::play::Player;
use orbe_player::Content;
use orbe_screen::Screen;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Where the game comes from.
enum Source {
    /// The pack carried by this program.
    Embedded(Pack),
    /// A pack file or a project folder given on the command line.
    Given(PathBuf),
}

pub fn main() -> ExitCode {
    let mut check = false;
    let mut given = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--version" | "-V" => {
                println!("orbe-player {}", orbe_core::VERSION);
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                println!("Usage: orbe-player [--check] [game.orbepack | project-folder]");
                println!(
                    "       orbe-player --export project-folder output-file [system [player]]"
                );
                println!(
                    "       The system is linux, macos, windows or web. Without one, an output"
                );
                println!("       file that ends in .html is a web page, one that ends in .exe a");
                println!("       program for Windows, and any other a program for this system.");
                println!("       A game for another system needs the player of that system.");
                return ExitCode::SUCCESS;
            }
            "--export" => {
                let rest: Vec<String> = args.collect();
                return match export(&rest) {
                    Ok(done) => {
                        println!("{done}");
                        ExitCode::SUCCESS
                    }
                    Err(e) => fail(&e, true),
                };
            }
            "--check" => check = true,
            path => given = Some(PathBuf::from(path)),
        }
    }
    let source = match find_source(given) {
        Ok(source) => source,
        Err(e) => return fail(&e, check),
    };
    let loaded = load(source);
    if check {
        return match loaded {
            Ok((mut content, _)) => {
                let scripts = content.script_problems();
                content.problems.extend(scripts);
                println!(
                    "{}: ok ({} images, {} problems)",
                    content.project.name,
                    content.images,
                    content.problems.len()
                );
                for p in &content.problems {
                    println!("  {p}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => fail(&e, true),
        };
    }
    let title = match &loaded {
        Ok((c, _)) if !c.project.name.is_empty() => c.project.name.clone(),
        _ => "Orbe".to_string(),
    };
    // As big as the game was made for.
    let window = match &loaded {
        Ok((c, _)) => <[f32; 2]>::from(c.project.screen.size()),
        Err(_) => [1152.0, 648.0],
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title.clone())
        .with_inner_size(window)
        .with_min_inner_size([320.0, 200.0]);
    if matches!(&loaded, Ok((c, _)) if c.project.screen.full) {
        viewport = viewport.with_fullscreen(true);
    }
    let (loaded, icon) = match loaded {
        Ok((content, icon)) => (Ok(content), icon),
        Err(e) => (Err(e), None),
    };
    if let Some(icon) = icon.map(|icon| icon.at(WINDOW_ICON.min(icon.side()))) {
        viewport = viewport.with_icon(egui::IconData {
            width: icon.side(),
            height: icon.side(),
            rgba: icon.rgba().to_vec(),
        });
    }
    let renderer = Renderer::from_env();
    let result = orbe_screen::run(&title, renderer, viewport, move |cc| {
        let screen = Screen::new(renderer, cc.wgpu_render_state.clone());
        Ok(Box::new(Player::new(loaded, screen)))
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e.to_string(), true),
    }
}

/// Makes a game of a project, from what follows `--export`: the project's folder, the file to
/// write, the system it is for and the player to use. Says what it wrote.
fn export(args: &[String]) -> Result<String, String> {
    let (folder, out, system, player) = match args {
        [folder, out] => (folder, out, None, None),
        [folder, out, system] => (folder, out, Some(system), None),
        [folder, out, system, player] => (folder, out, Some(system), Some(player)),
        _ => return Err("--export takes a project folder and an output file".into()),
    };
    let out = PathBuf::from(out);
    let target = target_for(&out, system.map(String::as_str))?;
    let out = target.with_extension(out);
    let player = match player {
        Some(player) => PathBuf::from(player),
        None => own_player(target)?,
    };
    let folder = Path::new(folder);
    let pack = Pack::from_folder(folder).map_err(|e| e.to_string())?;
    let name = orbe_project::Project::load(folder)
        .ok()
        .flatten()
        .map(|p| p.name)
        .unwrap_or_default();
    orbe_export::export(target, &player, &pack, &name, &out).map_err(|e| e.to_string())?;
    Ok(format!("{}: {} files", out.display(), pack.len()))
}

/// The system a game written to `out` is for: the one named, or the one its ending says.
fn target_for(out: &Path, system: Option<&str>) -> Result<Target, String> {
    if let Some(id) = system {
        return Target::from_id(id)
            .ok_or_else(|| format!("{id} is not a system; use linux, macos, windows or web"));
    }
    let ends = |with: &str| {
        out.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(with))
    };
    if ends("html") {
        Ok(Target::Web)
    } else if ends("exe") {
        Ok(Target::Windows)
    } else {
        Target::host().ok_or_else(|| "name the system the game is for".into())
    }
}

/// The player for `target` that is at hand: this program for its own system, and the page beside
/// it for the web.
fn own_player(target: Target) -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    if Target::host() == Some(target) {
        return Ok(me);
    }
    if target == Target::Web {
        return me
            .parent()
            .and_then(|folder| Target::Web.player_in(folder))
            .ok_or_else(|| {
                "the player's web page, orbe-player.html, is not beside this program".into()
            });
    }
    Err(format!(
        "give the player for {} too: it is published with each release of Orbe",
        target.id()
    ))
}

fn fail(message: &str, print: bool) -> ExitCode {
    if print {
        eprintln!("orbe-player: {message}");
    }
    ExitCode::FAILURE
}

fn find_source(given: Option<PathBuf>) -> Result<Source, String> {
    if let Some(path) = given {
        return Ok(Source::Given(path));
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    match orbe_export::game_of(&exe).map_err(|e| e.to_string())? {
        Some(pack) => Ok(Source::Embedded(pack)),
        None => Err("this player carries no game; give it a pack file or a project folder".into()),
    }
}

/// Largest side of the icon a window is given, in pixels.
const WINDOW_ICON: u32 = 256;

/// The game and the icon of its window. An icon that cannot be read is one more problem of the
/// game's, and does not stop it.
fn load(source: Source) -> Result<(Content, Option<Icon>), String> {
    let pack = match source {
        Source::Embedded(pack) => pack,
        Source::Given(path) => pack_from(&path)?,
    };
    let mut content = Content::from_pack(&pack).map_err(|e| e.to_string())?;
    let icon = Icon::shown(&pack)
        .map_err(|e| content.problems.push(e.to_string()))
        .ok();
    Ok((content, icon))
}

fn pack_from(path: &Path) -> Result<Pack, String> {
    // The project file stands for the folder it is in.
    let named = path
        .file_name()
        .is_some_and(|n| n == "project.orb" || n == "project.orbe");
    let path = match path.parent() {
        Some(folder) if named && folder.as_os_str().is_empty() => Path::new("."),
        Some(folder) if named => folder,
        _ => path,
    };
    if path.is_dir() {
        Pack::from_folder(path).map_err(|e| e.to_string())
    } else {
        // A pack file, or a program that carries one.
        if let Some(pack) = orbe_export::game_of(path).map_err(|e| e.to_string())? {
            return Ok(pack);
        }
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Pack::from_bytes(&bytes).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_or_the_name_says_the_system() {
        let of = |out: &str, system| target_for(Path::new(out), system);
        assert_eq!(of("a.html", None), Ok(Target::Web));
        assert_eq!(of("a.EXE", None), Ok(Target::Windows));
        assert_eq!(of("a", None).ok(), Target::host());
        assert_eq!(of("a", Some("macos")), Ok(Target::MacOs));
        assert!(of("a", Some("amiga")).is_err());
    }

    #[test]
    fn a_missing_icon_is_a_problem_and_the_game_still_starts() {
        let game = |icon: &str| {
            let mut pack = Pack::new();
            let project = format!("orbe_project 1\nmain_scene = \"res://a.orb\"\n{icon}");
            pack.insert("project.orb", project.into_bytes()).unwrap();
            let scene = b"orbe_scene 1\n\nnode \"A\" \"Node2D\"\n";
            pack.insert("a.orb", scene.to_vec()).unwrap();
            load(Source::Embedded(pack)).unwrap()
        };
        let (content, icon) = game("");
        assert!(content.problems.is_empty() && icon.is_some());
        let (content, icon) = game("icon = \"res://none.png\"\n");
        assert_eq!(content.problems.len(), 1);
        assert!(icon.is_none());
    }

    #[test]
    fn another_system_needs_its_player() {
        for target in [Target::Linux, Target::MacOs, Target::Windows] {
            assert_eq!(own_player(target).is_ok(), Target::host() == Some(target));
        }
        assert!(export(&["only".to_string()]).is_err());
    }
}
