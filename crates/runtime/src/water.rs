// SPDX-License-Identifier: MIT
//! `Water3D`: what floats on it. Each rigid body in it is held up by how much of it is under the
//! waves, slowed down and taken along with the water, whatever it weighs: its `buoyancy` says
//! how well it floats, half sunk with 1 and not at all with 0. Waters lift the layers of their
//! `collision_mask`.

use crate::bodies::{bits, Bodies, STEP};
use crate::splash::Dip;
use crate::vehicles::value;
use orbe_collision::space::world_transform;
use orbe_core::{Handle, Variant};
use orbe_land::{Water, Waves, WATER};
use orbe_math::{Mat4, Quat, Vec3};
use orbe_physics3d::{Body, Piece, Shape, World};
use orbe_scene::{Node, SceneTree};

/// Most pieces of a body that are looked at one by one.
const MAX_PIECES: usize = 24;
/// How fast things take the speed of the water, across and up and down, in a second.
const SLOWS: (f32, f32) = (0.8, 3.0);

/// A water of the scene as it is now.
struct Sea {
    node: Handle<Node>,
    water: Water,
    waves: Waves,
    world: Mat4,
    back: Mat4,
    /// Where it takes what floats, in the scene.
    flow: Vec3,
}

impl Sea {
    fn of(tree: &SceneTree, h: Handle<Node>) -> Option<Sea> {
        let world = world_transform(tree, h);
        let back = world.inverse()?;
        let water = Water::of(tree, h);
        let flow = world.transform_vector(water.flow);
        Some(Sea {
            node: h,
            waves: water.waves().carried(flow),
            water,
            world,
            back,
            flow,
        })
    }

    /// The height of the waves over or under a place that is not below its bottom.
    fn surface(&self, place: Vec3, time: f32) -> Option<f32> {
        let at = self.back.transform_point(place);
        if !at.is_finite() || !self.water.covers(at) || at.y < -self.water.depth {
            return None;
        }
        let still = self.world.transform_point(Vec3::new(at.x, 0.0, at.z)).y;
        Some(still + self.waves.height(place.x, place.z, time))
    }
}

/// Every water of `tree` that `wanted` picks.
fn seas(tree: &SceneTree, wanted: impl Fn(&Water) -> bool) -> Vec<Sea> {
    let all = tree.subtree(tree.root()).into_iter();
    all.filter(|h| tree.node(*h).is_some_and(|n| n.kind() == WATER))
        .filter_map(|h| Sea::of(tree, h))
        .filter(|sea| wanted(&sea.water))
        .collect()
}

/// How high the water is over or under a place at `time`, or `nil` where there is none.
pub(crate) fn height(tree: &SceneTree, place: Vec3, time: f64) -> Variant {
    let all = seas(tree, |_| true);
    let high = all.iter().filter_map(|s| s.surface(place, time as f32));
    high.reduce(f32::max)
        .map_or(Variant::Nil, |y| Variant::Float(f64::from(y)))
}

/// A part of a body, as a box: its middle from the place of the body, its sides and how much of
/// the body it is.
struct Part {
    middle: Vec3,
    sides: [Vec3; 3],
    share: f32,
}

/// The box around a shape: its middle and half its size.
fn box_of(shape: &Shape) -> Option<(Vec3, Vec3)> {
    let round = |r: f32, half: f32| (Vec3::ZERO, Vec3::new(r, half, r));
    Some(match shape {
        Shape::Sphere { radius } => round(*radius, *radius),
        Shape::Box { half } => (Vec3::ZERO, *half),
        Shape::Capsule { radius, half } => round(*radius, half + radius),
        Shape::Cylinder { radius, half } => round(*radius, *half),
        Shape::Hull(hull) => {
            let first = *hull.corners().first()?;
            let (low, high) = hull
                .corners()
                .iter()
                .fold((first, first), |(low, high), p| {
                    (
                        Vec3::new(low.x.min(p.x), low.y.min(p.y), low.z.min(p.z)),
                        Vec3::new(high.x.max(p.x), high.y.max(p.y), high.z.max(p.z)),
                    )
                });
            ((low + high) * 0.5, (high - low) * 0.5)
        }
        Shape::Floor { .. } | Shape::Mesh(_) => return None,
    })
}

/// A body in eight boxes for each of its pieces, turned as it is.
fn parts(pieces: &[Piece], turned: Quat) -> Vec<Part> {
    let mut all: Vec<Part> = pieces
        .iter()
        .filter(|p| p.solid())
        .take(MAX_PIECES)
        .filter_map(|p| Some((p, box_of(p.shape())?)))
        .flat_map(|(piece, (middle, half))| {
            let way = turned * piece.rotation();
            let sides = [
                way.rotate(Vec3::X * (half.x * 0.5)),
                way.rotate(Vec3::Y * (half.y * 0.5)),
                way.rotate(Vec3::Z * (half.z * 0.5)),
            ];
            let centre = turned.rotate(piece.offset()) + way.rotate(middle);
            (0..8).map(move |i| {
                let [x, y, z] = sides;
                let to = |bit: i32, side: Vec3| if i & bit == 0 { side } else { side * -1.0 };
                Part {
                    middle: centre + to(1, x) + to(2, y) + to(4, z),
                    sides,
                    share: half.x * half.y * half.z,
                }
            })
        })
        .collect();
    let whole: f32 = all.iter().map(|p| p.share).sum();
    for part in &mut all {
        part.share /= whole.max(f32::MIN_POSITIVE);
    }
    all
}

/// The pushes the water gives `body` in a step, each as far from the place of the body as it says.
fn pushes(sea: &Sea, body: &Body, (fall, floats): (f32, f32), time: f32) -> Vec<(Vec3, Vec3)> {
    let (dt, mass) = (STEP as f32, body.mass());
    let keeps = |slows: f32| 1.0 - (-slows * sea.water.drag * dt).exp();
    let (across, upright) = (keeps(SLOWS.0), keeps(SLOWS.1));
    parts(body.pieces(), body.rotation())
        .into_iter()
        .filter_map(|part| {
            let place = body.position() + part.middle;
            let surface = sea.surface(place, time)?;
            let reach: f32 = part.sides.iter().map(|s| s.y.abs()).sum::<f32>().max(1e-4);
            let under = ((surface - place.y + reach) / (2.0 * reach)).clamp(0.0, 1.0);
            if under <= 0.0 {
                return None;
            }
            let wet = mass * part.share * under;
            let off = sea.flow - body.velocity_at(place);
            let up = 2.0 * fall * sea.water.push * floats * dt;
            let push = Vec3::new(off.x * across, off.y * upright + up, off.z * across) * wet;
            push.is_finite().then_some((push, part.middle))
        })
        .collect()
}

/// How far a body goes from its place: down, up and, as if it were round, to its sides.
fn reach(body: &Body) -> (f32, f32, f32) {
    let all = parts(body.pieces(), body.rotation());
    let far = |way: Vec3| {
        let side =
            |p: &Part| p.middle.dot(way) + p.sides.iter().map(|s| s.dot(way).abs()).sum::<f32>();
        all.iter().map(side).fold(0.0, f32::max)
    };
    let wide = (far(Vec3::X) + far(-Vec3::X)) * (far(Vec3::Z) + far(-Vec3::Z));
    (far(-Vec3::Y), far(Vec3::Y), wide.max(0.0).sqrt() * 0.5)
}

/// Lifts every body that is in some water of the scene, for the step about to run at `now`, and
/// says how each is beside the waters that look at it.
pub(crate) fn lift(bodies: &mut Bodies<World>, tree: &mut SceneTree, now: f64) -> Vec<Dip> {
    let all = seas(tree, |w| w.mask != 0);
    let mut dips = Vec::new();
    if all.is_empty() {
        return dips;
    }
    let time = now as f32;
    for h in tree.subtree(tree.root()) {
        let kind = tree.node(h).map(Node::kind);
        let walks = kind == Some("CharacterBody3D");
        if !walks && !matches!(kind, Some("RigidBody3D" | "VehicleBody3D")) {
            continue;
        }
        let layers = bits(tree, h, "collision_layer");
        let Some(id) = bodies.body_of(tree, h) else {
            continue;
        };
        let Some(body) = bodies.world.body(id) else {
            continue;
        };
        let fall = (-bodies.world.gravity().y).max(0.0) * value(tree, h, "gravity_scale", 1.0);
        let floats = value(tree, h, "buoyancy", 1.0).clamp(0.0, 100.0);
        // Only the water it is deepest in holds it.
        let deepest = |wanted: &dyn Fn(&&Sea) -> bool| {
            all.iter()
                .filter(|sea| sea.water.mask & layers != 0)
                .filter(wanted)
                .filter_map(|sea| Some((sea, sea.surface(body.position(), time)?)))
                .max_by(|a, b| a.1.total_cmp(&b.1))
        };
        dips.push(Dip {
            body: h,
            place: body.position(),
            reach: reach(body),
            water: deepest(&|_| true).map(|(sea, y)| (sea.node, y)),
        });
        if walks || body.mass() <= 0.0 {
            continue;
        }
        let held = deepest(&|sea| sea.water.floats)
            .map(|(sea, _)| pushes(sea, body, (fall, floats), time));
        for (push, at) in held.into_iter().flatten() {
            bodies.push(tree, h, push, Some(at));
        }
    }
    dips
}
