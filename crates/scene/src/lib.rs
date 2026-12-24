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
mod tree;

pub use error::{FormatError, SceneError};
pub use format::{FORMAT_VERSION, MAX_FILE_BYTES};
pub use instance::{
    expand, rebase, Loader, INSTANCE_KEY, MAX_INSTANCE_DEPTH, MAX_INSTANCE_WORK, PLACEHOLDER_KIND,
};
pub use signals::{
    connections, connections_value, keeping_connections, relative_path, set_connections,
    Connection, CONNECTIONS_KEY, MAX_CONNECTIONS,
};
pub use tree::{
    valid_kind, valid_name, valid_property, Node, SceneTree, MAX_NODES, MAX_TREE_DEPTH,
};
