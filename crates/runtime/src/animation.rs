// SPDX-License-Identifier: MIT
//! `AnimationPlayer` and `AnimationTree` nodes at run time.
//!
//! An `AnimationPlayer` keeps its animations in the property `animations`: a dictionary from a
//! name to `{ length, loop, tracks }`, where `tracks` is an array of
//! `{ node, property, interpolation ("linear" or "step"), keys: [{ time, value }] }` and `node` is
//! a path from the player's parent. Setting `current_animation` plays that animation from its start
//! (an empty name stops it); `autoplay` names the one that starts with the scene; `speed_scale`
//! scales time. The player writes `is_playing` and `current_animation_position`. When an animation
//! that does not loop comes to its end, the player calls its script's `_animation_finished()`, which is
//! a signal too.
//!
//! A track without a `property` makes things happen to its node: a key `{ time, call, args }` calls
//! the function `call` of the node's script, if it has one, and a key `{ time, play }` lets the node,
//! an `AudioStreamPlayer`, play that sound. They happen when the animation comes by their time, also
//! at its start and at its end, before `_process`. What an `AnimationTree` does not let be heard makes
//! nothing happen.
//!
//! With `playback_default_blend_time` a new animation comes in over that many seconds instead of at
//! once. `interpolation` can also be "cubic", or "jump": a "step" that leaves the property as it is
//! until its first key.
//!
//! An `AnimationTree` mixes the animations of a player (`anim_player` is the path to it) by what its
//! `tree_root` says; see the `blending` module. Without a player it plays its own `animations`.
//! `active` = false pauses it and gives the player back to itself.
//!
//! Not yet: bones. The importer writes bezier curves out as keys.

use crate::blending::Graph;
use orbe_anim::{Animation, Event, Interpolation, Key, Player, Pose, Side, Track, What};
use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;

const PLAYER: &str = "AnimationPlayer";
const TREE: &str = "AnimationTree";
/// Most seconds an animation may take to come in.
const MAX_BLEND: f32 = 60.0;

struct Running {
    node: Handle<Node>,
    name: String,
    player: Option<Player>,
    /// The animation that is going out, and for how long it has been.
    leaving: Option<(Player, f32)>,
    seen: bool,
}

/// A function of a script to call.
pub(crate) struct Called {
    /// The node whose script has it.
    pub node: Handle<Node>,
    pub name: String,
    pub args: Vec<Variant>,
}

/// Most calls in one update.
const MAX_CALLS: usize = 4096;

/// Lets `events` happen to the nodes they name from `root`: sounds at once, and calls once the
/// scripts have their turn.
fn happen(tree: &mut SceneTree, root: Handle<Node>, events: Vec<Event>, calls: &mut Vec<Called>) {
    for event in events {
        let Some(node) = tree.find(root, &event.node) else {
            continue;
        };
        match event.what {
            What::Call { name, args } if calls.len() < MAX_CALLS => {
                calls.push(Called { node, name, args });
            }
            What::Call { .. } => {}
            What::Play(stream) => {
                let _ = tree.set_property(node, "stream", Variant::Str(stream));
                let _ = tree.set_property(node, "playing", Variant::Bool(true));
            }
        }
    }
}

/// Moves `player` on and returns what it comes by. It `starts` in its first step.
fn moved(player: &mut Player, dt: f32, starts: bool) -> Vec<Event> {
    if !player.playing() {
        return Vec::new();
    }
    let (from, by) = (player.time(), dt * player.speed());
    let events = player.animation().passed(from, by, starts);
    let events = events.into_iter().cloned().collect();
    player.advance(dt);
    events
}

/// The running animation players and trees of a scene.
#[derive(Default)]
pub(crate) struct Animations {
    players: Vec<Running>,
    graphs: Vec<(Handle<Node>, Graph)>,
    /// The players whose animation came to its end in the last step.
    ended: Vec<Handle<Node>>,
}

pub(crate) fn num(v: Option<&Variant>) -> Option<f32> {
    match v {
        Some(Variant::Float(f)) if f.is_finite() => Some(*f as f32),
        Some(Variant::Int(i)) => Some(*i as f32),
        _ => None,
    }
}

pub(crate) fn text<'a>(d: &'a BTreeMap<String, Variant>, k: &str) -> Option<&'a str> {
    match d.get(k) {
        Some(Variant::Str(s)) => Some(s.as_str()),
        _ => None,
    }
}

/// The animation kept as `v` in the `animations` of a player, under `name`.
pub fn decode_animation(name: &str, v: &Variant) -> Option<Animation> {
    decode(name, v)
}

pub(crate) fn decode(name: &str, v: &Variant) -> Option<Animation> {
    let Variant::Dict(d) = v else { return None };
    let length = num(d.get("length"))?;
    let looping = matches!(d.get("loop"), Some(Variant::Bool(true)));
    let mut anim = Animation::new(name, length, looping).ok()?;
    let Some(Variant::Array(tracks)) = d.get("tracks") else {
        return Some(anim);
    };
    for t in tracks {
        let Variant::Dict(t) = t else { continue };
        let Some(node) = text(t, "node") else {
            continue;
        };
        let Some(property) = text(t, "property") else {
            for event in events(node, t.get("keys")) {
                let _ = anim.add_event(event);
            }
            continue;
        };
        let mode = Interpolation::named(text(t, "interpolation").unwrap_or_default());
        let (keys, (eases, slopes)): (Vec<Key>, (Vec<f32>, Vec<_>)) = match t.get("keys") {
            Some(Variant::Array(ks)) => ks
                .iter()
                .filter_map(|k| match k {
                    Variant::Dict(k) => Some((
                        Key {
                            time: num(k.get("time"))?,
                            value: k.get("value")?.clone(),
                        },
                        (
                            num(k.get("transition")).unwrap_or(1.0),
                            Side::BOTH.map(|side| k.get(side.field()).cloned()),
                        ),
                    )),
                    _ => None,
                })
                .unzip(),
            _ => continue,
        };
        if let Ok(track) = Track::new(node, property, mode, keys) {
            let _ = anim.add_track(track.with_eases(eases).with_slopes(slopes));
        }
    }
    Some(anim)
}

/// The keys of a track that makes things happen.
fn events(node: &str, keys: Option<&Variant>) -> Vec<Event> {
    let Some(Variant::Array(keys)) = keys else {
        return Vec::new();
    };
    let read = |k: &Variant| {
        let Variant::Dict(k) = k else { return None };
        let what = match (text(k, "call"), text(k, "play")) {
            (Some(name), _) => What::Call {
                name: name.to_string(),
                args: match k.get("args") {
                    Some(Variant::Array(args)) => args.clone(),
                    _ => Vec::new(),
                },
            },
            (None, stream) => What::Play(stream?.to_string()),
        };
        Some(Event {
            time: num(k.get("time"))?,
            node: node.to_string(),
            what,
        })
    };
    keys.iter().filter_map(read).collect()
}

pub(crate) fn string(tree: &SceneTree, h: Handle<Node>, key: &str) -> String {
    match tree.property(h, key) {
        Some(Variant::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

impl Animations {
    /// Advances every tree by `dt`, and every player that no tree plays. Returns what they call.
    /// Takes the players that finished since the last time.
    pub(crate) fn take_ended(&mut self) -> Vec<Handle<Node>> {
        std::mem::take(&mut self.ended)
    }

    /// Those of the nodes in `still` wait.
    pub(crate) fn step(
        &mut self,
        tree: &mut SceneTree,
        dt: f32,
        still: &std::collections::HashSet<Handle<Node>>,
    ) -> Vec<Called> {
        let mut calls = Vec::new();
        let all = tree.subtree(tree.root());
        let kind = |h: &Handle<Node>, k: &str| tree.node(*h).is_some_and(|n| n.kind() == k);
        let trees: Vec<Handle<Node>> = all.iter().copied().filter(|h| kind(h, TREE)).collect();
        let players: Vec<Handle<Node>> = all.iter().copied().filter(|h| kind(h, PLAYER)).collect();
        self.graphs.retain(|(h, _)| trees.contains(h));
        self.players.retain(|p| players.contains(&p.node));
        let mut taken = Vec::new();
        for t in trees {
            if still.contains(&t) {
                // The player it plays waits with it.
                let path = string(tree, t, "anim_player");
                taken.extend(tree.find(t, &path));
                continue;
            }
            if let Some(p) = self.graph(tree, t, dt, &mut calls) {
                taken.push(p);
            }
        }
        for p in players {
            if !taken.contains(&p) && !still.contains(&p) {
                self.player(tree, p, dt, &mut calls);
            }
        }
        calls
    }

    /// Plays the tree at `t`. Returns the player it plays, or `None` when it does not play.
    fn graph(
        &mut self,
        tree: &mut SceneTree,
        t: Handle<Node>,
        dt: f32,
        calls: &mut Vec<Called>,
    ) -> Option<Handle<Node>> {
        if matches!(tree.property(t, "active"), Some(Variant::Bool(false))) {
            return None;
        }
        let path = string(tree, t, "anim_player");
        let player = if path.is_empty() {
            tree.property(t, "animations").map(|_| t)?
        } else {
            tree.find(t, &path)?
        };
        if player != t && tree.node(player)?.kind() != PLAYER {
            return None;
        }
        if !self.graphs.iter().any(|(h, _)| *h == t) {
            self.graphs.push((t, Graph::default()));
        }
        let (_, graph) = self.graphs.iter_mut().find(|(h, _)| *h == t)?;
        let events = graph.step(tree, t, player, dt)?;
        let from = tree.node(player).and_then(Node::parent).unwrap_or(player);
        happen(tree, from, events, calls);
        Some(player)
    }

    fn player(&mut self, tree: &mut SceneTree, p: Handle<Node>, dt: f32, calls: &mut Vec<Called>) {
        let at = match self.players.iter().position(|r| r.node == p) {
            Some(i) => i,
            None => {
                self.players.push(Running {
                    node: p,
                    name: String::new(),
                    player: None,
                    leaving: None,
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
        let starts = want != run.name;
        if starts {
            run.name = want.clone();
            let old = run.player.take();
            run.leaving = old.filter(|_| !want.is_empty()).map(|p| (p, 0.0));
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
        let blend = num(tree.property(p, "playback_default_blend_time")).unwrap_or(0.0);
        let blend = blend.clamp(0.0, MAX_BLEND);
        let root = tree.node(p).and_then(Node::parent).unwrap_or(p);
        let (playing, pos) = match run.player.as_mut() {
            Some(pl) => {
                pl.set_speed(speed);
                let was = pl.playing();
                let mut events = moved(pl, dt, starts);
                let mut pose = Pose::of(pl.animation(), pl.time());
                if let Some((old, gone)) = run.leaving.as_mut() {
                    *gone += dt;
                    if *gone < blend {
                        old.set_speed(speed);
                        events.splice(0..0, moved(old, dt, false));
                        pose = Pose::of(old.animation(), old.time()).mix(pose, *gone / blend);
                    } else {
                        run.leaving = None;
                    }
                }
                pose.apply(tree, root);
                happen(tree, root, events, calls);
                if was && !pl.playing() {
                    self.ended.push(p);
                }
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
