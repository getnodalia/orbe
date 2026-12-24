// SPDX-License-Identifier: MIT
//! Multiplayer as scripts use it: `net_host`, `net_join`, `net_send` and their companions, and
//! the `_peer_joined`, `_net_message` and other functions the engine calls back.

use orbe_core::Variant;
use orbe_net::{Event, Net};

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
