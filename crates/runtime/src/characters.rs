// SPDX-License-Identifier: MIT
//! `CharacterBody2D` and `CharacterBody3D`: a body its own script moves.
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
//! | `up_direction` | The way up, `(0, -1)` in 2D and `(0, 1, 0)` in 3D |
//! | `floor_max_angle` | The steepest floor, in radians (45°) |
//! | `floor_snap_length` | How far down it follows the floor (1; 0.1 in 3D) |
//! | `floor_stop_on_slope` | Whether it stays put on a slope (`true`) |
//! | `floor_constant_speed` | Whether slopes do not change its speed (`false`) |
//! | `slide_on_ceiling` | Whether it slides along ceilings (`true`) |
//! | `max_slides` | How often it may turn in one move (4; 6 in 3D) |
//! | `safe_margin` | How far it stays from everything (0.08; 0.001 in 3D) |
//! | `platform_on_leave` | What the platform it jumps off gives it: 0 its speed, 1 only its speed upwards, 2 nothing |

use crate::bodies::Bodies;
use crate::space::{kind_in, Found, Space};
use orbe_collision::number;
use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneTree};
use std::collections::{BTreeMap, HashMap};

/// What a character touched after its last move.
pub(crate) struct Stance<S: Space> {
    floor: Option<(S::Id, S::Vector)>,
    wall: bool,
    ceiling: bool,
}

/// What the characters of a game touch.
pub(crate) struct Characters<S: Space> {
    stances: HashMap<Handle<Node>, Stance<S>>,
}

impl<S: Space> Default for Characters<S> {
    fn default() -> Characters<S> {
        Characters {
            stances: HashMap::new(),
        }
    }
}

/// What was met, for a script: `node`, `position` and `normal`.
pub(crate) fn met<S: Space>(
    bodies: &Bodies<S>,
    tree: &SceneTree,
    hit: &Found<S>,
) -> BTreeMap<String, Variant> {
    let node = bodies.owner(hit.body).and_then(|h| tree.path_of(h));
    BTreeMap::from([
        ("node".to_string(), node.map_or(Variant::Nil, Variant::Str)),
        ("position".to_string(), hit.point.into()),
        ("normal".to_string(), hit.normal.into()),
    ])
}

impl<S: Space> Characters<S> {
    pub(crate) fn stance(&self, h: Handle<Node>) -> Option<&Stance<S>> {
        self.stances.get(&h)
    }

    /// Forgets the characters that are gone.
    pub(crate) fn tidy(&mut self, tree: &SceneTree) {
        self.stances.retain(|h, _| tree.node(*h).is_some());
    }

    /// Moves a character by its `velocity` for `dt` seconds. Whether it met anything; the error
    /// says why it cannot move.
    pub(crate) fn slide(
        &mut self,
        bodies: &mut Bodies<S>,
        tree: &mut SceneTree,
        h: Handle<Node>,
        dt: f64,
    ) -> Result<bool, String> {
        let id = character(bodies, tree, h, "move_and_slide")?;
        if dt <= 0.0 {
            return Ok(false);
        }
        let velocity = S::vector(tree, h, "velocity").unwrap_or(S::ZERO);
        let before = self.stance(h).and_then(|s| s.floor).map(|f| f.0);
        let ridden = before.map_or(S::ZERO, |f| bodies.world.ridden(f, id));
        let walked = bodies.world.walk(id, velocity, dt as f32, before, tree, h);
        let Some(mut walked) = walked else {
            return Err("move_and_slide: velocity is not a number".to_string());
        };
        if before.is_some() && walked.floor.is_none() {
            walked.velocity = walked.velocity
                + match number(tree, h, "platform_on_leave") {
                    Some(1.0) => S::rise(tree, h, ridden),
                    Some(2.0) => S::ZERO,
                    _ => ridden,
                };
        }
        bodies.show(tree, h, true);
        let stance = Stance {
            floor: walked.floor,
            wall: walked.wall,
            ceiling: walked.ceiling,
        };
        for (key, value) in [
            ("velocity", walked.velocity.into()),
            ("on_floor", Variant::Bool(stance.floor.is_some())),
            ("on_wall", Variant::Bool(stance.wall)),
            ("on_ceiling", Variant::Bool(stance.ceiling)),
        ] {
            let _ = tree.set_property(h, key, value);
        }
        self.stances.insert(h, stance);
        Ok(walked.met)
    }
}

impl<S: Space> Stance<S> {
    pub(crate) fn on_floor(&self) -> bool {
        self.floor.is_some()
    }
    pub(crate) fn on_wall(&self) -> bool {
        self.wall
    }
    pub(crate) fn on_ceiling(&self) -> bool {
        self.ceiling
    }
    pub(crate) fn floor_normal(&self) -> S::Vector {
        self.floor.map_or(S::ZERO, |f| f.1)
    }
}

fn character<S: Space>(
    bodies: &mut Bodies<S>,
    tree: &SceneTree,
    h: Handle<Node>,
    what: &str,
) -> Result<S::Id, String> {
    if kind_in::<S>(tree, h) != Some("CharacterBody") {
        let kind = S::ENDING;
        return Err(format!("{what}: this node is not a CharacterBody{kind}"));
    }
    bodies
        .body_of(tree, h)
        .ok_or_else(|| format!("{what}: this node has no usable shape or place"))
}

/// Moves a character by `motion` until something is in the way, which is returned.
pub(crate) fn collide<S: Space>(
    bodies: &mut Bodies<S>,
    tree: &mut SceneTree,
    h: Handle<Node>,
    motion: S::Vector,
) -> Result<Variant, String> {
    let id = character(bodies, tree, h, "move_and_collide")?;
    let (travel, hit) = bodies.world.free_way(id, motion, tree, h);
    if !bodies.world.shift(id, travel) {
        return Err("move_and_collide: that is not a place it can go to".to_string());
    }
    bodies.show(tree, h, false);
    Ok(hit.map_or(Variant::Nil, |hit| {
        let mut found = met(bodies, tree, &hit);
        found.insert("travel".to_string(), travel.into());
        Variant::Dict(found)
    }))
}
