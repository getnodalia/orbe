// SPDX-License-Identifier: MIT
//! Orbe's scene tree: a tree of named, typed nodes that carry properties, and the text format
//! (`.orbe`) scenes are saved in.
//!
//! A [`SceneTree`] never panics on hostile input: every operation that can fail returns a
//! [`SceneError`], and the tree is bounded in size ([`MAX_NODES`]) and depth ([`MAX_TREE_DEPTH`]).

mod error;
mod format;
mod instance;
mod signals;
mod themes;
mod tree;

/// What scene files end in.
pub const EXTENSION: &str = "orb";
/// What earlier versions saved them as; those still open.
pub const OLDER_EXTENSION: &str = "orbe";

/// Whether `extension` (no dot, any case) is a scene file's, current or older.
pub fn is_scene_extension(extension: &str) -> bool {
    extension.eq_ignore_ascii_case(EXTENSION) || extension.eq_ignore_ascii_case(OLDER_EXTENSION)
}

pub use error::{FormatError, SceneError};
pub use format::{FORMAT_VERSION, MAX_FILE_BYTES};
pub use instance::{
    expand, rebase, rebase_path, Loader, INSTANCE_KEY, MAX_INSTANCE_DEPTH, MAX_INSTANCE_WORK,
    PLACEHOLDER_KIND,
};
pub use signals::{
    connections, connections_value, keeping_connections, relative_path, set_connections,
    Connection, CONNECTIONS_KEY, MAX_CONNECTIONS,
};
pub use themes::{
    read_theme, style_picture, theme_pictures, write_theme, Theme, ThemeError, Themes,
    MAX_THEME_BYTES, THEME_EXTENSION,
};
pub use tree::{
    valid_kind, valid_name, valid_property, Letters, Node, SceneTree, MAX_NODES, MAX_TREE_DEPTH,
    TOP_LEVEL_KEY, UNIQUE_KEY,
};
