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

mod crc;
pub mod embed;
pub mod pack;
pub mod page;
mod target;

pub use embed::{embedded_pack, export_executable};
pub use pack::Pack;
pub use page::export_page;
pub use target::Target;

use std::fmt;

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
