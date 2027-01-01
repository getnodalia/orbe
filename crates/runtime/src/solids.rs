// SPDX-License-Identifier: MIT
//! Still bodies for the CSG solids that ask for one with `use_collision`, and for `GridMap`s and
//! `Terrain3D`s, which have one unless `use_collision` is off. Cutting the solids is
//! the renderer's work, so whoever starts the game says how their triangles are had.

use orbe_core::{Handle, Variant};
use orbe_math::Vec3;
use orbe_scene::{Node, SceneTree};
use orbe_tiles::grid;
use std::collections::BTreeMap;

/// Most triangles one body may have.
const MOST: usize = 20_000;

/// The triangles a node draws, in its own space.
pub type Shaper = Box<dyn Fn(&SceneTree, Handle<Node>) -> Vec<[Vec3; 3]>>;

fn csg(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h).is_some_and(|n| n.kind().starts_with("CSG"))
}

/// The name of the bodies made here; those after the first also have a number.
const BODY: &str = "CSGSolid";
/// Cells along each side of the blocks a grid's bodies are cut into.
const BLOCK: f32 = 16.0;

/// Puts a concave still body under `h` when it tops a solid that collides, or a few of them, each
/// for a part of the grid, when it is a grid.
pub(crate) fn make(tree: &mut SceneTree, shaper: &Shaper, h: Handle<Node>) {
    let grid = tree.node(h).is_some_and(|n| n.kind() == grid::KIND)
        && tree.property(h, "use_collision") != Some(&Variant::Bool(false));
    let solid = csg(tree, h)
        && matches!(tree.property(h, "use_collision"), Some(Variant::Bool(true)))
        && !tree
            .node(h)
            .and_then(|n| n.parent())
            .is_some_and(|p| csg(tree, p));
    let wanted = (grid || solid) && tree.child_named(h, BODY).is_none();
    if !wanted {
        return;
    }
    let triangles = shaper(tree, h);
    if grid {
        let blocks = blocks(triangles, grid::cell_size(tree, h));
        for (i, triangles) in blocks.into_iter().enumerate() {
            let name = match i {
                0 => BODY.to_string(),
                n => format!("{BODY}{}", n + 1),
            };
            body(tree, h, &name, triangles);
        }
    } else if !triangles.is_empty() && triangles.len() <= MOST {
        body(tree, h, BODY, triangles);
    }
}

/// Makes the bodies of the grid `h` again, after its cells have changed.
pub(crate) fn again(tree: &mut SceneTree, shaper: &Shaper, h: Handle<Node>) {
    let children = tree.node(h).map(Node::children).unwrap_or_default();
    let old: Vec<Handle<Node>> = children
        .iter()
        .copied()
        .filter(|&c| {
            tree.node(c)
                .is_some_and(|n| n.kind() == "StaticBody3D" && n.name().starts_with(BODY))
        })
        .collect();
    for body in old {
        let _ = tree.remove(body);
    }
    make(tree, shaper, h);
}

/// The triangles of a grid by the block of cells they are in, so what moves on one side of a large
/// map is not checked against the other, none with more than [`MOST`].
fn blocks(triangles: Vec<[Vec3; 3]>, cell: Vec3) -> Vec<Vec<[Vec3; 3]>> {
    let mut by: BTreeMap<[i32; 3], Vec<[Vec3; 3]>> = BTreeMap::new();
    for t in triangles {
        let [a, b, c] = t;
        let at =
            |v: fn(Vec3) -> f32| ((v(a) + v(b) + v(c)) / 3.0 / (v(cell) * BLOCK)).floor() as i32;
        by.entry([at(|p| p.x), at(|p| p.y), at(|p| p.z)])
            .or_default()
            .push(t);
    }
    by.into_values()
        .flat_map(|block| {
            let parts = block.chunks(MOST).map(<[_]>::to_vec);
            parts.collect::<Vec<_>>()
        })
        .collect()
}

/// Cells along each side of the blocks a terrain's bodies are cut into.
const PATCH: usize = 64;

/// Gives the terrain `h` its bodies, one for each block, or takes those it has to its ground as it
/// is now.
pub(crate) fn lay(tree: &mut SceneTree, h: Handle<Node>) {
    let wanted = tree.node(h).is_some_and(|n| n.kind() == orbe_land::KIND)
        && tree.property(h, "use_collision") != Some(&Variant::Bool(false));
    if !wanted {
        return;
    }
    let (land, side) = (orbe_land::of(tree, h), orbe_land::side(tree, h));
    let step = side / land.cells() as f32;
    let blocks = land.cells().div_ceil(PATCH);
    for (i, (bz, bx)) in (0..blocks)
        .flat_map(|z| (0..blocks).map(move |x| (z, x)))
        .enumerate()
    {
        let heights = (0..=PATCH).flat_map(|z| {
            let land = &land;
            (0..=PATCH).map(move |x| {
                let high = land.point((bx * PATCH + x) as isize, (bz * PATCH + z) as isize);
                Variant::Float(f64::from(high))
            })
        });
        let name = match i {
            0 => BODY.to_string(),
            n => format!("{BODY}{}", n + 1),
        };
        let heights = Variant::Array(heights.collect());
        if let Some(body) = tree.child_named(h, &name) {
            if tree.property(body, "map_data") != Some(&heights) {
                let _ = tree.set_property(body, "map_data", heights);
            }
            continue;
        }
        let middle = |b: usize| (b as f32 + 0.5) * PATCH as f32 * step - side * 0.5;
        let place = Vec3::new(middle(bx), 0.0, middle(bz));
        let shape = [
            ("shape", Variant::Str("heightmap".into())),
            ("map_width", Variant::Int(PATCH as i64 + 1)),
            ("map_step", Variant::Float(f64::from(step))),
            ("map_data", heights),
            ("position", Variant::Vec3(place)),
        ];
        still(tree, h, &name, shape);
    }
}

fn body(tree: &mut SceneTree, h: Handle<Node>, name: &str, triangles: Vec<[Vec3; 3]>) {
    let faces = triangles.into_iter().flatten().map(Variant::Vec3).collect();
    let shape = [
        ("shape", Variant::Str("concave".into())),
        ("faces", Variant::Array(faces)),
    ];
    still(tree, h, name, shape);
}

/// A still body under `h`, which collides with what `h` says.
fn still<const N: usize>(
    tree: &mut SceneTree,
    h: Handle<Node>,
    name: &str,
    shape: [(&str, Variant); N],
) {
    let layers: Vec<(&str, Variant)> = ["collision_layer", "collision_mask"]
        .into_iter()
        .filter_map(|key| Some((key, tree.property(h, key)?.clone())))
        .collect();
    let Ok(body) = tree.add_child(h, name, "StaticBody3D") else {
        return;
    };
    for (key, value) in shape.into_iter().chain(layers) {
        let _ = tree.set_property(body, key, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_grid_is_cut_into_blocks_of_a_size_that_collides() {
        let flat = |x: f32| [Vec3::new(x, 0.0, 0.0); 3];
        let near = std::iter::repeat_n(flat(1.0), MOST + 1);
        let far = [flat(-1.0), flat(33.0)];
        let all = near.chain(far).collect();
        let sizes: Vec<usize> = blocks(all, Vec3::new(2.0, 2.0, 2.0))
            .iter()
            .map(Vec::len)
            .collect();
        assert_eq!(sizes, [1, MOST, 1, 1]);
    }
}
