// SPDX-License-Identifier: MIT
//! Multiplayer as scripts use it: `net_host`, `net_join`, `net_send` and their companions, and
//! the `_peer_joined`, `_net_message` and other functions the engine calls back.

use std::collections::BTreeMap;

use orbe_core::{Handle, Variant};
use orbe_net::{Event, Net, HOST};
use orbe_scene::{Node, SceneTree};

/// What marks a message as a synchronizer's and not a script's.
const SYNC: &str = "$sync";
/// The node that keeps others the same as the host has them.
const SYNCHRONIZER: &str = "MultiplayerSynchronizer";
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

fn synchronizers(tree: &SceneTree) -> Vec<Handle<Node>> {
    tree.subtree(tree.root())
        .into_iter()
        .filter(|h| tree.node(*h).is_some_and(|n| n.kind() == SYNCHRONIZER))
        .collect()
}

/// Sends every guest what the host's synchronizers keep, each at most once every
/// `replication_interval` seconds (every frame by default).
pub(crate) fn share(net: &mut Net, tree: &mut SceneTree, dt: f64) {
    if net.id() != HOST || net.peers().is_empty() {
        return;
    }
    for h in synchronizers(tree) {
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

/// Whether `event` is a synchronizer's message. One from the host is applied to what the same
/// synchronizer here keeps; from anybody else it is ignored.
pub(crate) fn taken(tree: &mut SceneTree, event: &Event) -> bool {
    let Event::Message {
        from,
        data: Variant::Dict(message),
    } = event
    else {
        return false;
    };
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
        ("net_id", []) => Ok(Variant::Int(i64::from(net.id()))),
        ("net_peers", []) => Ok(Variant::Array(
            net.peers()
                .into_iter()
                .map(|p| Variant::Int(i64::from(p)))
                .collect(),
        )),
        ("net_host" | "net_join" | "net_leave" | "net_send" | "net_id" | "net_peers", _) => bad(),
        _ => return None,
    };
    Some(done.map_err(|e| format!("{name}: {e}")))
}
