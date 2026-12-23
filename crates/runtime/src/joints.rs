// SPDX-License-Identifier: MIT
//! Joints declared in the scene: what ties two bodies together.
//!
//! `node_a` and `node_b` are the paths of the two bodies from the joint; one left empty ties the
//! other to the scene itself. The two do not collide with each other unless `disable_collision`
//! (`exclude_nodes_from_collision` in 3D) is `false`. The joint holds them as they are when the
//! game starts, at the joint's own place.
//!
//! | Kind | Properties |
//! |---|---|
//! | `PinJoint2D` | `softness`; `angular_limit_enabled`, `angular_limit_lower`, `angular_limit_upper`; `motor_enabled`, `motor_target_velocity` |
//! | `DampedSpringJoint2D` | `length` (50, down from the joint), `rest_length` (0 for the same), `stiffness` (20), `damping` (1) |
//! | `GrooveJoint2D` | `length` (50, down from the joint), `initial_offset` (25), where the second body starts along it |
//! | `PinJoint3D` | None: the bodies turn every way around it |
//! | `HingeJoint3D` | They turn around its z axis. `angular_limit/enable`, `/lower`, `/upper`; `motor/enable`, `/target_velocity`, `/max_impulse` (for each step) |
//! | `SliderJoint3D` | They slide along its x axis from `linear_limit/lower_distance` (-1) to `/upper_distance` (1), and turn around it from `angular_limit/lower_angle` to `/upper_angle` (both 0) |
//! | `ConeTwistJoint3D` | Their x axes swing up to `swing_span` (a quarter of a half turn) and twist up to `twist_span` (a half turn) |
//! | `Generic6DOFJoint3D` | For each of `x`, `y` and `z`: `linear_limit_x/enabled`, `/lower_distance`, `/upper_distance`; `angular_limit_x/enabled`, `/lower_angle`, `/upper_angle`; `linear_motor_x` and `angular_motor_x` with `/enabled`, `/target_velocity`, `/force_limit`; `linear_spring_x` and `angular_spring_x` with `/enabled`, `/stiffness`, `/damping`, `/equilibrium_point` |
//!
//! A limit whose lower end is above its upper one is no limit.

use crate::space::{Space, Wrong};
use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneTree};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

struct Tied<S: Space> {
    joint: Option<S::JointId>,
    /// What it was made from.
    print: u64,
}

/// The joints of the scene that are in the physics world.
pub(crate) struct Joints<S: Space> {
    tied: HashMap<Handle<Node>, Tied<S>>,
}

impl<S: Space> Default for Joints<S> {
    fn default() -> Joints<S> {
        Joints {
            tied: HashMap::new(),
        }
    }
}

/// The node a joint names: `Some(None)` when it names none, `None` when there is no such node.
fn named(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<Option<Handle<Node>>> {
    match tree.property(h, key) {
        Some(Variant::Str(path)) if !path.is_empty() => tree.find(h, path).map(Some),
        _ => Some(None),
    }
}

fn print<S: Space>(tree: &SceneTree, h: Handle<Node>, a: Option<S::Id>, b: Option<S::Id>) -> u64 {
    let mut hasher = DefaultHasher::new();
    (a, b).hash(&mut hasher);
    S::joint_print(tree, h, &mut hasher);
    hasher.finish()
}

impl<S: Space> Joints<S> {
    /// Brings the joints up to date with the scene; `body` gives a node's body. Returns those that
    /// could not be made and why.
    pub(crate) fn sync(
        &mut self,
        world: &mut S,
        tree: &SceneTree,
        nodes: &[Handle<Node>],
        body: &dyn Fn(Handle<Node>) -> Option<S::Id>,
    ) -> Wrong {
        self.tied.retain(|h, t| {
            let stays = tree.node(*h).is_some();
            if let Some(j) = t.joint.filter(|_| !stays) {
                world.untie(j);
            }
            stays
        });
        let mut wrong = Wrong::new();
        for &h in nodes {
            if !tree.node(h).is_some_and(|n| S::is_joint(n.kind())) {
                continue;
            }
            // Each end is a body, or the scene when the joint names none.
            let end = |key: &str| match named(tree, h, key) {
                Some(Some(n)) => body(n).map(Some),
                Some(None) => Some(None),
                None => None,
            };
            let ends = end("node_a").zip(end("node_b"));
            let (a, b) = ends.unwrap_or_default();
            let print = print::<S>(tree, h, a, b);
            if let Some(t) = self.tied.get(&h).filter(|t| t.print == print) {
                if let Some(j) = t.joint.filter(|j| world.tied(*j)) {
                    world.drive_joint(j, tree, h);
                    continue;
                }
                if t.joint.is_none() {
                    continue;
                }
            }
            if let Some(j) = self.tied.remove(&h).and_then(|t| t.joint) {
                world.untie(j);
            }
            let mut joint = None;
            if a.is_some() || b.is_some() {
                match world.tie(tree, h, a, b) {
                    Ok(id) => joint = Some(id),
                    Err(e) => wrong.push((h, e)),
                }
            }
            self.tied.insert(h, Tied { joint, print });
        }
        wrong
    }
}
