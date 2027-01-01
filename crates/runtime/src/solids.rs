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
/// The start of the names of the bodies of a scatter's plants, and most plants that have one.
const POST: &str = "PlantBody";
const POSTS: usize = 4_096;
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
        let name = match i {
            0 => BODY.to_string(),
            n => format!("{BODY}{}", n + 1),
        };
        let (x0, z0) = (bx * PATCH, bz * PATCH);
        let body = match tree.child_named(h, &name) {
            Some(body) => body,
            None => {
                let middle = |b: usize| (b as f32 + 0.5) * PATCH as f32 * step - side * 0.5;
                let shape = [
                    ("map_width", Variant::Int(PATCH as i64 + 1)),
                    ("map_step", Variant::Float(f64::from(step))),
                    (
                        "position",
                        Variant::Vec3(Vec3::new(middle(bx), 0.0, middle(bz))),
                    ),
                ];
                let Some(body) = still(tree, h, &name, shape) else {
                    return;
                };
                body
            }
        };
        let points = || (0..=PATCH).flat_map(|z| (0..=PATCH).map(move |x| (x0 + x, z0 + z)));
        // A block with a hole is its triangles, and the others the heights of their points.
        let holed = land.has_holes() && points().any(|(x, z)| land.open(x, z) >= 0.5);
        let (kind, key, data): (_, _, Vec<Variant>) = if holed {
            let back = match tree.property(body, "position") {
                Some(Variant::Vec3(p)) => *p,
                _ => Vec3::ZERO,
            };
            let corners = land.triangles((x0, z0), PATCH, side).into_iter().flatten();
            let faces = corners.map(|p| Variant::Vec3(p - back)).collect();
            ("concave", "faces", faces)
        } else {
            let heights = points().map(|(x, z)| {
                let high = land.point(x as isize, z as isize);
                Variant::Float(f64::from(high))
            });
            ("heightmap", "map_data", heights.collect())
        };
        for (key, value) in [
            (key, Variant::Array(data)),
            ("shape", Variant::Str(kind.into())),
        ] {
            if tree.property(body, key) != Some(&value) {
                let _ = tree.set_property(body, key, value);
            }
        }
    }
}

/// Gives the plants of the scatter `h` a post each to run into, when it says so, or puts those
/// they have where they stand now. There is a body for each tile of them.
pub(crate) fn plant(tree: &mut SceneTree, h: Handle<Node>) {
    let Some(ground) = orbe_land::sown_on(tree, h) else {
        return;
    };
    for old in posts(tree, h) {
        let _ = tree.remove(old);
    }
    if tree.property(h, "use_collision") != Some(&Variant::Bool(true)) {
        return;
    }
    // They stand where their ground does, whatever their node says of itself.
    for key in ["position", "rotation", "scale"] {
        let _ = tree.remove_property(h, key);
    }
    let float = |key: &str, usual: f32| match tree.property(h, key) {
        Some(Variant::Float(f)) if f.is_finite() => (*f as f32).clamp(0.01, 100.0),
        Some(Variant::Int(i)) => (*i as f32).clamp(0.01, 100.0),
        _ => usual,
    };
    let (radius, tall) = (
        float("collision_radius", 0.25),
        float("collision_height", 3.0),
    );
    let scatter = orbe_land::Scatter::of(tree, h);
    let (land, side) = (orbe_land::of(tree, ground), orbe_land::side(tree, ground));
    let (many, _) = scatter.tiles(side);
    let mut left = POSTS;
    for tile in (0..many).flat_map(|j| (0..many).map(move |i| (i, j))) {
        let mut plants = scatter.sow(&land, side, tile, 1.0);
        plants.truncate(left);
        left -= plants.len();
        let Some(middle) = plants.first().map(|p| p.at) else {
            continue;
        };
        let name = format!("{POST}{}x{}", tile.0, tile.1);
        let place = [("position", Variant::Vec3(middle))];
        let Some(body) = still(tree, h, &name, place) else {
            return;
        };
        for (n, plant) in plants.iter().enumerate() {
            let Ok(post) = tree.add_child(body, &format!("Post{n}"), "CollisionShape3D") else {
                return;
            };
            let high = tall * plant.size;
            let at = plant.at - middle + Vec3::Y * (high * 0.5);
            for (key, value) in [
                ("shape", Variant::Str("cylinder".into())),
                ("radius", Variant::Float(f64::from(radius * plant.size))),
                ("height", Variant::Float(f64::from(high))),
                ("position", Variant::Vec3(at)),
            ] {
                let _ = tree.set_property(post, key, value);
            }
        }
        if left == 0 {
            return;
        }
    }
}

/// The bodies [`plant`] gave `h`.
fn posts(tree: &SceneTree, h: Handle<Node>) -> Vec<Handle<Node>> {
    let children = tree.node(h).map(Node::children).unwrap_or_default();
    let is = |c: &Handle<Node>| {
        tree.node(*c)
            .is_some_and(|n| n.kind() == "StaticBody3D" && n.name().starts_with(POST))
    };
    children.iter().copied().filter(is).collect()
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
) -> Option<Handle<Node>> {
    let layers: Vec<(&str, Variant)> = ["collision_layer", "collision_mask"]
        .into_iter()
        .filter_map(|key| Some((key, tree.property(h, key)?.clone())))
        .collect();
    let body = tree.add_child(h, name, "StaticBody3D").ok()?;
    for (key, value) in shape.into_iter().chain(layers) {
        let _ = tree.set_property(body, key, value);
    }
    Some(body)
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
