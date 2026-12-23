// SPDX-License-Identifier: MIT
//! `CharacterBody2D`: a body its own script moves.
//!
//! The script sets `velocity` and calls `move_and_slide()`, once for each `_physics_process` or
//! `_process`. The body moves for that time, slides along what it meets, and `velocity` becomes
//! what is left of it. Afterwards `is_on_floor()`, `is_on_wall()` and `is_on_ceiling()` say what it
//! touches and `floor_normal()` how the floor leans; the same is in the node's `on_floor`,
//! `on_wall` and `on_ceiling`. `move_and_collide(motion)` moves it until the first thing in the way
//! and returns that, or `nil`.
//!
//! | Property | Meaning |
//! |---|---|
//! | `velocity` | How fast it wants to go |
//! | `motion_mode` | 0 for a world with floors, 1 for one seen from above, where everything is a wall |
//! | `up_direction` | The way up, `(0, -1)` |
//! | `floor_max_angle` | The steepest floor, in radians (45°) |
//! | `floor_snap_length` | How far down it follows the floor (1) |
//! | `floor_stop_on_slope` | Whether it stays put on a slope (`true`) |
//! | `floor_constant_speed` | Whether slopes do not change its speed (`false`) |
//! | `slide_on_ceiling` | Whether it slides along ceilings (`true`) |
//! | `max_slides` | How often it may turn in one move (4) |
//! | `safe_margin` | How far it stays from everything (0.08) |
//! | `platform_on_leave` | What the platform it jumps off gives it: 0 its speed, 1 only its speed upwards, 2 nothing |

use crate::bodies::Bodies;
use orbe_collision::{flag, number, vector};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_physics::{BodyId, Hit, Walk};
use orbe_scene::{Node, SceneTree};
use std::collections::{BTreeMap, HashMap};

/// What a character touched after its last move.
#[derive(Clone, Copy, Default)]
pub(crate) struct Stance {
    floor: Option<(BodyId, Vec2)>,
    wall: bool,
    ceiling: bool,
}

/// What the characters of a game touch.
#[derive(Default)]
pub(crate) struct Characters {
    stances: HashMap<Handle<Node>, Stance>,
}

fn how(tree: &SceneTree, h: Handle<Node>) -> Walk {
    let default = Walk::default();
    let set = |key: &str, default: f32| {
        number(tree, h, key)
            .filter(|v| v.is_finite())
            .unwrap_or(default)
    };
    Walk {
        up: (number(tree, h, "motion_mode") != Some(1.0))
            .then(|| vector(tree, h, "up_direction").unwrap_or(Vec2::new(0.0, -1.0))),
        steepest: set("floor_max_angle", default.steepest),
        snap: set("floor_snap_length", default.snap),
        margin: set("safe_margin", default.margin),
        slides: set("max_slides", default.slides as f32).clamp(1.0, 32.0) as u32,
        stays: flag(tree, h, "floor_stop_on_slope", default.stays),
        steady: flag(tree, h, "floor_constant_speed", default.steady),
        glances: flag(tree, h, "slide_on_ceiling", default.glances),
    }
}

/// What was met, for a script: `node`, `position` and `normal`.
pub(crate) fn met(bodies: &Bodies, tree: &SceneTree, hit: &Hit) -> BTreeMap<String, Variant> {
    let node = bodies.owner(hit.body).and_then(|h| tree.path_of(h));
    BTreeMap::from([
        ("node".to_string(), node.map_or(Variant::Nil, Variant::Str)),
        ("position".to_string(), Variant::Vec2(hit.point)),
        ("normal".to_string(), Variant::Vec2(hit.normal)),
    ])
}

impl Characters {
    pub(crate) fn stance(&self, h: Handle<Node>) -> Stance {
        self.stances.get(&h).copied().unwrap_or_default()
    }

    /// Forgets the characters that are gone.
    pub(crate) fn tidy(&mut self, tree: &SceneTree) {
        self.stances.retain(|h, _| tree.node(*h).is_some());
    }

    /// Moves a character by its `velocity` for `dt` seconds. Whether it met anything; the error
    /// says why it cannot move.
    pub(crate) fn slide(
        &mut self,
        bodies: &mut Bodies,
        tree: &mut SceneTree,
        h: Handle<Node>,
        dt: f64,
    ) -> Result<bool, String> {
        let id = character(bodies, tree, h, "move_and_slide")?;
        if dt <= 0.0 {
            return Ok(false);
        }
        let velocity = vector(tree, h, "velocity").unwrap_or(Vec2::ZERO);
        let how = how(tree, h);
        let before = self.stance(h).floor.map(|f| f.0);
        let ridden = before
            .and_then(|f| bodies.world.body(f))
            .zip(bodies.world.body(id))
            .map(|(f, own)| f.velocity_at(own.position()))
            .unwrap_or(Vec2::ZERO);
        let Some(mut walked) = bodies.world.walk(id, velocity, dt as f32, before, &how) else {
            return Err("move_and_slide: velocity is not a number".to_string());
        };
        if before.is_some() && walked.floor.is_none() {
            let up = how.up.and_then(Vec2::normalized).unwrap_or(Vec2::ZERO);
            walked.velocity = walked.velocity
                + match number(tree, h, "platform_on_leave") {
                    Some(1.0) => up * ridden.dot(up).max(0.0),
                    Some(2.0) => Vec2::ZERO,
                    _ => ridden,
                };
        }
        bodies.show(tree, h, true);
        let stance = Stance {
            floor: walked.floor,
            wall: walked.wall.is_some(),
            ceiling: walked.ceiling,
        };
        self.stances.insert(h, stance);
        for (key, value) in [
            ("velocity", Variant::Vec2(walked.velocity)),
            ("on_floor", Variant::Bool(stance.floor.is_some())),
            ("on_wall", Variant::Bool(stance.wall)),
            ("on_ceiling", Variant::Bool(stance.ceiling)),
        ] {
            let _ = tree.set_property(h, key, value);
        }
        Ok(!walked.hits.is_empty())
    }
}

impl Stance {
    pub(crate) fn on_floor(&self) -> bool {
        self.floor.is_some()
    }
    pub(crate) fn on_wall(&self) -> bool {
        self.wall
    }
    pub(crate) fn on_ceiling(&self) -> bool {
        self.ceiling
    }
    pub(crate) fn floor_normal(&self) -> Vec2 {
        self.floor.map_or(Vec2::ZERO, |f| f.1)
    }
}

fn character(
    bodies: &mut Bodies,
    tree: &SceneTree,
    h: Handle<Node>,
    what: &str,
) -> Result<BodyId, String> {
    if tree.node(h).map(Node::kind) != Some("CharacterBody2D") {
        return Err(format!("{what}: this node is not a CharacterBody2D"));
    }
    bodies
        .body_of(tree, h)
        .ok_or_else(|| format!("{what}: this node has no usable shape or place"))
}

/// Moves a character by `motion` until something is in the way, which is returned.
pub(crate) fn collide(
    bodies: &mut Bodies,
    tree: &mut SceneTree,
    h: Handle<Node>,
    motion: Vec2,
) -> Result<Variant, String> {
    let id = character(bodies, tree, h, "move_and_collide")?;
    if !motion.is_finite() {
        return Err("move_and_collide: motion is not a number".to_string());
    }
    let margin = how(tree, h).margin.clamp(0.0, 100.0);
    let Some(body) = bodies.world.body(id) else {
        return Ok(Variant::Nil);
    };
    let (pieces, at, angle) = (body.pieces().to_vec(), body.position(), body.angle());
    let hit = bodies
        .world
        .cast(&pieces, at, angle, motion, body.traits().mask, &[id]);
    let long = motion.length();
    let free = hit.map_or(1.0, |h| {
        (h.fraction - margin / long.max(f32::MIN_POSITIVE)).max(0.0)
    });
    let travel = motion * free;
    if !bodies.world.place(id, at + travel, angle) {
        return Err("move_and_collide: that is too far away".to_string());
    }
    bodies.show(tree, h, false);
    Ok(hit.map_or(Variant::Nil, |hit| {
        let mut found = met(bodies, tree, &hit);
        found.insert("travel".to_string(), Variant::Vec2(travel));
        Variant::Dict(found)
    }))
}
