// SPDX-License-Identifier: MIT
//! Physics bodies declared in the scene.
//!
//! A `RigidBody2D` node is a dynamic body and a `StaticBody2D` node never moves. Properties:
//! `shape` (`"box"`, the default, or `"circle"`), `size` (a `vec2`, for boxes), `radius` (circles),
//! `density`, `restitution`, `friction`, `position`, `rotation` and `velocity`. The root's
//! `gravity` (a `vec2`, default `(0, 980)`) sets gravity. The body's `position` is its world
//! position, so bodies belong directly under a root without a transform of its own.
//!
//! After every physics step the dynamic bodies' `position`, `rotation` and `velocity` are written
//! back to their nodes. A script may change `velocity` (a jump, a push); changes to `position` of a
//! dynamic body are overwritten by the simulation.

use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_physics::{BodyDef, BodyId, BodyKind, Shape, World};
use orbe_scene::{Node, SceneTree};

/// Seconds simulated per physics step.
const STEP: f64 = 1.0 / 60.0;
/// Most steps one update may run; the rest of the time is dropped.
const MAX_STEPS: u32 = 8;
const DEFAULT_GRAVITY: Vec2 = Vec2 { x: 0.0, y: 980.0 };

struct Linked {
    node: Handle<Node>,
    body: BodyId,
    dynamic: bool,
    velocity: Vec2,
}

/// The physics world of a running game and the nodes it drives.
pub(crate) struct Bodies {
    world: World,
    linked: Vec<Linked>,
    carry: f64,
    problems: Vec<String>,
}

fn number(v: Option<&Variant>) -> Option<f32> {
    match v? {
        Variant::Float(f) => Some(*f as f32),
        Variant::Int(i) => Some(*i as f32),
        _ => None,
    }
}

fn vec2(v: Option<&Variant>) -> Option<Vec2> {
    match v? {
        Variant::Vec2(v) => Some(*v),
        _ => None,
    }
}

impl Bodies {
    /// Reads every body node of the scene.
    pub(crate) fn new(tree: &SceneTree) -> Bodies {
        let gravity = vec2(tree.property(tree.root(), "gravity")).unwrap_or(DEFAULT_GRAVITY);
        let mut bodies = Bodies {
            world: World::new(gravity),
            linked: Vec::new(),
            carry: 0.0,
            problems: Vec::new(),
        };
        for h in tree.subtree(tree.root()) {
            let Some(node) = tree.node(h) else { continue };
            let kind = match node.kind() {
                "RigidBody2D" => BodyKind::Dynamic,
                "StaticBody2D" => BodyKind::Static,
                _ => continue,
            };
            let shape = match tree.property(h, "shape") {
                Some(Variant::Str(s)) if s == "circle" => Shape::Circle {
                    radius: number(tree.property(h, "radius")).unwrap_or(16.0),
                },
                _ => {
                    let size = vec2(tree.property(h, "size")).unwrap_or(Vec2::new(32.0, 32.0));
                    Shape::Box {
                        half: Vec2::new(size.x * 0.5, size.y * 0.5),
                    }
                }
            };
            let position = vec2(tree.property(h, "position")).unwrap_or(Vec2::ZERO);
            let mut def = BodyDef::new(kind, shape, position);
            def.angle = number(tree.property(h, "rotation")).unwrap_or(0.0);
            def.density = number(tree.property(h, "density")).unwrap_or(def.density);
            def.restitution = number(tree.property(h, "restitution")).unwrap_or(def.restitution);
            def.friction = number(tree.property(h, "friction")).unwrap_or(def.friction);
            let velocity = vec2(tree.property(h, "velocity")).unwrap_or(Vec2::ZERO);
            def.linear_velocity = velocity;
            match bodies.world.add_body(def) {
                Ok(body) => bodies.linked.push(Linked {
                    node: h,
                    body,
                    dynamic: kind == BodyKind::Dynamic,
                    velocity,
                }),
                Err(e) => {
                    let path = tree.path_of(h).unwrap_or_default();
                    bodies.problems.push(format!("{path}: {e:?}"));
                }
            }
        }
        bodies
    }

    pub(crate) fn len(&self) -> usize {
        self.linked.len()
    }

    pub(crate) fn problems(&self) -> &[String] {
        &self.problems
    }

    /// Advances the simulation by `dt` seconds and writes the results to the scene.
    pub(crate) fn step(&mut self, tree: &mut SceneTree, dt: f64) {
        let world = &mut self.world;
        self.linked.retain(|l| {
            let alive = tree.node(l.node).is_some();
            if !alive {
                world.remove_body(l.body);
            }
            alive
        });
        // Honour velocities that scripts changed since the last write-back.
        for l in self.linked.iter_mut().filter(|l| l.dynamic) {
            if let Some(v) = vec2(tree.property(l.node, "velocity")) {
                if v != l.velocity && v.x.is_finite() && v.y.is_finite() {
                    self.world.set_linear_velocity(l.body, v);
                }
            }
        }
        self.carry += dt;
        let mut steps = 0;
        while self.carry >= STEP && steps < MAX_STEPS {
            self.world.step(STEP as f32);
            self.carry -= STEP;
            steps += 1;
        }
        if steps == MAX_STEPS {
            self.carry = 0.0;
        }
        if steps == 0 {
            return;
        }
        for l in self.linked.iter_mut().filter(|l| l.dynamic) {
            let Some(body) = self.world.body(l.body) else {
                continue;
            };
            l.velocity = body.linear_velocity();
            let _ = tree.set_property(l.node, "position", Variant::Vec2(body.position()));
            let _ = tree.set_property(l.node, "rotation", Variant::Float(f64::from(body.angle())));
            let _ = tree.set_property(l.node, "velocity", Variant::Vec2(l.velocity));
        }
    }
}
