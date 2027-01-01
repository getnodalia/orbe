// SPDX-License-Identifier: MIT
//! Terrains (`Terrain3D`): the ground [`orbe_land`] keeps, in squares of triangles that are only
//! made again when they change, with the paint that mixes its layers over it.

use crate::kept::Kept;
use crate::mesh::Mesh;
use crate::model::{Model3d, Models, Skin};
use crate::scene::{color, float, named, Camera3d, Material, Object, Scene3d, Showing};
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
/// How many cells may go together where that is not seen.
const COARSER: [usize; 4] = [2, 4, 8, 16];
/// The dots of a picture from top to bottom that a terrain is made to look right in.
const DOTS: f32 = 1000.0;
/// How much the way the ground faces may turn without anyone seeing it in its light.
const TURNED: f32 = 0.03;
/// How many dots a cell may take where its ground is rough.
const SMALL: f32 = 8.0;
/// Most points of all the squares that are kept, those of a few of the finest terrains; and most
/// pictures of layers and terrains.
const MOST_POINTS: usize = 2_000_000;
const MOST_ROUGH: usize = 4096;
const MOST_PICTURES: usize = 8;
const MOST_LANDS: usize = 8;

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

static SQUARES: Mutex<Kept<Mesh>> =
    Mutex::new(Kept::new(|mesh| mesh.positions().len(), MOST_POINTS));
static ROUGH: Mutex<Kept<Rough>> = Mutex::new(Kept::new(|_| 1, MOST_ROUGH));
static PICTURES: Mutex<Kept<Texture>> = Mutex::new(Kept::new(|_| 1, MOST_PICTURES));

/// What goes with `key` in `all`, made with `make` unless it was before.
fn known<T>(all: &Mutex<Kept<T>>, key: u64, make: impl FnOnce() -> Option<T>) -> Option<Arc<T>> {
    let mut all = all.lock().unwrap_or_else(PoisonError::into_inner);
    all.get(key, make)
}

/// Numbers that change when a square or the layers of a terrain do.
struct Prints {
    squares: Vec<u64>,
    layers: u64,
}

/// The [`Prints`] of `land`, for cells of `step` metres.
fn prints(land: &Arc<Land>, step: f32) -> Arc<Prints> {
    type Known = Vec<(Arc<Land>, u32, Arc<Prints>)>;
    static KNOWN: Mutex<Known> = Mutex::new(Vec::new());
    let mut all = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let same =
        |(l, s, _): &&(Arc<Land>, u32, Arc<Prints>)| Arc::ptr_eq(l, land) && *s == step.to_bits();
    if let Some((_, _, found)) = all.iter().find(same) {
        return Arc::clone(found);
    }
    let squares = starts(land).map(|(x0, z0)| {
        let mut hasher = DefaultHasher::new();
        (land.cells(), step.to_bits(), x0, z0).hash(&mut hasher);
        // The points around it say how its edges face the light.
        for z in z0 as isize - 1..=(z0 + SQUARE) as isize + 1 {
            for x in x0 as isize - 1..=(x0 + SQUARE) as isize + 1 {
                land.point(x, z).to_bits().hash(&mut hasher);
            }
        }
        if land.has_holes() {
            for z in z0..=z0 + SQUARE {
                for x in x0..=x0 + SQUARE {
                    land.open(x, z).to_bits().hash(&mut hasher);
                }
            }
        }
        hasher.finish()
    });
    let mut hasher = DefaultHasher::new();
    (land.cells(), land.layers()).hash(&mut hasher);
    let made = Arc::new(Prints {
        squares: squares.collect(),
        layers: hasher.finish(),
    });
    if all.len() >= MOST_LANDS {
        all.remove(0);
    }
    all.push((Arc::clone(land), step.to_bits(), Arc::clone(&made)));
    made
}

/// The first cell of each square of `land`, a row along x after another along z.
fn starts(land: &Land) -> impl Iterator<Item = (usize, usize)> {
    let cells = land.cells();
    let firsts = move || (0..cells).step_by(SQUARE);
    firsts().flat_map(move |z| firsts().map(move |x| (x, z)))
}

/// A square of a terrain that is drawn on its own.
struct Square<'a> {
    land: &'a Land,
    /// How long a cell is, in metres.
    step: f32,
    /// Its first cell.
    x0: usize,
    z0: usize,
    /// What it is known by.
    print: u64,
}

/// How many cells go together in a square, and in those to its left, its right, before it and
/// behind it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Coarse {
    own: usize,
    around: [usize; 4],
}

impl Coarse {
    /// Every cell by itself.
    const FINE: Coarse = Coarse {
        own: 1,
        around: [1; 4],
    };
}

/// The point among those `coarse` steps apart that is nearest to `at`, along a side of a square:
/// the one towards its nearer end when two are, so no triangle of a corner stands upright.
fn nearest(at: usize, coarse: usize) -> usize {
    let half = if at * 2 > SQUARE {
        coarse / 2
    } else {
        (coarse - 1) / 2
    };
    (at + half) / coarse * coarse
}

impl Square<'_> {
    /// The cells it has along x and along z: fewer at the end of a terrain of an odd size.
    fn size(&self) -> (usize, usize) {
        let left = |from: usize| (self.land.cells() - from).min(SQUARE);
        (left(self.x0), left(self.z0))
    }

    /// The place of a point, in cells from its first.
    fn place(&self, x: usize, z: usize) -> Vec3 {
        let half = self.land.cells() as f32 * self.step * 0.5;
        let (x, z) = (self.x0 + x, self.z0 + z);
        Vec3::new(
            x as f32 * self.step - half,
            self.land.point(x as isize, z as isize),
            z as f32 * self.step - half,
        )
    }

    fn normal(&self, x: usize, z: usize) -> Vec3 {
        self.land.normal(self.x0 + x, self.z0 + z, self.step)
    }

    /// Whether there is a hole in it or on its edge. Then none of its cells go together, nor those
    /// of the square beyond that edge, so the hole keeps its shape.
    fn holed(&self) -> bool {
        let all = |from: usize| from..=from + SQUARE;
        self.land.has_holes()
            && all(self.z0).any(|z| all(self.x0).any(|x| self.land.open(x, z) >= 0.5))
    }

    /// Its triangles. The points of an edge go to those the coarser square beyond it has, so there
    /// is never a gap between the two.
    fn mesh(&self, coarse: Coarse) -> Option<Arc<Mesh>> {
        let own = coarse.own;
        let coarse = Coarse {
            own,
            around: coarse.around.map(|other| other.max(own)),
        };
        let mut hasher = DefaultHasher::new();
        (self.print, coarse).hash(&mut hasher);
        known(&SQUARES, hasher.finish(), || {
            let (wide, long) = self.size();
            let [left, right, before, behind] = coarse.around;
            let (across, down) = (wide / own + 1, long / own + 1);
            let points = across * down;
            let (mut places, mut normals) =
                (Vec::with_capacity(points), Vec::with_capacity(points));
            let mut uvs = Vec::with_capacity(points);
            let mut open = Vec::new();
            let holed = self.holed();
            let uv = |v: usize| (v as f32 + 0.5) / (self.land.cells() + 1) as f32;
            for z in (0..=long).step_by(own) {
                for x in (0..=wide).step_by(own) {
                    let z = match x {
                        0 => nearest(z, left),
                        x if x == wide => nearest(z, right),
                        _ => z,
                    };
                    let x = match z {
                        0 => nearest(x, before),
                        z if z == long => nearest(x, behind),
                        _ => x,
                    };
                    places.push(self.place(x, z));
                    normals.push(self.normal(x, z));
                    uvs.push([uv(self.x0 + x), uv(self.z0 + z)]);
                    if holed {
                        open.push(self.land.open(self.x0 + x, self.z0 + z));
                    }
                }
            }
            let mut triangles = Vec::with_capacity((across - 1) * (down - 1) * 2);
            let at = |i: usize| places.get(i).copied();
            for z in 0..down - 1 {
                for x in 0..across - 1 {
                    let a = z * across + x;
                    let (b, c) = (a + 1, a + across);
                    for [a, b, c] in [[a, c, b], [b, c, c + 1]] {
                        // Those with two corners in one place are nothing.
                        if at(a) != at(b) && at(b) != at(c) && at(c) != at(a) {
                            triangles.push([a, b, c]);
                        }
                    }
                }
            }
            if holed {
                let mut points = Points {
                    places,
                    normals,
                    uvs,
                };
                triangles = points.cut(&open, triangles);
                (places, normals, uvs) = (points.places, points.normals, points.uvs);
            }
            let corners = triangles.into_iter().flatten().map(|i| i as u32).collect();
            Mesh::new(places, normals, corners)
                .and_then(|m| m.with_uvs(uvs))
                .ok()
        })
    }

    /// How much is lost when its cells go together.
    fn rough(&self) -> Option<Arc<Rough>> {
        known(&ROUGH, self.print, || {
            let (wide, long) = self.size();
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            let mut lost = [(0.0_f32, 0.0_f32); COARSER.len()];
            for z in 0..=long {
                for x in 0..=wide {
                    let (place, normal) = (self.place(x, z), self.normal(x, z));
                    (low, high) = (low.min(place.y), high.max(place.y));
                    for (own, lost) in COARSER.into_iter().zip(&mut lost) {
                        let (y, faces) = self.without(x, z, own);
                        lost.0 += (place.y - y) * (place.y - y);
                        lost.1 += (normal - faces).dot(normal - faces);
                    }
                }
            }
            let many = ((wide + 1) * (long + 1)) as f32;
            let lost = lost.map(|(deep, turned)| ((deep / many).sqrt(), (turned / many).sqrt()));
            Some(Rough { low, high, lost })
        })
    }

    /// The height and the way a point faces when only one of each `own` is there.
    fn without(&self, x: usize, z: usize, own: usize) -> (f32, Vec3) {
        let (wide, long) = self.size();
        let first = |v: usize, most: usize| (v / own * own).min(most.saturating_sub(own));
        let (x0, z0) = (first(x, wide), first(z, long));
        let (fx, fz) = ((x - x0) as f32 / own as f32, (z - z0) as f32 / own as f32);
        let at = |x: usize, z: usize| (self.place(x, z).y, self.normal(x, z));
        let (b, c) = (at(x0 + own, z0), at(x0, z0 + own));
        // The corner that is alone, and how far it is from the other two.
        let ((y, n), [(by, bn), (cy, cn)], fx, fz) = if fx + fz <= 1.0 {
            (at(x0, z0), [b, c], fx, fz)
        } else {
            (at(x0 + own, z0 + own), [c, b], 1.0 - fx, 1.0 - fz)
        };
        (
            y + (by - y) * fx + (cy - y) * fz,
            n + (bn - n) * fx + (cn - n) * fz,
        )
    }
}

/// The points of a square that is being cut.
struct Points {
    places: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<[f32; 2]>,
}

impl Points {
    /// What is left of `triangles` when each point is as open as `open` says, with new points
    /// where the edges of the holes cross them.
    fn cut(&mut self, open: &[f32], triangles: Vec<[usize; 3]>) -> Vec<[usize; 3]> {
        let mut out = Vec::with_capacity(triangles.len());
        for corners in triangles {
            let shares = corners.map(|i| open.get(i).copied().unwrap_or(0.0));
            let left = orbe_land::left(shares);
            let left: Vec<usize> = left.iter().filter_map(|c| self.add(corners, *c)).collect();
            out.extend(orbe_land::fan(&left));
        }
        out
    }

    /// The point that has `shares` of each of these three: one of them, or a new one.
    fn add(&mut self, corners: [usize; 3], shares: [f32; 3]) -> Option<usize> {
        let whole = corners.iter().zip(shares).find(|(_, share)| *share == 1.0);
        if let Some((i, _)) = whole {
            return Some(*i);
        }
        let (mut place, mut normal, mut uv) = (Vec3::ZERO, Vec3::ZERO, [0.0; 2]);
        for (i, share) in corners.into_iter().zip(shares) {
            place = place + *self.places.get(i)? * share;
            normal = normal + *self.normals.get(i)? * share;
            for (to, v) in uv.iter_mut().zip(self.uvs.get(i)?) {
                *to += v * share;
            }
        }
        self.places.push(place);
        self.normals.push(normal.normalized().unwrap_or(Vec3::Y));
        self.uvs.push(uv);
        Some(self.places.len() - 1)
    }
}

/// How much a square loses for each of [`COARSER`], in the middle of its points: how far its ground
/// goes, in metres, and how much the way it faces turns.
struct Rough {
    low: f32,
    high: f32,
    lost: [(f32, f32); COARSER.len()],
}

/// Draws the terrains of `scene` with fewer triangles where no one could tell from its camera.
pub(crate) fn thin(tree: &SceneTree, scene: &mut Scene3d) {
    let Some(camera) = scene.camera else { return };
    for drawn in scene.objects.chunk_by_mut(|a, b| a.source == b.source) {
        let Some(h) = drawn.first().and_then(|o| o.source) else {
            continue;
        };
        if tree.node(h).is_some_and(|n| n.kind() == KIND) {
            thin_one(tree, h, &camera, drawn);
        }
    }
}

fn thin_one(tree: &SceneTree, h: Handle<Node>, camera: &Camera3d, drawn: &mut [Object]) {
    let Some(world) = drawn.first().map(|o| o.world) else {
        return;
    };
    let Some(back) = world.inverse() else { return };
    let land = orbe_land::of(tree, h);
    let across = land.cells() / SQUARE;
    // Those of another size have no whole squares to put together.
    if across * SQUARE != land.cells() || drawn.len() != across * across {
        return;
    }
    let step = orbe_land::side(tree, h) / land.cells() as f32;
    let prints = prints(&land, step);
    let eye = back.transform_point(camera.stand());
    // How many metres of ground a dot of the picture covers, `away` metres from it.
    let dot = |away: f32| match camera.tall {
        Some(tall) => back.transform_vector(Vec3::Y * tall).length() / DOTS,
        None => away * camera.fov_y / DOTS,
    };
    let squares: Vec<Square> = starts(&land)
        .zip(&prints.squares)
        .map(|((x0, z0), print)| Square {
            land: &land,
            step,
            x0,
            z0,
            print: *print,
        })
        .collect();
    let chosen: Vec<usize> = squares
        .iter()
        .map(|square| {
            if square.holed() {
                return 1;
            }
            let Some(rough) = square.rough() else {
                return 1;
            };
            let (a, b) = (square.place(0, 0), square.place(SQUARE, SQUARE));
            let out = |v: f32, low: f32, high: f32| (low - v).max(v - high).max(0.0);
            let away = Vec3::new(
                out(eye.x, a.x, b.x),
                out(eye.y, rough.low, rough.high),
                out(eye.z, a.z, b.z),
            );
            let dot = dot(away.length());
            let fits = |(own, (deep, turned)): &(usize, (f32, f32))| {
                let small = *own as f32 * step <= dot * SMALL && *deep <= dot * 2.0;
                small || (*turned <= TURNED && *deep <= dot)
            };
            let all = COARSER.into_iter().zip(rough.lost);
            all.take_while(fits).last().map_or(1, |(own, _)| own)
        })
        .collect();
    for (i, (object, square)) in drawn.iter_mut().zip(&squares).enumerate() {
        let (x, z) = (i % across, i / across);
        let at = |there: bool, i: usize| match there {
            true => chosen.get(i).copied().unwrap_or(1),
            false => 1,
        };
        let coarse = Coarse {
            own: at(true, i),
            around: [
                at(x > 0, i.wrapping_sub(1)),
                at(x + 1 < across, i + 1),
                at(z > 0, i.wrapping_sub(across)),
                at(z + 1 < across, i + across),
            ],
        };
        if let Some(mesh) = square.mesh(coarse) {
            object.mesh = mesh;
        }
    }
}

/// How much there is of each layer, as a picture with a dot for each point.
fn layers(land: &Land, print: u64) -> Option<Arc<Texture>> {
    known(&PICTURES, print, || {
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
        reach: 0.0,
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
    let land = orbe_land::of(tree, h);
    let step = orbe_land::side(tree, h) / land.cells() as f32;
    let prints = prints(&land, step);
    let skin = Skin {
        texture: layers(&land, prints.layers),
        coat: ground(tree, h, models),
        ..Skin::default()
    };
    starts(&land)
        .zip(&prints.squares)
        .filter_map(|((x0, z0), print)| {
            let square = Square {
                land: &land,
                step,
                x0,
                z0,
                print: *print,
            };
            square.mesh(Coarse::FINE)
        })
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
    land.triangles((0, 0), land.cells(), side)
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

    /// The triangles of `drawn`, each with the points of its corners.
    fn corners(drawn: &[Object]) -> Vec<[Vec3; 3]> {
        let each = drawn.iter().flat_map(|o| {
            let at = o.mesh.positions();
            let all = o.mesh.indices().as_chunks::<3>().0;
            all.iter().map(|t| t.map(|i| at[i as usize]))
        });
        each.collect()
    }

    #[test]
    fn far_ground_has_fewer_triangles_and_no_gaps() {
        let (mut t, h) = scene(Some(Land::made(
            Form::Mountains,
            256,
            1024.0,
            200.0,
            1.0,
            4,
        )));
        t.set_property(h, "side", Variant::Float(1024.0)).unwrap();
        t.set_property(h, "detail", Variant::Int(256)).unwrap();
        let root = t.root();
        let eye = t.add_child(root, "Eye", "Camera3D").unwrap();
        let mut counts = Vec::new();
        for away in [0.0, 700.0, 4000.0, 60_000.0] {
            let place = Vec3::new(-400.0, 220.0, 400.0 + away);
            t.set_property(eye, "position", Variant::Vec3(place))
                .unwrap();
            let drawn = crate::prepare(&t, &crate::Orbit::default(), false).objects;
            assert_eq!(drawn.len(), 64);
            let all = corners(&drawn);
            counts.push(all.len());
            // It covers all of its ground once, and always faces up.
            let mut covered = 0.0;
            let mut edges = std::collections::HashMap::new();
            for [a, b, c] in &all {
                let up = (*b - *a).cross(*c - *a).y;
                assert!(up > 0.0, "{away} {a:?} {b:?} {c:?}");
                covered += f64::from(up) * 0.5;
                for (from, to) in [(a, b), (b, c), (c, a)] {
                    let key = |p: &Vec3| [p.x, p.y, p.z].map(f32::to_bits);
                    *edges.entry((key(from), key(to))).or_insert(0) += 1;
                }
            }
            assert!((covered - 1024.0 * 1024.0).abs() < 1.0, "{covered}");
            // Each side of a triangle is that of another, but those at the end of the terrain.
            for ((from, to), many) in &edges {
                let ends = |i: usize| {
                    let [a, b] = [from[i], to[i]].map(f32::from_bits);
                    a == b && a.abs() == 512.0
                };
                assert_eq!(*many, 1);
                assert!(edges.contains_key(&(*to, *from)) || ends(0) || ends(2));
            }
        }
        assert!(counts.windows(2).all(|w| w[0] > w[1]), "{counts:?}");
        assert!(counts[0] < 256 * 256 * 2 && counts[3] < 2000, "{counts:?}");
    }

    #[test]
    fn a_hole_keeps_its_shape_from_near_and_far() {
        let mut land = Land::made(Form::Hills, 128, 128.0, 20.0, 1.0, 3);
        // One in the middle of a square, and one on the corner of four.
        let holes = [Vec3::new(17.0, 0.0, 15.0), Vec3::ZERO];
        for at in holes {
            let (radius, tool) = (5.0, Tool::Open);
            land.brush(&Stroke { at, radius, tool }, 128.0);
        }
        let (mut t, h) = scene(Some(land));
        let root = t.root();
        let eye = t.add_child(root, "Eye", "Camera3D").unwrap();
        let gone = 2.0 * std::f32::consts::PI * 25.0;
        for away in [0.0, 300.0, 9000.0] {
            let place = Variant::Vec3(Vec3::new(0.0, 60.0, away));
            t.set_property(eye, "position", place).unwrap();
            let drawn = crate::prepare(&t, &crate::Orbit::default(), false).objects;
            let mut covered = 0.0;
            for [a, b, c] in corners(&drawn) {
                covered += (b - a).cross(c - a).y * 0.5;
                let middle = (a + b + c) * (1.0 / 3.0);
                for at in holes {
                    let far = (middle.x - at.x).hypot(middle.z - at.z);
                    assert!(far > 4.9, "{away} {middle:?}");
                }
            }
            let missing = 128.0 * 128.0 - covered;
            assert!((missing / gone - 1.0).abs() < 0.03, "{missing} {gone}");
        }
        // The same is left for what walks over it.
        let walked: f32 = triangles(&t, h)
            .iter()
            .map(|[a, b, c]| (*b - *a).cross(*c - *a).y * 0.5)
            .sum();
        assert!((128.0 * 128.0 - walked - gone).abs() < 4.0, "{walked}");
    }

    #[test]
    fn what_is_seen_up_close_keeps_its_points() {
        let (mut t, _) = scene(Some(Land::made(Form::Mountains, 128, 128.0, 40.0, 1.0, 4)));
        let root = t.root();
        let eye = t.add_child(root, "Eye", "Camera3D").unwrap();
        let place = Variant::Vec3(Vec3::new(-50.0, 30.0, -50.0));
        t.set_property(eye, "position", place).unwrap();
        let drawn = crate::prepare(&t, &crate::Orbit::default(), false).objects;
        assert_eq!(drawn[0].mesh.indices().len(), SQUARE * SQUARE * 6);
        // Flat ground needs no more than a few, however near.
        let (mut t, _) = scene(None);
        let root = t.root();
        t.add_child(root, "Eye", "Camera3D").unwrap();
        let drawn = crate::prepare(&t, &crate::Orbit::default(), false).objects;
        assert_eq!(corners(&drawn).len(), 16 * 2 * 2 * 2);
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
