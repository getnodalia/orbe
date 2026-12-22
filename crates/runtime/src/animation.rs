// SPDX-License-Identifier: MIT
//! `AnimationPlayer` and `AnimationTree` nodes at run time.
//!
//! An `AnimationPlayer` keeps its animations in the property `animations`: a dictionary from a
//! name to `{ length, loop, tracks }`, where `tracks` is an array of
//! `{ node, property, interpolation ("linear" or "step"), keys: [{ time, value }] }` and `node` is
//! a path from the player's parent. Setting `current_animation` plays that animation from its start
//! (an empty name stops it); `autoplay` names the one that starts with the scene; `speed_scale`
//! scales time. The player writes `is_playing` and `current_animation_position`.
//!
//! An `AnimationTree` is a state machine over a player (`anim_player` is the path to it). Its
//! `tree_root` is `{ start, states: { state: animation }, transitions: [{ from, to, condition,
//! at_end }] }`. A transition fires when its `condition` is true (the tree's bool property
//! `conditions/<condition>`) and, for `at_end`, the animation has finished. Setting `travel` to a
//! state name moves there at once. The tree writes `current_state`. `active` = false pauses it.
//!
//! Not yet: blending between animations, blend spaces, one-shot nodes, method and audio tracks,
//! bezier and cubic interpolation, and reading animation resources from imported scenes.

use orbe_anim::{Animation, Interpolation, Key, Player, Track};
use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;

const PLAYER: &str = "AnimationPlayer";
const TREE: &str = "AnimationTree";
const MAX_STATES: usize = 256;
const MAX_TRANSITIONS: usize = 1024;

struct Running {
    node: Handle<Node>,
    name: String,
    player: Option<Player>,
    seen: bool,
}

struct Machine {
    node: Handle<Node>,
    state: Option<String>,
}

/// The running animation players and state machines of a scene.
#[derive(Default)]
pub(crate) struct Animations {
    players: Vec<Running>,
    machines: Vec<Machine>,
}

fn num(v: Option<&Variant>) -> Option<f32> {
    match v {
        Some(Variant::Float(f)) if f.is_finite() => Some(*f as f32),
        Some(Variant::Int(i)) => Some(*i as f32),
        _ => None,
    }
}

fn text<'a>(d: &'a BTreeMap<String, Variant>, k: &str) -> Option<&'a str> {
    match d.get(k) {
        Some(Variant::Str(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn decode(name: &str, v: &Variant) -> Option<Animation> {
    let Variant::Dict(d) = v else { return None };
    let length = num(d.get("length"))?;
    let looping = matches!(d.get("loop"), Some(Variant::Bool(true)));
    let mut anim = Animation::new(name, length, looping).ok()?;
    let Some(Variant::Array(tracks)) = d.get("tracks") else {
        return Some(anim);
    };
    for t in tracks {
        let Variant::Dict(t) = t else { continue };
        let (Some(node), Some(property)) = (text(t, "node"), text(t, "property")) else {
            continue;
        };
        let mode = if text(t, "interpolation") == Some("step") {
            Interpolation::Step
        } else {
            Interpolation::Linear
        };
        let keys: Vec<Key> = match t.get("keys") {
            Some(Variant::Array(ks)) => ks
                .iter()
                .filter_map(|k| match k {
                    Variant::Dict(k) => Some(Key {
                        time: num(k.get("time"))?,
                        value: k.get("value")?.clone(),
                    }),
                    _ => None,
                })
                .collect(),
            _ => continue,
        };
        if let Ok(track) = Track::new(node, property, mode, keys) {
            let _ = anim.add_track(track);
        }
    }
    Some(anim)
}

fn string(tree: &SceneTree, h: Handle<Node>, key: &str) -> String {
    match tree.property(h, key) {
        Some(Variant::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

impl Animations {
    /// Advances every player by `dt` and every state machine by one step.
    pub(crate) fn step(&mut self, tree: &mut SceneTree, dt: f32) {
        let all = tree.subtree(tree.root());
        let kind = |h: &Handle<Node>, k: &str| tree.node(*h).is_some_and(|n| n.kind() == k);
        let trees: Vec<Handle<Node>> = all.iter().copied().filter(|h| kind(h, TREE)).collect();
        let players: Vec<Handle<Node>> = all.iter().copied().filter(|h| kind(h, PLAYER)).collect();
        self.machines.retain(|m| trees.contains(&m.node));
        self.players.retain(|p| players.contains(&p.node));
        for t in trees {
            self.machine(tree, t);
        }
        for p in players {
            self.player(tree, p, dt);
        }
    }

    fn machine(&mut self, tree: &mut SceneTree, t: Handle<Node>) {
        if matches!(tree.property(t, "active"), Some(Variant::Bool(false))) {
            return;
        }
        let Some(Variant::Dict(root)) = tree.property(t, "tree_root").cloned() else {
            return;
        };
        let path = string(tree, t, "anim_player");
        let Some(p) = tree
            .find(t, &path)
            .filter(|h| tree.node(*h).is_some_and(|n| n.kind() == PLAYER))
        else {
            return;
        };
        let Some(Variant::Dict(states)) = root.get("states") else {
            return;
        };
        if states.len() > MAX_STATES {
            return;
        }
        let at = match self.machines.iter().position(|m| m.node == t) {
            Some(i) => i,
            None => {
                self.machines.push(Machine {
                    node: t,
                    state: text(&root, "start").map(str::to_string),
                });
                self.machines.len() - 1
            }
        };
        let Some(m) = self.machines.get_mut(at) else {
            return;
        };
        let travel = string(tree, t, "travel");
        if !travel.is_empty() {
            if states.contains_key(&travel) {
                m.state = Some(travel);
            }
            let _ = tree.set_property(t, "travel", Variant::Str(String::new()));
        } else if let (Some(cur), Some(Variant::Array(ts))) =
            (m.state.clone(), root.get("transitions"))
        {
            let finished = !matches!(tree.property(p, "is_playing"), Some(Variant::Bool(true)));
            for tr in ts.iter().take(MAX_TRANSITIONS) {
                let Variant::Dict(tr) = tr else { continue };
                if text(tr, "from") != Some(cur.as_str()) {
                    continue;
                }
                let Some(to) = text(tr, "to").filter(|to| states.contains_key(*to)) else {
                    continue;
                };
                let on = match text(tr, "condition") {
                    Some(c) => matches!(
                        tree.property(t, &format!("conditions/{c}")),
                        Some(Variant::Bool(true))
                    ),
                    None => true,
                };
                let end = !matches!(tr.get("at_end"), Some(Variant::Bool(true))) || finished;
                if on && end {
                    m.state = Some(to.to_string());
                    break;
                }
            }
        }
        let Some(state) = m.state.clone() else { return };
        let anim = match states.get(&state) {
            Some(Variant::Str(a)) => a.clone(),
            _ => String::new(),
        };
        let _ = tree.set_property(t, "current_state", Variant::Str(state));
        if string(tree, p, "current_animation") != anim {
            let _ = tree.set_property(p, "current_animation", Variant::Str(anim));
        }
    }

    fn player(&mut self, tree: &mut SceneTree, p: Handle<Node>, dt: f32) {
        let at = match self.players.iter().position(|r| r.node == p) {
            Some(i) => i,
            None => {
                self.players.push(Running {
                    node: p,
                    name: String::new(),
                    player: None,
                    seen: false,
                });
                self.players.len() - 1
            }
        };
        let Some(run) = self.players.get_mut(at) else {
            return;
        };
        if !run.seen {
            run.seen = true;
            let auto = string(tree, p, "autoplay");
            if !auto.is_empty() && string(tree, p, "current_animation").is_empty() {
                let _ = tree.set_property(p, "current_animation", Variant::Str(auto));
            }
        }
        let want = string(tree, p, "current_animation");
        if want != run.name {
            run.name = want.clone();
            run.player = None;
            if !want.is_empty() {
                let anim = match tree.property(p, "animations") {
                    Some(Variant::Dict(d)) => d.get(&want).and_then(|a| decode(&want, a)),
                    _ => None,
                };
                run.player = anim.map(|a| {
                    let mut pl = Player::new(a);
                    pl.play();
                    pl
                });
            }
        }
        let speed = num(tree.property(p, "speed_scale")).unwrap_or(1.0);
        let root = tree.node(p).and_then(Node::parent).unwrap_or(p);
        let (playing, pos) = match run.player.as_mut() {
            Some(pl) => {
                pl.set_speed(speed);
                pl.advance(dt);
                pl.apply(tree, root);
                (pl.playing(), pl.time())
            }
            None => (false, 0.0),
        };
        let _ = tree.set_property(p, "is_playing", Variant::Bool(playing));
        let _ = tree.set_property(
            p,
            "current_animation_position",
            Variant::Float(f64::from(pos)),
        );
    }
}
