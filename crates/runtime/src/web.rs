// SPDX-License-Identifier: MIT
//! `HTTPRequest`: a script asks a web server with `request(path, url)`, or sends it something
//! with `request(path, url, body)`, and the node's `_request_completed(reply)` gets
//! `{ok, code, body}` when the answer is in.

use orbe_core::{Handle, Variant};
use orbe_net::http::{Request, Requests};
use orbe_scene::{Node, SceneTree};
use std::collections::{BTreeMap, HashMap};

#[derive(Default)]
pub(crate) struct Web {
    requests: Requests,
    waiting: HashMap<u64, Handle<Node>>,
    asked: u64,
}

impl Web {
    /// Starts the request of the `HTTPRequest` at `h`; `false` when it could not be started.
    pub(crate) fn request(
        &mut self,
        tree: &SceneTree,
        h: Handle<Node>,
        url: &str,
        body: Option<String>,
    ) -> Result<bool, String> {
        if tree.node(h).map(Node::kind) != Some("HTTPRequest") {
            return Err("expects an HTTPRequest".to_string());
        }
        let number = |key: &str, default: f64| match tree.property(h, key) {
            Some(Variant::Float(f)) => *f,
            Some(Variant::Int(i)) => *i as f64,
            _ => default,
        };
        let request = Request {
            url: url.to_string(),
            body,
            timeout: number("timeout", 0.0),
            redirects: number("max_redirects", 8.0).clamp(0.0, 64.0) as u32,
            limit: number("body_size_limit", 0.0).max(0.0) as u64,
        };
        let id = self.asked;
        let started = self.requests.start(id, request).is_ok();
        if started {
            self.asked += 1;
            self.waiting.insert(id, h);
        }
        Ok(started)
    }

    /// The replies that are in, with the node that asked for each.
    pub(crate) fn poll(&mut self) -> Vec<(Handle<Node>, Variant)> {
        self.requests
            .poll()
            .into_iter()
            .filter_map(|(id, reply)| {
                let node = self.waiting.remove(&id)?;
                let reply = BTreeMap::from([
                    ("ok".to_string(), Variant::Bool(reply.ok)),
                    ("code".to_string(), Variant::Int(i64::from(reply.code))),
                    ("body".to_string(), Variant::Str(reply.body)),
                ]);
                Some((node, Variant::Dict(reply)))
            })
            .collect()
    }
}
