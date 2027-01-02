// SPDX-License-Identifier: MIT
//! Water (`Water3D`): squares of triangles that are finer near the camera, moved by the waves of
//! [`orbe_land::Water`] and painted with what is under them.

use crate::environment::{Environment, Fog};
use crate::light::LightKind;
use crate::mesh::Mesh;
use crate::model::{Blend, Skin};
use crate::scene::{is_on, string_of, Camera3d, Casts, Material, Object, Scene3d, Showing};
use orbe_collision::space::world_transform;
use orbe_core::Handle;
use orbe_land::{Splash, Water, WATER, WAVES};
use orbe_math::{Color, Mat4, Vec3};
use orbe_paint::{Paint, Values};
use orbe_render::Coat;
use orbe_scene::{Node, SceneTree};
use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

const PAINT: &str = include_str!("water.paint");

/// Cells along each side of a square that is drawn on its own.
const CELLS: usize = 16;
/// A square is made of four smaller ones while it is nearer than so many times its side.
const NEAR: f32 = 2.5;
/// How many of the smallest cells there are along the longest wave.
const FINEST: f32 = 40.0;
/// Most squares along the longer side before any is split.
const LONGEST: f32 = 256.0;
/// Most squares of a stretch of water.
const MOST: usize = 4096;
/// How much light goes through water that gets darker as it is looked through: what is left of it
/// after the distance that can be seen.
const LEFT: f32 = 2.2;

/// A square of still water, in the space of its node: its middle and how long its sides are.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Square {
    x: f32,
    z: f32,
    wide: f32,
    long: f32,
    /// How many times it was split, and which one along x and along z it is of those as large.
    level: u8,
    at: (i32, i32),
}

impl Square {
    /// How far `eye` is from it, when its node makes things `scale` times as large.
    fn away(&self, eye: Vec3, scale: Vec3) -> f32 {
        let out = |v: f32, middle: f32, side: f32| ((v - middle).abs() - side * 0.5).max(0.0);
        Vec3::new(
            out(eye.x, self.x, self.wide) * scale.x,
            eye.y * scale.y,
            out(eye.z, self.z, self.long) * scale.z,
        )
        .length()
    }

    fn side(&self, scale: Vec3) -> f32 {
        (self.wide * scale.x).max(self.long * scale.z)
    }

    /// What lays a square of one metre there.
    fn place(&self) -> Mat4 {
        Mat4::from_translation(Vec3::new(self.x, 0.0, self.z))
            * Mat4::from_scale(Vec3::new(self.wide, 1.0, self.long))
    }

    fn split(&self) -> [Square; 4] {
        let (wide, long) = (self.wide * 0.5, self.long * 0.5);
        [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)].map(|(x, z)| Square {
            x: self.x + x * wide,
            z: self.z + z * long,
            wide,
            long,
            level: self.level + 1,
            at: (
                self.at.0 * 2 + i32::from(x > 0.0),
                self.at.1 * 2 + i32::from(z > 0.0),
            ),
        })
    }
}

/// The squares `water` is laid out in before any is split, as square as its sides allow.
fn whole(water: &Water) -> Vec<Square> {
    let (x, z) = (water.size.x, water.size.y);
    let short = x.min(z).max(x.max(z) / LONGEST);
    let many = |side: f32| (side / short).round().clamp(1.0, LONGEST);
    let (across, down) = (many(x), many(z));
    let (wide, long) = (x / across, z / down);
    let middle = |i: usize, side: f32, all: f32| (i as f32 + 0.5) * side - all * 0.5;
    (0..down as usize)
        .flat_map(|j| (0..across as usize).map(move |i| (i, j)))
        .map(|(i, j)| Square {
            x: middle(i, wide, x),
            z: middle(j, long, z),
            wide,
            long,
            level: 0,
            at: (i as i32, j as i32),
        })
        .collect()
}

/// How long the sides of the node's own space are in the world.
fn scale_of(world: &Mat4) -> Vec3 {
    let long = |v| world.transform_vector(v).length();
    Vec3::new(long(Vec3::X), long(Vec3::Y), long(Vec3::Z))
}

/// The squares of `water` as they are to be seen from `camera`.
fn squares(water: &Water, world: &Mat4, camera: &Camera3d) -> Option<Vec<Square>> {
    let scale = scale_of(world);
    let mut done = whole(water);
    if water.height <= 0.0 {
        return Some(done);
    }
    let eye = world.inverse()?.transform_point(camera.stand());
    let least = water.length / FINEST * CELLS as f32;
    // Without perspective every place is as near as any other.
    let even = camera
        .tall
        .map(|tall| (tall * 0.25).max(least))
        .unwrap_or_default();
    let wants = |s: &Square| {
        let side = s.side(scale);
        let near = match camera.tall {
            Some(_) => side > even,
            None => s.away(eye, scale) < side * NEAR,
        };
        side > least && near
    };
    let mut open = std::mem::take(&mut done);
    while !open.is_empty() {
        let (split, stay): (Vec<Square>, Vec<Square>) = open.iter().copied().partition(wants);
        done.extend(stay);
        if done.len() + split.len() * 4 > MOST {
            done.extend(split);
            break;
        }
        open = split.iter().flat_map(Square::split).collect();
    }
    Some(done)
}

/// A square of one metre around its middle whose edges have half the points where the square
/// beyond them does: to its left, to its right, before it and behind it.
fn shape(coarse: [bool; 4]) -> Option<Arc<Mesh>> {
    static SHAPES: OnceLock<Vec<Option<Arc<Mesh>>>> = OnceLock::new();
    let all = SHAPES.get_or_init(|| {
        (0..16)
            .map(|bits| lattice([1, 2, 4, 8].map(|b| bits & b != 0)).map(Arc::new))
            .collect()
    });
    let at = coarse.iter().rev().fold(0, |n, c| n * 2 + usize::from(*c));
    all.get(at)?.clone()
}

fn lattice([left, right, before, behind]: [bool; 4]) -> Option<Mesh> {
    let points = CELLS + 1;
    // The points that are not there go to the one nearer to the end of the edge.
    let even = |at: usize| {
        if at * 2 > CELLS {
            at.div_ceil(2) * 2
        } else {
            at / 2 * 2
        }
    };
    let mut places = Vec::with_capacity(points * points);
    for z in 0..points {
        for x in 0..points {
            let edge = (x == 0 && left) || (x == CELLS && right);
            let end = (z == 0 && before) || (z == CELLS && behind);
            let (x, z) = (
                if end { even(x) } else { x },
                if edge { even(z) } else { z },
            );
            let at = |v: usize| v as f32 / CELLS as f32 - 0.5;
            places.push(Vec3::new(at(x), 0.0, at(z)));
        }
    }
    let uvs = places.iter().map(|p| [p.x + 0.5, p.z + 0.5]).collect();
    let mut corners = Vec::with_capacity(CELLS * CELLS * 6);
    let at = |i: usize| places.get(i).copied();
    for z in 0..CELLS {
        for x in 0..CELLS {
            let a = z * points + x;
            let (b, c) = (a + 1, a + points);
            for [a, b, c] in [[a, c, b], [b, c, c + 1]] {
                // Those with two corners in one place are nothing.
                if at(a) != at(b) && at(b) != at(c) && at(c) != at(a) {
                    corners.extend([a as u32, b as u32, c as u32]);
                }
            }
        }
    }
    let normals = vec![Vec3::Y; places.len()];
    Mesh::new(places, normals, corners)
        .and_then(|m| m.with_uvs(uvs))
        .ok()
}

/// Which sides of each of `squares` touch a larger one.
fn beside(squares: &[Square]) -> Vec<[bool; 4]> {
    let all: HashSet<(u8, i32, i32)> = squares.iter().map(|s| (s.level, s.at.0, s.at.1)).collect();
    let larger = |s: &Square, x: i32, z: i32| {
        let level = s.level.checked_sub(1);
        level.is_some_and(|l| all.contains(&(l, (s.at.0 + x) >> 1, (s.at.1 + z) >> 1)))
    };
    squares
        .iter()
        .map(|s| [(-1, 0), (1, 0), (0, -1), (0, 1)].map(|(x, z)| larger(s, x, z)))
        .collect()
}

/// What `h` says of its water, and where it takes things in the world.
fn of(tree: &SceneTree, h: Handle<Node>, world: &Mat4) -> (Water, Vec3) {
    let water = Water::of(tree, h);
    let flow = world.transform_vector(water.flow);
    (water, flow)
}

/// The paint of its surface.
fn coat(water: &Water, rings: &[Splash], flow: Vec3, eye: Option<Vec3>) -> Option<Arc<Coat>> {
    static OWN: OnceLock<Option<Arc<Paint>>> = OnceLock::new();
    let paint = OWN
        .get_or_init(|| Paint::parse(PAINT).ok().map(Arc::new))
        .as_ref()?;
    let waves = water.waves().carried(flow);
    let mut values = Values::of(paint);
    let half = |all: &[f32; WAVES], second: bool| {
        let mut out = [0.0; 4];
        let from = all.iter().skip(if second { 4 } else { 0 });
        out.iter_mut().zip(from).for_each(|(to, v)| *to = *v);
        out
    };
    for (names, all) in [
        (["across1", "across2"], &waves.across),
        (["along1", "along2"], &waves.along),
        (["tall1", "tall2"], &waves.tall),
        (["beat1", "beat2"], &waves.beat),
    ] {
        for (name, second) in names.into_iter().zip([false, true]) {
            values.set(paint, name, half(all, second));
        }
    }
    for (name, ring) in ["ring1", "ring2", "ring3"].into_iter().zip(rings) {
        values.set(paint, name, [ring.x, ring.z, ring.time, ring.tall]);
    }
    let look = [waves.round, water.clarity, water.bends, water.ripples];
    values.set(paint, "water", look);
    values.set(paint, "more", [water.foam, flow.x, flow.z, 0.0]);
    let eye = eye.map_or([0.0; 4], |e| [e.x, e.y, e.z, 1.0]);
    values.set(paint, "eye", eye);
    for (name, c) in ["shallow", "deep"].into_iter().zip(water.colors) {
        values.set(paint, name, [c.r, c.g, c.b, 1.0]);
    }
    Some(Arc::new(Coat {
        paint: Arc::clone(paint),
        values,
        pictures: [None, None, None, None],
        left: 1.0,
        reach: waves.reach(),
    }))
}

/// The water of the node `h` in so many squares.
fn lay(
    h: Handle<Node>,
    world: Mat4,
    squares: &[Square],
    skin: &Skin,
    like: &Showing,
) -> Vec<Object> {
    let sides = beside(squares);
    squares
        .iter()
        .zip(sides)
        .filter_map(|(s, coarse)| {
            Some(Object {
                mesh: shape(coarse)?,
                world: world * s.place(),
                material: Material {
                    albedo: Color::new(1.0, 1.0, 1.0, 1.0),
                    ..Material::default()
                },
                skin: skin.clone(),
                source: Some(h),
                facing: None,
                showing: *like,
            })
        })
        .collect()
}

/// What a water draws before it is known from where it is seen.
pub(crate) fn objects(tree: &SceneTree, h: Handle<Node>, world: Mat4, layers: u32) -> Vec<Object> {
    let (water, flow) = of(tree, h, &world);
    let skin = Skin {
        coat: coat(&water, &Splash::all(tree, h), flow, None),
        blend: Blend::Mix,
        double_sided: true,
        passing: true,
        ..Skin::default()
    };
    let showing = Showing {
        layers,
        casts: Casts::Off,
    };
    lay(h, world, &whole(&water), &skin, &showing)
}

/// Lays the waters of `scene` out again, with small squares where its camera is near.
pub(crate) fn lay_out(tree: &SceneTree, scene: &mut Scene3d) {
    let Some(camera) = scene.camera else { return };
    let is = |o: &Object| {
        let kind = o.source.and_then(|h| tree.node(h)).map(Node::kind);
        kind == Some(WATER)
    };
    if !scene.objects.iter().any(is) {
        return;
    }
    let all = std::mem::take(&mut scene.objects);
    for drawn in all.chunk_by(|a, b| a.source == b.source) {
        let again = drawn.first().filter(|o| is(o)).and_then(|first| {
            let h = first.source?;
            let water = Water::of(tree, h);
            let world = first.world * whole(&water).first()?.place().inverse()?;
            let flow = world.transform_vector(water.flow);
            let squares = squares(&water, &world, &camera)?;
            let mut skin = first.skin.clone();
            // Another paint may be over it.
            if string_of(tree, h, orbe_render::PAINT).is_none() {
                let eye = camera.tall.is_none().then(|| camera.stand());
                skin.coat = coat(&water, &Splash::all(tree, h), flow, eye);
            }
            Some(lay(h, world, &squares, &skin, &first.showing))
        });
        match again {
            Some(again) => scene.objects.extend(again),
            None => scene.objects.extend_from_slice(drawn),
        }
    }
}

/// The triangles of still water, in the space of its node.
pub(crate) fn triangles(tree: &SceneTree, h: Handle<Node>) -> Vec<[Vec3; 3]> {
    let size = Water::of(tree, h).size;
    let at = |x: f32, z: f32| Vec3::new(size.x * x, 0.0, size.y * z);
    let [a, b, c, d] = [at(-0.5, -0.5), at(0.5, -0.5), at(-0.5, 0.5), at(0.5, 0.5)];
    vec![[a, c, b], [b, c, d]]
}

/// Whether `h` and all it is in are seen.
fn is_seen(tree: &SceneTree, h: Handle<Node>) -> bool {
    let mut at = Some(h);
    while let Some(h) = at {
        let Some(node) = tree.node(h) else { break };
        if !is_on_or_unsaid(tree, h) {
            return false;
        }
        at = node.parent();
    }
    true
}

fn is_on_or_unsaid(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.property(h, "visible").is_none() || is_on(tree, h, "visible")
}

/// Fills what the camera sees with water when it is in it, at the time of the scene: everything
/// fades into its colour, and the sky is only seen from near the surface.
pub fn dive(tree: &SceneTree, scene: &mut Scene3d) {
    let Some(eye) = scene.camera.map(|c| c.stand()) else {
        return;
    };
    let all = tree.subtree(tree.root()).into_iter();
    let mut waters = all.filter(|h| tree.node(*h).is_some_and(|n| n.kind() == WATER));
    let Some((water, depth)) = waters.find_map(|h| {
        let world = world_transform(tree, h);
        let (water, flow) = of(tree, h, &world);
        let at = world.inverse()?.transform_point(eye);
        if !water.covers(at) || at.y < -water.depth || !is_seen(tree, h) {
            return None;
        }
        let waves = water.waves().carried(flow);
        // A wave goes up and down whichever way the water leans.
        let surface = world.transform_point(Vec3::new(at.x, 0.0, at.z)).y;
        let depth = surface + waves.height(eye.x, eye.z, scene.time) - eye.y;
        (depth > 0.0).then_some((water, depth))
    }) else {
        return;
    };
    let light = daylight(scene);
    let [shallow, deep] = water.colors;
    // It gets darker on the way down.
    let down = (-depth / (water.clarity * 4.0)).exp();
    let tone = |s: f32, d: f32, light: f32| (d + (s - d) * 0.5 * down) * light * (0.3 + 0.7 * down);
    let color = Color::new(
        tone(shallow.r, deep.r, light[0]),
        tone(shallow.g, deep.g, light[1]),
        tone(shallow.b, deep.b, light[2]),
        1.0,
    );
    let around: &mut Environment = &mut scene.environment;
    around.fog = Some(Fog {
        color,
        density: LEFT / water.clarity,
    });
    // What has nothing behind it is water without end.
    around.sky = None;
    around.background = Some(color);
    scene.panorama = None;
}

/// About how much light comes from above, in each colour.
fn daylight(scene: &Scene3d) -> [f32; 3] {
    let soft = match scene.environment.sky {
        Some(sky) => {
            let (share, energy) = (scene.environment.sky_light, scene.environment.sky_energy);
            let of = |sky: f32, flat: f32| flat + (sky * energy - flat) * share;
            let (top, flat) = (sky.top, scene.ambient);
            [of(top.r, flat.r), of(top.g, flat.g), of(top.b, flat.b)]
        }
        None => [scene.ambient.r, scene.ambient.g, scene.ambient.b],
    };
    let suns = scene.lights.iter().filter_map(|l| match l.kind {
        LightKind::Directional { direction } => Some((l, (-direction.y).max(0.0) * l.energy / 3.2)),
        _ => None,
    });
    suns.fold(soft, |[r, g, b], (l, e)| {
        [r + l.color.r * e, g + l.color.g * e, b + l.color.b * e]
    })
    .map(|v| (v * scene.environment.exposure).clamp(0.0, 2.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_scene3d, prepare, render3d, Orbit};
    use orbe_core::Variant;
    use orbe_math::Vec2;

    /// Water of 40 by 40 metres and a camera at `eye` that looks `down` so many radians.
    fn pool(eye: Vec3, down: f32, set: &[(&str, Variant)]) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let root = t.root();
        let w = t.add_child(root, "Water", WATER).unwrap();
        let size = Variant::Vec2(Vec2::new(40.0, 40.0));
        t.set_property(w, "size", size).unwrap();
        for (key, value) in set {
            t.set_property(w, key, value.clone()).unwrap();
        }
        let c = t.add_child(root, "Eye", "Camera3D").unwrap();
        t.set_property(c, "position", Variant::Vec3(eye)).unwrap();
        let turn = Variant::Vec3(Vec3::new(-down, 0.0, 0.0));
        t.set_property(c, "rotation", turn).unwrap();
        (t, w)
    }

    fn floor(t: &mut SceneTree, deep: f32) {
        let root = t.root();
        let m = t.add_child(root, "Floor", "MeshInstance3D").unwrap();
        for (key, value) in [
            ("mesh", Variant::from("cube")),
            ("position", Variant::Vec3(Vec3::new(0.0, -deep - 0.5, 0.0))),
            ("scale", Variant::Vec3(Vec3::new(60.0, 1.0, 60.0))),
            ("albedo", Variant::Color(Color::new(0.8, 0.8, 0.8, 1.0))),
        ] {
            t.set_property(m, key, value).unwrap();
        }
    }

    fn middle(t: &SceneTree) -> [u8; 4] {
        let mut scene = prepare(t, &Orbit::default(), false);
        dive(t, &mut scene);
        let picture = render3d(&scene, 64, 48, Color::new(0.0, 0.0, 0.0, 1.0)).unwrap();
        picture.pixel(32, 24).unwrap()
    }

    #[test]
    fn the_paint_of_the_water_is_read() {
        let paint = Paint::parse(PAINT).unwrap();
        assert!(paint.measures_behind() && paint.is_alive());
        let (t, _) = pool(Vec3::new(0.0, 3.0, 0.0), 0.5, &[]);
        let scene = build_scene3d(&t);
        let object = &scene.objects[0];
        assert!(object.skin.coat.is_some() && object.skin.see_through());
        assert!(crate::flows(&t, &crate::Models::default()));
    }

    #[test]
    fn a_ring_spreads_over_still_water_and_goes() {
        let still = [("wave_height", 0.0), ("ripples", 0.0)];
        let still = still.map(|(k, v)| (k, Variant::Float(v)));
        let (mut t, h) = pool(
            Vec3::new(0.0, 6.0, 0.0),
            std::f32::consts::FRAC_PI_2,
            &still,
        );
        floor(&mut t, 3.0);
        let seen = |t: &SceneTree, time: f32| {
            let mut scene = prepare(t, &Orbit::default(), false);
            scene.time = time;
            let black = Color::new(0.0, 0.0, 0.0, 1.0);
            let picture = render3d(&scene, 64, 64, black).unwrap();
            (0..32)
                .map(|x| i32::from(picture.pixel(x, 32).unwrap()[1]))
                .collect::<Vec<_>>()
        };
        let before = seen(&t, 0.0);
        let (x, z, time, tall) = (0.0, 0.0, 10.0, 0.3);
        Splash { x, z, time, tall }.add(&mut t, h);
        // How far from the middle the water has changed the most, which is white at first.
        let changed = |time: f32| {
            let now = seen(&t, time);
            let off = |(a, b): (&i32, &i32)| (a - b).abs();
            now.iter().zip(&before).map(off).collect::<Vec<_>>()
        };
        assert!(changed(9.5).iter().all(|d| *d == 0));
        assert!(changed(10.2)[30] > 20, "{:?}", changed(10.2));
        let edge = |all: &[i32]| all.iter().position(|d| *d > 1).map(|x| 32 - x);
        let (soon, later) = (edge(&changed(10.2)), edge(&changed(11.2)));
        assert!(soon > Some(0) && later > soon, "{soon:?} {later:?}");
        assert!(changed(15.5).iter().all(|d| *d == 0));
    }

    #[test]
    fn squares_are_small_near_and_cover_it_once() {
        let (t, h) = pool(Vec3::new(3.0, 1.7, 9.0), 0.1, &[]);
        let water = Water {
            size: Vec2::new(900.0, 300.0),
            ..Water::of(&t, h)
        };
        let camera = build_scene3d(&t).camera.unwrap();
        let all = squares(&water, &Mat4::IDENTITY, &camera).unwrap();
        let ground: f32 = all.iter().map(|s| s.wide * s.long).sum();
        assert!((ground - 270_000.0).abs() < 10.0, "{ground}");
        assert!(all.len() > 40 && all.len() < 400, "{}", all.len());
        let sides = beside(&all);
        let (mut steps, one) = (0, Vec3::new(1.0, 1.0, 1.0));
        for (s, coarse) in all.iter().zip(&sides) {
            let near = s.away(Vec3::new(3.0, 1.7, 9.0), one);
            let small = s.wide <= water.length / FINEST * CELLS as f32;
            assert!(near >= s.wide * NEAR || small);
            // None touches one more than twice as large, or there would be gaps.
            for o in &all {
                let apart = |a: f32, b: f32, sides: f32| (a - b).abs() - sides * 0.5;
                let touch = apart(s.x, o.x, s.wide + o.wide).max(apart(s.z, o.z, s.long + o.long));
                if touch < 1e-3 {
                    assert!(s.level.abs_diff(o.level) <= 1, "{s:?} {o:?}");
                }
            }
            steps += coarse.iter().filter(|c| **c).count();
        }
        assert!(steps > 8);
    }

    #[test]
    fn edges_beside_larger_squares_have_their_points() {
        let whole = shape([false; 4]).unwrap();
        assert_eq!(whole.indices().len(), CELLS * CELLS * 6);
        let step = 2.0 / CELLS as f32;
        for (i, sign) in [-1.0, 1.0].into_iter().enumerate() {
            let mut coarse = [false; 4];
            coarse[i] = true;
            let mesh = shape(coarse).unwrap();
            let edge = mesh.positions().iter().filter(|p| p.x == 0.5 * sign);
            for p in edge {
                let at = (p.z + 0.5) / step;
                assert!((at - at.round()).abs() < 1e-4, "{p:?}");
            }
            let area: f32 = (mesh.indices().as_chunks::<3>().0.iter())
                .map(|t| {
                    let [a, b, c] = t.map(|i| mesh.positions()[i as usize]);
                    let up = (b - a).cross(c - a).y * 0.5;
                    assert!(up > 0.0);
                    up
                })
                .sum();
            assert!((area - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn little_water_is_seen_through_and_much_is_not() {
        let still = [
            ("wave_height", Variant::Float(0.0)),
            ("foam", Variant::Float(0.0)),
        ];
        let down = std::f32::consts::FRAC_PI_2;
        let look = |deep: f32| {
            let (mut t, _) = pool(Vec3::new(0.0, 4.0, 0.0), down, &still);
            floor(&mut t, deep);
            middle(&t)
        };
        let (shore, pond, sea) = (look(0.05), look(2.0), look(30.0));
        assert!(shore[0] > 150, "{shore:?}");
        assert!(
            pond[0] < shore[0] - 40 && pond[1] > pond[0] + 20,
            "{pond:?}"
        );
        assert!(sea[0] < pond[0] && sea[1] < pond[1], "{sea:?} {pond:?}");
    }

    #[test]
    fn a_camera_in_the_water_sees_its_colour() {
        let (mut t, _) = pool(Vec3::new(0.0, -3.0, 0.0), 0.0, &[]);
        floor(&mut t, 30.0);
        let [r, _, b, _] = middle(&t);
        assert!(b > r + 15, "{r} {b}");
        let mut scene = prepare(&t, &Orbit::default(), false);
        scene.camera = Some(Camera3d {
            world: Mat4::from_translation(Vec3::new(0.0, 3.0, 0.0)),
            ..scene.camera.unwrap()
        });
        let before = scene.environment;
        dive(&t, &mut scene);
        assert_eq!(scene.environment, before, "over it nothing changes");
    }
}
