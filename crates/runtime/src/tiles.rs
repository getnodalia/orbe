// SPDX-License-Identifier: MIT
//! `get_cell`, `set_cell`, `erase_cell` and what goes with them: how scripts read and change tile layers and grids. The
//! cells of a layer and the places of its sheet are whole `vec2`s; the cells of a grid are `vec3`s
//! and hold the name of a piece.

use orbe_core::{Handle, Variant};
use orbe_math::{Vec2, Vec3};
use orbe_scene::{Node, SceneTree};
use orbe_tiles::grid::{self, Placed};
use orbe_tiles::rules::Rules;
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

/// What the sheet calls the tile at a cell: `nil` when there is none, or it has no name.
pub(crate) fn name(
    tree: &SceneTree,
    from: Handle<Node>,
    path: &str,
    at: Vec2,
) -> Result<Variant, String> {
    let h = layer(tree, from, path)?;
    let at = cell(at)?;
    let Some(tile) = orbe_tiles::cells(tree, h).get(&at).copied() else {
        return Ok(Variant::Nil);
    };
    Ok(match Rules::of(tree, h).get(tile) {
        Some(rule) if !rule.name.is_empty() => Variant::Str(rule.name.clone()),
        _ => Variant::Nil,
    })
}

/// The cell of a layer that a place of the scene is in.
pub(crate) fn under(
    tree: &SceneTree,
    from: Handle<Node>,
    path: &str,
    point: Vec2,
) -> Result<Variant, String> {
    let h = layer(tree, from, path)?;
    let back = orbe_collision::world_transform(tree, h).inverse();
    let local = back.map(|b| b.apply(point));
    let size = orbe_tiles::tile_size(tree, h);
    Ok(local
        .and_then(|p| orbe_tiles::cell_at(p, size))
        .map_or(Variant::Nil, |(x, y)| {
            Variant::Vec2(Vec2::new(x as f32, y as f32))
        }))
}

/// Puts a land of the sheet in a cell, with the tile that goes with those around it.
pub(crate) fn lay(
    tree: &mut SceneTree,
    from: Handle<Node>,
    path: &str,
    at: Vec2,
    land: i64,
) -> Result<Variant, String> {
    let h = layer(tree, from, path)?;
    let at = cell(at)?;
    let rules = Rules::of(tree, h);
    let land = u8::try_from(land)
        .ok()
        .filter(|l| rules.lands().contains(l))
        .ok_or_else(|| format!("the sheet of `{path}` has no land {land}"))?;
    let mut cells = orbe_tiles::cells(tree, h);
    rules.lay(&mut cells, land, &[at], MAX_CELLS);
    if !cells.contains_key(&at) {
        return Err("the layer is full".to_string());
    }
    tree.set_property(h, orbe_tiles::CELLS, orbe_tiles::encode(&cells))
        .map(|_| Variant::Nil)
        .map_err(|e| e.to_string())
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
            // The land around it closes the gap with an edge.
            Rules::of(tree, h).settle(&mut cells, &[at]);
        }
    }
    tree.set_property(h, orbe_tiles::CELLS, orbe_tiles::encode(&cells))
        .map(|_| Variant::Nil)
        .map_err(|e| e.to_string())
}

fn grid(tree: &SceneTree, from: Handle<Node>, path: &str) -> Result<Handle<Node>, String> {
    tree.find(from, path)
        .filter(|&h| tree.node(h).is_some_and(|n| n.kind() == grid::KIND))
        .ok_or_else(|| format!("no grid at `{path}`"))
}

/// The name of the piece in a cell of a grid (`""` for the grid's own mesh), or `nil`.
pub(crate) fn piece(
    tree: &SceneTree,
    from: Handle<Node>,
    path: &str,
    at: Vec3,
) -> Result<Variant, String> {
    let h = grid(tree, from, path)?;
    let cell = grid::cell_of(at).ok_or("cell out of range")?;
    let held = grid::filled(tree, h).filter(|(c, ..)| *c == cell).last();
    Ok(held.map_or(Variant::Nil, |(_, name, _)| Variant::Str(name.into())))
}

/// Puts a piece in a cell of a grid, or empties it. The grid, whose bodies have to be made again.
pub(crate) fn place(
    tree: &mut SceneTree,
    from: Handle<Node>,
    path: &str,
    at: Vec3,
    piece: Option<Placed>,
) -> Result<Handle<Node>, String> {
    let h = grid(tree, from, path)?;
    let cell = grid::cell_of(at).ok_or("cell out of range")?;
    let mut cells = grid::cells(tree, h);
    match piece {
        Some(placed) => {
            let known = placed.piece.is_empty()
                || tree
                    .child_named(h, &placed.piece)
                    .is_some_and(|c| grid::is_piece(tree, c));
            if !known {
                return Err(format!("the grid has no piece `{}`", placed.piece));
            }
            if cells.len() >= MAX_CELLS && !cells.contains_key(&cell) {
                return Err("the grid is full".to_string());
            }
            cells.insert(cell, placed);
        }
        None => {
            cells.remove(&cell);
        }
    }
    tree.set_property(h, orbe_tiles::CELLS, grid::encode(&cells))
        .map(|_| h)
        .map_err(|e| e.to_string())
}
