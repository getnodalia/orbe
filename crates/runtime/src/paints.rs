// SPDX-License-Identifier: MIT
//! What a script changes of the paint a node wears.

use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;

/// The property a node keeps the settings of its paint in, which the renderer reads.
const VALUES: &str = "paint_values";
/// Settings and pictures a paint can have, with room for names a script gets wrong.
const MOST: usize = 64;

/// Sets one setting or picture of the paint of `h`; nothing takes it back to the paint's own.
pub(crate) fn set_paint(
    tree: &mut SceneTree,
    h: Handle<Node>,
    setting: &str,
    value: &Variant,
) -> Result<(), String> {
    let mut set = match tree.property(h, VALUES) {
        Some(Variant::Dict(set)) => set.clone(),
        _ => BTreeMap::new(),
    };
    if set.get(setting) == Some(value) {
        return Ok(());
    }
    if matches!(value, Variant::Nil) {
        set.remove(setting);
    } else if set.len() < MOST || set.contains_key(setting) {
        set.insert(setting.to_owned(), value.clone());
    } else {
        return Err(format!("no room for `{setting}`"));
    }
    tree.set_property(h, VALUES, Variant::Dict(set))
        .map(|_| ())
        .map_err(|e| e.to_string())
}
