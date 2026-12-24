// SPDX-License-Identifier: MIT
//! Multiplayer as scripts use it: `net_host`, `net_join`, `net_send`, `net_call` and their companions, and
//! the `_peer_joined`, `_net_message` and other functions the engine calls back.

use std::collections::BTreeMap;

use orbe_core::{Handle, Variant};
use orbe_net::{Event, Net, HOST};
use orbe_scene::{Node, SceneTree, INSTANCE_KEY, PLACEHOLDER_KIND};

use crate::animation::Called;
use crate::spawning::{Orders, Scenes, MAX_GAME_NODES};

/// What marks a message as a synchronizer's and not a script's.
const SYNC: &str = "$sync";
/// What marks a message as a call of a function on a node.
const CALL: &str = "$call";
/// How the name of a function other players may call starts; no other is run for them.
const REMOTE: &str = "rpc_";
/// Most arguments such a call carries.
const MAX_ARGS: usize = 8;
/// Most such calls taken between two updates.
const MAX_CALLS: usize = 256;
/// The node that keeps others the same as the host has them.
const SYNCHRONIZER: &str = "MultiplayerSynchronizer";
/// The node that makes and removes on the guests what the host spawns.
const SPAWNER: &str = "MultiplayerSpawner";
/// What marks a message as a spawner's.
const SPAWNED: &str = "$spawn";
/// Most nodes one spawner keeps.
const MAX_SPAWNED: usize = 256;
/// Most properties one synchronizer keeps.
const MAX_KEPT: usize = 64;

/// The node a synchronizer keeps (its `root_path`, the parent by default) and the names of what it
/// keeps (`properties`), never its script.
fn kept(tree: &SceneTree, h: Handle<Node>) -> Option<(Handle<Node>, Vec<String>)> {
    let path = match tree.property(h, "root_path") {
        Some(Variant::Str(p)) => p.as_str(),
        _ => "..",
    };
    let of = tree.find(h, path)?;
    let Some(Variant::Array(names)) = tree.property(h, "properties") else {
        return None;
    };
    let names = names
        .iter()
        .filter_map(|n| match n {
            Variant::Str(s) if s != "script" => Some(s.clone()),
            _ => None,
        })
        .take(MAX_KEPT)
        .collect();
    Some((of, names))
}

fn of_kind(tree: &SceneTree, kind: &str) -> Vec<Handle<Node>> {
    tree.subtree(tree.root())
        .into_iter()
        .filter(|h| tree.node(*h).is_some_and(|n| n.kind() == kind))
        .collect()
}

/// The node a spawner watches, and what is made from scenes under it as `(name, scene)`.
type Spawned = (Handle<Node>, Vec<(String, String)>);

/// The node a spawner watches (`spawn_path`, its parent by default) and the scenes made from
/// scenes under it, as `[name, scene]` pairs.
fn spawned(tree: &SceneTree, h: Handle<Node>) -> Option<Spawned> {
    let path = match tree.property(h, "spawn_path") {
        Some(Variant::Str(p)) if !p.is_empty() => p.as_str(),
        _ => "..",
    };
    let under = tree.find(h, path)?;
    let made = tree
        .node(under)?
        .children()
        .iter()
        .filter_map(|&c| match tree.property(c, INSTANCE_KEY) {
            Some(Variant::Str(s)) => Some((tree.node(c)?.name().to_string(), s.clone())),
            _ => None,
        })
        .take(MAX_SPAWNED)
        .collect();
    Some((under, made))
}

/// Tells every guest what the host's spawners have, when that or who is joined changes.
fn share_spawned(net: &mut Net, tree: &mut SceneTree) {
    for h in of_kind(tree, SPAWNER) {
        let Some((under, made)) = spawned(tree, h) else {
            continue;
        };
        let pair = |(name, scene): &(String, String)| {
            Variant::Array(vec![
                Variant::Str(name.clone()),
                Variant::Str(scene.clone()),
            ])
        };
        let list = Variant::Array(made.iter().map(pair).collect());
        let peers = net.peers().into_iter().map(|p| Variant::Int(p.into()));
        let told = Variant::Array(vec![list, Variant::Array(peers.collect())]);
        if tree.property(h, "spawn_told") == Some(&told) {
            continue;
        }
        let entries = made.iter().map(|(name, scene)| {
            let at = tree
                .child_named(under, name)
                .and_then(|c| tree.property(c, "position").cloned());
            Variant::Array(vec![
                Variant::Str(name.clone()),
                Variant::Str(scene.clone()),
                at.unwrap_or(Variant::Nil),
            ])
        });
        let Some(path) = tree.path_of(h) else {
            continue;
        };
        let message = BTreeMap::from([
            (SPAWNED.to_string(), Variant::Str(path)),
            ("nodes".to_string(), Variant::Array(entries.collect())),
        ]);
        if net.send(&Variant::Dict(message), None).is_ok() {
            let _ = tree.set_property(h, "spawn_told", told);
        }
    }
}

/// Makes the guest's nodes under a spawner match the host's list, spawning only the scenes its
/// own `spawnable_scenes` names.
fn apply_spawned(
    tree: &mut SceneTree,
    h: Handle<Node>,
    list: &[Variant],
    scenes: &mut Scenes,
    orders: &mut Orders,
) {
    let Some((under, mine)) = spawned(tree, h) else {
        return;
    };
    let Some(Variant::Array(allowed)) = tree.property(h, "spawnable_scenes") else {
        return;
    };
    let allowed = allowed.clone();
    let wanted: Vec<(&str, &str, &Variant)> = list
        .iter()
        .take(MAX_SPAWNED)
        .filter_map(|e| match e {
            Variant::Array(e) => match e.as_slice() {
                [Variant::Str(name), Variant::Str(scene), at] => {
                    Some((name.as_str(), scene.as_str(), at))
                }
                _ => None,
            },
            _ => None,
        })
        .filter(|w| {
            allowed
                .iter()
                .any(|a| matches!(a, Variant::Str(s) if s == w.1))
        })
        .collect();
    for (name, scene) in &mine {
        if !wanted.iter().any(|w| w.0 == name && w.1 == scene) {
            if let Some(c) = tree.child_named(under, name) {
                orders.gone.push(c);
            }
        }
    }
    for (name, scene, at) in wanted {
        if tree.child_named(under, name).is_some() {
            continue;
        }
        let Ok(source) = scenes.read(scene) else {
            continue;
        };
        if tree.len().saturating_add(source.len()) > MAX_GAME_NODES {
            break;
        }
        let Ok(c) = tree.add_child(under, name, PLACEHOLDER_KIND) else {
            continue;
        };
        let _ = tree.set_property(c, INSTANCE_KEY, Variant::Str(scene.to_string()));
        if matches!(at, Variant::Vec2(_) | Variant::Vec3(_)) {
            let _ = tree.set_property(c, "position", at.clone());
        }
        if scenes.fill(tree, c).is_empty() {
            orders.born.push(c);
        } else {
            let _ = tree.remove(c);
        }
    }
}

/// Sends every guest what the host's synchronizers keep, each at most once every
/// `replication_interval` seconds (every frame by default).
pub(crate) fn share(net: &mut Net, tree: &mut SceneTree, dt: f64) {
    if net.id() != HOST || net.peers().is_empty() {
        return;
    }
    share_spawned(net, tree);
    for h in of_kind(tree, SYNCHRONIZER) {
        let number = |key| match tree.property(h, key) {
            Some(Variant::Float(f)) if f.is_finite() => *f,
            Some(Variant::Int(i)) => *i as f64,
            _ => 0.0,
        };
        let (every, wait) = (number("replication_interval"), number("sync_wait") - dt);
        if wait > 0.0 {
            let _ = tree.set_property(h, "sync_wait", Variant::Float(wait));
            continue;
        }
        if every > 0.0 {
            let _ = tree.set_property(h, "sync_wait", Variant::Float(every));
        }
        let Some((of, names)) = kept(tree, h) else {
            continue;
        };
        let values: BTreeMap<String, Variant> = names
            .into_iter()
            .filter_map(|n| tree.property(of, &n).cloned().map(|v| (n, v)))
            .collect();
        let Some(path) = tree.path_of(h) else {
            continue;
        };
        let message = BTreeMap::from([
            (SYNC.to_string(), Variant::Str(path)),
            ("values".to_string(), Variant::Dict(values)),
        ]);
        // A message too large for the line is left out; the game goes on.
        let _ = net.send(&Variant::Dict(message), None);
    }
}

/// Whether `event` is the engine's own message and not one for the scripts. A synchronizer's or a
/// spawner's from the host is applied through the same node here and from anybody else ignored. A
/// call from any player goes into `calls`, with who sent it before its arguments.
pub(crate) fn taken(
    tree: &mut SceneTree,
    event: &Event,
    scenes: &mut Scenes,
    orders: &mut Orders,
    calls: &mut Vec<Called>,
) -> bool {
    let Event::Message {
        from,
        data: Variant::Dict(message),
    } = event
    else {
        return false;
    };
    if let Some(Variant::Str(path)) = message.get(CALL) {
        let name = match message.get("function") {
            Some(Variant::Str(n)) if n.starts_with(REMOTE) => Some(n),
            _ => None,
        };
        let node = tree.find(tree.root(), path);
        if let (Some(node), Some(name), Some(Variant::Array(args))) =
            (node, name, message.get("args"))
        {
            if args.len() <= MAX_ARGS && calls.len() < MAX_CALLS {
                let sender = std::iter::once(Variant::Int((*from).into()));
                calls.push(Called {
                    node,
                    name: name.clone(),
                    args: sender.chain(args.iter().cloned()).collect(),
                });
            }
        }
        return true;
    }
    if let Some(Variant::Str(path)) = message.get(SPAWNED) {
        let spawner = (*from == HOST)
            .then(|| tree.find(tree.root(), path))
            .flatten()
            .filter(|h| tree.node(*h).is_some_and(|n| n.kind() == SPAWNER));
        if let (Some(h), Some(Variant::Array(list))) = (spawner, message.get("nodes")) {
            apply_spawned(tree, h, list, scenes, orders);
        }
        return true;
    }
    let Some(Variant::Str(path)) = message.get(SYNC) else {
        return false;
    };
    let target = (*from == HOST)
        .then(|| tree.find(tree.root(), path))
        .flatten()
        .filter(|h| tree.node(*h).is_some_and(|n| n.kind() == SYNCHRONIZER))
        .and_then(|h| kept(tree, h));
    if let (Some((of, names)), Some(Variant::Dict(values))) = (target, message.get("values")) {
        for name in names {
            if let Some(v) = values.get(&name) {
                let _ = tree.set_property(of, &name, v.clone());
            }
        }
    }
    true
}

fn port(value: &Variant) -> Option<u16> {
    match value {
        Variant::Int(i) => u16::try_from(*i).ok(),
        _ => None,
    }
}

/// The function called for something that happened, with what it is handed.
pub(crate) fn called(event: Event) -> (&'static str, Vec<Variant>) {
    let number = |n: u32| Variant::Int(i64::from(n));
    match event {
        Event::Connected(id) => ("_net_connected", vec![number(id)]),
        Event::Failed(why) => ("_net_failed", vec![Variant::Str(why)]),
        Event::Disconnected => ("_net_disconnected", Vec::new()),
        Event::Joined(id) => ("_peer_joined", vec![number(id)]),
        Event::Left(id) => ("_peer_left", vec![number(id)]),
        Event::Message { from, data } => ("_net_message", vec![number(from), data]),
    }
}

/// Asks player `to`, or every other one, to call `function` on the node at `path`.
fn remote(
    net: &mut Net,
    path: &str,
    function: &str,
    args: &[Variant],
    to: Option<u32>,
) -> Result<(), String> {
    if !function.starts_with(REMOTE) {
        return Err(format!(
            "only functions that start with {REMOTE} are called"
        ));
    }
    if args.len() > MAX_ARGS {
        return Err(format!("at most {MAX_ARGS} arguments go with a call"));
    }
    let message = BTreeMap::from([
        (CALL.to_string(), Variant::Str(path.to_string())),
        ("function".to_string(), Variant::Str(function.to_string())),
        ("args".to_string(), Variant::Array(args.to_vec())),
    ]);
    net.send(&Variant::Dict(message), to)
}

/// One `net_` function of the script language, `None` for any other name.
pub(crate) fn call(net: &mut Net, name: &str, args: &[Variant]) -> Option<Result<Variant, String>> {
    let bad = || Err("wrong arguments".to_string());
    let done = match (name, args) {
        ("net_host", [at]) => match port(at) {
            Some(at) => net.host(at).map(|p| Variant::Int(i64::from(p))),
            None => bad(),
        },
        ("net_join", [Variant::Str(address), at]) => match port(at) {
            Some(at) => net.join(address, at).map(|()| Variant::Nil),
            None => bad(),
        },
        ("net_leave", []) => {
            net.leave();
            Ok(Variant::Nil)
        }
        ("net_send", [data]) => net.send(data, None).map(|()| Variant::Nil),
        ("net_send", [data, Variant::Int(to)]) => match u32::try_from(*to) {
            Ok(to) if to > 0 => net.send(data, Some(to)).map(|()| Variant::Nil),
            _ => bad(),
        },
        ("net_call", [Variant::Str(path), Variant::Str(function), Variant::Array(args)]) => {
            remote(net, path, function, args, None).map(|()| Variant::Nil)
        }
        (
            "net_call",
            [Variant::Str(path), Variant::Str(function), Variant::Array(args), Variant::Int(to)],
        ) => match u32::try_from(*to) {
            Ok(to) if to > 0 => remote(net, path, function, args, Some(to)).map(|()| Variant::Nil),
            _ => bad(),
        },
        ("net_id", []) => Ok(Variant::Int(i64::from(net.id()))),
        ("net_peers", []) => Ok(Variant::Array(
            net.peers()
                .into_iter()
                .map(|p| Variant::Int(i64::from(p)))
                .collect(),
        )),
        (
            "net_host" | "net_join" | "net_leave" | "net_send" | "net_call" | "net_id"
            | "net_peers",
            _,
        ) => bad(),
        _ => return None,
    };
    Some(done.map_err(|e| format!("{name}: {e}")))
}
