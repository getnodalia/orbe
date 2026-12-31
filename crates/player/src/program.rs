// SPDX-License-Identifier: MIT
//! The player as a program of its own: its command line, and where the game comes from.

use eframe::egui;
use orbe_export::{Pack, Target};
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
                println!("       orbe-player --export project-folder output-file");
                println!("       An output file that ends in .html is a web page");
                return ExitCode::SUCCESS;
            }
            "--export" => {
                return match (args.next(), args.next(), args.next()) {
                    (Some(folder), Some(out), None) => export(Path::new(&folder), Path::new(&out)),
                    _ => fail("--export takes a project folder and an output file", true),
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
            Ok(mut content) => {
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
        Ok(c) if !c.project.name.is_empty() => c.project.name.clone(),
        _ => "Orbe".to_string(),
    };
    let viewport = egui::ViewportBuilder::default()
        .with_title(title.clone())
        .with_inner_size([1280.0, 720.0])
        .with_min_inner_size([320.0, 200.0]);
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

/// Makes a game of the project in `folder`: a web page when `out` ends in `.html`, made from the
/// player's page beside this program, and otherwise a program for the platform this player runs
/// on, a copy of it with the game's pack appended.
fn export(folder: &Path, out: &Path) -> ExitCode {
    let result = (|| -> Result<usize, String> {
        let pack = Pack::from_folder(folder).map_err(|e| e.to_string())?;
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        if out
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("html"))
        {
            let page = me
                .parent()
                .and_then(|folder| Target::Web.player_in(folder))
                .ok_or("the player's web page, orbe-player.html, is not beside this program")?;
            let name = orbe_project::Project::load(folder)
                .ok()
                .flatten()
                .map(|p| p.name)
                .unwrap_or_default();
            orbe_export::export_page(&page, &pack, &name, out).map_err(|e| e.to_string())?;
        } else {
            orbe_export::export_executable(&me, &pack, out).map_err(|e| e.to_string())?;
        }
        Ok(pack.len())
    })();
    match result {
        Ok(files) => {
            println!("{}: {files} files", out.display());
            ExitCode::SUCCESS
        }
        Err(e) => fail(&e, true),
    }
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
    match orbe_export::embedded_pack(&exe).map_err(|e| e.to_string())? {
        Some(pack) => Ok(Source::Embedded(pack)),
        None => Err("this player carries no game; give it a pack file or a project folder".into()),
    }
}

fn load(source: Source) -> Result<Content, String> {
    let pack = match source {
        Source::Embedded(pack) => pack,
        Source::Given(path) => pack_from(&path)?,
    };
    Content::from_pack(&pack).map_err(|e| e.to_string())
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
        if let Some(pack) = orbe_export::embedded_pack(path).map_err(|e| e.to_string())? {
            return Ok(pack);
        }
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Pack::from_bytes(&bytes).map_err(|e| e.to_string())
    }
}
