// SPDX-License-Identifier: MIT
//! What an `AnimationTree` plays: a tree of nodes that mix the animations of a player.
//!
//! `tree_root` is one node, and each node is one of these:
//!
//! | Node | What it plays |
//! |---|---|
//! | `"walk"` | that animation of the player |
//! | `{ type: "blend", a, b, amount }` | from the node `a` (0) to the node `b` (1) |
//! | `{ type: "add", a, b, amount, rest }` | `a`, with `amount` of how far `b` has moved on top: from the start of the animation `rest`, or without it from its own start |
//! | `{ type: "space", points: [{ at, node }], position, in_step, cycle }` | what is around `position` among nodes that stand on a line (`at` is a number) or a plane (`at` is a vector). With `in_step` they all go through their animations together, however long each is: in `cycle` seconds, or without it in the average of those that are heard |
//! | `{ type: "once", a, shot, fire, fade_in, fade_out }` | `a`, and `shot` over it once whenever the parameter `fire` is set to true |
//! | `{ type: "speed", a, by }` | `a`, that many times as fast |
//! | `{ start, states: { name: node }, transitions, name }` | one of its states at a time |
//!
//! What is not heard in a blend, a space or under a shot stands still, and goes on from there; with
//! `sync` it plays on in silence.
//!
//! A transition is `{ from, to, condition, at_end, fade, auto }`. It happens when its `condition` is
//! true and, for `at_end`, when the state is over or has only `fade` seconds left; the two states are
//! mixed for `fade` seconds. With `auto` = false only `travel` makes it. A state starts from its
//! beginning.
//!
//! `amount`, `position`, `by` and `fire` are values, or the name of a parameter: the property
//! `parameters/<name>` of the tree, which scripts write. `fire` can also be a number: 1 fires and
//! 2 stops the shot. A condition is the property `conditions/<name>`, or the parameter of that name.
//! Setting `travel` to a state moves the machine at the root there, through the fade of the
//! transition that leads there, and the tree writes `current_state`. A machine inside another node
//! does the same with `travel/<name>` and `current_state/<name>` when it has a `name`.
//!
//! An animation shows its start in the step it begins. A machine shows the state it is in and then
//! decides, so a change is seen from the next step on, and one change ends before another begins.
//!
//! An animation is read from the player the first time the tree plays it.
//!
//! The tree plays by itself while it is active: its player only lends it the animations, and says
//! in `current_animation`, `is_playing` and `current_animation_position` what the tree plays when
//! that is one animation alone.

use crate::animation::{decode, num, string, text};
use orbe_anim::{shares, Animation, Event, Pose};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;

const MAX_STATES: usize = 256;
const MAX_TRANSITIONS: usize = 1024;
const MAX_POINTS: usize = 64;
/// Most nodes inside each other, and most in one step.
const MAX_NESTED: usize = 24;
const MAX_NODES: usize = 1024;
/// Most seconds a mix may last.
const MAX_FADE: f32 = 60.0;

type Dict = BTreeMap<String, Variant>;

/// What a node of the tree remembers from one step to the next.
enum Memory {
    /// Where an animation is.
    Clock(f32),
    Machine {
        state: String,
        fading: Option<Fade>,
    },
    /// How long a shot has been going, and how long it had left.
    Shot {
        gone: f32,
        left: f32,
    },
}

/// A state that is being left.
struct Fade {
    from: String,
    gone: f32,
    whole: f32,
}

/// One tree as it plays.
#[derive(Default)]
pub(crate) struct Graph {
    memory: BTreeMap<String, Memory>,
    /// The animations that were asked for; none for those that are not there.
    animations: BTreeMap<String, Option<Animation>>,
}

/// What a node plays in one step.
#[derive(Default)]
struct Out {
    pose: Pose,
    /// Seconds until it is over; without end when it repeats.
    left: f32,
    /// The animation and its time, when it is one alone.
    alone: Option<(String, f32)>,
}

/// One step of one tree.
struct Step<'a> {
    graph: &'a mut Graph,
    tree: &'a mut SceneTree,
    this: Handle<Node>,
    player: Handle<Node>,
    nodes: usize,
    /// Whether what is being played now is heard at all.
    heard: bool,
    /// What the animations that are heard came by.
    events: Vec<Event>,
}

fn part<'a>(d: &'a Dict, key: &str) -> &'a Variant {
    d.get(key).unwrap_or(&Variant::Nil)
}

fn fade(d: &Dict, key: &str) -> f32 {
    num(d.get(key)).unwrap_or(0.0).clamp(0.0, MAX_FADE)
}

/// Whether what a node plays goes on while it is not heard.
fn goes_on(d: &Dict) -> bool {
    matches!(d.get("sync"), Some(Variant::Bool(true)))
}

/// How much of a mix of `whole` seconds is done after `gone`.
fn done(gone: f32, whole: f32) -> f32 {
    if whole > 0.0 {
        (gone / whole).clamp(0.0, 1.0)
    } else {
        1.0
    }
}

impl Graph {
    /// Moves the tree node `this` on by `dt` seconds and gives the scene what it plays. Returns
    /// what it came by, or `None` when it did not play: without a root or a player.
    pub(crate) fn step(
        &mut self,
        tree: &mut SceneTree,
        this: Handle<Node>,
        player: Handle<Node>,
        dt: f32,
    ) -> Option<Vec<Event>> {
        let root = match tree.property(this, "tree_root") {
            Some(root @ (Variant::Dict(_) | Variant::Str(_))) => root.clone(),
            _ => return None,
        };
        let speed = num(tree.property(player, "speed_scale")).unwrap_or(1.0);
        let mut step = Step {
            graph: self,
            tree,
            this,
            player,
            nodes: 0,
            heard: true,
            events: Vec::new(),
        };
        let out = step.node(&root, "", dt * speed.clamp(-1000.0, 1000.0), 0);
        let events = std::mem::take(&mut step.events);
        let from = tree.node(player).and_then(Node::parent).unwrap_or(player);
        out.pose.apply(tree, from);
        let (name, time) = out.alone.unwrap_or_default();
        let _ = tree.set_property(player, "current_animation", Variant::Str(name));
        let _ = tree.set_property(player, "is_playing", Variant::Bool(out.left > 0.0));
        let time = Variant::Float(f64::from(time));
        let _ = tree.set_property(player, "current_animation_position", time);
        Some(events)
    }

    /// Forgets where everything at `key` and below it was.
    fn restart(&mut self, key: &str) {
        self.memory.retain(|k, _| {
            let rest = k.strip_prefix(key);
            !rest.is_some_and(|r| r.is_empty() || r.starts_with('/'))
        });
    }

    fn animation(
        &mut self,
        tree: &SceneTree,
        player: Handle<Node>,
        name: &str,
    ) -> Option<&Animation> {
        if !self.animations.contains_key(name) {
            let found = match tree.property(player, "animations") {
                Some(Variant::Dict(d)) => d.get(name).and_then(|a| decode(name, a)),
                _ => None,
            };
            self.animations.insert(name.to_string(), found);
        }
        self.animations.get(name)?.as_ref()
    }
}

impl Step<'_> {
    /// The value of a setting: itself, or that of the parameter it names.
    fn setting(&self, d: &Dict, key: &str) -> Variant {
        match d.get(key) {
            Some(Variant::Str(name)) => {
                let named = self.tree.property(self.this, &format!("parameters/{name}"));
                named.cloned().unwrap_or_default()
            }
            Some(v) => v.clone(),
            None => Variant::Nil,
        }
    }

    fn number(&self, d: &Dict, key: &str, default: f32) -> f32 {
        num(Some(&self.setting(d, key))).unwrap_or(default)
    }

    /// What goes into a mix with this weight. What is not heard stands still unless it goes on in
    /// silence (`how.1`).
    fn input(&mut self, node: &Variant, key: &str, how: (f32, bool), dt: f32, depth: usize) -> Out {
        let above = self.heard;
        self.heard = above && how.0 != 0.0;
        let dt = if self.heard || how.1 { dt } else { 0.0 };
        let out = self.node(node, key, dt, depth + 1);
        self.heard = above;
        out
    }

    /// What `node`, whose memory is under `key`, plays `dt` seconds after the last step.
    fn node(&mut self, node: &Variant, key: &str, dt: f32, depth: usize) -> Out {
        self.nodes += 1;
        if depth > MAX_NESTED || self.nodes > MAX_NODES {
            return Out::default();
        }
        let d = match node {
            Variant::Str(name) => return self.clip(name, key, dt),
            Variant::Dict(d) => d,
            _ => return Out::default(),
        };
        let inner = |name: &str| format!("{key}/{name}");
        match text(d, "type") {
            Some("blend") => {
                let amount = self.number(d, "amount", 0.0).clamp(0.0, 1.0);
                let on = goes_on(d);
                let a = self.input(part(d, "a"), &inner("a"), (1.0 - amount, on), dt, depth);
                let b = self.input(part(d, "b"), &inner("b"), (amount, on), dt, depth);
                mixed(vec![(a, 1.0 - amount), (b, amount)])
            }
            Some("add") => {
                let amount = self.number(d, "amount", 1.0);
                let on = goes_on(d);
                let a = self.input(part(d, "a"), &inner("a"), (1.0, on), dt, depth);
                let b = self.input(part(d, "b"), &inner("b"), (amount, on), dt, depth);
                // Without a pose to count from, `b` moves from its own start.
                let rest = match d.get("rest") {
                    Some(rest) => self.start_of(rest).or_nothing(&b.pose),
                    None => self.start_of(part(d, "b")),
                };
                Out {
                    pose: a.pose.add(&b.pose, &rest, amount),
                    left: a.left,
                    alone: None,
                }
            }
            Some("space") => self.space(d, key, dt, depth),
            Some("once") => self.once(d, key, dt, depth),
            Some("speed") => {
                let by = self.number(d, "by", 1.0).clamp(-1000.0, 1000.0);
                let mut out = self.node(part(d, "a"), &inner("a"), dt * by, depth + 1);
                if by != 0.0 {
                    out.left /= by.abs();
                } else if out.left > 0.0 {
                    out.left = f32::INFINITY;
                }
                out
            }
            Some("machine") | None => self.machine(d, key, dt, depth),
            Some(_) => Out::default(),
        }
    }

    /// The pose at the start of the animation `node` names; nothing for any other node.
    fn start_of(&mut self, node: &Variant) -> Pose {
        let Variant::Str(name) = node else {
            return Pose::default();
        };
        let animation = self.graph.animation(self.tree, self.player, name);
        animation.map(|a| Pose::of(a, 0.0)).unwrap_or_default()
    }

    fn clip(&mut self, name: &str, key: &str, dt: f32) -> Out {
        let last = match self.graph.memory.get(key) {
            Some(Memory::Clock(t)) => Some(*t),
            _ => None,
        };
        let Some(a) = self.graph.animation(self.tree, self.player, name) else {
            return Out::default();
        };
        // Backwards it starts at its end.
        let first = if dt < 0.0 { a.length() } else { 0.0 };
        // The step it starts in shows that, and the next one moves on.
        let time = a.wrap(last.map_or(first, |t| t + dt));
        let left = match (a.looping(), dt < 0.0) {
            (true, _) => f32::INFINITY,
            (false, true) => time,
            (false, false) => a.length() - time,
        };
        let out = Out {
            pose: Pose::of(a, time),
            left,
            alone: Some((name.to_string(), time)),
        };
        if self.heard {
            let (from, by) = last.map_or((first, 0.0), |t| (t, dt));
            let passed = a.passed(from, by, last.is_none());
            self.events.extend(passed.into_iter().cloned());
        }
        self.graph
            .memory
            .insert(key.to_string(), Memory::Clock(time));
        out
    }

    fn space(&mut self, d: &Dict, key: &str, dt: f32, depth: usize) -> Out {
        let place = |v: &Variant| match v {
            Variant::Vec2(v) => Some(*v),
            v => num(Some(v)).map(|x| Vec2::new(x, 0.0)),
        };
        let Some(Variant::Array(all)) = d.get("points") else {
            return Out::default();
        };
        let points = all.iter().take(MAX_POINTS).filter_map(|p| match p {
            Variant::Dict(p) => Some((place(part(p, "at"))?, part(p, "node"))),
            _ => None,
        });
        let (places, nodes): (Vec<Vec2>, Vec<&Variant>) = points.unzip();
        let at = place(&self.setting(d, "position")).unwrap_or(Vec2::ZERO);
        let weights = shares(&places, at);
        let length = |step: &mut Self, node: &Variant| match node {
            Variant::Str(name) => {
                let a = step.graph.animation(step.tree, step.player, name);
                a.map(Animation::length)
            }
            _ => None,
        };
        let synced = matches!(d.get("in_step"), Some(Variant::Bool(true)));
        let on = synced || goes_on(d);
        // In step, all of them take a cycle, or as long as the average of those that are heard.
        let mut common = num(d.get("cycle")).unwrap_or(0.0);
        if synced && common <= 0.0 {
            common = 0.0;
            for (node, w) in nodes.iter().zip(&weights) {
                common += length(self, node).unwrap_or(0.0) * w;
            }
        }
        let mut outs = Vec::with_capacity(nodes.len());
        for (i, (node, w)) in nodes.into_iter().zip(weights).enumerate() {
            let own = if synced { length(self, node) } else { None };
            let dt = match own {
                Some(own) if common > 0.0 => dt * own / common,
                _ => dt,
            };
            outs.push((
                self.input(node, &format!("{key}/{i}"), (w, on), dt, depth),
                w,
            ));
        }
        mixed(outs)
    }

    fn once(&mut self, d: &Dict, key: &str, dt: f32, depth: usize) -> Out {
        let shot_key = format!("{key}/shot");
        let own = format!("{key}/once");
        let mut starts = false;
        if let Some(name) = text(d, "fire") {
            let property = format!("parameters/{name}");
            let (fires, none) = match self.tree.property(self.this, &property) {
                Some(Variant::Bool(true)) => (true, Variant::Bool(false)),
                Some(Variant::Int(1)) => (true, Variant::Int(0)),
                Some(Variant::Int(2)) => (false, Variant::Int(0)),
                _ => (false, Variant::Nil),
            };
            if none != Variant::Nil {
                let _ = self.tree.set_property(self.this, &property, none);
                self.graph.restart(&shot_key);
                let left = if fires { f32::INFINITY } else { 0.0 };
                starts = fires;
                // One that is already going starts again without coming in again.
                let gone = match self.graph.memory.get(&own) {
                    Some(Memory::Shot { gone, left }) if *left > 0.0 => *gone,
                    _ => 0.0,
                };
                let shot = Memory::Shot { gone, left };
                self.graph.memory.insert(own.clone(), shot);
            }
        }
        let (gone, had) = match self.graph.memory.get(&own) {
            Some(Memory::Shot { gone, left }) if *left > 0.0 => (*gone, *left),
            _ => return self.node(part(d, "a"), &format!("{key}/a"), dt, depth + 1),
        };
        let shot = self.node(part(d, "shot"), &shot_key, dt, depth + 1);
        let left = shot.left;
        // It comes in, and goes out again before its end. How loud it is was settled by the step
        // before.
        let weight = done(gone, fade(d, "fade_in")).min(done(had, fade(d, "fade_out")));
        let gone = if starts { gone } else { gone + dt.abs() };
        self.graph.memory.insert(own, Memory::Shot { gone, left });
        let how = (1.0 - weight, goes_on(d));
        let under = self.input(part(d, "a"), &format!("{key}/a"), how, dt, depth);
        let rest = under.left;
        let mut out = mixed(vec![(under, 1.0 - weight), (shot, weight)]);
        out.left = rest.max(left);
        out
    }

    fn machine(&mut self, d: &Dict, key: &str, dt: f32, depth: usize) -> Out {
        let Some(Variant::Dict(states)) = d.get("states") else {
            return Out::default();
        };
        if states.len() > MAX_STATES {
            return Out::default();
        }
        let named = |word: &str| match text(d, "name") {
            _ if key.is_empty() => Some(word.to_string()),
            Some(name) => Some(format!("{word}/{name}")),
            None => None,
        };
        let empty = Vec::new();
        let transitions = match d.get("transitions") {
            Some(Variant::Array(all)) => all,
            _ => &empty,
        };
        let leading = |from: &str| {
            let all = transitions.iter().take(MAX_TRANSITIONS);
            let from = from.to_string();
            all.filter_map(move |t| match t {
                Variant::Dict(t) if text(t, "from") == Some(from.as_str()) => {
                    Some((t, text(t, "to").filter(|to| states.contains_key(*to))?))
                }
                _ => None,
            })
        };
        let own = format!("{key}/machine");
        let (mut state, mut fading) = match self.graph.memory.remove(&own) {
            Some(Memory::Machine { state, fading }) => (state, fading),
            _ => match text(d, "start") {
                Some(start) => (start.to_string(), None),
                None => return Out::default(),
            },
        };
        let travel = named("travel");
        let place = |state: &str| format!("{key}/states/{state}");
        // A state with nothing in it is left at once, so the step shows the first that plays.
        let mut passed = 0;
        while part(states, &state) == &Variant::Nil && passed < states.len() {
            let ways: Vec<_> = leading(&state).collect();
            let Some((_, to)) = self.next(&ways, states, travel.as_deref(), f32::INFINITY) else {
                break;
            };
            self.graph.restart(&place(&to));
            (state, fading) = (to, None);
            passed += 1;
        }
        let mut out = self.node(part(states, &state), &place(&state), dt, depth + 1);
        let left = out.left;
        if let Some(f) = &mut fading {
            f.gone += dt.abs();
            let there = done(f.gone, f.whole);
            if there < 1.0 {
                let old = self.node(part(states, &f.from), &place(&f.from), dt, depth + 1);
                out = mixed(vec![(old, 1.0 - there), (out, there)]);
                out.left = left;
            } else {
                fading = None;
            }
        }
        // What is decided now shows from the next step on, and one change ends before another.
        if fading.is_none() {
            let ways: Vec<_> = leading(&state).collect();
            if let Some((whole, to)) = self.next(&ways, states, travel.as_deref(), left) {
                if to != state && whole > 0.0 {
                    fading = Some(Fade {
                        from: state,
                        gone: 0.0,
                        whole,
                    });
                }
                self.graph.restart(&place(&to));
                state = to;
            }
        }
        if let Some(property) = named("current_state") {
            let state = Variant::Str(state.clone());
            let _ = self.tree.set_property(self.this, &property, state);
        }
        let memory = Memory::Machine { state, fading };
        self.graph.memory.insert(own, memory);
        out
    }

    /// Where a machine goes from a state with these ways out and `left` seconds to play, and the
    /// seconds the change takes. What `travel` asks for goes first.
    fn next(
        &mut self,
        ways: &[(&Dict, &str)],
        states: &Dict,
        travel: Option<&str>,
        left: f32,
    ) -> Option<(f32, String)> {
        if let Some(property) = travel {
            let to = string(self.tree, self.this, property);
            if !to.is_empty() {
                let none = Variant::Str(String::new());
                let _ = self.tree.set_property(self.this, property, none);
            }
            if states.contains_key(&to) {
                let way = ways.iter().find(|(_, end)| *end == to);
                return Some((way.map_or(0.0, |(t, _)| fade(t, "fade")), to));
            }
        }
        ways.iter().find_map(|(t, to)| {
            if matches!(t.get("auto"), Some(Variant::Bool(false))) {
                return None;
            }
            let whole = fade(t, "fade");
            let on = text(t, "condition").is_none_or(|c| {
                ["conditions", "parameters"].iter().any(|of| {
                    let property = format!("{of}/{c}");
                    self.tree.property(self.this, &property) == Some(&Variant::Bool(true))
                })
            });
            let waits = matches!(t.get("at_end"), Some(Variant::Bool(true)));
            (on && (!waits || left <= whole)).then(|| (whole, (*to).to_string()))
        })
    }
}

/// Several things at once, each heard by its weight. It lasts as long as the longest that is heard.
fn mixed(outs: Vec<(Out, f32)>) -> Out {
    let mut heard: Vec<(Out, f32)> = outs.into_iter().filter(|(_, w)| *w > 0.0).collect();
    if heard.len() < 2 {
        return heard.pop().map(|(o, _)| o).unwrap_or_default();
    }
    let left = heard.iter().map(|(o, _)| o.left).fold(0.0, f32::max);
    Out {
        pose: Pose::average(heard.into_iter().map(|(o, w)| (o.pose, w))),
        left,
        alone: None,
    }
}
