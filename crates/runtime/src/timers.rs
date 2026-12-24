// SPDX-License-Identifier: MIT
//! `Timer` nodes: counting down in game time and telling the scene when time is up.
//!
//! A timer node has these properties:
//!
//! | Property | Meaning |
//! |---|---|
//! | `wait_time` | Seconds between timeouts, `1` by default; a value that is not a number above 0.001 counts as that |
//! | `one_shot` | Whether it stops after one timeout, `false` by default |
//! | `autostart` | Whether it starts with the game, `false` by default |
//! | `running` | Set it to `true` (from a script, an animation, the editor) to start the timer, to `false` to stop it; it reads `false` again after a one-shot timeout |
//! | `time_left` | Seconds until the next timeout, written by the runtime |
//! | `timeouts` | How many timeouts there have been, written by the runtime |
//!
//! At each timeout the node's own script (if it has one) gets a call to `_timeout()`. Timers a
//! script brings in with `spawn` are watched too.

use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneTree};

/// The node kind that counts down.
pub const KIND: &str = "Timer";

/// Smallest wait, in seconds; a timer cannot fire faster than this however it is set.
pub const MIN_WAIT: f64 = 0.001;
/// Most timeouts one timer reports in one update, so a tiny wait and a long frame cannot stall the
/// game.
pub const MAX_FIRES_PER_UPDATE: u32 = 100;

struct Timer {
    node: Handle<Node>,
    active: bool,
    left: f64,
}

/// The timers of a running game.
#[derive(Default)]
pub(crate) struct Timers {
    timers: Vec<Timer>,
}

fn flag(tree: &SceneTree, h: Handle<Node>, key: &str) -> bool {
    matches!(tree.property(h, key), Some(Variant::Bool(true)))
}

fn wait_time(tree: &SceneTree, h: Handle<Node>) -> f64 {
    let v = match tree.property(h, "wait_time") {
        Some(Variant::Float(v)) => *v,
        Some(Variant::Int(v)) => *v as f64,
        _ => 1.0,
    };
    if v.is_finite() {
        v.clamp(MIN_WAIT, 1.0e9)
    } else {
        1.0
    }
}

impl Timers {
    /// Watches the node at `h` if it is a timer.
    pub(crate) fn watch(&mut self, tree: &mut SceneTree, h: Handle<Node>) {
        if tree.node(h).map(Node::kind) != Some(KIND) {
            return;
        }
        if flag(tree, h, "autostart") {
            let _ = tree.set_property(h, "running", Variant::Bool(true));
        }
        self.timers.push(Timer {
            node: h,
            active: false,
            left: 0.0,
        });
    }

    /// Keeps only the timers of nodes that moved to another tree, each where it was.
    pub(crate) fn carry(&mut self, moved: &crate::globals::Moved) {
        self.timers.retain_mut(|t| match moved.get(&t.node) {
            Some(new) => {
                t.node = *new;
                true
            }
            None => false,
        });
    }

    /// Advances every timer by `dt` seconds and returns how many times each one timed out.
    /// Those of the nodes in `still` wait.
    pub(crate) fn step(
        &mut self,
        tree: &mut SceneTree,
        dt: f64,
        still: &std::collections::HashSet<Handle<Node>>,
    ) -> Vec<(Handle<Node>, u32)> {
        self.timers.retain(|t| tree.node(t.node).is_some());
        let mut fired = Vec::new();
        for t in &mut self.timers {
            let h = t.node;
            if still.contains(&h) {
                continue;
            }
            let wait = wait_time(tree, h);
            let asked = flag(tree, h, "running");
            if asked && !t.active {
                t.active = true;
                t.left = wait;
            } else if !asked {
                t.active = false;
            }
            let mut fires = 0;
            if t.active {
                t.left -= dt;
                while t.left <= 0.0 && fires < MAX_FIRES_PER_UPDATE {
                    fires += 1;
                    if flag(tree, h, "one_shot") {
                        t.active = false;
                        break;
                    }
                    t.left += wait;
                }
                if t.active && t.left <= 0.0 {
                    // Too far behind to catch up.
                    t.left = wait;
                }
            }
            let _ = tree.set_property(h, "running", Variant::Bool(t.active));
            let left = if t.active { t.left.max(0.0) } else { 0.0 };
            let _ = tree.set_property(h, "time_left", Variant::Float(left));
            if fires > 0 {
                let before = match tree.property(h, "timeouts") {
                    Some(Variant::Int(n)) => *n,
                    _ => 0,
                };
                let _ = tree.set_property(
                    h,
                    "timeouts",
                    Variant::Int(before.saturating_add(i64::from(fires))),
                );
                fired.push((h, fires));
            }
        }
        fired
    }
}
