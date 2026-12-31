// SPDX-License-Identifier: MIT
//! Orbe's exporter (phase R8). A game's folder becomes one [`Pack`]; appending that pack to a
//! player program (see [`embed`]) makes a single runnable file for a platform,
//! and writing it in the player's web page (see [`page`]) a game any browser opens. Nothing here
//! panics: bad input, damaged packs and unwritable folders are an [`ExportError`].
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

mod bundle;
mod crc;
pub mod embed;
mod icon;
pub mod pack;
pub mod page;
mod sign;
mod target;
mod windows;
mod zip;

pub use bundle::{export_mac, export_zipped, game_of};
pub use embed::{embedded_pack, export_executable};
pub use icon::Icon;
pub use pack::Pack;
pub use page::export_page;
pub use target::Target;

use std::fmt;
use std::path::Path;

/// Writes the game in `pack`, called `name`, to `out` for `target`, whose player is `player`: a
/// web page, a Mac app in a zip, or one program, itself in a zip when `out` ends in `.zip`. The
/// page, the app and the program for Windows get the icon the project names.
pub fn export(
    target: Target,
    player: &Path,
    pack: &Pack,
    name: &str,
    out: &Path,
) -> Result<(), ExportError> {
    let zipped = out
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    match target {
        Target::Web => export_page(player, pack, name, out),
        Target::MacOs => export_mac(player, pack, &Target::safe_name(name), out),
        _ if zipped => export_zipped(target, player, pack, name, out),
        _ => export_executable(target, player, pack, out),
    }
}

/// Why packing or exporting failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportError {
    message: String,
}

impl ExportError {
    pub(crate) fn new(message: impl Into<String>) -> ExportError {
        ExportError {
            message: message.into(),
        }
    }
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ExportError {}
