// SPDX-License-Identifier: MIT
//! Physics bodies declared in the scene.
//!
//! | Kind | What it is |
//! |---|---|
//! | `RigidBody2D`, `RigidBody3D` | Falls, collides and turns by itself |
//! | `StaticBody2D`, `StaticBody3D` | Stays where the scene puts it |
//! | `AnimatableBody2D`, `AnimatableBody3D` | Goes where animations and scripts put it, pushing and carrying what it meets |
//! | `CharacterBody2D`, `CharacterBody3D` | Moved by its script with `move_and_slide()` (see the `characters` module) |
//!
//! What they are made of is in `orbe-collision`: their collision shape and collision polygon
//! children, or their own `shape`. Properties of all of them: `friction`, `restitution`,
//! `collision_layer` and `collision_mask` (bits; a body is stopped by those on a layer of its mask).
//!
//! A rigid body also has `mass` (1; or `density`, for a mass that follows its size),
//! `velocity` and `angular_velocity`, `gravity_scale`, `linear_damp`, `angular_damp`,
//! `constant_force`, `constant_torque`, `lock_rotation`, and `freeze` to hold it still. With
//! `contact_monitor` its script gets `_entered(path)` and `_exited(path)` when it starts and stops
//! touching something, `touching` lists the paths and `contact_count` says how many there are.
//! One that has come to rest falls asleep, with `sleeping` set, and costs next to nothing until
//! something touches it, pushes it or changes it; a script may set `sleeping` too, and with
//! `can_sleep` off it never does by itself.
//! A static or animatable body with `constant_linear_velocity` or
//! `constant_angular_velocity` carries what is on it along, like a conveyor belt.
//!
//! The root's `gravity` sets gravity: a `vec2` (default `(0, 980)`) for 2D bodies, a `vec3`
//! (default `(0, -9.8, 0)`) for 3D ones. The two kinds are in worlds of their own and never meet.
//! In 3D, `angular_velocity` and `constant_torque` are an axis times radians per second or torque,
//! and `axis_lock_linear_x` to `axis_lock_angular_z` stop a rigid body from moving along an axis
//! or turning around it.
//!
//! Tile layers (`TileMapLayer`, `TileMap`) with `solid` set are static too: their tiles are
//! covered by boxes (see `orbe-tiles`), rebuilt when the tiles, the tile size or the place change.
//! A layer's place is the sum of `position` up the tree; rotation and scale do not apply.
//!
//! Physics advances in steps of 1/60 s. After each one the `position`, `rotation`, `velocity` and
//! `angular_velocity` of rigid bodies are written to their nodes. A script may change any of them:
//! the body goes on from there.

use crate::areas::AreaEvent;
use crate::joints::Joints;
use crate::space::{kind_in, Motion, Space};
use orbe_collision::{digest, flag, number};
use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneTree};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Seconds simulated per physics step.
pub(crate) const STEP: f64 = 1.0 / 60.0;
/// Most bodies one that watches its contacts tells about.
const MAX_TOUCHING: usize = 64;

/// A body node and its place in the physics world.
struct Linked<S: Space> {
    /// `None` while its properties do not make a body.
    body: Option<S::Id>,
    /// What it was made from.
    print: u64,
    motion: Motion,
    /// Where the node was when it and the body last agreed.
    seen: Option<S::Pose>,
    velocity: S::Vector,
    spin: S::Spin,
    /// Whether it and its node last agreed that it rests.
    asleep: bool,
    /// Whether `move_and_slide` moved it since the last step.
    walked: bool,
    /// What it touches, when it watches.
    touching: Vec<Handle<Node>>,
}

/// The physics world of a running game and the nodes it drives.
pub(crate) struct Bodies<S: Space> {
    pub(crate) world: S,
    linked: HashMap<Handle<Node>, Linked<S>>,
    /// The body nodes in the order of the tree, parents first.
    order: Vec<Handle<Node>>,
    /// Which node each body is of.
    owners: HashMap<S::Id, Handle<Node>>,
    extra: S::Extra,
    joints: Joints<S>,
    problems: Vec<String>,
}

/// The bits of a layer or mask property.
pub(crate) fn bits(tree: &SceneTree, h: Handle<Node>, key: &str) -> u32 {
    match tree.property(h, key) {
        // The lowest 32 bits, so that a mask written as -1 is every layer.
        Some(Variant::Int(i)) => (*i & 0xffff_ffff) as u32,
        _ => 1,
    }
}

/// How the scene's node moves.
pub(crate) fn motion_of<S: Space>(tree: &SceneTree, h: Handle<Node>) -> Option<Motion> {
    Some(match kind_in::<S>(tree, h)? {
        "RigidBody" | "VehicleBody" if !flag(tree, h, "freeze", false) => Motion::Dynamic,
        "RigidBody" | "VehicleBody" if number(tree, h, "freeze_mode") == Some(1.0) => {
            Motion::Kinematic
        }
        "RigidBody" | "VehicleBody" | "StaticBody" => Motion::Static,
        "AnimatableBody" | "CharacterBody" => Motion::Kinematic,
        _ => return None,
    })
}

/// The name a rigid body's speed goes by in this scene.
fn speed_key(tree: &SceneTree, h: Handle<Node>) -> &'static str {
    if tree.property(h, "velocity").is_none() && tree.property(h, "linear_velocity").is_some() {
        "linear_velocity"
    } else {
        "velocity"
    }
}

/// The linear and angular speed a node asks for: its own when it moves by itself, what it gives
/// to others when it does not.
fn speeds<S: Space>(tree: &SceneTree, h: Handle<Node>, motion: Motion) -> (S::Vector, S::Spin) {
    let (linear, angular) = match motion {
        Motion::Dynamic => (speed_key(tree, h), "angular_velocity"),
        _ => ("constant_linear_velocity", "constant_angular_velocity"),
    };
    (
        S::vector(tree, h, linear).unwrap_or(S::ZERO),
        S::spin(tree, h, angular),
    )
}

/// A number that changes when the body has to be made anew.
fn print<S: Space>(tree: &SceneTree, h: Handle<Node>, motion: Motion) -> u64 {
    let mut hasher = DefaultHasher::new();
    motion.hash(&mut hasher);
    S::fingerprint(tree, h).hash(&mut hasher);
    for key in S::MADE_FROM {
        digest(tree.property(h, key), &mut hasher);
    }
    hasher.finish()
}

impl<S: Space> Bodies<S> {
    /// Reads every body node of the scene.
    pub(crate) fn new(tree: &SceneTree) -> Bodies<S> {
        let mut bodies = Bodies {
            world: S::empty(),
            linked: HashMap::new(),
            order: Vec::new(),
            owners: HashMap::new(),
            extra: S::Extra::default(),
            joints: Joints::default(),
            problems: Vec::new(),
        };
        bodies.sync(tree);
        bodies
    }

    /// The path of a node and why it is not in the world, once for each way it is wrong.
    fn complain(&mut self, tree: &SceneTree, h: Handle<Node>, why: &str) {
        const MOST: usize = 256;
        let line = format!("{}: {why}", tree.path_of(h).unwrap_or_default());
        if self.problems.len() < MOST && !self.problems.contains(&line) {
            self.problems.push(line);
        }
    }

    /// Brings the world up to date with what the scene says now.
    fn sync(&mut self, tree: &SceneTree) {
        if let Some(g) = S::vector(tree, tree.root(), "gravity") {
            self.world.fall(g);
        }
        let nodes = tree.subtree(tree.root());
        let moving = |h: &Handle<Node>| motion_of::<S>(tree, *h).is_some();
        self.order = nodes.iter().copied().filter(moving).collect();
        let there: HashSet<Handle<Node>> = self.order.iter().copied().collect();
        let (world, owners) = (&mut self.world, &mut self.owners);
        self.linked.retain(|h, l| {
            let stays = there.contains(h);
            if let Some(b) = l.body.filter(|_| !stays) {
                world.remove(b);
                owners.remove(&b);
            }
            stays
        });
        for h in self.order.clone() {
            self.sync_body(tree, h);
        }
        let extra = self
            .world
            .sync_extra(&mut self.extra, &mut self.owners, tree, &nodes);
        let joints = self.joints.sync(&mut self.world, tree, &nodes, &|n| {
            self.linked.get(&n).and_then(|l| l.body)
        });
        for (h, why) in extra.into_iter().chain(joints) {
            self.complain(tree, h, &why);
        }
    }

    /// Brings one body up to date with its node.
    fn sync_body(&mut self, tree: &SceneTree, h: Handle<Node>) {
        let Some(motion) = motion_of::<S>(tree, h) else {
            return;
        };
        let at = S::pose(tree, h);
        let print = print::<S>(tree, h, motion);
        let same = self.linked.get(&h).is_some_and(|l| l.print == print);
        if !same {
            self.make(tree, h, motion, at, print);
            return;
        }
        let Some(l) = self.linked.get_mut(&h) else {
            return;
        };
        let moved = at != l.seen;
        let (Some(id), Some(pose)) = (l.body, at) else {
            // It may be in a place now, or its place may be the only thing wrong.
            if l.body.is_none() && at.is_some() && moved {
                self.make(tree, h, motion, at, print);
            }
            return;
        };
        self.world.refresh(id, tree, h);
        let character = kind_in::<S>(tree, h) == Some("CharacterBody");
        match motion {
            Motion::Kinematic if moved && !character => self.world.lead(id, pose),
            Motion::Kinematic => {
                if moved {
                    self.world.put_body(id, pose);
                }
                if !l.walked {
                    self.world.still(id);
                }
            }
            Motion::Static | Motion::Dynamic => {
                if moved {
                    self.world.put_body(id, pose);
                }
                let (velocity, spin) = speeds::<S>(tree, h, motion);
                if velocity != l.velocity {
                    self.world.set_velocity(id, velocity);
                }
                if spin != l.spin {
                    self.world.set_spin(id, spin);
                }
                (l.velocity, l.spin) = (velocity, spin);
                let asleep = motion == Motion::Dynamic && flag(tree, h, "sleeping", false);
                if asleep != l.asleep {
                    self.world.rest(id, asleep);
                    l.asleep = asleep;
                }
            }
        }
        l.seen = at;
        l.walked = false;
    }

    /// Puts a node in the world, or makes its body anew.
    fn make(
        &mut self,
        tree: &SceneTree,
        h: Handle<Node>,
        motion: Motion,
        at: Option<S::Pose>,
        print: u64,
    ) {
        let (velocity, spin) = speeds::<S>(tree, h, motion);
        let old = self.linked.get(&h).and_then(|l| l.body);
        let made = self.world.make(old, tree, h, motion, at, (velocity, spin));
        let body = match made {
            Ok(id) => {
                self.owners.insert(id, h);
                Some(id)
            }
            Err(e) => {
                if let Some(id) = old {
                    self.world.remove(id);
                    self.owners.remove(&id);
                }
                self.complain(tree, h, &e);
                None
            }
        };
        // A new one starts asleep when its node says so; one made anew has changed and wakes.
        let asleep = motion == Motion::Dynamic && flag(tree, h, "sleeping", false);
        if let Some(id) = body.filter(|_| asleep && old.is_none()) {
            self.world.rest(id, true);
        }
        let touching = self
            .linked
            .remove(&h)
            .map(|l| l.touching)
            .unwrap_or_default();
        self.linked.insert(
            h,
            Linked {
                body,
                print,
                motion,
                seen: at,
                velocity,
                spin,
                asleep,
                walked: false,
                touching,
            },
        );
    }

    pub(crate) fn len(&self) -> usize {
        self.linked.values().filter(|l| l.body.is_some()).count()
    }

    pub(crate) fn problems(&self) -> &[String] {
        &self.problems
    }

    /// The node a body is of.
    pub(crate) fn owner(&self, id: S::Id) -> Option<Handle<Node>> {
        self.owners.get(&id).copied()
    }

    /// The body of a node, as the scene has it now.
    pub(crate) fn body_of(&mut self, tree: &SceneTree, h: Handle<Node>) -> Option<S::Id> {
        if !self.linked.contains_key(&h) {
            self.sync(tree);
        }
        let l = self.linked.get(&h)?;
        let (id, motion, seen) = (l.body?, l.motion, l.seen);
        // A script may have moved it since: go on from there.
        if motion != Motion::Static {
            if let Some(at) = S::pose(tree, h).filter(|p| Some(*p) != seen) {
                self.world.put_body(id, at);
                if let Some(l) = self.linked.get_mut(&h) {
                    l.seen = Some(at);
                }
            }
        }
        Some(id)
    }

    /// Writes where a body is to its node and remembers that they agree.
    pub(crate) fn show(&mut self, tree: &mut SceneTree, h: Handle<Node>, walked: bool) {
        let Some(l) = self.linked.get_mut(&h) else {
            return;
        };
        let Some(pose) = l.body.and_then(|b| self.world.pose_of(b)) else {
            return;
        };
        S::put(tree, h, pose);
        l.seen = S::pose(tree, h).or(l.seen);
        l.walked |= walked;
    }

    /// Pushes or turns a rigid body at once with `how`, which says whether it did.
    fn strike(
        &mut self,
        tree: &mut SceneTree,
        h: Handle<Node>,
        how: impl FnOnce(&mut S, S::Id) -> bool,
    ) -> bool {
        let Some(id) = self.body_of(tree, h) else {
            return false;
        };
        let dynamic = |l: &&mut Linked<S>| l.motion == Motion::Dynamic;
        let Some(l) = self.linked.get_mut(&h).filter(dynamic) else {
            return false;
        };
        // What the script asked for before the push still counts.
        let (velocity, spin) = speeds::<S>(tree, h, l.motion);
        self.world.set_velocity(id, velocity);
        self.world.set_spin(id, spin);
        let done = how(&mut self.world, id);
        if let Some(now) = self.world.speeds(id) {
            (l.velocity, l.spin) = now;
        }
        write_speeds(tree, h, l);
        done
    }

    /// Pushes a rigid body at once, at its centre or `at` this far from its place.
    pub(crate) fn push(
        &mut self,
        tree: &mut SceneTree,
        h: Handle<Node>,
        impulse: S::Vector,
        at: Option<S::Vector>,
    ) -> bool {
        self.strike(tree, h, |world, id| world.push(id, impulse, at))
    }

    /// Changes the speed of a rigid body by `by`, whatever it weighs.
    pub(crate) fn hasten(
        &mut self,
        tree: &mut SceneTree,
        h: Handle<Node>,
        by: S::Vector,
        keep: f32,
    ) -> bool {
        self.strike(tree, h, |world, id| match world.speeds(id) {
            Some((velocity, _)) => {
                world.set_velocity(id, velocity * keep + by);
                true
            }
            None => false,
        })
    }

    /// Turns a rigid body at once.
    pub(crate) fn twist(
        &mut self,
        tree: &mut SceneTree,
        h: Handle<Node>,
        impulse: S::Spin,
    ) -> bool {
        self.strike(tree, h, |world, id| world.twist(id, impulse))
    }

    /// Advances the simulation by one step and writes the results to the scene. Returns what
    /// bodies that watch their contacts started and stopped touching.
    pub(crate) fn step(&mut self, tree: &mut SceneTree) -> Vec<AreaEvent> {
        self.sync(tree);
        self.world.advance();
        for h in self.order.clone() {
            let Some(l) = self.linked.get_mut(&h) else {
                continue;
            };
            if l.motion != Motion::Dynamic {
                continue;
            }
            let Some((id, now)) = l.body.and_then(|b| Some((b, self.world.speeds(b)?))) else {
                continue;
            };
            let asleep = self.world.rests(id);
            if asleep && l.asleep {
                // Nothing about it has changed.
                continue;
            }
            if asleep != l.asleep {
                let _ = tree.set_property(h, "sleeping", Variant::Bool(asleep));
                l.asleep = asleep;
            }
            (l.velocity, l.spin) = now;
            write_speeds(tree, h, l);
            self.show(tree, h, false);
        }
        self.watch(tree)
    }

    /// Tells the bodies with `contact_monitor` what they touch.
    fn watch(&mut self, tree: &mut SceneTree) -> Vec<AreaEvent> {
        let mut events = Vec::new();
        for &h in &self.order {
            let Some(l) = self.linked.get_mut(&h) else {
                continue;
            };
            let watches = flag(tree, h, "contact_monitor", false);
            if !watches && l.touching.is_empty() {
                continue;
            }
            let mut now: Vec<Handle<Node>> = Vec::new();
            for (a, b) in self.world.touching() {
                let other = match l.body.filter(|_| watches) {
                    Some(id) if id == a => b,
                    Some(id) if id == b => a,
                    _ => continue,
                };
                if let Some(o) = self.owners.get(&other) {
                    if now.len() < MAX_TOUCHING && !now.contains(o) {
                        now.push(*o);
                    }
                }
            }
            let mut tell = |other: Handle<Node>, entered: bool| {
                if let Some(other) = tree.node(other).and_then(|_| tree.path_of(other)) {
                    events.push(AreaEvent {
                        area: h,
                        other,
                        entered,
                    });
                }
            };
            for o in now.iter().filter(|o| !l.touching.contains(o)) {
                tell(*o, true);
            }
            for o in l.touching.iter().filter(|o| !now.contains(o)) {
                tell(*o, false);
            }
            let paths: Vec<Variant> = now
                .iter()
                .filter_map(|o| tree.path_of(*o))
                .map(Variant::Str)
                .collect();
            let _ = tree.set_property(h, "contact_count", Variant::Int(now.len() as i64));
            let _ = tree.set_property(h, "touching", Variant::Array(paths));
            l.touching = now;
        }
        events
    }
}

fn write_speeds<S: Space>(tree: &mut SceneTree, h: Handle<Node>, l: &Linked<S>) {
    let key = speed_key(tree, h);
    let _ = tree.set_property(h, key, l.velocity.into());
    let _ = tree.set_property(h, "angular_velocity", S::spin_value(l.spin));
}
