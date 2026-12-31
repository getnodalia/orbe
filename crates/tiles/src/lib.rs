// SPDX-License-Identifier: MIT
//! Tile layers (`TileMapLayer` and `TileMap` nodes), shared by the renderer and the runtime.
//!
//! A layer has these properties:
//!
//! - `tile_size`: a `vec2` in scene units, also the size of a cell in the tile sheet's pixels
//!   (default 16×16);
//! - `texture`: the tile sheet, a grid of tiles of that size;
//! - `cells`: an array of integers, four per tile: cell column, cell row, sheet column, sheet row.
//!   A later entry for the same cell replaces an earlier one. The sheet column may carry
//!   [`FLIP_H`], [`FLIP_V`] and [`TRANSPOSE`];
//! - `solid`: when true every tile blocks physics bodies.
//!
//! Cell `(0, 0)` has its top-left corner at the layer's origin.

pub mod grid;

use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;

/// Most tiles one layer holds; more are ignored.
pub const MAX_CELLS: usize = 65_536;
/// Furthest a cell may be from the origin, in cells.
pub const MAX_COORD: i64 = 1_000_000;
/// Largest sheet column or row.
pub const MAX_ATLAS: i64 = 4095;
/// Added to a sheet column: the tile is mirrored left to right.
pub const FLIP_H: u16 = 0x1000;
/// Added to a sheet column: the tile is mirrored top to bottom.
pub const FLIP_V: u16 = 0x2000;
/// Added to a sheet column: the tile's rows and columns are swapped, before any mirroring.
pub const TRANSPOSE: u16 = 0x4000;
/// The bits of a sheet column that are the column itself.
pub const COLUMN: u16 = 0x0FFF;
/// The property that holds the tiles.
pub const CELLS: &str = "cells";

/// Whether nodes of this kind are tile layers.
pub fn is_layer(kind: &str) -> bool {
    matches!(kind, "TileMapLayer" | "TileMap")
}

/// The tiles of a map: cell (column, row) to sheet (column, row).
pub type Cells = BTreeMap<(i32, i32), (u16, u16)>;

fn coord(v: i64) -> Option<i32> {
    (-MAX_COORD..=MAX_COORD)
        .contains(&v)
        .then(|| i32::try_from(v).ok())
        .flatten()
}

fn atlas(v: i64) -> Option<u16> {
    (0..=MAX_ATLAS)
        .contains(&v)
        .then(|| u16::try_from(v).ok())
        .flatten()
}

fn int(v: &Variant) -> Option<i64> {
    match v {
        Variant::Int(i) => Some(*i),
        Variant::Float(f) if f.is_finite() && f.fract() == 0.0 => Some(*f as i64),
        _ => None,
    }
}

/// The tiles of the layer at `node`. Entries that are not four in-range integers are skipped.
pub fn cells(tree: &SceneTree, node: Handle<Node>) -> Cells {
    let mut out = Cells::new();
    let Some(Variant::Array(items)) = tree.property(node, CELLS) else {
        return out;
    };
    for entry in items.as_chunks::<4>().0.iter().take(MAX_CELLS) {
        let [x, y, ax, ay] = entry;
        let cell = (int(x).and_then(coord), int(y).and_then(coord));
        let turned = i64::from(FLIP_H | FLIP_V | TRANSPOSE);
        let across = int(ax)
            .filter(|&v| v >= 0 && v & !(turned | i64::from(COLUMN)) == 0)
            .and_then(|v| u16::try_from(v).ok());
        let tile = (across, int(ay).and_then(atlas));
        if let ((Some(x), Some(y)), (Some(ax), Some(ay))) = (cell, tile) {
            out.insert((x, y), (ax, ay));
        }
    }
    out
}

/// The `cells` property that holds `map`.
pub fn encode(map: &Cells) -> Variant {
    Variant::Array(
        map.iter()
            .flat_map(|(&(x, y), &(ax, ay))| {
                [x.into(), y.into(), ax.into(), ay.into()].map(Variant::Int)
            })
            .collect(),
    )
}

/// The size of one tile.
pub fn tile_size(tree: &SceneTree, node: Handle<Node>) -> Vec2 {
    match tree.property(node, "tile_size") {
        Some(Variant::Vec2(v))
            if (1.0..=4096.0).contains(&v.x) && (1.0..=4096.0).contains(&v.y) =>
        {
            *v
        }
        _ => Vec2::new(16.0, 16.0),
    }
}

/// Whether `h` is a tile layer that blocks bodies.
pub fn is_solid(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h).is_some_and(|n| is_layer(n.kind()))
        && matches!(tree.property(h, "solid"), Some(Variant::Bool(true)))
}

/// Where a solid layer is in the scene's space: the sum of `position` up the tree.
pub fn origin(tree: &SceneTree, h: Handle<Node>) -> Vec2 {
    let mut at = Some(h);
    let mut sum = Vec2::ZERO;
    for _ in 0..1024 {
        let Some(n) = at else { break };
        match tree.property(n, "position") {
            Some(Variant::Vec2(p)) if p.is_finite() => sum = sum + *p,
            _ => {}
        }
        at = tree.node(n).and_then(Node::parent);
    }
    sum
}

/// The boxes a solid layer blocks, each as its middle in the scene's space and half its size.
pub fn boxes(tree: &SceneTree, h: Handle<Node>) -> Vec<(Vec2, Vec2)> {
    let (size, origin) = (tile_size(tree, h), origin(tree, h));
    let boxed = |b: Block| {
        let half = Vec2::new(b.w as f32 * size.x * 0.5, b.h as f32 * size.y * 0.5);
        let corner = Vec2::new(b.x as f32 * size.x, b.y as f32 * size.y);
        (origin + corner + half, half)
    };
    blocks(&cells(tree, h)).into_iter().map(boxed).collect()
}

/// The cell that holds `point`, given in the layer's own space.
pub fn cell_at(point: Vec2, size: Vec2) -> Option<(i32, i32)> {
    let x = (point.x / size.x).floor();
    let y = (point.y / size.y).floor();
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    Some((coord(x as i64)?, coord(y as i64)?))
}

/// A block of tiles: first column, first row, columns, rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    /// First column.
    pub x: i32,
    /// First row.
    pub y: i32,
    /// Columns.
    pub w: u32,
    /// Rows.
    pub h: u32,
}

/// Covers the filled cells with few rectangles: runs along each row, joined with the row below
/// when it has the same run. Bodies sliding over a floor then meet no seams between tiles.
pub fn blocks(map: &Cells) -> Vec<Block> {
    let mut rows: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
    for &(x, y) in map.keys() {
        rows.entry(y).or_default().push(x);
    }
    let mut done: Vec<Block> = Vec::new();
    // Blocks that still reach the previous row, keyed by their first column and width.
    let mut open: BTreeMap<(i32, u32), Block> = BTreeMap::new();
    for (y, mut xs) in rows {
        xs.sort_unstable();
        let mut runs: Vec<(i32, u32)> = Vec::new();
        for x in xs {
            match runs.last_mut() {
                Some((start, w)) if i64::from(*start) + i64::from(*w) == i64::from(x) => *w += 1,
                _ => runs.push((x, 1)),
            }
        }
        let mut next: BTreeMap<(i32, u32), Block> = BTreeMap::new();
        for (x, w) in runs {
            let block = match open.remove(&(x, w)) {
                Some(mut b) if i64::from(b.y) + i64::from(b.h) == i64::from(y) => {
                    b.h += 1;
                    b
                }
                other => {
                    done.extend(other);
                    Block { x, y, w, h: 1 }
                }
            };
            next.insert((x, w), block);
        }
        done.extend(open.into_values());
        open = next;
    }
    done.extend(open.into_values());
    done.sort_by_key(|b| (b.y, b.x));
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(values: &[i64]) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let l = t.add_child(root, "Map", "TileMapLayer").unwrap();
        let v = Variant::Array(values.iter().map(|&i| Variant::Int(i)).collect());
        t.set_property(l, CELLS, v).unwrap();
        (t, l)
    }

    #[test]
    fn reads_cells_and_skips_bad_entries() {
        let (t, l) = layer(&[1, 2, 0, 0, 1, 2, 3, 1, 9, 9, -1, 0, i64::MAX, 0, 0, 0, 5]);
        let map = cells(&t, l);
        assert_eq!(map.len(), 1);
        assert_eq!(map.get(&(1, 2)), Some(&(3, 1)));
    }

    #[test]
    fn a_sheet_column_may_say_how_the_tile_is_turned() {
        let turned = i64::from(3 | FLIP_H | TRANSPOSE);
        let (t, l) = layer(&[0, 0, turned, 1, 1, 0, 0x8000, 0]);
        let map = cells(&t, l);
        assert_eq!(map.len(), 1);
        assert_eq!(map.get(&(0, 0)).map(|c| c.0 & COLUMN), Some(3));
    }

    #[test]
    fn encoding_reads_back() {
        let (mut t, l) = layer(&[]);
        let map = Cells::from([((-3, 4), (2, 0)), ((0, 0), (0, 1))]);
        t.set_property(l, CELLS, encode(&map)).unwrap();
        assert_eq!(cells(&t, l), map);
    }

    #[test]
    fn a_floor_and_a_wall_make_two_blocks() {
        let mut map = Cells::new();
        for x in 0..10 {
            map.insert((x, 5), (0, 0));
            map.insert((x, 6), (0, 0));
        }
        for y in 0..5 {
            map.insert((0, y), (0, 0));
        }
        assert_eq!(
            blocks(&map),
            [
                Block {
                    x: 0,
                    y: 0,
                    w: 1,
                    h: 5
                },
                Block {
                    x: 0,
                    y: 5,
                    w: 10,
                    h: 2
                },
            ]
        );
    }

    #[test]
    fn a_gap_splits_the_rows() {
        let map: Cells = [(0, 0), (2, 0), (0, 2)]
            .into_iter()
            .map(|c| (c, (0, 0)))
            .collect();
        assert_eq!(blocks(&map).len(), 3);
    }

    #[test]
    fn cell_at_floors_negative_points() {
        let size = Vec2::new(16.0, 16.0);
        assert_eq!(cell_at(Vec2::new(-1.0, 17.0), size), Some((-1, 1)));
        assert_eq!(cell_at(Vec2::new(f32::NAN, 0.0), size), None);
    }
}
