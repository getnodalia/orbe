// SPDX-License-Identifier: MIT
//! Plants scattered over terrains (`Scatter3D`): [`orbe_land`] says where each one stands, and here
//! those near the camera get a body. What is small is put together tile by tile into single meshes
//! that are kept, so a field of grass is drawn in a few goes; what is rich is drawn one by one,
//! sharing its triangles.

use crate::coat;
use crate::foliage;
use crate::kept::Kept;
use crate::light::Light;
use crate::mesh::Mesh;
use crate::model::{Models, Skin};
use crate::scene::{
    color, fade, float, showing, Camera3d, Casts, Material, Object, Scene3d, Showing, MAX_OBJECTS,
};
use orbe_collision::space::local_transform;
use orbe_core::{Handle, Variant};
use orbe_land::{Plant, Scatter, Sown};
use orbe_math::{Color, Mat4, Quat, Vec3};
use orbe_paint::{Paint, Values};
use orbe_render::Coat;
use orbe_scene::{Node, SceneTree};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// The colours of the leaves, and of the bark or the petals, when the node does not say.
pub const LEAF: Color = Color::new(0.159, 0.254, 0.0423, 1.0);
/// See [`LEAF`].
pub const OTHER: Color = Color::new(0.1441, 0.0802, 0.0513, 1.0);

const PAINT: &str = include_str!("plants.paint");

/// Most corners of a mesh that is put together with others; a richer one is drawn by itself.
const SMALL: usize = 400;
/// Most corners of all the tiles that are kept.
const MOST_CORNERS: usize = 6_000_000;
/// Most tiles that are sown around one place.
const MOST_TILES: f32 = 5_000.0;
/// From which part of the distance on things are simpler, and then simpler still.
const SIMPLER: [f32; 2] = [0.3, 0.6];
/// From which part of the distance on they sink into the ground, in so many steps.
const SINKS: (f32, f32) = (0.82, 8.0);
/// Much further than the wind takes anything.
const SWAY: f32 = 0.5;

/// A scatter of a scene and where its terrain is.
pub(crate) struct Field {
    pub(crate) node: Handle<Node>,
    pub(crate) world: Mat4,
}

/// From where plants are seen, and around which places they are sown.
pub(crate) struct Seen<'a> {
    pub(crate) eye: Vec3,
    pub(crate) around: &'a [Vec3],
}

/// What is kept from one picture to the next.
struct Store {
    /// The plants of each tile.
    plants: Kept<Vec<Sown>>,
    /// The tiles put together, and the mesh each was made of, so no other takes its address.
    tiles: Kept<Tile>,
}

/// A mesh that is shared with the objects that draw it, and what it was made of.
type Tile = (Arc<Mesh>, Option<Arc<Mesh>>);

fn store() -> &'static Mutex<Store> {
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    STORE.get_or_init(|| {
        Mutex::new(Store {
            plants: Kept::new(Vec::len, MOST_CORNERS),
            tiles: Kept::new(|(mesh, _)| mesh.positions().len(), MOST_CORNERS),
        })
    })
}

/// What a scatter sows.
enum Seed {
    /// Its own plants.
    Own(Plant),
    /// Each of the objects that one of its meshes draws.
    Mesh(Vec<Object>),
}

/// The way a plant stands: its own sides and up, as long as it is large.
fn sides(plant: &Sown) -> [Vec3; 3] {
    let (sin, cos) = plant.turn.sin_cos();
    let ahead = Vec3::new(sin, 0.0, cos);
    let right = plant.up.cross(ahead).normalized().unwrap_or(Vec3::X);
    let back = right.cross(plant.up);
    [right, plant.up, back].map(|side| side * plant.size)
}

/// Puts the plants of a tile together, each with the shape `shape` gives it, around `middle`.
/// Those of its own plants get their number across their picture, and may be `wide`r.
fn together(
    plants: &[Sown],
    middle: Vec3,
    wide: f32,
    own: bool,
    shape: impl Fn(&Sown) -> Option<Arc<Mesh>>,
) -> Option<Mesh> {
    let (mut places, mut normals, mut uvs) = (Vec::new(), Vec::new(), Vec::new());
    let mut corners: Vec<u32> = Vec::new();
    for plant in plants {
        let Some(mesh) = shape(plant) else { continue };
        let [x, y, z] = sides(plant);
        let first = places.len() as u32;
        let (wx, wz) = (x * wide, z * wide);
        let at = plant.at - middle;
        places.extend(
            mesh.positions()
                .iter()
                .map(|p| at + wx * p.x + y * p.y + wz * p.z),
        );
        normals.extend(mesh.normals().iter().map(|n| {
            let n = x * n.x + y * n.y + z * n.z;
            n.normalized().unwrap_or(Vec3::Y)
        }));
        if own {
            let number = plant.own * 0.998;
            uvs.extend(mesh.uvs().iter().map(|[u, v]| [u + number, *v]));
        } else if mesh.uvs().is_empty() {
            uvs.extend(std::iter::repeat_n([0.0; 2], mesh.positions().len()));
        } else {
            uvs.extend(mesh.uvs());
        }
        corners.extend(mesh.indices().iter().map(|i| first + i));
    }
    Mesh::new(places, normals, corners)
        .and_then(|m| m.with_uvs(uvs))
        .ok()
}

/// The paint of its own plants, as the node sets it.
fn dress(tree: &SceneTree, h: Handle<Node>, plant: Plant, size: f32) -> Option<Coat> {
    let of = |key: &str, usual: Color| color(tree, h, key).unwrap_or(usual);
    let colors = [of("leaf_color", LEAF), of("other_color", OTHER)];
    painted(plant, colors, wind(tree, h, plant), size)
}

/// The paint of a plant in its two colours.
fn painted(plant: Plant, [leaf, other]: [Color; 2], wind: f32, size: f32) -> Option<Coat> {
    static OWN: OnceLock<Option<Arc<Paint>>> = OnceLock::new();
    let paint = OWN
        .get_or_init(|| Paint::parse(PAINT).ok().map(Arc::new))
        .as_ref()?;
    let mut values = Values::of(paint);
    let mut set = |name: &str, [r, g, b]: [f32; 3]| values.set(paint, name, [r, g, b, 1.0]);
    for (name, c) in [("leaf", leaf), ("other", other)] {
        set(name, [c.r, c.g, c.b]);
    }
    let thin = matches!(plant, Plant::Grass | Plant::Flowers);
    for (name, value) in [
        ("wind", wind),
        ("tall", foliage::height(plant) * size),
        ("soft", f32::from(u8::from(thin))),
    ] {
        set(name, [value, 0.0, 0.0]);
    }
    Some(Coat {
        paint: Arc::clone(paint),
        values,
        pictures: [None, None, None, None],
        left: 1.0,
        reach: SWAY,
    })
}

/// How hard the wind blows on a scatter.
fn wind(tree: &SceneTree, h: Handle<Node>, plant: Plant) -> f32 {
    if plant == Plant::Stone {
        return 0.0;
    }
    float(tree, h, "wind").unwrap_or(1.0).clamp(0.0, 4.0)
}

/// Whether a wind moves the plants of the node `h`.
pub(crate) fn is_windy(tree: &SceneTree, h: Handle<Node>) -> bool {
    orbe_land::sown_on(tree, h).is_some()
        && orbe_land::seeds(tree, h).is_empty()
        && wind(tree, h, Scatter::of(tree, h).plant) > 0.0
}

/// A picture of `plant` in its two colours, to choose it by: a tuft of what is small, one of the
/// rest, seen from the front in the light of the day.
pub fn portrait(plant: Plant, colors: [Color; 2]) -> Scene3d {
    let places: &[(f32, f32)] = match plant {
        Plant::Grass | Plant::Flowers => &[(0.0, 0.0), (-0.16, 0.1), (0.15, 0.12), (0.03, 0.22)],
        _ => &[(0.0, 0.0)],
    };
    let plants = places.iter().enumerate().map(|(i, (x, z))| Sown {
        at: Vec3::new(*x, 0.0, *z),
        up: Vec3::Y,
        turn: i as f32 * 1.9 + 0.4,
        size: 1.0,
        own: i as f32 * 0.23 + 0.1,
    });
    let plants: Vec<Sown> = plants.collect();
    let shapes = foliage::shapes(plant, 0);
    let pick = |s: &Sown| {
        shapes
            .get((s.own * 10.0) as usize % shapes.len().max(1))
            .cloned()
    };
    let Some(mesh) = together(&plants, Vec3::ZERO, 1.0, true, pick) else {
        return Scene3d::default();
    };
    let (low, high) = mesh.bounds();
    let (middle, size) = ((low + high) * 0.5, high - low);
    let wide = size.x.max(size.y).max(1e-3) * 0.54;
    let tilt = Quat::from_euler(Vec3::new(-0.16, 0.0, 0.0)).unwrap_or(Quat::IDENTITY);
    let fov_y = 0.4_f32;
    let away = wide / (fov_y * 0.5).tan() + size.z * 0.5;
    let world = Mat4::from_translation(middle) * Mat4::from_quat(tilt);
    let skin = Skin {
        coat: painted(plant, colors, 0.0, 1.0).map(Arc::new),
        double_sided: plant != Plant::Stone,
        ..Skin::default()
    };
    let light = Vec3::new(-0.5, -0.9, -0.6);
    let white = Color::new(1.0, 1.0, 1.0, 1.0);
    Scene3d {
        objects: vec![Object {
            mesh: Arc::new(mesh),
            world: Mat4::IDENTITY,
            material: Material {
                albedo: white,
                ..Material::default()
            },
            skin,
            source: None,
            facing: None,
            showing: Showing::default(),
        }],
        lights: vec![Light::directional(light, white, 3.0)],
        camera: Some(Camera3d {
            world: world * Mat4::from_translation(Vec3::new(0.0, 0.0, away)),
            fov_y,
            tall: None,
            drawn_back: 0.0,
            near: 0.02,
            far: 200.0,
            layers: u32::MAX,
        }),
        ambient: Color::new(0.5, 0.5, 0.5, 1.0),
        ..Scene3d::default()
    }
}

/// The plants of the scatter `field`, as they are seen from `seen`.
fn objects(
    tree: &SceneTree,
    field: &Field,
    models: &Models,
    seen: &Seen<'_>,
    room: usize,
) -> Vec<Object> {
    let h = field.node;
    let Some(ground) = orbe_land::sown_on(tree, h) else {
        return Vec::new();
    };
    let Some(back) = field.world.inverse() else {
        return Vec::new();
    };
    let scatter = Scatter::of(tree, h);
    let (land, side) = (orbe_land::of(tree, ground), orbe_land::side(tree, ground));
    let (many, long) = scatter.tiles(side);
    let meshes = orbe_land::seeds(tree, h);
    let seeds: Vec<Seed> = if meshes.is_empty() {
        vec![Seed::Own(scatter.plant)]
    } else {
        let still = crate::land::Land::default();
        let drawn = meshes.iter().map(|&m| {
            let place = local_transform(tree, m);
            Seed::Mesh(crate::scene::drawn(tree, m, place, models, &still))
        });
        drawn.collect()
    };
    let coat = match seeds.first() {
        Some(Seed::Own(plant)) => dress(tree, h, *plant, scatter.size),
        _ => None,
    };
    // Those that sink are the same paint a little lower, one for each step.
    let mut sunk: HashMap<u32, Arc<Coat>> = HashMap::new();
    // Distances are in metres of the scene.
    let scale = field.world.transform_vector(Vec3::X).length().max(1e-6);
    let wanted = scatter.distance / scale;
    let reach = wanted.min(long * (MOST_TILES / std::f32::consts::PI).sqrt());
    let half = side * 0.5;
    let eye = back.transform_point(seen.eye);
    let from = |at: Vec3, (i, j): (usize, usize)| {
        let near = |v: f32, n: usize| {
            let low = n as f32 * long - half;
            (v - v.clamp(low, low + long)).abs()
        };
        let middle = Vec3::new(
            (i as f32 + 0.5) * long - half,
            0.0,
            (j as f32 + 0.5) * long - half,
        );
        let high = land.height(middle, side).unwrap_or(0.0);
        // Up and down counts from how high the ground is there, give or take its own rise.
        let over = ((at.y - high).abs() - long * 0.5).max(0.0);
        near(at.x, i).hypot(near(at.z, j)).hypot(over)
    };
    let mut whole = DefaultHasher::new();
    (orbe_land::print_of(tree, ground), &scatter).hash(&mut whole);
    let whole = whole.finish();
    let mut done: HashSet<(usize, usize)> = HashSet::new();
    let mut out: Vec<Object> = Vec::new();
    let mut store = store().lock().unwrap_or_else(PoisonError::into_inner);
    for around in seen.around {
        let around = back.transform_point(*around);
        if !around.is_finite() {
            continue;
        }
        let range = |v: f32| {
            let to = |v: f32| ((v + half) / long).clamp(0.0, many as f32);
            to(v - reach).floor() as usize..(to(v + reach).ceil() as usize).min(many)
        };
        for tile in range(around.z).flat_map(|j| range(around.x).map(move |i| (i, j))) {
            let away = from(around, tile) / reach;
            if away >= 1.0 || !done.insert(tile) {
                continue;
            }
            let eye = from(eye, tile) / reach;
            let rough = SIMPLER.iter().filter(|s| eye >= **s).count();
            let middle = Vec3::new(
                (tile.0 as f32 + 0.5) * long - half,
                0.0,
                (tile.1 as f32 + 0.5) * long - half,
            );
            let world = field.world * Mat4::from_translation(middle);
            let object = |mesh: &Arc<Mesh>, skin: Skin, material: Material| Object {
                mesh: Arc::clone(mesh),
                world,
                material,
                skin,
                source: Some(h),
                facing: None,
                showing: Showing::default(),
            };
            let Store { plants, tiles } = &mut *store;
            for (n, seed) in seeds.iter().enumerate() {
                match seed {
                    Seed::Own(plant) => {
                        let grass = matches!(plant, Plant::Grass | Plant::Flowers);
                        // Of what is thin there is less far away, and that is wider.
                        let (share, wide) = match rough {
                            0 => (1.0, 1.0),
                            _ if !grass => (1.0, 1.0),
                            1 => (0.5, 1.4),
                            _ => (0.25, 2.1),
                        };
                        let mut key = DefaultHasher::new();
                        (whole, tile, rough, "own").hash(&mut key);
                        let made = tiles.get(key.finish(), || {
                            let all = scatter.sow(&land, side, tile, share);
                            let shapes = foliage::shapes(*plant, rough);
                            let shape = |s: &Sown| {
                                let pick = (s.own * 97.0).fract() * shapes.len() as f32;
                                shapes.get(pick as usize).cloned()
                            };
                            let mesh = together(&all, middle, wide, true, shape)?;
                            Some((Arc::new(mesh), None))
                        });
                        let Some(made) = made else { continue };
                        let low = ((away - SINKS.0) / (1.0 - SINKS.0)).clamp(0.0, 1.0);
                        let step = (low * SINKS.1).floor() as u32;
                        let coat = coat.as_ref().map(|coat| {
                            let of = sunk.entry(step).or_insert_with(|| {
                                let mut coat = coat.clone();
                                let left = 1.0 - step as f32 / SINKS.1;
                                coat.values.set(&coat.paint, "left", [left, 0.0, 0.0, 0.0]);
                                coat.reach +=
                                    (1.0 - left) * 2.0 * foliage::height(*plant) * scatter.size;
                                Arc::new(coat)
                            });
                            Arc::clone(of)
                        });
                        let skin = Skin {
                            coat,
                            double_sided: *plant != Plant::Stone,
                            passing: true,
                            ..Skin::default()
                        };
                        let white = Material {
                            albedo: Color::new(1.0, 1.0, 1.0, 1.0),
                            ..Material::default()
                        };
                        let mut new = object(&made.0, skin, white);
                        if grass {
                            new.showing.casts = Casts::Off;
                        }
                        out.push(new);
                    }
                    Seed::Mesh(parts) => {
                        let mut key = DefaultHasher::new();
                        (whole, tile, "plants").hash(&mut key);
                        let all =
                            plants.get(key.finish(), || Some(scatter.sow(&land, side, tile, 1.0)));
                        let Some(all) = all else { continue };
                        let mine = |s: &&Sown| (s.own * seeds.len() as f32) as usize == n;
                        for (p, part) in parts.iter().enumerate() {
                            let skin = Skin {
                                passing: true,
                                ..part.skin.clone()
                            };
                            let moving = tree
                                .property(meshes.get(n).copied().unwrap_or(h), "model_animation");
                            if part.mesh.positions().len() > SMALL || moving.is_some() {
                                out.extend(all.iter().filter(mine).map(|s| Object {
                                    world: field.world * stand(s) * part.world,
                                    ..object(&part.mesh, skin.clone(), part.material)
                                }));
                                continue;
                            }
                            let mut key = DefaultHasher::new();
                            (whole, tile, n, p, seeds.len()).hash(&mut key);
                            (Arc::as_ptr(&part.mesh) as usize).hash(&mut key);
                            for v in part.world.cols.iter().flatten() {
                                v.to_bits().hash(&mut key);
                            }
                            let made = tiles.get(key.finish(), || {
                                let placed = Arc::new(placed(&part.mesh, &part.world)?);
                                let all: Vec<Sown> = all.iter().filter(mine).copied().collect();
                                let shape = |_: &Sown| Some(Arc::clone(&placed));
                                let mesh = together(&all, middle, 1.0, false, shape)?;
                                Some((Arc::new(mesh), Some(Arc::clone(&part.mesh))))
                            });
                            out.extend(made.map(|made| object(&made.0, skin, part.material)));
                        }
                    }
                }
            }
            if out.len() >= room {
                out.truncate(room);
                return out;
            }
        }
    }
    out
}

/// Where a plant stands, as a transform.
fn stand(plant: &Sown) -> Mat4 {
    let [x, y, z] = sides(plant);
    let col = |v: Vec3, w: f32| [v.x, v.y, v.z, w];
    Mat4 {
        cols: [col(x, 0.0), col(y, 0.0), col(z, 0.0), col(plant.at, 1.0)],
    }
}

/// `mesh` moved as `world` says.
fn placed(mesh: &Mesh, world: &Mat4) -> Option<Mesh> {
    let back = world.inverse()?;
    // The inverse transpose turns the ways it faces.
    let [x, y, z, _] = back.cols.map(|[x, y, z, _]| Vec3::new(x, y, z));
    let places = mesh.positions().iter().map(|p| world.transform_point(*p));
    let normals = mesh.normals().iter().map(|n| {
        let n = Vec3::new(x.dot(*n), y.dot(*n), z.dot(*n));
        n.normalized().unwrap_or(Vec3::Y)
    });
    let moved = Mesh::new(places.collect(), normals.collect(), mesh.indices().to_vec()).ok()?;
    if mesh.uvs().is_empty() {
        return Some(moved);
    }
    moved.with_uvs(mesh.uvs().to_vec()).ok()
}

/// Grows in `scene` the plants of `fields` that are near enough to be seen.
pub(crate) fn grow(
    tree: &SceneTree,
    models: &Models,
    fields: &[Field],
    seen: &Seen<'_>,
    scene: &mut Scene3d,
) {
    for field in fields {
        let room = MAX_OBJECTS.saturating_sub(scene.objects.len());
        if room == 0 {
            return;
        }
        let mut new = objects(tree, field, models, seen, room);
        let h = field.node;
        coat::wear(tree, h, models, &mut new);
        fade(tree, h, &mut new);
        let showing = showing(tree, h);
        let told = matches!(tree.property(h, "cast_shadow"), Some(Variant::Int(3)));
        for object in &mut new {
            let casts = object.showing.casts;
            object.showing = showing;
            // Grass is too thin and too much of it to throw shadows worth their price.
            if casts == Casts::Off && !told {
                object.showing.casts = Casts::Off;
            }
        }
        scene.objects.append(&mut new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_scene3d, prepare, Orbit};

    /// A flat terrain of 64 m with a scatter over it, and a camera 2 m over its middle.
    fn meadow(set: &[(&str, Variant)]) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let root = t.root();
        let eye = t.add_child(root, "Eye", "Camera3D").unwrap();
        let up = Variant::Vec3(Vec3::new(0.0, 2.0, 0.0));
        t.set_property(eye, "position", up).unwrap();
        let ground = t.add_child(root, "Ground", orbe_land::KIND).unwrap();
        t.set_property(ground, "side", Variant::Float(64.0))
            .unwrap();
        let h = t.add_child(ground, "Plants", orbe_land::SCATTER).unwrap();
        t.set_property(h, "clumps", Variant::Float(0.0)).unwrap();
        for (key, v) in set {
            t.set_property(h, key, v.clone()).unwrap();
        }
        (t, h)
    }

    fn grown(t: &SceneTree, h: Handle<Node>) -> Vec<Object> {
        let scene = prepare(t, &Orbit::default(), false);
        let all = scene.objects.into_iter();
        all.filter(|o| o.source == Some(h)).collect()
    }

    fn corners(objects: &[Object]) -> usize {
        objects.iter().map(|o| o.mesh.positions().len()).sum()
    }

    #[test]
    fn grass_is_drawn_in_a_few_goes_and_only_near_the_camera() {
        let (mut t, h) = meadow(&[("distance", Variant::Float(20.0))]);
        let near = grown(&t, h);
        assert!(!near.is_empty() && near.len() < 120, "{}", near.len());
        assert!(near.iter().all(|o| o.showing.casts == Casts::Off));
        for o in &near {
            for c in o.box_corners() {
                assert!(c.x.abs() < 31.0 && c.z.abs() < 31.0 && c.y.abs() < 2.0);
            }
        }
        t.set_property(h, "distance", Variant::Float(45.0)).unwrap();
        assert!(corners(&grown(&t, h)) > corners(&near));
        // Nothing is made again for a second look.
        let (a, b) = (grown(&t, h), grown(&t, h));
        assert!(a.iter().zip(&b).all(|(a, b)| Arc::ptr_eq(&a.mesh, &b.mesh)));
        // It is not part of what does not depend on a camera.
        assert!(build_scene3d(&t)
            .objects
            .iter()
            .all(|o| o.source != Some(h)));
        t.set_property(h, "visible", Variant::Bool(false)).unwrap();
        assert!(grown(&t, h).is_empty());
    }

    #[test]
    fn what_is_far_is_simpler_and_sinks() {
        let (t, h) = meadow(&[
            ("plant", Variant::Int(3)),
            ("density", Variant::Float(4.0)),
            ("distance", Variant::Float(30.0)),
        ]);
        let all = grown(&t, h);
        assert!(all
            .iter()
            .all(|o| o.showing.casts == Casts::On && o.skin.passing));
        let left = |o: &Object| {
            let coat = o.skin.coat.as_ref().unwrap();
            let at = coat.paint.params().iter().position(|p| p.name == "left");
            coat.values.all()[at.unwrap()][0]
        };
        assert!(all.iter().any(|o| left(o) == 1.0));
        let (t, h) = meadow(&[("distance", Variant::Float(30.0))]);
        assert!(grown(&t, h).iter().any(|o| left(o) < 1.0));
    }

    #[test]
    fn meshes_under_it_are_sown_instead_and_not_drawn_by_themselves() {
        let (mut t, h) = meadow(&[("density", Variant::Float(10.0))]);
        let post = t.add_child(h, "Post", "MeshInstance3D").unwrap();
        t.set_property(post, "mesh", Variant::from("cube")).unwrap();
        let wide = grown(&t, h);
        let sown: usize = corners(&wide);
        assert!(sown >= 24 * 20, "{sown}");
        assert!(grown(&t, post).is_empty());
        // A rich one is drawn one by one.
        t.set_property(post, "mesh", Variant::from("sphere"))
            .unwrap();
        let many = grown(&t, h);
        assert!(corners(&wide) / 24 == many.len(), "{}", many.len());
        assert!(many.iter().all(|o| Arc::ptr_eq(&o.mesh, &many[0].mesh)));
        // Those put together stand where those drawn one by one do.
        let (low, high) = many[0].mesh.bounds();
        let middle = many[0].world.transform_point((low + high) * 0.5);
        t.set_property(post, "mesh", Variant::from("cube")).unwrap();
        let there = wide.iter().any(|o| {
            o.mesh.positions().chunks(24).any(|one| {
                let sum = one.iter().fold(Vec3::ZERO, |a, p| a + *p);
                let at = o.world.transform_point(sum * (1.0 / one.len() as f32));
                (at - middle).length() < 0.01
            })
        });
        assert!(there);
    }

    #[test]
    fn a_scatter_without_ground_under_it_draws_nothing() {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let h = t.add_child(t.root(), "Plants", orbe_land::SCATTER).unwrap();
        assert!(grown(&t, h).is_empty());
        assert!(!is_windy(&t, h));
        let (mut t, h) = meadow(&[]);
        assert!(is_windy(&t, h));
        t.set_property(h, "wind", Variant::Float(0.0)).unwrap();
        assert!(!is_windy(&t, h));
    }
}
