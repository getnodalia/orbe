// SPDX-License-Identifier: MIT
//! Grids of 3D pieces (`GridMap` nodes), shared by the renderer, the runtime and the editor.
//!
//! A grid has these properties:
//!
//! - `cell_size`: a `vec3`, the size of a cell (default 2×2×2);
//! - `cells`: an array with a `vec3` per filled cell, its column, floor and row. After it may come
//!   a string, the name of the piece in the cell, and a whole number, how many quarter turns to the
//!   left the piece makes. A later entry for the same cell replaces an earlier one.
//!
//! A piece is a `MeshInstance3D` directly under the grid: it is drawn in the cells that name it and
//! nowhere else, with its own place counted from the middle of the cell. A cell that names none
//! holds the grid's own `mesh`.

use crate::{CELLS, MAX_CELLS, MAX_COORD};
use orbe_core::{Handle, Variant};
use orbe_math::Vec3;
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;

/// The kind of the nodes that are grids.
pub const KIND: &str = "GridMap";
/// The kind of the nodes under a grid that are its pieces.
pub const PIECE_KIND: &str = "MeshInstance3D";

/// A cell: column (x), floor (y) and row (z).
pub type Cell = (i32, i32, i32);

/// What a cell holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placed {
    /// The name of the piece, or nothing for the grid's own mesh.
    pub piece: String,
    /// Quarter turns to the left, 0 to 3.
    pub turns: u8,
}

/// The pieces of a grid by cell.
pub type Grid = BTreeMap<Cell, Placed>;

/// Whether `h` is a piece of a grid.
pub fn is_piece(tree: &SceneTree, h: Handle<Node>) -> bool {
    let parent = tree
        .node(h)
        .filter(|n| n.kind() == PIECE_KIND)
        .and_then(Node::parent)
        .and_then(|p| tree.node(p));
    parent.is_some_and(|p| p.kind() == KIND)
}

/// The pieces of the grid `h`, in the order of the scene.
pub fn pieces(tree: &SceneTree, h: Handle<Node>) -> Vec<Handle<Node>> {
    let children = tree.node(h).map(Node::children).unwrap_or_default();
    children
        .iter()
        .copied()
        .filter(|&c| is_piece(tree, c))
        .collect()
}

/// The size of a cell of the grid `h`.
pub fn cell_size(tree: &SceneTree, h: Handle<Node>) -> Vec3 {
    let fits = |v: f32| (0.001..=100_000.0).contains(&v);
    match tree.property(h, "cell_size") {
        Some(Variant::Vec3(v)) if fits(v.x) && fits(v.y) && fits(v.z) => *v,
        _ => Vec3::new(2.0, 2.0, 2.0),
    }
}

fn whole(v: f32) -> Option<i32> {
    let v = v.floor();
    // Compared this way round, what is no number is out too.
    (v.abs() <= MAX_COORD as f32).then_some(v as i32)
}

/// The cell a `vec3` of the `cells` property, or of a script, names.
pub fn cell_of(at: Vec3) -> Option<Cell> {
    Some((whole(at.x)?, whole(at.y)?, whole(at.z)?))
}

/// The filled cells of the grid `h` as they are written: the cell, the name of its piece and its
/// quarter turns.
pub fn filled(tree: &SceneTree, h: Handle<Node>) -> impl Iterator<Item = (Cell, &str, u8)> {
    let list = match tree.property(h, CELLS) {
        Some(Variant::Array(list)) => list.as_slice(),
        _ => &[],
    };
    list.iter()
        .enumerate()
        .filter_map(move |(i, v)| {
            let Variant::Vec3(at) = v else { return None };
            let (piece, turned) = match list.get(i + 1) {
                Some(Variant::Str(name)) => (name.as_str(), list.get(i + 2)),
                next => ("", next),
            };
            let turns = match turned {
                Some(Variant::Int(n)) => n.rem_euclid(4) as u8,
                _ => 0,
            };
            Some((cell_of(*at)?, piece, turns))
        })
        .take(MAX_CELLS)
}

/// The cells of the grid `h`, each once.
pub fn cells(tree: &SceneTree, h: Handle<Node>) -> Grid {
    filled(tree, h)
        .map(|(cell, piece, turns)| {
            let piece = piece.to_string();
            (cell, Placed { piece, turns })
        })
        .collect()
}

/// The `cells` property that holds `grid`.
pub fn encode(grid: &Grid) -> Variant {
    let mut out = Vec::with_capacity(grid.len() * 2);
    for (&(x, y, z), placed) in grid {
        out.push(Variant::Vec3(Vec3::new(x as f32, y as f32, z as f32)));
        if !placed.piece.is_empty() {
            out.push(Variant::Str(placed.piece.clone()));
        }
        if placed.turns != 0 {
            out.push(Variant::Int(i64::from(placed.turns)));
        }
    }
    Variant::Array(out)
}

/// The middle of `cell`, in the grid's own space.
pub fn middle((x, y, z): Cell, size: Vec3) -> Vec3 {
    let at = |c: i32, side: f32| (c as f32 + 0.5) * side;
    Vec3::new(at(x, size.x), at(y, size.y), at(z, size.z))
}

/// The cell that holds `point`, given in the grid's own space.
pub fn cell_at(point: Vec3, size: Vec3) -> Option<Cell> {
    cell_of(Vec3::new(
        point.x / size.x,
        point.y / size.y,
        point.z / size.z,
    ))
}

/// `grid` with its cells of the piece `from` holding the piece `to`, or nothing when it has none.
pub fn renamed(grid: &Grid, from: &str, to: &str) -> Option<Grid> {
    if !grid.values().any(|p| p.piece == from) {
        return None;
    }
    let mut out = grid.clone();
    for placed in out.values_mut().filter(|p| p.piece == from) {
        placed.piece = to.to_string();
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(cells: Vec<Variant>) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let g = t.add_child(t.root(), "Walls", KIND).unwrap();
        t.set_property(g, CELLS, Variant::Array(cells)).unwrap();
        (t, g)
    }

    fn at(x: f32, y: f32, z: f32) -> Variant {
        Variant::Vec3(Vec3::new(x, y, z))
    }

    #[test]
    fn a_cell_may_say_its_piece_and_its_turns_and_reads_back_the_same() {
        let (mut t, g) = with(vec![
            at(0.0, 0.0, 0.0),
            at(1.0, 0.0, 0.0),
            "Wall".into(),
            at(2.0, 0.0, -1.0),
            Variant::Int(-1),
            at(3.0, 1.0, 0.0),
            "Door".into(),
            Variant::Int(6),
        ]);
        let grid = cells(&t, g);
        let placed = |piece: &str, turns| Placed {
            piece: piece.into(),
            turns,
        };
        assert_eq!(grid.len(), 4);
        assert_eq!(grid[&(0, 0, 0)], placed("", 0));
        assert_eq!(grid[&(1, 0, 0)], placed("Wall", 0));
        assert_eq!(grid[&(2, 0, -1)], placed("", 3));
        assert_eq!(grid[&(3, 1, 0)], placed("Door", 2));
        t.set_property(g, CELLS, encode(&grid)).unwrap();
        assert_eq!(cells(&t, g), grid);
        assert_eq!(renamed(&grid, "Gate", "X"), None);
        let gate = renamed(&grid, "Door", "Gate").unwrap();
        assert_eq!(gate[&(3, 1, 0)], placed("Gate", 2));
    }

    #[test]
    fn what_is_no_cell_is_left_out() {
        let (t, g) = with(vec![
            "Lost".into(),
            Variant::Int(1),
            at(f32::NAN, 0.0, 0.0),
            at(0.0, f32::INFINITY, 0.0),
            at(0.0, 0.0, 1.0e9),
            at(0.5, -0.5, 0.0),
        ]);
        let grid = cells(&t, g);
        assert_eq!(grid.keys().collect::<Vec<_>>(), [&(0, -1, 0)]);
        assert_eq!(
            cell_at(Vec3::new(3.0, -0.1, 0.0), cell_size(&t, g)),
            Some((1, -1, 0))
        );
        assert_eq!(
            middle((1, -1, 0), cell_size(&t, g)),
            Vec3::new(3.0, -1.0, 1.0)
        );
    }

    #[test]
    fn only_the_meshes_right_under_a_grid_are_pieces() {
        let (mut t, g) = with(Vec::new());
        let wall = t.add_child(g, "Wall", PIECE_KIND).unwrap();
        let inner = t.add_child(wall, "Inner", PIECE_KIND).unwrap();
        t.add_child(g, "Light", "OmniLight3D").unwrap();
        assert_eq!(pieces(&t, g), [wall]);
        assert!(is_piece(&t, wall) && !is_piece(&t, inner) && !is_piece(&t, g));
    }
}
