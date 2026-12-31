// SPDX-License-Identifier: MIT
//! What the flat and the deep physics of a game have in common.
//!
//! [`Space`] is what the runtime needs from a physics world. The 2D one is in the `flat` module and
//! the 3D one in `deep`; bodies, areas, characters, joints and rays are written once for both.

use crate::areas::{self, AreaEvent, Areas};
use crate::bodies::Bodies;
use crate::characters::Characters;
use crate::rays;
use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneTree};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash};
use std::ops::{Add, Mul};

/// How a body moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Motion {
    /// Not at all.
    Static,
    /// Where it is told to.
    Kinematic,
    /// By what pushes it.
    Dynamic,
}

/// A body in the way of something.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Found<S: Space> {
    pub(crate) body: S::Id,
    /// How much of the way was free.
    pub(crate) fraction: f32,
    pub(crate) point: S::Vector,
    /// The way out of the body.
    pub(crate) normal: S::Vector,
}

/// How a character's move ended.
pub(crate) struct Walked<S: Space> {
    pub(crate) velocity: S::Vector,
    pub(crate) floor: Option<(S::Id, S::Vector)>,
    pub(crate) wall: bool,
    pub(crate) ceiling: bool,
    /// Whether it met anything.
    pub(crate) met: bool,
}

/// What could not be made, and why.
pub(crate) type Wrong = Vec<(Handle<Node>, String)>;

/// A physics world the nodes of a scene can be in.
pub(crate) trait Space: Sized {
    /// A body.
    type Id: Copy + Eq + Hash + std::fmt::Debug;
    /// A joint.
    type JointId: Copy;
    /// A place, a direction or a speed.
    type Vector: Copy
        + PartialEq
        + std::fmt::Debug
        + Into<Variant>
        + Add<Output = Self::Vector>
        + Mul<f32, Output = Self::Vector>;
    /// How fast something turns.
    type Spin: Copy + PartialEq + Default;
    /// Where a node stands.
    type Pose: Copy + PartialEq;
    /// Everything within the shapes of a node.
    type Region;
    /// What else of the scene is in the world.
    type Extra: Default;

    /// How the kinds of its nodes end.
    const ENDING: &'static str;
    /// The vector that goes nowhere.
    const ZERO: Self::Vector;
    /// How things fall when the scene does not say.
    const GRAVITY: Self::Vector;
    /// Properties that a body is made from, besides its shape.
    const MADE_FROM: &'static [&'static str];

    /// An empty world with its usual gravity.
    fn empty() -> Self;
    /// Sets how things fall.
    fn fall(&mut self, gravity: Self::Vector);
    /// How long a vector is.
    fn strength(vector: Self::Vector) -> f32;

    /// A vector in a property, when its numbers are finite.
    fn vector(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<Self::Vector>;
    /// A turning speed in a property; none when it is not one.
    fn spin(tree: &SceneTree, h: Handle<Node>, key: &str) -> Self::Spin;
    /// A turning speed as a property.
    fn spin_value(spin: Self::Spin) -> Variant;
    /// Where a node stands in the scene.
    fn pose(tree: &SceneTree, h: Handle<Node>) -> Option<Self::Pose>;
    /// Where the point `local` of a node's own space is in the scene.
    fn point(tree: &SceneTree, h: Handle<Node>, local: Self::Vector) -> Self::Vector;
    /// Moves a node there.
    fn put(tree: &mut SceneTree, h: Handle<Node>, pose: Self::Pose);
    /// A number that changes when the shapes of a node do.
    fn fingerprint(tree: &SceneTree, h: Handle<Node>) -> u64;

    /// Makes the body of a node, in the place of `old` when there is one.
    fn make(
        &mut self,
        old: Option<Self::Id>,
        tree: &SceneTree,
        h: Handle<Node>,
        motion: Motion,
        at: Option<Self::Pose>,
        speeds: (Self::Vector, Self::Spin),
    ) -> Result<Self::Id, String>;
    fn remove(&mut self, id: Self::Id);
    /// Brings what can change without making the body anew up to date.
    fn refresh(&mut self, id: Self::Id, tree: &SceneTree, h: Handle<Node>);
    fn put_body(&mut self, id: Self::Id, pose: Self::Pose);
    /// Moves a body there by the end of the next step, pushing what is in the way.
    fn lead(&mut self, id: Self::Id, pose: Self::Pose);
    /// Stops a body that was told to move.
    fn still(&mut self, id: Self::Id);
    /// Whether a body rests until something reaches it.
    fn rests(&self, id: Self::Id) -> bool;
    /// Has a body rest, or go on.
    fn rest(&mut self, id: Self::Id, rests: bool);
    /// Moves a body along; `false` when that is too far away.
    fn shift(&mut self, id: Self::Id, by: Self::Vector) -> bool;
    fn set_velocity(&mut self, id: Self::Id, velocity: Self::Vector);
    fn set_spin(&mut self, id: Self::Id, spin: Self::Spin);
    fn speeds(&self, id: Self::Id) -> Option<(Self::Vector, Self::Spin)>;
    fn pose_of(&self, id: Self::Id) -> Option<Self::Pose>;
    /// Pushes a body at its centre, or `at` this far from its place.
    fn push(&mut self, id: Self::Id, impulse: Self::Vector, at: Option<Self::Vector>) -> bool;
    /// Turns a body at once.
    fn twist(&mut self, id: Self::Id, impulse: Self::Spin) -> bool;
    /// Goes on for one step.
    fn advance(&mut self);
    /// The bodies that touch, two by two.
    fn touching(&self) -> impl Iterator<Item = (Self::Id, Self::Id)>;

    /// Brings what else of the scene is in the world up to date.
    fn sync_extra(
        &mut self,
        _extra: &mut Self::Extra,
        _owners: &mut HashMap<Self::Id, Handle<Node>>,
        _tree: &SceneTree,
        _nodes: &[Handle<Node>],
    ) -> Wrong {
        Vec::new()
    }

    /// Whether nodes of this kind tie bodies together.
    fn is_joint(kind: &str) -> bool;
    /// Hashes what a joint is made from.
    fn joint_print(tree: &SceneTree, h: Handle<Node>, hasher: &mut DefaultHasher);
    /// Makes a joint.
    fn tie(
        &mut self,
        tree: &SceneTree,
        h: Handle<Node>,
        a: Option<Self::Id>,
        b: Option<Self::Id>,
    ) -> Result<Self::JointId, String>;
    fn tied(&self, joint: Self::JointId) -> bool;
    fn untie(&mut self, joint: Self::JointId);
    /// Brings the motors of a joint up to date.
    fn drive_joint(&mut self, joint: Self::JointId, tree: &SceneTree, h: Handle<Node>);

    /// The region of a node.
    fn region(tree: &SceneTree, h: Handle<Node>) -> Option<Self::Region>;
    fn overlap(a: &Self::Region, b: &Self::Region) -> bool;
    /// The region of a node that blocks bodies without being one, such as a solid tile layer.
    fn solid_region(_tree: &SceneTree, _h: Handle<Node>) -> Option<Self::Region> {
        None
    }

    /// Moves the body of a character by `velocity` for `dt` seconds, along what it meets. It stood
    /// on `floor` before.
    fn walk(
        &mut self,
        id: Self::Id,
        velocity: Self::Vector,
        dt: f32,
        floor: Option<Self::Id>,
        tree: &SceneTree,
        h: Handle<Node>,
    ) -> Option<Walked<Self>>;
    /// How fast the part of `floor` under the body `id` goes.
    fn ridden(&self, floor: Self::Id, id: Self::Id) -> Self::Vector;
    /// The part of a speed that goes up for this character, when it does.
    fn rise(tree: &SceneTree, h: Handle<Node>, velocity: Self::Vector) -> Self::Vector;
    /// What is in the way of a character that moves by `motion`, and how far it gets keeping its
    /// margin.
    fn free_way(
        &self,
        id: Self::Id,
        motion: Self::Vector,
        tree: &SceneTree,
        h: Handle<Node>,
    ) -> (Self::Vector, Option<Found<Self>>);

    /// The first body from one place to another.
    fn ray(
        &self,
        from: Self::Vector,
        to: Self::Vector,
        mask: u32,
        skip: &[Self::Id],
    ) -> Option<Found<Self>>;
    /// What a ray node, or one that casts its shape, finds.
    fn look(
        &self,
        tree: &SceneTree,
        h: Handle<Node>,
        shape: bool,
        mask: u32,
        skip: &[Self::Id],
    ) -> Option<Found<Self>>;
}

/// The part of [`Space`] that reads the same for both worlds. `$engine` is the crate, `$vector` its
/// vector and `$turn` what it calls the way a body is turned.
macro_rules! shared {
    ($engine:ident, $vector:ident, $turn:ident) => {
        type Id = $engine::BodyId;
        type JointId = $engine::JointId;
        type Vector = $vector;

        const ZERO: $vector = $vector::ZERO;
        const GRAVITY: $vector = GRAVITY;

        fn empty() -> Self {
            $engine::World::new(GRAVITY)
        }

        fn fall(&mut self, gravity: $vector) {
            self.set_gravity(gravity);
        }

        fn strength(vector: $vector) -> f32 {
            vector.length_squared().sqrt()
        }

        fn vector(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<$vector> {
            vector(tree, h, key).filter(|v| v.is_finite())
        }

        fn put(tree: &mut SceneTree, h: Handle<Node>, pose: Pose) {
            put(tree, h, pose);
        }

        fn fingerprint(tree: &SceneTree, h: Handle<Node>) -> u64 {
            fingerprint(tree, h)
        }

        fn make(
            &mut self,
            old: Option<Self::Id>,
            tree: &SceneTree,
            h: Handle<Node>,
            motion: Motion,
            at: Option<Pose>,
            speeds: ($vector, Self::Spin),
        ) -> Result<Self::Id, String> {
            let kind = match motion {
                Motion::Static => $engine::BodyKind::Static,
                Motion::Kinematic => $engine::BodyKind::Kinematic,
                Motion::Dynamic => $engine::BodyKind::Dynamic,
            };
            let at = at.ok_or_else(|| "its place in the scene is not a place".to_string())?;
            let mut def = definition(tree, h, kind, at);
            match number(tree, h, "density") {
                Some(d) if tree.property(h, "mass").is_none() => def.density = d,
                _ => def.mass = Some(number(tree, h, "mass").unwrap_or(1.0)),
            }
            (def.linear_velocity, def.angular_velocity) = speeds;
            def.traits = traits(tree, h);
            match old {
                Some(id) => self.remake(id, def).map(|_| id),
                None => self.add_body(def),
            }
            .map_err(|e| e.to_string())
        }

        fn remove(&mut self, id: Self::Id) {
            self.remove_body(id);
        }

        fn refresh(&mut self, id: Self::Id, tree: &SceneTree, h: Handle<Node>) {
            self.set_traits(id, traits(tree, h));
        }

        fn put_body(&mut self, id: Self::Id, pose: Pose) {
            if let Some(turn) = self.body(id).map(|b| nearest(pose.$turn, b.$turn())) {
                self.place(id, pose.position, turn);
            }
        }

        fn lead(&mut self, id: Self::Id, pose: Pose) {
            if let Some(turn) = self.body(id).map(|b| nearest(pose.$turn, b.$turn())) {
                self.move_to(id, pose.position, turn, STEP as f32);
            }
        }

        fn still(&mut self, id: Self::Id) {
            self.halt(id);
        }

        fn rests(&self, id: Self::Id) -> bool {
            self.body(id).is_some_and(|b| b.asleep())
        }

        fn rest(&mut self, id: Self::Id, rests: bool) {
            if rests {
                self.sleep(id);
            } else {
                self.wake(id);
            }
        }

        fn shift(&mut self, id: Self::Id, by: $vector) -> bool {
            let at = self.body(id).map(|b| (b.position() + by, b.$turn()));
            at.is_some_and(|(position, turn)| self.place(id, position, turn))
        }

        fn set_velocity(&mut self, id: Self::Id, velocity: $vector) {
            self.set_linear_velocity(id, velocity);
        }

        fn set_spin(&mut self, id: Self::Id, spin: Self::Spin) {
            self.set_angular_velocity(id, spin);
        }

        fn speeds(&self, id: Self::Id) -> Option<($vector, Self::Spin)> {
            let body = self.body(id)?;
            Some((body.linear_velocity(), body.angular_velocity()))
        }

        fn pose_of(&self, id: Self::Id) -> Option<Pose> {
            self.body(id).map(|b| Pose {
                position: b.position(),
                $turn: b.$turn(),
            })
        }

        fn push(&mut self, id: Self::Id, impulse: $vector, at: Option<$vector>) -> bool {
            let point = self.body(id).map(|b| match at {
                Some(at) => b.position() + at,
                None => b.centre(),
            });
            point.is_some_and(|p| self.apply_impulse_at(id, impulse, p))
        }

        fn twist(&mut self, id: Self::Id, impulse: Self::Spin) -> bool {
            self.apply_twist(id, impulse)
        }

        fn advance(&mut self) {
            self.step(STEP as f32);
        }

        fn touching(&self) -> impl Iterator<Item = (Self::Id, Self::Id)> {
            self.contacts().iter().map(|(a, b, _)| (*a, *b))
        }

        fn tied(&self, joint: Self::JointId) -> bool {
            self.joint(joint).is_some()
        }

        fn untie(&mut self, joint: Self::JointId) {
            self.remove_joint(joint);
        }

        fn walk(
            &mut self,
            id: Self::Id,
            velocity: $vector,
            dt: f32,
            floor: Option<Self::Id>,
            tree: &SceneTree,
            h: Handle<Node>,
        ) -> Option<Walked<Self>> {
            let done = $engine::World::walk(self, id, velocity, dt, floor, &walk(tree, h))?;
            Some(Walked {
                velocity: done.velocity,
                floor: done.floor,
                wall: done.wall.is_some(),
                ceiling: done.ceiling,
                met: !done.hits.is_empty(),
            })
        }

        fn ridden(&self, floor: Self::Id, id: Self::Id) -> $vector {
            let own = self.body(id).map(|b| b.position());
            self.body(floor)
                .zip(own)
                .map_or($vector::ZERO, |(f, at)| f.velocity_at(at))
        }

        fn rise(tree: &SceneTree, h: Handle<Node>, velocity: $vector) -> $vector {
            let up = walk(tree, h).up.and_then($vector::normalized);
            up.map_or($vector::ZERO, |up| up * velocity.dot(up).max(0.0))
        }

        fn free_way(
            &self,
            id: Self::Id,
            motion: $vector,
            tree: &SceneTree,
            h: Handle<Node>,
        ) -> ($vector, Option<Found<Self>>) {
            let Some(body) = self.body(id) else {
                return ($vector::ZERO, None);
            };
            let mask = body.traits().mask;
            let (at, turn) = (body.position(), body.$turn());
            let hit = self.cast(body.pieces(), at, turn, motion, mask, &[id]);
            let margin = walk(tree, h).margin.clamp(0.0, 100.0);
            let free = hit.map_or(1.0, |h| {
                (h.fraction - margin / motion.length().max(f32::MIN_POSITIVE)).max(0.0)
            });
            (motion * free, hit.map(found))
        }

        fn ray(
            &self,
            from: $vector,
            to: $vector,
            mask: u32,
            skip: &[Self::Id],
        ) -> Option<Found<Self>> {
            $engine::World::ray(self, from, to, mask, skip).map(found)
        }
    };
}

/// The functions of a module that [`shared`] uses and that read the same in both.
macro_rules! readers {
    ($engine:ident, $vector:ident, $up:expr) => {
        fn traits(tree: &SceneTree, h: Handle<Node>) -> $engine::Traits {
            let default = $engine::Traits::default();
            let set = |key: &str, default: f32| number(tree, h, key).unwrap_or(default);
            $engine::Traits {
                restitution: set("restitution", default.restitution),
                friction: set("friction", default.friction),
                gravity_scale: set("gravity_scale", 1.0),
                linear_damp: set("linear_damp", 0.0),
                angular_damp: set("angular_damp", 0.0),
                force: vector(tree, h, "constant_force").unwrap_or($vector::ZERO),
                torque: $engine::World::spin(tree, h, "constant_torque"),
                layer: bits(tree, h, "collision_layer"),
                mask: bits(tree, h, "collision_mask"),
                sleeps: flag(tree, h, "can_sleep", default.sleeps),
            }
        }

        /// How a character walks.
        fn walk(tree: &SceneTree, h: Handle<Node>) -> $engine::Walk {
            let default = $engine::Walk::default();
            let set = |key: &str, default: f32| {
                number(tree, h, key)
                    .filter(|v| v.is_finite())
                    .unwrap_or(default)
            };
            $engine::Walk {
                up: (number(tree, h, "motion_mode") != Some(1.0))
                    .then(|| vector(tree, h, "up_direction").unwrap_or($up)),
                steepest: set("floor_max_angle", default.steepest),
                snap: set("floor_snap_length", default.snap),
                margin: set("safe_margin", default.margin),
                slides: set("max_slides", default.slides as f32).clamp(1.0, 32.0) as u32,
                stays: flag(tree, h, "floor_stop_on_slope", default.stays),
                steady: flag(tree, h, "floor_constant_speed", default.steady),
                glances: flag(tree, h, "slide_on_ceiling", default.glances),
            }
        }

        fn found(hit: $engine::Hit) -> Found<$engine::World> {
            Found {
                body: hit.body,
                fraction: hit.fraction,
                point: hit.point,
                normal: hit.normal,
            }
        }
    };
}

pub(crate) use {readers, shared};

/// The kind of a node without its ending, when it is one of this space.
pub(crate) fn kind_in<S: Space>(tree: &SceneTree, h: Handle<Node>) -> Option<&str> {
    tree.node(h)?.kind().strip_suffix(S::ENDING)
}

/// The physics of a running game in one of the two spaces.
pub(crate) struct Physics<S: Space> {
    pub(crate) bodies: Bodies<S>,
    pub(crate) characters: Characters<S>,
    pub(crate) areas: Areas<S>,
}

impl<S: Space> Physics<S> {
    /// Reads every body node of the scene.
    pub(crate) fn new(tree: &SceneTree) -> Physics<S> {
        Physics {
            bodies: Bodies::new(tree),
            characters: Characters::default(),
            areas: Areas::default(),
        }
    }

    /// Goes on for one step. Returns what bodies that watch their contacts started and stopped
    /// touching.
    pub(crate) fn step(&mut self, tree: &mut SceneTree) -> Vec<AreaEvent> {
        areas::pull(&mut self.bodies, tree);
        let events = self.bodies.step(tree);
        rays::step(&mut self.bodies, tree);
        events
    }

    /// Looks at the areas after the steps of an update, and forgets what is gone.
    pub(crate) fn settle(&mut self, tree: &mut SceneTree) -> Vec<AreaEvent> {
        self.characters.tidy(tree);
        self.areas.step(tree)
    }
}
