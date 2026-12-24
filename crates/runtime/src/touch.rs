// SPDX-License-Identifier: MIT
//! `TouchScreenButton`: a picture on the screen that holds an input action while it is touched.
//! `VirtualJoystick`: a stick that holds four actions as strongly as it is pushed.

use crate::controls::{hidden, Signal, CLICK};
use orbe_core::{Handle, Variant};
use orbe_input::InputState;
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use std::collections::{BTreeMap, HashMap, HashSet};

const KIND: &str = "TouchScreenButton";
const STICK: &str = "VirtualJoystick";

/// The side of a button that has neither a size nor a picture.
const SIDE: f32 = 64.0;

/// What the buttons know from one update to the next.
#[derive(Default)]
pub(crate) struct Touch {
    /// The buttons being touched.
    held: HashSet<Handle<Node>>,
    /// The sticks being pushed and where their middle is, in their own coordinates.
    sticks: HashMap<Handle<Node>, Vec2>,
    /// The sizes of the pictures the front end has read, by the path that names them.
    pictures: HashMap<String, Vec2>,
}

/// Where the pointer is and what it does.
pub(crate) struct Pointer<'a> {
    pub input: &'a InputState,
    /// In the scene.
    pub world: Vec2,
    /// On the screen, for the buttons of a canvas layer.
    pub screen: Vec2,
}

impl Touch {
    pub(crate) fn set_picture(&mut self, path: &str, size: Vec2) {
        // Asked again every frame: only a new picture costs anything.
        if self.pictures.get(path) != Some(&size) {
            self.pictures.insert(path.to_string(), size);
        }
    }

    /// Presses and lets go of buttons. Returns their signals and the actions they hold.
    pub(crate) fn step(
        &mut self,
        tree: &mut SceneTree,
        at: &Pointer,
        still: &HashSet<Handle<Node>>,
    ) -> (Vec<Signal>, BTreeMap<String, f32>) {
        let buttons: Vec<Handle<Node>> = tree
            .subtree(tree.root())
            .into_iter()
            .filter(|h| tree.node(*h).is_some_and(|n| n.kind() == KIND))
            .collect();
        self.held.retain(|h| buttons.contains(h));
        let mut signals = Vec::new();
        let mut actions = BTreeMap::new();
        for h in buttons {
            let inside = !still.contains(&h) && !hidden(tree, h) && self.touches(tree, h, at);
            let was = self.held.contains(&h);
            let slid_in = matches!(tree.property(h, "passby_press"), Some(Variant::Bool(true)));
            let now = inside
                && if was {
                    at.input.held(CLICK)
                } else {
                    at.input.went_down(CLICK) || slid_in && at.input.held(CLICK)
                };
            if now != was {
                if now {
                    self.held.insert(h);
                } else {
                    self.held.remove(&h);
                }
                signals.push(Signal {
                    node: h,
                    name: if now { "_pressed" } else { "_released" },
                    arg: None,
                });
            }
            let _ = tree.set_property(h, "pressed", Variant::Bool(now));
            if now {
                if let Some(Variant::Str(action)) = tree.property(h, "action") {
                    if !action.is_empty() {
                        actions.insert(action.clone(), 1.0);
                    }
                }
            }
        }
        self.push_sticks(tree, at, still, &mut actions);
        (signals, actions)
    }

    /// Moves the sticks under the pointer. A stick's `stick` property is where it is pushed
    /// to, at most length 1, and each of its four actions is held that far.
    fn push_sticks(
        &mut self,
        tree: &mut SceneTree,
        at: &Pointer,
        still: &HashSet<Handle<Node>>,
        actions: &mut BTreeMap<String, f32>,
    ) {
        let sticks: Vec<Handle<Node>> = tree
            .subtree(tree.root())
            .into_iter()
            .filter(|h| tree.node(*h).is_some_and(|n| n.kind() == STICK))
            .collect();
        self.sticks.retain(|h, _| sticks.contains(h));
        for h in sticks {
            let number = |key: &str, or: f32| match tree.property(h, key) {
                Some(Variant::Float(f)) => *f as f32,
                Some(Variant::Int(i)) => *i as f32,
                _ => or,
            };
            let radius = (number("joystick_size", 100.0) / 2.0).max(1.0);
            let reach = radius * number("clampzone_ratio", 1.0).max(0.01);
            let dead = number("deadzone_ratio", 0.0).clamp(0.0, 0.99);
            let mode = number("joystick_mode", 0.0) as i32;
            let size = self.size(tree, h);
            let ratio = match tree.property(h, "initial_offset_ratio") {
                Some(Variant::Vec2(v)) => *v,
                _ => Vec2::new(0.5, 0.5),
            };
            let home = Vec2::new(size.x * ratio.x, size.y * ratio.y);
            let pointer = (!still.contains(&h) && !hidden(tree, h) && at.input.held(CLICK))
                .then(|| local_point(tree, h, at))
                .flatten();
            let mut push = Vec2::ZERO;
            let mut middle = home;
            match pointer {
                Some(p) => {
                    let start = self.sticks.get(&h).copied().or_else(|| {
                        let inside = p.x >= 0.0 && p.y >= 0.0 && p.x < size.x && p.y < size.y;
                        (at.input.went_down(CLICK) && inside).then_some(if mode == 0 {
                            home
                        } else {
                            p
                        })
                    });
                    if let Some(start) = start {
                        middle = start;
                        let mut away = Vec2::new(p.x - middle.x, p.y - middle.y);
                        let length = away.length();
                        // A following stick is dragged along by a finger that goes too far.
                        if mode == 2 && length > reach {
                            let beyond = (length - reach) / length;
                            middle =
                                Vec2::new(middle.x + away.x * beyond, middle.y + away.y * beyond);
                            away = Vec2::new(p.x - middle.x, p.y - middle.y);
                        }
                        let length = away.length();
                        let far = (length / reach).min(1.0);
                        if far > dead && length > 0.0 {
                            let kept = (far - dead) / (1.0 - dead);
                            push = Vec2::new(away.x / length * kept, away.y / length * kept);
                        }
                        self.sticks.insert(h, middle);
                    }
                }
                None => {
                    self.sticks.remove(&h);
                }
            }
            for (key, or, strength) in [
                ("action_left", "ui_left", -push.x),
                ("action_right", "ui_right", push.x),
                ("action_up", "ui_up", -push.y),
                ("action_down", "ui_down", push.y),
            ] {
                let action = match tree.property(h, key) {
                    Some(Variant::Str(a)) => a.clone(),
                    _ => or.to_string(),
                };
                if !action.is_empty() && strength > 0.0 {
                    let held = actions.entry(action).or_insert(0.0);
                    *held = held.max(strength);
                }
            }
            let held = self.sticks.contains_key(&h);
            let _ = tree.set_property(h, "pressed", Variant::Bool(held));
            let _ = tree.set_property(h, "stick", Variant::Vec2(push));
            let _ = tree.set_property(h, "stick_middle", Variant::Vec2(middle));
        }
    }

    /// Whether the pointer is over the button, whose top left corner is at its place.
    fn touches(&self, tree: &SceneTree, h: Handle<Node>, at: &Pointer) -> bool {
        let Some(p) = local_point(tree, h, at) else {
            return false;
        };
        let size = self.size(tree, h);
        p.x >= 0.0 && p.y >= 0.0 && p.x < size.x && p.y < size.y
    }

    fn size(&self, tree: &SceneTree, h: Handle<Node>) -> Vec2 {
        if let Some(Variant::Vec2(s)) = tree.property(h, "size") {
            if s.x > 0.0 && s.y > 0.0 {
                return *s;
            }
        }
        match tree.property(h, "texture_normal") {
            Some(Variant::Str(path)) => self.pictures.get(path).copied(),
            _ => None,
        }
        .unwrap_or(Vec2::new(SIDE, SIDE))
    }
}

/// Where the pointer is in the node's own coordinates.
fn local_point(tree: &SceneTree, h: Handle<Node>, at: &Pointer) -> Option<Vec2> {
    let world = orbe_collision::world_transform(tree, h);
    let (to_scene, pointer) = match orbe_ui::canvas_layer(tree, h) {
        // A layer starts from its offset on the screen, whatever holds it.
        Some(layer) => {
            let offset = match tree.property(layer, "offset") {
                Some(Variant::Vec2(o)) => *o,
                _ => Vec2::ZERO,
            };
            let out = orbe_collision::world_transform(tree, layer).inverse()?;
            let p = Vec2::new(at.screen.x - offset.x, at.screen.y - offset.y);
            (out.then(world), p)
        }
        None => (world, at.world),
    };
    Some(to_scene.inverse()?.apply(pointer))
}
