// SPDX-License-Identifier: MIT
//! The bodies and areas under the pointer.
//!
//! | Property | Meaning |
//! |---|---|
//! | `input_ray_pickable` | Whether a 3D body or area feels the pointer; `true` by default |
//! | `input_capture_on_drag` | Whether one that is pressed goes on being told of the pointer until it is released, wherever it goes |
//! | `input_pickable` | The same as the first for 2D ones; `false` by default |
//!
//! Their scripts get `_mouse_entered()`, `_mouse_exited()` and, for each press and move over them,
//! `_input_event(event)`: what `_input` gets, with the `place` of the scene that the pointer is on
//! and the `normal` out of the surface there. Whoever is connected to those signals hears them
//! too. The nearest thing to the camera takes the pointer, and a 2D one before any 3D one; a
//! control that answers the pointer keeps it from both.

use crate::animation::Called;
use crate::controls::hidden;
use crate::space::{kind_in, Motion, Physics, Space};
use crate::spawning::listeners;
use orbe_collision::flag;
use orbe_core::{Handle, Variant};
use orbe_math::{Vec2, Vec3};
use orbe_physics::World as Flat;
use orbe_physics3d::World as Deep;
use orbe_scene::{Node, SceneTree};
use std::collections::HashSet;

/// Most bodies that do not feel the pointer that it is looked for behind.
const MOST_PASSED: usize = 32;
/// Most nodes that are looked at besides the bodies of the 3D world.
const MOST_LOOKED: usize = 2048;

/// Where the pointer is.
pub(crate) struct Pointer {
    /// In the 2D scene.
    pub flat: Vec2,
    /// From where and up to where the 3D camera looks through it.
    pub deep: Option<(Vec3, Vec3)>,
    /// Whether something else has it.
    pub taken: bool,
}

/// What the pointer is on.
struct Met {
    node: Handle<Node>,
    place: Variant,
    normal: Variant,
}

/// Which body the pointer is on, and which one holds it.
#[derive(Default)]
pub(crate) struct Pointing {
    over: Option<Handle<Node>>,
    held: Option<Handle<Node>>,
}

/// A world with only the shapes of `h` in it, where it stands.
fn alone<S: Space>(tree: &SceneTree, h: Handle<Node>) -> Option<S> {
    let mut world = S::empty();
    let still = (S::ZERO, S::Spin::default());
    world
        .make(None, tree, h, Motion::Static, S::pose(tree, h), still)
        .ok()?;
    Some(world)
}

/// The 2D body or area at a place, the last of the scene when there are several.
fn flat(tree: &SceneTree, at: Vec2) -> Option<Met> {
    let feels = |h: &Handle<Node>| {
        kind_in::<Flat>(tree, *h).is_some()
            && flag(tree, *h, "input_pickable", false)
            && !hidden(tree, *h)
    };
    let all = tree.subtree(tree.root()).into_iter().filter(feels);
    let node = all
        .take(MOST_LOOKED)
        .filter(|h| {
            let world: Option<Flat> = alone(tree, *h);
            world.is_some_and(|w| w.around(at, u32::MAX, &[]).is_some())
        })
        .last()?;
    Some(Met {
        node,
        place: Variant::Vec2(at),
        normal: Variant::Vec2(Vec2::ZERO),
    })
}

/// The first 3D body or area on a straight way that feels the pointer.
fn deep(tree: &SceneTree, physics: &Physics<Deep>, (from, to): (Vec3, Vec3)) -> Option<Met> {
    let feels = |h: Handle<Node>| flag(tree, h, "input_ray_pickable", true) && !hidden(tree, h);
    let mut best: Option<(f32, Met)> = None;
    let mut passed = Vec::new();
    while passed.len() < MOST_PASSED {
        let bodies = &physics.bodies;
        let Some(hit) = Space::ray(&bodies.world, from, to, u32::MAX, &passed) else {
            break;
        };
        if let Some(node) = bodies.owner(hit.body).filter(|h| feels(*h)) {
            let met = Met {
                node,
                place: Variant::Vec3(hit.point),
                normal: Variant::Vec3(hit.normal),
            };
            best = Some((hit.fraction, met));
            break;
        }
        passed.push(hit.body);
    }
    let areas = tree.subtree(tree.root()).into_iter();
    let areas = areas.filter(|h| kind_in::<Deep>(tree, *h) == Some("Area") && feels(*h));
    for node in areas.take(MOST_LOOKED) {
        let world: Option<Deep> = alone(tree, node);
        let hit = world.and_then(|w| Space::ray(&w, from, to, u32::MAX, &[]));
        let Some(hit) = hit else { continue };
        if best.as_ref().is_none_or(|(near, _)| hit.fraction < *near) {
            let met = Met {
                node,
                place: Variant::Vec3(hit.point),
                normal: Variant::Vec3(hit.normal),
            };
            best = Some((hit.fraction, met));
        }
    }
    best.map(|(_, met)| met)
}

/// Whether an event of the devices is one of the pointer, and then whether it presses (`true`),
/// releases (`false`) or only moves.
fn of_pointer(event: &Variant) -> Option<Option<bool>> {
    let Variant::Dict(parts) = event else {
        return None;
    };
    match parts.get("type") {
        Some(Variant::Str(t)) if t == "mouse_motion" => Some(None),
        Some(Variant::Str(t)) if t == "mouse_button" => {
            Some(Some(parts.get("pressed") == Some(&Variant::Bool(true))))
        }
        _ => None,
    }
}

impl Pointing {
    /// Finds what the pointer is on, and what that and the one it was on are told of `events`.
    pub(crate) fn step(
        &mut self,
        tree: &mut SceneTree,
        physics: &Physics<Deep>,
        pointer: &Pointer,
        events: &[Variant],
        still: &HashSet<Handle<Node>>,
    ) -> Vec<Called> {
        let met = (!pointer.taken)
            .then(|| {
                flat(tree, pointer.flat)
                    .or_else(|| pointer.deep.and_then(|way| deep(tree, physics, way)))
            })
            .flatten()
            .filter(|met| !still.contains(&met.node));
        let mut out = Vec::new();
        let mut tell = |tree: &mut SceneTree, node, signal: &str, args: Vec<Variant>| {
            listeners(tree, node, signal, &args, &mut out);
            out.push(Called {
                node,
                name: format!("_{signal}"),
                args,
            });
        };
        let over = met.as_ref().map(|met| met.node);
        if over != self.over {
            if let Some(old) = self.over.filter(|h| tree.node(*h).is_some()) {
                tell(tree, old, "mouse_exited", Vec::new());
            }
            if let Some(new) = over {
                tell(tree, new, "mouse_entered", Vec::new());
            }
            self.over = over;
        }
        self.held = self.held.filter(|h| tree.node(*h).is_some());
        for event in events {
            let Some(press) = of_pointer(event) else {
                continue;
            };
            let Some(to) = self.held.or(over) else {
                continue;
            };
            if let Variant::Dict(parts) = event {
                let mut parts = parts.clone();
                // One that holds the pointer may no longer be under it.
                let here = met.as_ref().filter(|met| met.node == to);
                let (place, normal) = here.map_or((Variant::Nil, Variant::Nil), |met| {
                    (met.place.clone(), met.normal.clone())
                });
                parts.insert("place".to_string(), place);
                parts.insert("normal".to_string(), normal);
                tell(tree, to, "input_event", vec![Variant::Dict(parts)]);
            }
            match press {
                Some(true) if flag(tree, to, "input_capture_on_drag", false) => {
                    self.held = Some(to);
                }
                Some(false) => self.held = None,
                _ => {}
            }
        }
        out
    }
}
