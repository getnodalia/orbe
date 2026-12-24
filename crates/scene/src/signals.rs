// SPDX-License-Identifier: MIT
//! Signals: what a node says when something happens to it, and who listens. A node keeps its
//! listeners in its `connections` property as `[signal, target, function]` rows (with a fourth
//! `true` for one that is heard only once, and a list of values handed to the function after the
//! signal's own), the target written as a path from the node itself, so a subtree can be moved or instanced whole.

use crate::{Node, SceneError, SceneTree};
use orbe_core::{Handle, Variant};

/// The property a node's connections are kept in.
pub const CONNECTIONS_KEY: &str = "connections";

/// Most connections of one node.
pub const MAX_CONNECTIONS: usize = 64;

/// One listener of a node's signal.
#[derive(Clone, Debug, PartialEq)]
pub struct Connection {
    /// The signal, such as `pressed`.
    pub signal: String,
    /// Path from the emitting node to the listening one.
    pub target: String,
    /// The function of the target's script that is called.
    pub function: String,
    /// The connection is taken away after the first time it is heard.
    pub once: bool,
    /// Values handed to the function after those of the signal.
    pub binds: Vec<Variant>,
}

/// The connections written on `node`. Rows that are not three texts are passed over.
pub fn connections(tree: &SceneTree, node: Handle<Node>) -> Vec<Connection> {
    let Some(Variant::Array(rows)) = tree.property(node, CONNECTIONS_KEY) else {
        return Vec::new();
    };
    rows.iter()
        .take(MAX_CONNECTIONS)
        .filter_map(|row| match row {
            Variant::Array(row) => match row.as_slice() {
                [Variant::Str(signal), Variant::Str(target), Variant::Str(function), rest @ ..] => {
                    Some(Connection {
                        signal: signal.clone(),
                        target: target.clone(),
                        function: function.clone(),
                        once: matches!(rest.first(), Some(Variant::Bool(true))),
                        binds: match rest.get(1) {
                            Some(Variant::Array(values)) => values.clone(),
                            _ => Vec::new(),
                        },
                    })
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The value of the `connections` property that keeps `list`.
pub fn connections_value(list: &[Connection]) -> Variant {
    Variant::Array(
        list.iter()
            .take(MAX_CONNECTIONS)
            .map(|c| {
                let mut row = vec![
                    Variant::Str(c.signal.clone()),
                    Variant::Str(c.target.clone()),
                    Variant::Str(c.function.clone()),
                ];
                if c.once || !c.binds.is_empty() {
                    row.push(Variant::Bool(c.once));
                }
                if !c.binds.is_empty() {
                    row.push(Variant::Array(c.binds.clone()));
                }
                Variant::Array(row)
            })
            .collect(),
    )
}

/// Writes `list` on `node`; an empty list takes the property away.
pub fn set_connections(
    tree: &mut SceneTree,
    node: Handle<Node>,
    list: &[Connection],
) -> Result<(), SceneError> {
    if list.is_empty() {
        tree.remove_property(node, CONNECTIONS_KEY);
        Ok(())
    } else {
        tree.set_property(node, CONNECTIONS_KEY, connections_value(list))
    }
}

/// A connection with the node it reaches, if any.
type Held = (Connection, Option<Handle<Node>>);

/// Runs `change` (a rename or a move) and rewrites the connections so each still reaches the
/// node it reached before.
pub fn keeping_connections<T>(
    tree: &mut SceneTree,
    change: impl FnOnce(&mut SceneTree) -> Result<T, SceneError>,
) -> Result<T, SceneError> {
    let held: Vec<(Handle<Node>, Vec<Held>)> = tree
        .subtree(tree.root())
        .into_iter()
        .filter(|h| tree.property(*h, CONNECTIONS_KEY).is_some())
        .map(|h| {
            let list = connections(tree, h)
                .into_iter()
                .map(|c| {
                    let target = tree.find(h, &c.target);
                    (c, target)
                })
                .collect();
            (h, list)
        })
        .collect();
    let done = change(tree)?;
    for (h, list) in held {
        let before = connections(tree, h);
        let after: Vec<Connection> = list
            .into_iter()
            .map(|(mut c, target)| {
                if let Some(path) = target.and_then(|t| relative_path(tree, h, t)) {
                    c.target = path;
                }
                c
            })
            .collect();
        if after != before {
            set_connections(tree, h, &after)?;
        }
    }
    Ok(done)
}

/// The path that leads from `from` to `to`, such as `../Door`; `.` for the node itself.
pub fn relative_path(tree: &SceneTree, from: Handle<Node>, to: Handle<Node>) -> Option<String> {
    let chain = |node| -> Option<Vec<String>> {
        let path = tree.path_of(node)?;
        Some(if path == "." {
            Vec::new()
        } else {
            path.split('/').map(str::to_string).collect()
        })
    };
    let (from, to) = (chain(from)?, chain(to)?);
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let up = std::iter::repeat_n("..", from.len().saturating_sub(shared));
    let down = to.iter().skip(shared).map(String::as_str);
    let path: Vec<&str> = up.chain(down).collect();
    Some(if path.is_empty() {
        ".".to_string()
    } else {
        path.join("/")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> (SceneTree, Handle<Node>, Handle<Node>, Handle<Node>) {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let a = t.add_child(t.root(), "A", "Node2D").unwrap();
        let b = t.add_child(a, "B", "Node2D").unwrap();
        let c = t.add_child(t.root(), "C", "Node2D").unwrap();
        (t, a, b, c)
    }

    #[test]
    fn a_path_from_one_node_leads_to_the_other() {
        let (t, a, b, c) = tree();
        for (from, to, want) in [
            (b, c, "../../C"),
            (c, b, "../A/B"),
            (a, b, "B"),
            (b, a, ".."),
            (a, a, "."),
            (t.root(), c, "C"),
        ] {
            let path = relative_path(&t, from, to).unwrap();
            assert_eq!(path, want);
            assert_eq!(t.find(from, &path), Some(to));
        }
    }

    #[test]
    fn renaming_and_moving_keep_the_connections() {
        let (mut t, a, b, c) = tree();
        let wire = |target: &str| Connection {
            signal: "pressed".into(),
            target: target.into(),
            function: "open".into(),
            once: false,
            binds: Vec::new(),
        };
        set_connections(&mut t, c, &[wire("../A/B"), wire("../Gone")]).unwrap();
        keeping_connections(&mut t, |t| t.rename(a, "Left")).unwrap();
        assert_eq!(connections(&t, c), [wire("../Left/B"), wire("../Gone")]);
        keeping_connections(&mut t, |t| t.reparent(b, t.root())).unwrap();
        assert_eq!(connections(&t, c), [wire("../B"), wire("../Gone")]);
    }

    #[test]
    fn connections_are_written_read_and_cleared() {
        let (mut t, a, ..) = tree();
        let list = vec![Connection {
            signal: "pressed".into(),
            target: "../C".into(),
            function: "open".into(),
            once: false,
            binds: Vec::new(),
        }];
        set_connections(&mut t, a, &list).unwrap();
        assert_eq!(connections(&t, a), list);
        set_connections(&mut t, a, &[]).unwrap();
        assert!(t.property(a, CONNECTIONS_KEY).is_none());
        // Anything else written there is passed over, not an error.
        t.set_property(a, CONNECTIONS_KEY, Variant::Array(vec![Variant::Int(3)]))
            .unwrap();
        assert!(connections(&t, a).is_empty());
    }
}
