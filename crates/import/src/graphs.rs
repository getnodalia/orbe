// SPDX-License-Identifier: MIT
//! What an imported `AnimationTree` plays, as the `tree_root` that Orbe's runtime reads.
//!
//! The parameters keep their names, so what sets `parameters/Walk/blend_position` still does.

use crate::animations::Notes;
use crate::bodies::{number, used, Resources};
use crate::import::SubResource;
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{valid_property, Node, SceneTree};
use std::collections::BTreeMap;

type Dict = BTreeMap<String, Variant>;

const BREAKS_LOOP: &str = "break_loop_at_end";

const MAX_NESTED: usize = 20;
const MAX_NODES: usize = 1000;
const MAX_POINTS: usize = 64;

struct Reader<'a> {
    resources: &'a Resources,
    notes: &'a mut Notes,
    nodes: usize,
    /// The parameters whose usual value is not the one Orbe takes when there is none.
    usual: Vec<(String, Variant)>,
}

fn text(s: &str) -> Variant {
    Variant::Str(s.to_string())
}

fn dict<'a>(entries: impl IntoIterator<Item = (&'a str, Variant)>) -> Variant {
    let entries = entries.into_iter();
    Variant::Dict(entries.map(|(k, v)| (k.to_string(), v)).collect())
}

/// Turns the resources of the tree node `h` into a `tree_root`.
pub(crate) fn graph(
    tree: &mut SceneTree,
    h: Handle<Node>,
    resources: &Resources,
    notes: &mut Notes,
) {
    let Some(root) = tree.property(h, "tree_root").cloned() else {
        return;
    };
    let Some(root) = used(&root, resources) else {
        notes.say("the nodes of an AnimationTree are in another file".to_string());
        tree.remove_property(h, "tree_root");
        return;
    };
    let mut reader = Reader {
        resources,
        notes,
        nodes: 0,
        usual: Vec::new(),
    };
    let made = reader.node(root, "", 0);
    let usual = reader.usual;
    let _ = tree.set_property(h, "tree_root", made);
    for (key, value) in usual {
        if tree.property(h, &key).is_none() {
            let _ = tree.set_property(h, &key, value);
        }
    }
    // What plays a state machine is a part of the tree itself.
    let playback: Vec<String> = tree
        .node(h)
        .into_iter()
        .flat_map(|n| n.properties().keys())
        .filter(|k| k.starts_with("parameters/") && k.ends_with("playback"))
        .cloned()
        .collect();
    for key in playback {
        tree.remove_property(h, &key);
    }
}

/// Whether what is not heard plays on.
fn syncs(r: &SubResource) -> bool {
    r.properties.get("sync") == Some(&Variant::Bool(true))
}

impl Reader<'_> {
    /// The name of the parameter `own` of the node at `path`, for a setting to read.
    fn parameter(&mut self, path: &str, own: &str, usual: Variant) -> Variant {
        let name = if path.is_empty() {
            own.to_string()
        } else {
            format!("{path}/{own}")
        };
        let key = format!("parameters/{name}");
        if !valid_property(&key) {
            self.notes.say(format!(
                "`{name}` is not a name a parameter can have; it keeps its usual value"
            ));
            return usual;
        }
        self.usual.push((key, usual));
        Variant::Str(name)
    }

    fn inner(&mut self, value: Option<&Variant>, path: &str, depth: usize) -> Variant {
        let resources = self.resources;
        match value.and_then(|v| used(v, resources)) {
            Some(node) => self.node(node, path, depth + 1),
            None => {
                if value.is_some() {
                    self.notes
                        .say(format!("the animation node `{path}` is in another file"));
                }
                Variant::Nil
            }
        }
    }

    fn node(&mut self, r: &SubResource, path: &str, depth: usize) -> Variant {
        self.nodes += 1;
        if depth > MAX_NESTED || self.nodes > MAX_NODES {
            self.notes
                .say("an AnimationTree has too many nodes; the rest was left out".to_string());
            return Variant::Nil;
        }
        match r.kind.as_str() {
            "AnimationNodeAnimation" => {
                let name = match r.properties.get("animation") {
                    Some(Variant::Str(s)) => text(s),
                    _ => Variant::Nil,
                };
                if r.properties.get("play_mode").and_then(number) == Some(1.0) {
                    return dict([
                        ("type", text("speed")),
                        ("a", name),
                        ("by", Variant::Float(-1.0)),
                    ]);
                }
                name
            }
            "AnimationNodeBlendTree" => self.wired(r, path, depth),
            "AnimationNodeBlendSpace1D" | "AnimationNodeBlendSpace2D" => self.space(r, path, depth),
            "AnimationNodeStateMachine" => self.machine(r, path, depth),
            kind => {
                self.notes
                    .say(format!("Orbe has no `{kind}`; it plays nothing"));
                Variant::Nil
            }
        }
    }

    fn space(&mut self, r: &SubResource, path: &str, depth: usize) -> Variant {
        let flat = r.kind.ends_with("1D");
        let mut points = Vec::new();
        for i in 0..MAX_POINTS {
            let own = format!("blend_point_{i}");
            let Some(node) = r.properties.get(&format!("{own}/node")) else {
                break;
            };
            let at = r.properties.get(&format!("{own}/pos")).cloned();
            let at = at.unwrap_or(if flat {
                Variant::Float(0.0)
            } else {
                Variant::Vec2(Vec2::ZERO)
            });
            let below = join(path, &i.to_string());
            let node = self.inner(Some(node), &below, depth);
            points.push(dict([("at", at), ("node", node)]));
        }
        if r.properties
            .get("blend_mode")
            .and_then(number)
            .unwrap_or(0.0)
            != 0.0
        {
            self.notes.say(format!(
                "the blend space `{path}` jumps between its points; in Orbe it mixes them"
            ));
        }
        let usual = if flat {
            Variant::Float(0.0)
        } else {
            Variant::Vec2(Vec2::ZERO)
        };
        let position = self.parameter(path, "blend_position", usual);
        let mode = r
            .properties
            .get("sync_mode")
            .and_then(number)
            .unwrap_or(0.0);
        let mut space = vec![
            ("type", text("space")),
            ("points", Variant::Array(points)),
            ("position", position),
            ("sync", Variant::Bool(syncs(r) || mode == 1.0)),
            ("in_step", Variant::Bool(mode >= 2.0)),
        ];
        if let (true, Some(cycle)) = (mode == 3.0, r.properties.get("cyclic_length")) {
            space.push(("cycle", cycle.clone()));
        }
        dict(space)
    }

    /// A blend tree: from its output back through what is connected to it.
    fn wired(&mut self, r: &SubResource, path: &str, depth: usize) -> Variant {
        let mut wires: BTreeMap<(String, i64), String> = BTreeMap::new();
        if let Some(Variant::Array(all)) = r.properties.get("node_connections") {
            for wire in all.as_chunks::<3>().0 {
                if let [Variant::Str(to), Variant::Int(slot), Variant::Str(from)] = wire {
                    wires.insert((to.clone(), *slot), from.clone());
                }
            }
        }
        self.wire(r, &wires, "output", 0, path, depth)
    }

    fn wire(
        &mut self,
        r: &SubResource,
        wires: &BTreeMap<(String, i64), String>,
        to: &str,
        slot: i64,
        path: &str,
        depth: usize,
    ) -> Variant {
        let Some(name) = wires.get(&(to.to_string(), slot)) else {
            return Variant::Nil;
        };
        let given = r.properties.get(&format!("nodes/{name}/node"));
        let below = join(path, name);
        let resources = self.resources;
        let Some(node) = given.and_then(|v| used(v, resources)) else {
            return self.inner(given, &below, depth);
        };
        self.nodes += 1;
        if depth > MAX_NESTED || self.nodes > MAX_NODES {
            self.notes
                .say("an AnimationTree has too many nodes; the rest was left out".to_string());
            return Variant::Nil;
        }
        if node.properties.get("filter_enabled") == Some(&Variant::Bool(true)) {
            self.notes.say(format!(
                "`{below}` mixes only some tracks; in Orbe it mixes them all"
            ));
        }
        let input = |me: &mut Self, slot: i64| me.wire(r, wires, name, slot, path, depth + 1);
        let seconds = |key: &str| {
            let given = node.properties.get(key).and_then(number);
            Variant::Float(given.unwrap_or(0.0))
        };
        let zero = Variant::Float(0.0);
        match node.kind.as_str() {
            "AnimationNodeBlend2" => {
                let (a, b) = (input(self, 0), input(self, 1));
                let amount = self.parameter(&below, "blend_amount", zero);
                dict([
                    ("type", text("blend")),
                    ("a", a),
                    ("b", b),
                    ("amount", amount),
                    ("sync", Variant::Bool(syncs(node))),
                ])
            }
            "AnimationNodeBlend3" => {
                let points = [-1.0, 0.0, 1.0].into_iter().zip(0..);
                let points = points.map(|(at, slot)| {
                    dict([("at", Variant::Float(at)), ("node", input(self, slot))])
                });
                let points = Variant::Array(points.collect());
                let position = self.parameter(&below, "blend_amount", zero);
                dict([
                    ("type", text("space")),
                    ("points", points),
                    ("position", position),
                    ("sync", Variant::Bool(syncs(node))),
                ])
            }
            "AnimationNodeAdd2" => {
                let (a, b) = (input(self, 0), input(self, 1));
                let amount = self.parameter(&below, "add_amount", zero);
                dict([
                    ("type", text("add")),
                    ("a", a),
                    ("b", b),
                    ("amount", amount),
                    ("rest", text("RESET")),
                    ("sync", Variant::Bool(syncs(node))),
                ])
            }
            "AnimationNodeOneShot" => {
                let (a, shot) = (input(self, 0), input(self, 1));
                if node.properties.get("autorestart") == Some(&Variant::Bool(true)) {
                    self.notes
                        .say(format!("`{below}` does not start again by itself in Orbe"));
                }
                if node.properties.get("mix_mode").and_then(number) == Some(1.0) {
                    self.notes.say(format!(
                        "`{below}` adds its shot to the rest; in Orbe the shot takes over"
                    ));
                }
                let extras = [
                    "fadein_curve",
                    "fadeout_curve",
                    BREAKS_LOOP,
                    "abort_on_reset",
                ];
                self.leaves_out(&format!("`{below}`"), &node.properties, &extras);
                let fire = self.parameter(&below, "request", Variant::Int(0));
                dict([
                    ("type", text("once")),
                    ("a", a),
                    ("shot", shot),
                    ("fire", fire),
                    ("fade_in", seconds("fadein_time")),
                    ("fade_out", seconds("fadeout_time")),
                    ("sync", Variant::Bool(syncs(node))),
                ])
            }
            "AnimationNodeTimeScale" => {
                let a = input(self, 0);
                let by = self.parameter(&below, "scale", Variant::Float(1.0));
                dict([("type", text("speed")), ("a", a), ("by", by)])
            }
            kind @ ("AnimationNodeAdd3"
            | "AnimationNodeSub2"
            | "AnimationNodeTimeSeek"
            | "AnimationNodeTransition") => {
                self.notes.say(format!(
                    "Orbe has no `{kind}`; `{below}` plays what goes into it"
                ));
                input(self, i64::from(kind.ends_with("Add3")))
            }
            _ => self.node(node, &below, depth + 1),
        }
    }

    fn machine(&mut self, r: &SubResource, path: &str, depth: usize) -> Variant {
        // The two that are always there play nothing.
        let mut states = Dict::from([
            ("Start".to_string(), Variant::Nil),
            ("End".to_string(), Variant::Nil),
        ]);
        for (key, value) in &r.properties {
            let own = key.strip_prefix("states/");
            let Some(name) = own.and_then(|k| k.strip_suffix("/node")) else {
                continue;
            };
            if name != "Start" && name != "End" {
                let made = self.inner(Some(value), &join(path, name), depth);
                states.insert(name.to_string(), made);
            }
        }
        let mut transitions: Vec<(i64, Variant)> = Vec::new();
        if let Some(Variant::Array(all)) = r.properties.get("transitions") {
            for one in all.as_chunks::<3>().0 {
                if let [Variant::Str(from), Variant::Str(to), how] = one {
                    transitions.push(self.transition(from, to, how, path));
                }
            }
        }
        // The lowest number goes first.
        transitions.sort_by_key(|(priority, _)| *priority);
        let mut made = Dict::from([
            ("type".to_string(), text("machine")),
            ("start".to_string(), text("Start")),
            ("states".to_string(), Variant::Dict(states)),
            (
                "transitions".to_string(),
                Variant::Array(transitions.into_iter().map(|(_, t)| t).collect()),
            ),
        ]);
        if !path.is_empty() && valid_property(&format!("current_state/{path}")) {
            made.insert("name".to_string(), text(path));
        }
        Variant::Dict(made)
    }

    /// Says which of these settings `what` has that Orbe does not follow.
    fn leaves_out(&mut self, what: &str, all: &Dict, settings: &[&str]) {
        for key in settings {
            if !matches!(
                all.get(*key),
                None | Some(Variant::Nil | Variant::Bool(false))
            ) {
                self.notes
                    .say(format!("{what} does without its `{key}` in Orbe"));
            }
        }
    }

    fn transition(&mut self, from: &str, to: &str, how: &Variant, path: &str) -> (i64, Variant) {
        let resources = self.resources;
        let how = used(how, resources).map(|r| &r.properties);
        let get = |key: &str| how.and_then(|p| p.get(key));
        let count = |key: &str| get(key).and_then(number).map(|n| n as i64);
        let mut made = Dict::from([
            ("from".to_string(), text(from)),
            ("to".to_string(), text(to)),
        ]);
        let mut put = |key: &str, value: Variant| made.insert(key.to_string(), value);
        if let Some(seconds) = get("xfade_time").and_then(number) {
            put("fade", Variant::Float(seconds));
        }
        match count("switch_mode") {
            Some(1) => self.notes.say(format!(
                "the change from `{from}` to `{to}` starts `{to}` from its beginning in Orbe"
            )),
            Some(2) => {
                put("at_end", Variant::Bool(true));
            }
            _ => {}
        }
        if let Some(all) = how {
            let what = format!("the change from `{from}` to `{to}`");
            self.leaves_out(&what, all, &["xfade_curve", BREAKS_LOOP]);
        }
        let mut alone = count("advance_mode").unwrap_or(1) == 2;
        if let Some(Variant::Str(c)) = get("advance_condition") {
            if !c.is_empty() {
                let name = self.parameter(&join(path, "conditions"), c, Variant::Bool(false));
                if matches!(name, Variant::Str(_)) {
                    put("condition", name);
                } else {
                    alone = false;
                }
            }
        }
        if matches!(get("advance_expression"), Some(Variant::Str(e)) if !e.is_empty()) {
            self.notes.say(format!(
                "the change from `{from}` to `{to}` waits for an expression; in Orbe only `travel` makes it"
            ));
            alone = false;
        }
        put("auto", Variant::Bool(alone));
        (count("priority").unwrap_or(1), Variant::Dict(made))
    }
}

fn join(path: &str, own: &str) -> String {
    if path.is_empty() {
        own.to_string()
    } else {
        format!("{path}/{own}")
    }
}
