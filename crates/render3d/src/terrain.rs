// SPDX-License-Identifier: MIT
//! Terrains (`Terrain3D`): the ground [`orbe_land`] keeps, in squares of triangles that are only
//! made again when they change, with the paint that mixes its layers over it.

use crate::mesh::Mesh;
use crate::model::{Model3d, Models, Skin};
use crate::scene::{color, float, named, Material, Object, Showing};
use orbe_core::Handle;
use orbe_land::{Land, LAYERS};
use orbe_math::{Color, Mat4, Vec3};
use orbe_paint::{Paint, Values};
use orbe_render::{Coat, Texture};
use orbe_scene::{Node, SceneTree};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

pub(crate) use orbe_land::KIND;

/// Cells along each side of a square that is drawn on its own.
const SQUARE: usize = 32;
/// Most squares and pictures of layers kept made: those of a few of the finest terrains.
const MOST_SQUARES: usize = 2048;
const MOST_PICTURES: usize = 8;

/// The paint of a terrain that has none of its own.
const GROUND: &str = include_str!("ground.paint");

/// The colour of each layer before anyone changes it, and how many metres its picture covers.
pub const GROUNDS: [(Color, f32); LAYERS] = [
    (Color::new(0.11444, 0.16827, 0.03820, 1.0), 4.0),
    (Color::new(0.194_62, 0.107_02, 0.048_17, 1.0), 4.0),
    (Color::new(0.644_48, 0.491_02, 0.258_18, 1.0), 4.0),
    (Color::new(0.205_08, 0.191_2, 0.168_27, 1.0), 6.0),
];

/// How steep the ground is, in degrees, where its last layer begins to show by itself.
pub const ROCKY: f32 = 40.0;

/// What has been made, by what it was made from.
struct Made<T> {
    kept: Mutex<Vec<(u64, Arc<T>)>>,
    most: usize,
}

impl<T> Made<T> {
    const fn new(most: usize) -> Made<T> {
        Made {
            kept: Mutex::new(Vec::new()),
            most,
        }
    }

    /// What goes with `key`, made with `make` unless it was before.
    fn get(&self, key: u64, make: impl FnOnce() -> Option<T>) -> Option<Arc<T>> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        match kept.binary_search_by_key(&key, |(k, _)| *k) {
            Ok(at) => kept.get(at).map(|(_, made)| Arc::clone(made)),
            Err(at) => {
                let made = Arc::new(make()?);
                let at = if kept.len() >= self.most {
                    kept.clear();
                    0
                } else {
                    at
                };
                kept.insert(at, (key, Arc::clone(&made)));
                Some(made)
            }
        }
    }
}

static SQUARES: Made<Mesh> = Made::new(MOST_SQUARES);
static PICTURES: Made<Texture> = Made::new(MOST_PICTURES);

/// The square of a terrain that starts at the cell `(x0, z0)`.
fn square(land: &Land, side: f32, x0: usize, z0: usize) -> Option<Arc<Mesh>> {
    let cells = land.cells();
    let (x1, z1) = ((x0 + SQUARE).min(cells), (z0 + SQUARE).min(cells));
    let mut hasher = DefaultHasher::new();
    (cells, side.to_bits(), x0, z0).hash(&mut hasher);
    // The points around it say how its edges face the light.
    for z in z0 as isize - 1..=z1 as isize + 1 {
        for x in x0 as isize - 1..=x1 as isize + 1 {
            land.point(x, z).to_bits().hash(&mut hasher);
        }
    }
    SQUARES.get(hasher.finish(), || {
        let step = side / cells as f32;
        let across = x1 - x0 + 1;
        let points = across * (z1 - z0 + 1);
        let (mut places, mut normals) = (Vec::with_capacity(points), Vec::with_capacity(points));
        let mut uvs = Vec::with_capacity(points);
        let uv = |v: usize| (v as f32 + 0.5) / (cells + 1) as f32;
        for z in z0..=z1 {
            for x in x0..=x1 {
                places.push(Vec3::new(
                    x as f32 * step - side * 0.5,
                    land.point(x as isize, z as isize),
                    z as f32 * step - side * 0.5,
                ));
                normals.push(land.normal(x, z, step));
                uvs.push([uv(x), uv(z)]);
            }
        }
        let mut corners = Vec::with_capacity((x1 - x0) * (z1 - z0) * 6);
        for z in 0..z1 - z0 {
            for x in 0..x1 - x0 {
                let a = (z * across + x) as u32;
                let (b, c) = (a + 1, a + across as u32);
                corners.extend([a, c, b, b, c, c + 1]);
            }
        }
        Mesh::new(places, normals, corners)
            .and_then(|m| m.with_uvs(uvs))
            .ok()
    })
}

/// How much there is of each layer, as a picture with a dot for each point.
fn layers(land: &Land) -> Option<Arc<Texture>> {
    let mut hasher = DefaultHasher::new();
    (land.cells(), land.layers()).hash(&mut hasher);
    PICTURES.get(hasher.finish(), || {
        let across = land.cells() as u32 + 1;
        let bytes: Vec<u8> = land
            .layers()
            .iter()
            .flat_map(|[b, c, d]| [*b, *c, *d, 255])
            .collect();
        Texture::from_data8(across, across, &bytes).ok()
    })
}

/// The paint that mixes the layers, as the node sets them.
fn ground(tree: &SceneTree, h: Handle<Node>, models: &Models) -> Option<Arc<Coat>> {
    static PAINT: OnceLock<Option<Arc<Paint>>> = OnceLock::new();
    let paint = PAINT
        .get_or_init(|| Paint::parse(GROUND).ok().map(Arc::new))
        .as_ref()?;
    let mut values = Values::of(paint);
    let mut pictures = [None, None, None, None];
    let mut sizes = [4.0; 4];
    let names = ["tint1", "tint2", "tint3", "tint4"];
    let each = GROUNDS.iter().zip(&mut pictures).zip(&mut sizes).zip(names);
    for (i, ((((usual, size), picture), to), name)) in each.enumerate() {
        let n = i + 1;
        let tint = color(tree, h, &format!("ground{n}_color")).unwrap_or(*usual);
        let tint = [tint.r, tint.g, tint.b, 1.0];
        values.set(paint, name, tint);
        *to = float(tree, h, &format!("ground{n}_size"))
            .unwrap_or(*size)
            .clamp(0.01, 10_000.0);
        *picture = named(tree, h, &format!("ground{n}_texture"), models)
            .and_then(Model3d::picture_texture)
            .cloned();
    }
    values.set(paint, "sizes", sizes);
    let steep = float(tree, h, "rock_angle").unwrap_or(ROCKY);
    let steep = match steep.clamp(0.0, 90.0) {
        // Not even what stands upright.
        s if s >= 90.0 => -2.0,
        s => s.to_radians().cos(),
    };
    values.set(paint, "steep", [steep, 0.0, 0.0, 0.0]);
    let variety = float(tree, h, "ground_variety").unwrap_or(1.0);
    values.set(paint, "variety", [variety.clamp(0.0, 2.0), 0.0, 0.0, 0.0]);
    let rough = float(tree, h, "roughness").unwrap_or(0.95);
    values.set(paint, "rough", [rough.clamp(0.0, 1.0), 0.0, 0.0, 0.0]);
    Some(Arc::new(Coat {
        paint: Arc::clone(paint),
        values,
        pictures,
        left: 1.0,
    }))
}

/// The picture files the layers of a terrain name.
pub(crate) fn picture_paths(tree: &SceneTree, h: Handle<Node>) -> impl Iterator<Item = &str> {
    (1..=LAYERS)
        .filter_map(move |n| crate::scene::string_of(tree, h, &format!("ground{n}_texture")))
}

/// What the terrain `h` at `world` draws.
pub(crate) fn objects(
    tree: &SceneTree,
    h: Handle<Node>,
    world: Mat4,
    models: &Models,
) -> Vec<Object> {
    let (land, side) = (orbe_land::of(tree, h), orbe_land::side(tree, h));
    let skin = Skin {
        texture: layers(&land),
        coat: ground(tree, h, models),
        ..Skin::default()
    };
    let starts = || (0..land.cells()).step_by(SQUARE);
    starts()
        .flat_map(|z| starts().map(move |x| (x, z)))
        .filter_map(|(x, z)| square(&land, side, x, z))
        .map(|mesh| Object {
            mesh,
            world,
            material: Material {
                albedo: Color::new(1.0, 1.0, 1.0, 1.0),
                ..Material::default()
            },
            skin: skin.clone(),
            source: Some(h),
            facing: None,
            showing: Showing::default(),
        })
        .collect()
}

/// The triangles of the terrain `h`, in its own space.
pub(crate) fn triangles(tree: &SceneTree, h: Handle<Node>) -> Vec<[Vec3; 3]> {
    let (land, side) = (orbe_land::of(tree, h), orbe_land::side(tree, h));
    let (cells, step) = (land.cells(), side / land.cells() as f32);
    let at = |x: usize, z: usize| {
        let out = |v: usize| v as f32 * step - side * 0.5;
        Vec3::new(out(x), land.point(x as isize, z as isize), out(z))
    };
    let mut out = Vec::with_capacity(cells * cells * 2);
    for z in 0..cells {
        for x in 0..cells {
            let (b, c) = (at(x + 1, z), at(x, z + 1));
            out.extend([[at(x, z), c, b], [b, c, at(x + 1, z + 1)]]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_scene3d;
    use orbe_core::Variant;
    use orbe_land::{Form, Stroke, Tool};

    fn scene(land: Option<Land>) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let root = t.root();
        let h = t.add_child(root, "Ground", KIND).unwrap();
        if let Some(land) = land {
            t.set_property(h, orbe_land::LAND, orbe_land::kept(land))
                .unwrap();
        }
        (t, h)
    }

    #[test]
    fn the_ground_has_a_paint_that_reads() {
        let paint = Paint::parse(GROUND).unwrap();
        assert_eq!((paint.pictures().len(), paint.params().len()), (4, 8));
        assert!(!paint.is_alive() && !paint.sees_behind());
        // The colours of the paint are those the inspector shows.
        let values = Values::of(&paint);
        for ((usual, _), said) in GROUNDS.iter().zip(values.all()) {
            let [r, g, b, _] = *said;
            for (a, b) in [(usual.r, r), (usual.g, g), (usual.b, b)] {
                assert!((a - b).abs() < 1e-3, "{usual:?} {said:?}");
            }
        }
    }

    #[test]
    fn a_terrain_is_drawn_in_squares_that_fit() {
        let land = Land::made(Form::Hills, 128, 128.0, 20.0, 1.0, 3);
        let (t, h) = scene(Some(land));
        let drawn = build_scene3d(&t).objects;
        assert_eq!(drawn.len(), 16);
        assert!(drawn.iter().all(|o| o.source == Some(h)));
        let (first, second) = (&drawn[0].mesh, &drawn[1].mesh);
        // The edge of one is that of the next, and both are lit the same there.
        for z in 0..=SQUARE {
            let (a, b) = (z * (SQUARE + 1) + SQUARE, z * (SQUARE + 1));
            assert_eq!(first.positions()[a], second.positions()[b]);
            assert_eq!(first.normals()[a], second.normals()[b]);
        }
        let all: usize = drawn.iter().map(|o| o.mesh.indices().len() / 3).sum();
        assert_eq!(all, triangles(&t, h).len());
        // Triangles face up.
        for [a, b, c] in triangles(&t, h) {
            assert!((b - a).cross(c - a).y > 0.0);
        }
    }

    #[test]
    fn a_brush_makes_only_what_it_touches_again() {
        let (mut t, h) = scene(Some(Land::made(Form::Hills, 128, 128.0, 20.0, 1.0, 8)));
        let before = build_scene3d(&t).objects;
        let mut land = Land::clone(&orbe_land::of(&t, h));
        land.brush(
            &Stroke {
                at: Vec3::new(-50.0, 0.0, -50.0),
                radius: 4.0,
                tool: Tool::Raise(2.0),
            },
            128.0,
        );
        t.set_property(h, orbe_land::LAND, orbe_land::kept(land))
            .unwrap();
        let after = build_scene3d(&t).objects;
        let same = before
            .iter()
            .zip(&after)
            .filter(|(a, b)| Arc::ptr_eq(&a.mesh, &b.mesh));
        assert_eq!(same.count(), 15);
    }

    #[test]
    fn a_terrain_takes_the_colours_its_node_says() {
        let (mut t, h) = scene(None);
        let red = Color::new(1.0, 0.0, 0.0, 1.0);
        t.set_property(h, "ground1_color", Variant::Color(red))
            .unwrap();
        t.set_property(h, "ground2_texture", Variant::Str("a.png".into()))
            .unwrap();
        assert!(crate::model_paths(&t).contains("a.png"));
        let coat = build_scene3d(&t).objects[0].skin.coat.clone().unwrap();
        assert_eq!(coat.values.all()[0][..3], [1.0, 0.0, 0.0]);
    }
}
