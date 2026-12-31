// SPDX-License-Identifier: MIT
//! The bones that swing by themselves: a `SpringBoneSimulator3D` under a model lets the bone it
//! names, and all that hangs from it, lag behind the body, sway and come back, as hair, a tail or
//! a cape does.
//!
//! | `SpringBoneSimulator3D` | Meaning |
//! |---|---|
//! | `bone_name` | The bone the hair or the tail starts at |
//! | `spring_pace` | How many times a second it would swing, `2` by default: more is stiffer |
//! | `spring_damping` | How soon it settles, from `0` to `1` (no swing past its place), `0.3` by default |
//! | `spring_gravity` | How much it hangs, in units per second per second, `4` by default |
//! | `spring_radius` | How thick it is for what it meets, `0.02` by default |
//! | `spring_time` | Seconds it has been moving, written by the runtime |
//!
//! The `SpringBoneCollisionSphere3D`, `SpringBoneCollisionCapsule3D` and
//! `SpringBoneCollisionPlane3D` inside it keep it out of the body: each stands where it is put from
//! the bone its own `bone_name` says, or from the model.
//!
//! How each bone moves is kept from one picture to the next by the time of the game, so several
//! pictures of one moment show the same, and a scene that is not running shows the model as it is.

use crate::scene::{float, string_of};
use crate::Models;
use orbe_collision::space::{local_transform, world_transform};
use orbe_core::{Handle, Variant};
use orbe_gltf::Rig;
use orbe_math::{Mat4, Vec3};
use orbe_scene::{Node, SceneTree};
use std::collections::{BTreeMap, HashMap};
use std::f32::consts::TAU;
use std::sync::{Arc, Mutex, PoisonError};

/// The node that lets a bone swing.
pub(crate) const SWING: &str = "SpringBoneSimulator3D";
/// How long a step is, in seconds.
const STEP: f64 = 1.0 / 60.0;
/// After this long without a picture it starts from rest again.
const LOST: f64 = 0.25;
/// Most chains remembered.
const MOST: usize = 4096;
/// Most shapes one chain is kept out of.
const SHAPES: usize = 32;
/// One that goes this many times its own length in a step has been put somewhere else.
const LEAP: f32 = 10.0;

/// How the end of a bone goes, in the scene.
#[derive(Clone, Copy, Debug)]
struct Tail {
    at: Vec3,
    speed: Vec3,
    /// From the bone to its end.
    way: Vec3,
}

/// A chain of bones that swings.
#[derive(Debug)]
struct Chain {
    time: f64,
    /// Where it starts.
    base: Vec3,
    tails: BTreeMap<usize, Tail>,
}

/// Whether nodes of this class keep the bones that swing out of the body.
pub fn is_guard(kind: &str) -> bool {
    kind.starts_with("SpringBoneCollision")
}

/// What keeps the bones that swing out of the bodies of the scene, and where each is with its
/// model as it is at rest, for a view of them while the scene is edited.
pub fn guards(tree: &SceneTree, models: &Models) -> Vec<(Handle<Node>, Mat4)> {
    let place = |h: Handle<Node>| {
        let spring = tree.node(h).filter(|n| is_guard(n.kind()))?.parent()?;
        let model = tree.node(spring).filter(|n| n.kind() == SWING)?.parent()?;
        let rig = &models.get(string_of(tree, model, "mesh")?)?.rig;
        let world = world_transform(tree, model) * bone_of(tree, h, rig, &rig.rest_worlds())?;
        Some((h, world * stands(tree, h)))
    };
    tree.subtree(tree.root())
        .into_iter()
        .filter_map(place)
        .collect()
}

/// The bone the shape `h` goes with, or the model itself.
fn bone_of(tree: &SceneTree, h: Handle<Node>, rig: &Rig, worlds: &[Mat4]) -> Option<Mat4> {
    match string_of(tree, h, "bone_name").filter(|b| !b.is_empty()) {
        Some(name) => worlds.get(rig.node_named(name)?).copied(),
        None => Some(Mat4::IDENTITY),
    }
}

/// How a shape stands from what it goes with.
fn stands(tree: &SceneTree, h: Handle<Node>) -> Mat4 {
    let offset = match tree.property(h, "position_offset") {
        Some(Variant::Vec3(v)) => *v,
        _ => Vec3::ZERO,
    };
    local_transform(tree, h) * Mat4::from_translation(offset)
}

/// How everything that swings goes. Copies share it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Memory(Arc<Mutex<Chains>>);

/// The chains by their node and the first of their bones.
type Chains = HashMap<(Handle<Node>, usize), Chain>;

/// What a chain is kept out of, in the scene.
enum Shape {
    /// Between two points, which are the same in a ball; `inside` keeps the chain in it.
    Round {
        ends: (Vec3, Vec3),
        radius: f32,
        inside: bool,
    },
    /// In front of a plane.
    Plane { at: Vec3, up: Vec3 },
}

impl Shape {
    fn read(tree: &SceneTree, h: Handle<Node>, bone: Mat4) -> Option<Shape> {
        let world = bone * stands(tree, h);
        let size = world.transform_vector(Vec3::X).length();
        let positive = |key, or| {
            float(tree, h, key)
                .filter(|v| v.is_finite())
                .unwrap_or(or)
                .max(0.0)
        };
        let radius = positive("radius", 0.1);
        let half = match tree.node(h)?.kind() {
            "SpringBoneCollisionSphere3D" => 0.0,
            "SpringBoneCollisionCapsule3D" => (positive("height", 0.5) / 2.0 - radius).max(0.0),
            "SpringBoneCollisionPlane3D" => {
                return Some(Shape::Plane {
                    at: world.transform_point(Vec3::ZERO),
                    up: world.transform_vector(Vec3::Y).normalized()?,
                })
            }
            _ => return None,
        };
        let end = |side: f32| world.transform_point(Vec3::Y * (half * side));
        Some(Shape::Round {
            ends: (end(-1.0), end(1.0)),
            radius: radius * size,
            inside: matches!(tree.property(h, "inside"), Some(Variant::Bool(true))),
        })
    }

    /// The nearest place to `p` that something `thick` may be in.
    fn clear(&self, p: Vec3, thick: f32) -> Vec3 {
        match self {
            Shape::Plane { at, up } => p + *up * (thick - (p - *at).dot(*up)).max(0.0),
            Shape::Round {
                ends: (a, b),
                radius,
                inside,
            } => {
                let along = *b - *a;
                let share = (p - *a).dot(along) / along.dot(along).max(1e-12);
                let near = *a + along * share.clamp(0.0, 1.0);
                let away = p - near;
                let far = away.length();
                let (out, limit) = if *inside {
                    let limit = (radius - thick).max(0.0);
                    (far > limit, limit)
                } else {
                    (far < radius + thick, radius + thick)
                };
                match away.normalized() {
                    Some(away) if out => near + away * limit,
                    _ => p,
                }
            }
        }
    }
}

/// How a chain behaves.
struct Feel {
    /// The pull back to its place, and what takes its speed away.
    pull: f32,
    drag: f32,
    gravity: f32,
    radius: f32,
}

impl Feel {
    fn of(tree: &SceneTree, h: Handle<Node>, size: f32) -> Feel {
        let number = |key, or: f32, most: f32| {
            let v = float(tree, h, key).filter(|v| v.is_finite()).unwrap_or(or);
            v.clamp(0.0, most)
        };
        let turn = number("spring_pace", 2.0, 60.0) * TAU;
        Feel {
            pull: turn * turn,
            drag: 2.0 * number("spring_damping", 0.3, 1.0) * turn,
            gravity: number("spring_gravity", 4.0, 1000.0),
            radius: number("spring_radius", 0.02, 1000.0) * size,
        }
    }
}

/// A model in the scene, as it stands.
pub(crate) struct Body<'a> {
    pub tree: &'a SceneTree,
    pub rig: &'a Rig,
    /// From the space of the model to the scene's, and back.
    pub out: Mat4,
    pub back: Mat4,
}

impl Body<'_> {
    fn at(&self, worlds: &[Mat4], bone: usize, local: Vec3) -> Option<Vec3> {
        let p = worlds.get(bone)?.transform_point(local);
        Some(self.out.transform_point(p)).filter(|p| p.is_finite())
    }

    fn shapes(&self, h: Handle<Node>, worlds: &[Mat4]) -> Vec<Shape> {
        let children = self.tree.node(h).map_or(&[][..], Node::children);
        let shapes = children.iter().filter_map(|&c| {
            let bone = bone_of(self.tree, c, self.rig, worlds)?;
            Shape::read(self.tree, c, self.out * bone)
        });
        shapes.take(SHAPES).collect()
    }

    /// Swings what hangs from `bone` as the node `h` says, by `share`.
    pub(crate) fn swing(
        &self,
        memory: &Memory,
        worlds: &mut [Mat4],
        (h, bone, share): (Handle<Node>, usize, f32),
    ) -> Option<()> {
        // A scene that does not run has no time.
        let time = match self.tree.property(h, "spring_time")? {
            Variant::Float(time) if time.is_finite() => *time,
            _ => return None,
        };
        let ends = self.rig.ends_from(bone);
        let base = self.at(worlds, bone, Vec3::ZERO)?;
        let size = self.out.transform_vector(Vec3::Y).length();
        let feel = Feel::of(self.tree, h, size);
        let mut all = memory.0.lock().unwrap_or_else(PoisonError::into_inner);
        if all.len() > MOST {
            all.clear();
        }
        let chain = all.entry((h, bone)).or_insert_with(|| Chain {
            time: f64::NEG_INFINITY,
            base,
            tails: BTreeMap::new(),
        });
        let since = time - chain.time;
        if !(0.0..=LOST).contains(&since) {
            chain.tails.clear();
        }
        chain.time = time;
        let went = base - chain.base;
        chain.base = base;
        let long: f32 = chain.tails.values().map(|t| t.way.length()).sum();
        if went.length() > long * LEAP {
            for tail in chain.tails.values_mut() {
                tail.at = tail.at + went;
            }
        }
        let steps = (since.clamp(0.0, LOST) / STEP).ceil();
        let dt = (since / steps.max(1.0)) as f32;
        if since > 0.0 && !chain.tails.is_empty() {
            let shapes = self.shapes(h, worlds);
            for _ in 0..steps as usize {
                let mut worlds = worlds.to_vec();
                for &(n, end) in &ends {
                    self.step(chain, &mut worlds, (n, end), (&feel, &shapes, dt));
                }
            }
        }
        for (n, end) in ends {
            let (Some(from), Some(to)) = (self.at(worlds, n, Vec3::ZERO), self.at(worlds, n, end))
            else {
                continue;
            };
            let way = to - from;
            let tail = chain.tails.entry(n).or_insert(Tail {
                at: to,
                speed: Vec3::ZERO,
                way,
            });
            self.turn(worlds, n, way, way.lerp(tail.way, share));
        }
        Some(())
    }

    /// Moves the end of one bone on by `dt`, and turns the bone after it.
    fn step(
        &self,
        chain: &mut Chain,
        worlds: &mut [Mat4],
        (n, end): (usize, Vec3),
        (feel, shapes, dt): (&Feel, &[Shape], f32),
    ) -> Option<()> {
        let from = self.at(worlds, n, Vec3::ZERO)?;
        let to = self.at(worlds, n, end)?;
        let way = to - from;
        let long = way.length();
        let tail = chain.tails.get_mut(&n)?;
        // Solved for the end of the step, so that no pull is too strong for it.
        let push = (to - tail.at) * feel.pull - Vec3::Y * feel.gravity;
        let speed = (tail.speed + push * dt) * (1.0 / (1.0 + dt * feel.drag + dt * dt * feel.pull));
        let mut at = tail.at + speed * dt;
        for _ in 0..2 {
            for shape in shapes {
                at = shape.clear(at, feel.radius);
            }
            // A bone does not stretch.
            at = from + (at - from).normalized().unwrap_or(way * (1.0 / long)) * long;
        }
        if !at.is_finite() {
            at = to;
        }
        *tail = Tail {
            at,
            speed: (at - tail.at) * (1.0 / dt),
            way: at - from,
        };
        self.turn(worlds, n, way, tail.way);
        Some(())
    }

    /// Turns the bone `n`, and all that hangs from it, from one way in the scene to another.
    fn turn(&self, worlds: &mut [Mat4], n: usize, from: Vec3, to: Vec3) {
        let own = |v| self.back.transform_vector(v);
        self.rig.swing(worlds, n, own(from), own(to));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reach::tests::{set, vec, Set};

    /// The body of the other tests, whose tail hangs from `(0, 1, -0.1)` down to `0.6`.
    struct Wag {
        s: Set,
        h: Handle<Node>,
        time: f64,
    }

    impl Wag {
        fn new(all: &[(&str, Variant)]) -> Wag {
            let mut s = Set::new();
            let h = s.under("Swing", SWING, &[("bone_name", "tail".into())]);
            set(&mut s.tree, h, all);
            Wag { s, h, time: 0.0 }
        }

        /// Goes on for `seconds` with the body at `x`, and says where the tip is.
        fn go(&mut self, x: f32, seconds: f64, rate: f64) -> Vec3 {
            set(
                &mut self.s.tree,
                self.s.body,
                &[("position", vec(x, 0.0, 0.0))],
            );
            let mut tip = Vec3::ZERO;
            for _ in 0..(seconds * rate).round() as usize {
                self.time += 1.0 / rate;
                let time = Variant::Float(self.time);
                set(&mut self.s.tree, self.h, &[("spring_time", time)]);
                tip = self.s.at("tail.2");
            }
            tip
        }
    }

    fn close(a: Vec3, b: Vec3, by: f32) {
        assert!((a - b).length() < by, "{a:?} {b:?}");
    }

    #[test]
    fn a_tail_lags_swings_past_its_place_and_settles() {
        let mut w = Wag::new(&[]);
        let rest = Vec3::new(0.0, 0.6, -0.1);
        close(w.s.at("tail.2"), rest, 1e-4);
        close(w.go(0.0, 0.2, 60.0), rest, 1e-4);
        let there = rest + Vec3::X * 0.3;
        let lag = w.go(0.3, 0.05, 60.0);
        assert!(lag.x < 0.2, "{lag:?}");
        // Seen twice at one moment it is in one place.
        close(w.s.at("tail.2"), lag, 1e-6);
        // Its bones keep their lengths.
        let (a, b) = (w.s.at("tail"), w.s.at("tail.1"));
        assert!(((b - a).length() - 0.2).abs() < 1e-4 && ((lag - b).length() - 0.2).abs() < 1e-4);
        let past = (0..20).map(|_| w.go(0.3, 0.05, 60.0).x);
        assert!(past.fold(0.0, f32::max) > 0.31);
        close(w.go(0.3, 4.0, 60.0), there, 1e-3);
        // Put far away it goes along.
        close(w.go(50.0, 0.05, 60.0), rest + Vec3::X * 50.0, 1e-2);
    }

    #[test]
    fn a_tail_swings_alike_at_any_rate_and_half_of_it_half_as_far() {
        let at = |rate: f64, share: f64| {
            let mut w = Wag::new(&[("influence", Variant::Float(share))]);
            w.go(0.0, 0.1, 60.0);
            w.go(0.1, 0.1, rate).x
        };
        assert!((at(30.0, 1.0) - at(60.0, 1.0)).abs() < 0.01);
        let (all, half, none) = (at(60.0, 1.0), at(60.0, 0.5), 0.1);
        assert!(all < half && half < none, "{all} {half}");
    }

    #[test]
    fn a_tail_hangs_when_the_body_lies_and_stays_out_of_what_it_meets() {
        let mut w = Wag::new(&[("spring_gravity", Variant::Float(1000.0))]);
        let lie = vec(std::f32::consts::FRAC_PI_2, 0.0, 0.0);
        set(&mut w.s.tree, w.s.body, &[("rotation", lie)]);
        w.go(0.0, 4.0, 60.0);
        let (top, tip) = (w.s.at("tail"), w.s.at("tail.2"));
        assert!(
            (tip - top).normalized().unwrap().y < -0.95,
            "{top:?} {tip:?}"
        );
        // A ball under the hips pushes it aside.
        let mut w = Wag::new(&[]);
        let ball =
            w.s.tree
                .add_child(w.h, "Ball", "SpringBoneCollisionSphere3D");
        let ball = ball.unwrap();
        let all = [
            ("bone_name", "hips".into()),
            ("position", vec(0.0, -0.4, 0.0)),
            ("radius", Variant::Float(0.2)),
        ];
        set(&mut w.s.tree, ball, &all);
        let tip = w.go(0.0, 3.0, 60.0);
        let middle = Vec3::new(0.0, 0.6, 0.0);
        let far = (tip - middle).length();
        assert!((far - 0.22).abs() < 5e-3 && tip.z < -0.15, "{tip:?} {far}");
        // An editor shows it there too.
        let all = guards(&w.s.tree, &w.s.models);
        let [(h, world)] = all[..] else {
            panic!("{all:?}")
        };
        assert_eq!(h, ball);
        close(world.transform_point(Vec3::ZERO), middle, 1e-5);
    }
}
