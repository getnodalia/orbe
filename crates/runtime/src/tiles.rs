// SPDX-License-Identifier: MIT
//! `get_cell`, `set_cell` and `erase_cell`: how scripts read and change tile layers. Cells and
//! sheet places are whole `vec2`s.

use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use orbe_tiles::{MAX_ATLAS, MAX_CELLS, MAX_COORD};

fn layer(tree: &SceneTree, from: Handle<Node>, path: &str) -> Result<Handle<Node>, String> {
    tree.find(from, path)
        .filter(|&h| tree.node(h).is_some_and(|n| orbe_tiles::is_layer(n.kind())))
        .ok_or_else(|| format!("no tile layer at `{path}`"))
}

fn whole(v: f32, range: std::ops::RangeInclusive<i64>) -> Result<i32, String> {
    let i = v as i64;
    if v.is_finite() && v.fract() == 0.0 && range.contains(&i) {
        i32::try_from(i).map_err(|_| "cell out of range".to_string())
    } else {
        Err(format!("{v} is not a whole number in range"))
    }
}

fn cell(at: Vec2) -> Result<(i32, i32), String> {
    let range = -MAX_COORD..=MAX_COORD;
    Ok((whole(at.x, range.clone())?, whole(at.y, range)?))
}

pub(crate) fn get(
    tree: &SceneTree,
    from: Handle<Node>,
    path: &str,
    at: Vec2,
) -> Result<Variant, String> {
    let h = layer(tree, from, path)?;
    Ok(orbe_tiles::cells(tree, h)
        .get(&cell(at)?)
        .map_or(Variant::Nil, |&(x, y)| {
            let column = x & orbe_tiles::COLUMN;
            Variant::Vec2(Vec2::new(f32::from(column), f32::from(y)))
        }))
}

pub(crate) fn set(
    tree: &mut SceneTree,
    from: Handle<Node>,
    path: &str,
    at: Vec2,
    tile: Option<Vec2>,
) -> Result<Variant, String> {
    let h = layer(tree, from, path)?;
    let at = cell(at)?;
    let mut cells = orbe_tiles::cells(tree, h);
    match tile {
        Some(t) => {
            let x = whole(t.x, 0..=MAX_ATLAS)?;
            let y = whole(t.y, 0..=MAX_ATLAS)?;
            if cells.len() >= MAX_CELLS && !cells.contains_key(&at) {
                return Err("the layer is full".to_string());
            }
            let tile = (
                u16::try_from(x).map_err(|e| e.to_string())?,
                u16::try_from(y).map_err(|e| e.to_string())?,
            );
            cells.insert(at, tile);
        }
        None => {
            cells.remove(&at);
        }
    }
    tree.set_property(h, orbe_tiles::CELLS, orbe_tiles::encode(&cells))
        .map(|_| Variant::Nil)
        .map_err(|e| e.to_string())
}
