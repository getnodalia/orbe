// SPDX-License-Identifier: MIT
//! `TouchScreenButton`: a picture on the screen that holds an input action while it is touched.

use crate::controls::{hidden, Signal, CLICK};
use orbe_core::{Handle, Variant};
use orbe_input::InputState;
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use std::collections::{BTreeSet, HashMap, HashSet};

const KIND: &str = "TouchScreenButton";

/// The side of a button that has neither a size nor a picture.
const SIDE: f32 = 64.0;

/// What the buttons know from one update to the next.
#[derive(Default)]
pub(crate) struct Touch {
    /// The buttons being touched.
    held: HashSet<Handle<Node>>,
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
    ) -> (Vec<Signal>, BTreeSet<String>) {
        let buttons: Vec<Handle<Node>> = tree
            .subtree(tree.root())
            .into_iter()
            .filter(|h| tree.node(*h).is_some_and(|n| n.kind() == KIND))
            .collect();
        self.held.retain(|h| buttons.contains(h));
        let mut signals = Vec::new();
        let mut actions = BTreeSet::new();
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
                        actions.insert(action.clone());
                    }
                }
            }
        }
        (signals, actions)
    }

    /// Whether the pointer is over the button, whose top left corner is at its place.
    fn touches(&self, tree: &SceneTree, h: Handle<Node>, at: &Pointer) -> bool {
        let world = orbe_collision::world_transform(tree, h);
        let (to_scene, pointer) = match orbe_ui::canvas_layer(tree, h) {
            // A layer starts from its offset on the screen, whatever holds it.
            Some(layer) => {
                let offset = match tree.property(layer, "offset") {
                    Some(Variant::Vec2(o)) => *o,
                    _ => Vec2::ZERO,
                };
                let Some(out) = orbe_collision::world_transform(tree, layer).inverse() else {
                    return false;
                };
                let p = Vec2::new(at.screen.x - offset.x, at.screen.y - offset.y);
                (out.then(world), p)
            }
            None => (world, at.world),
        };
        let Some(back) = to_scene.inverse() else {
            return false;
        };
        let p = back.apply(pointer);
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
