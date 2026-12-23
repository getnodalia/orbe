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
//! With `playback_default_blend_time` a new animation comes in over that many seconds instead of at
//! once. `interpolation` can also be "cubic", or "jump": a "step" that leaves the property as it is
//! until its first key.
//!
//! An `AnimationTree` mixes the animations of a player (`anim_player` is the path to it) by what its
//! `tree_root` says; see the `blending` module. Without a player it plays its own `animations`.
//! `active` = false pauses it and gives the player back to itself.
//!
//! Not yet: method and audio tracks, and bones. The importer writes bezier curves out as keys.

use crate::blending::Graph;
use orbe_anim::{Animation, Interpolation, Key, Player, Pose, Track};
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

/// The running animation players and trees of a scene.
#[derive(Default)]
pub(crate) struct Animations {
    players: Vec<Running>,
    graphs: Vec<(Handle<Node>, Graph)>,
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
        let (Some(node), Some(property)) = (text(t, "node"), text(t, "property")) else {
            continue;
        };
        let mode = match text(t, "interpolation") {
            Some("step") => Interpolation::Step,
            Some("jump") => Interpolation::Jump,
            Some("cubic") => Interpolation::Cubic,
            _ => Interpolation::Linear,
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

pub(crate) fn string(tree: &SceneTree, h: Handle<Node>, key: &str) -> String {
    match tree.property(h, key) {
        Some(Variant::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

impl Animations {
    /// Advances every tree by `dt`, and every player that no tree plays.
    pub(crate) fn step(&mut self, tree: &mut SceneTree, dt: f32) {
        let all = tree.subtree(tree.root());
        let kind = |h: &Handle<Node>, k: &str| tree.node(*h).is_some_and(|n| n.kind() == k);
        let trees: Vec<Handle<Node>> = all.iter().copied().filter(|h| kind(h, TREE)).collect();
        let players: Vec<Handle<Node>> = all.iter().copied().filter(|h| kind(h, PLAYER)).collect();
        self.graphs.retain(|(h, _)| trees.contains(h));
        self.players.retain(|p| players.contains(&p.node));
        let mut taken = Vec::new();
        for t in trees {
            if let Some(p) = self.graph(tree, t, dt) {
                taken.push(p);
            }
        }
        for p in players {
            if !taken.contains(&p) {
                self.player(tree, p, dt);
            }
        }
    }

    /// Plays the tree at `t`. Returns the player it plays, or `None` when it does not play.
    fn graph(&mut self, tree: &mut SceneTree, t: Handle<Node>, dt: f32) -> Option<Handle<Node>> {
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
        graph.step(tree, t, player, dt).then_some(player)
    }

    fn player(&mut self, tree: &mut SceneTree, p: Handle<Node>, dt: f32) {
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
        if want != run.name {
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
                pl.advance(dt);
                let mut pose = Pose::of(pl.animation(), pl.time());
                if let Some((old, gone)) = run.leaving.as_mut() {
                    *gone += dt;
                    if *gone < blend {
                        old.set_speed(speed);
                        old.advance(dt);
                        pose = Pose::of(old.animation(), old.time()).mix(pose, *gone / blend);
                    } else {
                        run.leaving = None;
                    }
                }
                pose.apply(tree, root);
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
