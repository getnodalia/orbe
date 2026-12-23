// SPDX-License-Identifier: MIT
//! Joints declared in the scene: `PinJoint2D`, `DampedSpringJoint2D` and `GrooveJoint2D`.
//!
//! `node_a` and `node_b` are the paths of the two bodies from the joint; one left empty ties the
//! other to the scene itself. The two do not collide with each other unless `disable_collision`
//! is `false`. The joint holds them as they are when the game starts, at the joint's own place.
//!
//! | Kind | Properties |
//! |---|---|
//! | `PinJoint2D` | `softness`; `angular_limit_enabled`, `angular_limit_lower`, `angular_limit_upper`; `motor_enabled`, `motor_target_velocity` |
//! | `DampedSpringJoint2D` | `length` (50, down from the joint), `rest_length` (0 for the same), `stiffness` (20), `damping` (1) |
//! | `GrooveJoint2D` | `length` (50, down from the joint), `initial_offset` (25), where the second body starts along it |

use orbe_collision::{digest, flag, number, world_transform};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_physics::{BodyId, JointDef, JointId, JointKind, PhysicsError, World};
use orbe_scene::{Node, SceneTree};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

struct Tied {
    joint: Option<JointId>,
    /// What it was made from.
    print: u64,
}

/// The joints of the scene that are in the physics world.
#[derive(Default)]
pub(crate) struct Joints {
    tied: HashMap<Handle<Node>, Tied>,
}

fn is_joint(kind: &str) -> bool {
    matches!(kind, "PinJoint2D" | "DampedSpringJoint2D" | "GrooveJoint2D")
}

/// The node a joint names: `Some(None)` when it names none, `None` when there is no such node.
fn named(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<Option<Handle<Node>>> {
    match tree.property(h, key) {
        Some(Variant::Str(path)) if !path.is_empty() => tree.find(h, path).map(Some),
        _ => Some(None),
    }
}

fn motor(tree: &SceneTree, h: Handle<Node>) -> Option<f32> {
    flag(tree, h, "motor_enabled", false)
        .then(|| number(tree, h, "motor_target_velocity").unwrap_or(0.0))
}

fn kind_of(tree: &SceneTree, h: Handle<Node>) -> Option<JointKind> {
    let world = world_transform(tree, h);
    let at = world.origin;
    let set = |key: &str, default: f32| number(tree, h, key).unwrap_or(default);
    let down = |by: f32| world.apply(Vec2::new(0.0, by));
    Some(match tree.node(h)?.kind() {
        "PinJoint2D" => JointKind::Pin {
            at,
            softness: set("softness", 0.0),
            limits: flag(tree, h, "angular_limit_enabled", false).then(|| {
                (
                    set("angular_limit_lower", 0.0),
                    set("angular_limit_upper", 0.0),
                )
            }),
            motor: motor(tree, h),
        },
        "DampedSpringJoint2D" => {
            let to = down(set("length", 50.0));
            let rest = set("rest_length", 0.0);
            JointKind::Spring {
                from: at,
                to,
                rest: if rest == 0.0 {
                    (to - at).length()
                } else {
                    rest
                },
                stiffness: set("stiffness", 20.0),
                damping: set("damping", 1.0),
            }
        }
        "GrooveJoint2D" => JointKind::Groove {
            from: at,
            to: down(set("length", 50.0)),
            at: down(set("initial_offset", 25.0)),
        },
        _ => return None,
    })
}

fn print(tree: &SceneTree, h: Handle<Node>, a: Option<BodyId>, b: Option<BodyId>) -> u64 {
    let mut hasher = DefaultHasher::new();
    (a, b).hash(&mut hasher);
    for key in [
        "disable_collision",
        "softness",
        "angular_limit_enabled",
        "angular_limit_lower",
        "angular_limit_upper",
        "length",
        "rest_length",
        "stiffness",
        "damping",
        "initial_offset",
    ] {
        digest(tree.property(h, key), &mut hasher);
    }
    hasher.finish()
}

impl Joints {
    /// Brings the joints up to date with the scene; `body` gives a node's body. Returns those that
    /// could not be made and why.
    pub(crate) fn sync(
        &mut self,
        world: &mut World,
        tree: &SceneTree,
        body: &dyn Fn(Handle<Node>) -> Option<BodyId>,
    ) -> Vec<(Handle<Node>, PhysicsError)> {
        self.tied.retain(|h, t| {
            let stays = tree.node(*h).is_some();
            if let Some(j) = t.joint.filter(|_| !stays) {
                world.remove_joint(j);
            }
            stays
        });
        let mut wrong = Vec::new();
        for h in tree.subtree(tree.root()) {
            if !tree.node(h).is_some_and(|n| is_joint(n.kind())) {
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
            let print = print(tree, h, a, b);
            if let Some(t) = self.tied.get(&h).filter(|t| t.print == print) {
                if let Some(j) = t.joint.filter(|j| world.joint(*j).is_some()) {
                    world.drive(j, motor(tree, h));
                    continue;
                }
                if t.joint.is_none() {
                    continue;
                }
            }
            if let Some(j) = self.tied.remove(&h).and_then(|t| t.joint) {
                world.remove_joint(j);
            }
            let mut joint = None;
            if a.is_some() || b.is_some() {
                if let Some(kind) = kind_of(tree, h) {
                    let collide = !flag(tree, h, "disable_collision", true);
                    match world.add_joint(JointDef {
                        kind,
                        a,
                        b,
                        collide,
                    }) {
                        Ok(id) => joint = Some(id),
                        Err(e) => wrong.push((h, e)),
                    }
                }
            }
            self.tied.insert(h, Tied { joint, print });
        }
        wrong
    }
}
