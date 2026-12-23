// SPDX-License-Identifier: MIT
//! Physics bodies declared in the scene.
//!
//! | Kind | What it is |
//! |---|---|
//! | `RigidBody2D` | Falls, collides and turns by itself |
//! | `StaticBody2D` | Stays where the scene puts it |
//! | `AnimatableBody2D` | Goes where animations and scripts put it, pushing and carrying what it meets |
//! | `CharacterBody2D` | Moved by its script with `move_and_slide()` (see the `characters` module) |
//!
//! What they are made of is in `orbe-collision`: their `CollisionShape2D` and `CollisionPolygon2D`
//! children, or their own `shape`. Properties of all of them: `friction`, `restitution`,
//! `collision_layer` and `collision_mask` (bits; a body is stopped by those on a layer of its mask).
//!
//! A `RigidBody2D` also has `mass` (1; or `density`, for a mass that follows its size),
//! `velocity` and `angular_velocity`, `gravity_scale`, `linear_damp`, `angular_damp`,
//! `constant_force`, `constant_torque`, `lock_rotation`, and `freeze` to hold it still. With
//! `contact_monitor` its script gets `_entered(path)` and `_exited(path)` when it starts and stops
//! touching something, `touching` lists the paths and `contact_count` says how many there are.
//! A `StaticBody2D` or `AnimatableBody2D` with `constant_linear_velocity` or
//! `constant_angular_velocity` carries what is on it along, like a conveyor belt.
//!
//! The root's `gravity` (a `vec2`, default `(0, 980)`) sets gravity.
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
use orbe_collision::{digest, flag, is_body, nearest_turn, number, put, vector, Pose};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_physics::{BodyDef, BodyId, BodyKind, Shape, Traits, World};
use orbe_scene::{Node, SceneTree};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

/// Seconds simulated per physics step.
pub(crate) const STEP: f64 = 1.0 / 60.0;
/// Most steps one update may run; the rest of the time is dropped.
const MAX_STEPS: u32 = 8;
const DEFAULT_GRAVITY: Vec2 = Vec2 { x: 0.0, y: 980.0 };
/// Most bodies one that watches its contacts tells about.
const MAX_TOUCHING: usize = 64;

/// A body node and its place in the physics world.
struct Linked {
    /// `None` while its properties do not make a body.
    body: Option<BodyId>,
    /// What it was made from.
    print: u64,
    kind: BodyKind,
    /// Where the node was when it and the body last agreed.
    seen: Pose,
    velocity: Vec2,
    spin: f32,
    /// Whether `move_and_slide` moved it since the last step.
    walked: bool,
    /// What it touches, when it watches.
    touching: Vec<Handle<Node>>,
}

/// The static boxes of one solid tile layer.
struct Tiles {
    node: Handle<Node>,
    key: u64,
    bodies: Vec<BodyId>,
}

/// The physics world of a running game and the nodes it drives.
pub(crate) struct Bodies {
    pub(crate) world: World,
    linked: HashMap<Handle<Node>, Linked>,
    /// The body nodes in the order of the tree, parents first.
    order: Vec<Handle<Node>>,
    /// Which node each body is of.
    owners: HashMap<BodyId, Handle<Node>>,
    tiles: Vec<Tiles>,
    joints: Joints,
    carry: f64,
    problems: Vec<String>,
}

/// Whether `h` is a tile layer that blocks bodies.
fn solid(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h).is_some_and(|n| orbe_tiles::is_layer(n.kind()))
        && matches!(tree.property(h, "solid"), Some(Variant::Bool(true)))
}

/// Where `h` is in the scene's space: the sum of `position` up the tree.
fn origin(tree: &SceneTree, h: Handle<Node>) -> Vec2 {
    let mut at = Some(h);
    let mut sum = Vec2::ZERO;
    for _ in 0..1024 {
        let Some(n) = at else { break };
        if let Some(p) = vector(tree, n, "position").filter(|p| p.is_finite()) {
            sum = sum + p;
        }
        at = tree.node(n).and_then(Node::parent);
    }
    sum
}

/// Where the node stands in the scene.
pub(crate) fn pose(tree: &SceneTree, h: Handle<Node>) -> Option<Pose> {
    Pose::of(orbe_collision::world_transform(tree, h))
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
fn kind_of(tree: &SceneTree, h: Handle<Node>) -> Option<BodyKind> {
    Some(match tree.node(h)?.kind() {
        "RigidBody2D" if !flag(tree, h, "freeze", false) => BodyKind::Dynamic,
        "RigidBody2D" if number(tree, h, "freeze_mode") == Some(1.0) => BodyKind::Kinematic,
        "RigidBody2D" | "StaticBody2D" => BodyKind::Static,
        "AnimatableBody2D" | "CharacterBody2D" => BodyKind::Kinematic,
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
fn speeds(tree: &SceneTree, h: Handle<Node>, kind: BodyKind) -> (Vec2, f32) {
    let (linear, angular) = match kind {
        BodyKind::Dynamic => (speed_key(tree, h), "angular_velocity"),
        _ => ("constant_linear_velocity", "constant_angular_velocity"),
    };
    (
        vector(tree, h, linear)
            .filter(|v| v.is_finite())
            .unwrap_or(Vec2::ZERO),
        number(tree, h, angular)
            .filter(|w| w.is_finite())
            .unwrap_or(0.0),
    )
}

fn traits(tree: &SceneTree, h: Handle<Node>) -> Traits {
    let default = Traits::default();
    let set = |key: &str, default: f32| number(tree, h, key).unwrap_or(default);
    Traits {
        restitution: set("restitution", default.restitution),
        friction: set("friction", default.friction),
        gravity_scale: set("gravity_scale", 1.0),
        linear_damp: set("linear_damp", 0.0),
        angular_damp: set("angular_damp", 0.0),
        force: vector(tree, h, "constant_force").unwrap_or(Vec2::ZERO),
        torque: set("constant_torque", 0.0),
        layer: bits(tree, h, "collision_layer"),
        mask: bits(tree, h, "collision_mask"),
    }
}

/// A number that changes when the body has to be made anew.
fn print(tree: &SceneTree, h: Handle<Node>, kind: BodyKind) -> u64 {
    let mut hasher = DefaultHasher::new();
    (kind as u8).hash(&mut hasher);
    orbe_collision::fingerprint(tree, h).hash(&mut hasher);
    for key in ["mass", "density", "lock_rotation"] {
        digest(tree.property(h, key), &mut hasher);
    }
    hasher.finish()
}

fn definition(tree: &SceneTree, h: Handle<Node>, kind: BodyKind, at: Pose) -> BodyDef {
    let mut def = BodyDef::of(kind, orbe_collision::pieces(tree, h), at.position);
    def.angle = at.angle;
    match number(tree, h, "density") {
        Some(d) if tree.property(h, "mass").is_none() => def.density = d,
        _ => def.mass = Some(number(tree, h, "mass").unwrap_or(1.0)),
    }
    def.upright = flag(tree, h, "lock_rotation", false);
    (def.linear_velocity, def.angular_velocity) = speeds(tree, h, kind);
    def.traits = traits(tree, h);
    def
}

impl Bodies {
    /// Reads every body node of the scene.
    pub(crate) fn new(tree: &SceneTree) -> Bodies {
        let gravity = vector(tree, tree.root(), "gravity").unwrap_or(DEFAULT_GRAVITY);
        let mut bodies = Bodies {
            world: World::new(gravity),
            linked: HashMap::new(),
            order: Vec::new(),
            owners: HashMap::new(),
            tiles: Vec::new(),
            joints: Joints::default(),
            carry: 0.0,
            problems: Vec::new(),
        };
        bodies.sync(tree);
        bodies
    }

    /// The path of a node and why it is not in the world, once for each way it is wrong.
    fn complain(&mut self, tree: &SceneTree, h: Handle<Node>, why: &dyn std::fmt::Display) {
        const MOST: usize = 256;
        let line = format!("{}: {why}", tree.path_of(h).unwrap_or_default());
        if self.problems.len() < MOST && !self.problems.contains(&line) {
            self.problems.push(line);
        }
    }

    /// Brings the world up to date with what the scene says now.
    fn sync(&mut self, tree: &SceneTree) {
        if let Some(g) = vector(tree, tree.root(), "gravity") {
            self.world.set_gravity(g);
        }
        self.order = tree
            .subtree(tree.root())
            .into_iter()
            .filter(|h| tree.node(*h).is_some_and(|n| is_body(n.kind())))
            .collect();
        let there: HashSet<Handle<Node>> = self.order.iter().copied().collect();
        let (world, owners) = (&mut self.world, &mut self.owners);
        self.linked.retain(|h, l| {
            let stays = there.contains(h);
            if let Some(b) = l.body.filter(|_| !stays) {
                world.remove_body(b);
                owners.remove(&b);
            }
            stays
        });
        for h in self.order.clone() {
            self.sync_body(tree, h);
        }
        self.sync_tiles(tree);
        for (h, why) in self.joints.sync(&mut self.world, tree, &|n| {
            self.linked.get(&n).and_then(|l| l.body)
        }) {
            self.complain(tree, h, &why);
        }
    }

    /// Brings one body up to date with its node.
    fn sync_body(&mut self, tree: &SceneTree, h: Handle<Node>) {
        let Some(kind) = kind_of(tree, h) else { return };
        let at = pose(tree, h);
        let print = print(tree, h, kind);
        let same = self.linked.get(&h).is_some_and(|l| l.print == print);
        if !same {
            self.make(tree, h, kind, at, print);
            return;
        }
        let Some(l) = self.linked.get_mut(&h) else {
            return;
        };
        let (Some(id), Some(at)) = (l.body, at) else {
            // It may be in a place now, or its place may be the only thing wrong.
            if l.body.is_none() && at.is_some_and(|p| p != l.seen) {
                self.make(tree, h, kind, at, print);
            }
            return;
        };
        self.world.set_traits(id, traits(tree, h));
        let moved = at != l.seen;
        let near = self.world.body(id).map_or(0.0, |b| b.angle());
        let angle = nearest_turn(at.angle, near);
        let character = tree.node(h).is_some_and(|n| n.kind() == "CharacterBody2D");
        match kind {
            BodyKind::Kinematic if moved && !character => {
                self.world.move_to(id, at.position, angle, STEP as f32);
            }
            BodyKind::Kinematic => {
                if moved {
                    self.world.place(id, at.position, angle);
                }
                if !l.walked {
                    self.world.halt(id);
                }
            }
            BodyKind::Static | BodyKind::Dynamic => {
                if moved {
                    self.world.place(id, at.position, angle);
                }
                let (velocity, spin) = speeds(tree, h, kind);
                if velocity != l.velocity {
                    self.world.set_linear_velocity(id, velocity);
                }
                if spin != l.spin {
                    self.world.set_angular_velocity(id, spin);
                }
                (l.velocity, l.spin) = (velocity, spin);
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
        kind: BodyKind,
        at: Option<Pose>,
        print: u64,
    ) {
        let place = at.unwrap_or(Pose {
            position: Vec2::new(f32::NAN, f32::NAN),
            angle: 0.0,
        });
        let def = definition(tree, h, kind, place);
        let (velocity, spin) = (def.linear_velocity, def.angular_velocity);
        let old = self.linked.get(&h).and_then(|l| l.body);
        let made = match old {
            Some(id) => self.world.remake(id, def).map(|_| id),
            None => self.world.add_body(def),
        };
        let body = match made {
            Ok(id) => {
                self.owners.insert(id, h);
                Some(id)
            }
            Err(e) => {
                if let Some(id) = old {
                    self.world.remove_body(id);
                    self.owners.remove(&id);
                }
                self.complain(tree, h, &e);
                None
            }
        };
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
                kind,
                seen: place,
                velocity,
                spin,
                walked: false,
                touching,
            },
        );
    }

    /// Brings the boxes of the solid tile layers up to date.
    fn sync_tiles(&mut self, tree: &SceneTree) {
        let (world, owners) = (&mut self.world, &mut self.owners);
        let mut clear = |bodies: &[BodyId]| {
            for b in bodies {
                world.remove_body(*b);
                owners.remove(b);
            }
        };
        self.tiles.retain(|t| {
            let alive = solid(tree, t.node);
            if !alive {
                clear(&t.bodies);
            }
            alive
        });
        for h in tree.subtree(tree.root()) {
            if !solid(tree, h) {
                continue;
            }
            let size = orbe_tiles::tile_size(tree, h);
            let origin = origin(tree, h);
            let cells = orbe_tiles::cells(tree, h);
            let mut hasher = DefaultHasher::new();
            for v in [size.x, size.y, origin.x, origin.y] {
                v.to_bits().hash(&mut hasher);
            }
            cells.keys().for_each(|c| c.hash(&mut hasher));
            let traits = traits(tree, h);
            (traits.layer, traits.mask).hash(&mut hasher);
            let key = hasher.finish();
            let at = self.tiles.iter().position(|t| t.node == h);
            if at
                .and_then(|i| self.tiles.get(i))
                .is_some_and(|t| t.key == key)
            {
                continue;
            }
            if let Some(i) = at {
                for b in self.tiles.swap_remove(i).bodies {
                    self.world.remove_body(b);
                    self.owners.remove(&b);
                }
            }
            let mut bodies = Vec::new();
            for block in orbe_tiles::blocks(&cells) {
                let half = Vec2::new(block.w as f32 * size.x * 0.5, block.h as f32 * size.y * 0.5);
                let centre = Vec2::new(
                    origin.x + block.x as f32 * size.x + half.x,
                    origin.y + block.y as f32 * size.y + half.y,
                );
                let mut def = BodyDef::new(BodyKind::Static, Shape::Box { half }, centre);
                def.traits.layer = traits.layer;
                def.traits.mask = traits.mask;
                match self.world.add_body(def) {
                    Ok(body) => {
                        self.owners.insert(body, h);
                        bodies.push(body);
                    }
                    Err(e) => {
                        self.complain(tree, h, &e);
                        break;
                    }
                }
            }
            self.tiles.push(Tiles {
                node: h,
                key,
                bodies,
            });
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.linked.values().filter(|l| l.body.is_some()).count()
    }

    pub(crate) fn problems(&self) -> &[String] {
        &self.problems
    }

    /// The node a body is of.
    pub(crate) fn owner(&self, id: BodyId) -> Option<Handle<Node>> {
        self.owners.get(&id).copied()
    }

    /// The body of a node, as the scene has it now.
    pub(crate) fn body_of(&mut self, tree: &SceneTree, h: Handle<Node>) -> Option<BodyId> {
        if !self.linked.contains_key(&h) {
            self.sync(tree);
        }
        let l = self.linked.get(&h)?;
        let (id, kind, seen) = (l.body?, l.kind, l.seen);
        // A script may have moved it since: go on from there.
        if kind != BodyKind::Static {
            if let Some(at) = pose(tree, h).filter(|p| *p != seen) {
                self.world.place(id, at.position, at.angle);
                if let Some(l) = self.linked.get_mut(&h) {
                    l.seen = at;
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
        let Some(body) = l.body.and_then(|b| self.world.body(b)) else {
            return;
        };
        put(
            tree,
            h,
            Pose {
                position: body.position(),
                angle: body.angle(),
            },
        );
        l.seen = pose(tree, h).unwrap_or(l.seen);
        l.walked |= walked;
    }

    /// Pushes a rigid body at once, at its centre or `at` this far from its place.
    pub(crate) fn push(
        &mut self,
        tree: &mut SceneTree,
        h: Handle<Node>,
        impulse: Vec2,
        at: Option<Vec2>,
    ) -> bool {
        let Some(id) = self.body_of(tree, h) else {
            return false;
        };
        let Some(l) = self
            .linked
            .get_mut(&h)
            .filter(|l| l.kind == BodyKind::Dynamic)
        else {
            return false;
        };
        // What the script asked for before the push still counts.
        let (velocity, spin) = speeds(tree, h, l.kind);
        self.world.set_linear_velocity(id, velocity);
        self.world.set_angular_velocity(id, spin);
        let point = self.world.body(id).map(|b| match at {
            Some(at) => b.position() + at,
            None => b.centre(),
        });
        let done = point.is_some_and(|p| self.world.apply_impulse_at(id, impulse, p));
        if let Some(body) = self.world.body(id) {
            l.velocity = body.linear_velocity();
            l.spin = body.angular_velocity();
        }
        write_speeds(tree, h, l);
        done
    }

    /// How many physics steps the next `dt` seconds take.
    pub(crate) fn due(&mut self, dt: f64) -> u32 {
        self.carry += dt;
        let steps = (self.carry / STEP + 1e-6).floor();
        if steps >= f64::from(MAX_STEPS) {
            self.carry = 0.0;
            return MAX_STEPS;
        }
        self.carry = (self.carry - steps * STEP).max(0.0);
        steps as u32
    }

    /// Advances the simulation by one step and writes the results to the scene. Returns what
    /// bodies that watch their contacts started and stopped touching.
    pub(crate) fn step(&mut self, tree: &mut SceneTree) -> Vec<AreaEvent> {
        self.sync(tree);
        self.world.step(STEP as f32);
        for h in self.order.clone() {
            let Some(l) = self.linked.get_mut(&h) else {
                continue;
            };
            if l.kind != BodyKind::Dynamic {
                continue;
            }
            let Some(body) = l.body.and_then(|b| self.world.body(b)) else {
                continue;
            };
            l.velocity = body.linear_velocity();
            l.spin = body.angular_velocity();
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
            for (a, b, _) in self.world.contacts() {
                let other = match l.body.filter(|_| watches) {
                    Some(id) if id == *a => b,
                    Some(id) if id == *b => a,
                    _ => continue,
                };
                if let Some(o) = self.owners.get(other) {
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

fn write_speeds(tree: &mut SceneTree, h: Handle<Node>, l: &Linked) {
    let key = speed_key(tree, h);
    let _ = tree.set_property(h, key, Variant::Vec2(l.velocity));
    let spin = Variant::Float(f64::from(l.spin));
    let _ = tree.set_property(h, "angular_velocity", spin);
}
