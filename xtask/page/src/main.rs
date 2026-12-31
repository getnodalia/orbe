// SPDX-License-Identifier: MIT
//! Makes the player's web page: `cargo run -p orbe-page -- [output.html]`.
//!
//! The player is built for WebAssembly and goes, compressed, inside one page with the little script
//! that starts it. The page is shipped beside the editor, which writes games in it
//! (`orbe_export::page`). Needs the target: `rustup target add wasm32-unknown-unknown`.

use orbe_export::page::{to_base64, CANVAS, GAME_MARK, ICON_MARK, NAME_MARK, STATUS};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use wasm_bindgen_cli_support::Bindgen;

const SHELL: &str = include_str!("page.html");
/// The name the player's script goes by in the page.
const PLAYER: &str = "orbe_player";

fn main() -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = std::env::args_os().nth(1).map_or_else(
        || root.join("target/release/orbe-player.html"),
        PathBuf::from,
    );
    match make(&root, &out) {
        Ok(size) => {
            println!("{}: {} KiB", out.display(), size / 1024);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("orbe-page: {e}");
            ExitCode::FAILURE
        }
    }
}

fn make(root: &Path, out: &Path) -> Result<usize, String> {
    let program = build(root)?;
    let mut made = Bindgen::new()
        .input_path(program)
        .out_name(PLAYER)
        .typescript(false)
        .remove_producers_section(true)
        .remove_name_section(true)
        .web(true)
        .map_err(|e| e.to_string())?
        .generate_output()
        .map_err(|e| format!("{e:#}"))?;
    let mut script = made.js().to_string();
    // One file has nothing beside it: the small scripts the player's libraries bring go inside.
    for (id, parts) in made.snippets() {
        for (n, part) in parts.iter().enumerate() {
            let inside = format!("data:text/javascript;base64,{}", to_base64(part.as_bytes()));
            // The player goes on asking for it by its name, which stays in what it is given.
            for quote in ['"', '\''] {
                script = script.replace(
                    &format!("from {quote}./snippets/{id}/inline{n}.js{quote}"),
                    &format!("from \"{inside}\""),
                );
            }
        }
    }
    let wasm = made.wasm_mut().emit_wasm();
    let page = page(&script, &wasm)?;
    if let Some(folder) = out.parent() {
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    std::fs::write(out, &page).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(page.len())
}

/// Builds the player for the web and says where it is.
fn build(root: &Path) -> Result<PathBuf, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .current_dir(root)
        .args(["build", "--locked", "--profile", "web"])
        .args(["--target", "wasm32-unknown-unknown", "-p", "orbe-player"])
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if !status.success() {
        return Err("the player was not built (rustup target add wasm32-unknown-unknown)".into());
    }
    let target =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    Ok(target.join("wasm32-unknown-unknown/web/orbe-player.wasm"))
}

fn page(script: &str, wasm: &[u8]) -> Result<String, String> {
    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    packed.write_all(wasm).map_err(|e| e.to_string())?;
    let packed = packed.finish().map_err(|e| e.to_string())?;
    if script.contains("from \"./") || script.contains("from './") {
        return Err("the player needs a script that is not in the page".into());
    }
    if script.contains("</script") {
        return Err("the player's script would end early in a page".into());
    }
    let mut page = SHELL.to_string();
    for (mark, value) in [
        ("@CANVAS@", CANVAS),
        ("@STATUS@", STATUS),
        ("@NAME_MARK@", NAME_MARK),
        ("@ICON_MARK@", ICON_MARK),
        ("@GAME_MARK@", GAME_MARK),
        ("@SCRIPT@", script),
        ("@PLAYER@", &to_base64(&packed)),
    ] {
        if !page.contains(mark) {
            return Err(format!("page.html has no {mark}"));
        }
        page = page.replace(mark, value);
    }
    Ok(page)
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_export::page::GAME;

    #[test]
    fn the_page_takes_a_game() {
        let made = page("let __wbg_init;", b"\0asm").unwrap();
        for mark in ["@CANVAS@", "@STATUS@", "@SCRIPT@", "@PLAYER@", "_MARK@"] {
            assert!(!made.contains(mark), "{mark} is filled in");
        }
        let mut pack = orbe_export::Pack::new();
        pack.insert("res://a", vec![1]).unwrap();
        let game = orbe_export::page::with_game(&made, &pack, "Lago").unwrap();
        assert!(game.contains("<title>Lago</title>"));
        // The game is read by the script, so it has to come first.
        assert!(game.find(GAME).unwrap() < game.find("DecompressionStream").unwrap());
        assert!(page("</script>", b"").is_err());
        assert!(page("import * as a from \"./snippets/a/inline0.js\"", b"").is_err());
    }
}
