// SPDX-License-Identifier: MIT
//! Orbe's player. A game exported from the editor is this program with the game's pack appended,
//! so it needs nothing beside it. For trying a game out it also takes a pack file or a project
//! folder: `orbe-player [--check] [game.orbepack | project-folder]`.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(target_arch = "wasm32"))]
mod program;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    program::main()
}

/// In a page the browser starts the player, which then waits for it.
#[cfg(target_arch = "wasm32")]
fn main() {
    orbe_player::web::start();
}
