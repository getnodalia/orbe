// SPDX-License-Identifier: MIT
//! `AudioStreamPlayer` nodes: asking for a sound to be played.
//!
//! The runtime makes no noise itself. A player node has these properties:
//!
//! | Property | Meaning |
//! |---|---|
//! | `stream` | The sound file, a path the front end resolves (`res://` or relative) |
//! | `volume` | Loudness, `1` by default |
//! | `loop` | Whether the sound repeats until the game stops, `false` by default |
//! | `autoplay` | Whether it starts with the game, `false` by default |
//! | `playing` | Set it to `true` (from a script, an animation, the editor) to start the sound; it reads `false` again once the request is made |
//!
//! Each request becomes a [`SoundRequest`] that [`crate::Game::take_sounds`] hands to the front
//! end, which owns the output device. Players a script brings in
//! with `spawn` are watched too.

use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneTree};

/// Most sound requests kept between two calls of [`crate::Game::take_sounds`]; later ones are
/// dropped, so a front end that never listens does not grow without limit.
pub const MAX_PENDING: usize = 256;

/// The node kind that plays sounds.
pub const KIND: &str = "AudioStreamPlayer";

/// One sound to start.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundRequest {
    /// Path of the player node.
    pub node: String,
    /// The `stream` value, as written in the scene.
    pub stream: String,
    /// Loudness, finite and not negative.
    pub volume: f32,
    /// Whether the sound repeats.
    pub looping: bool,
}

/// The players of a running game.
#[derive(Default)]
pub(crate) struct Sounds {
    players: Vec<Handle<Node>>,
    pending: Vec<SoundRequest>,
}

fn flag(tree: &SceneTree, h: Handle<Node>, key: &str) -> bool {
    matches!(tree.property(h, key), Some(Variant::Bool(true)))
}

impl Sounds {
    /// Watches the node at `h` if it is a sound player.
    pub(crate) fn watch(&mut self, tree: &mut SceneTree, h: Handle<Node>) {
        if tree.node(h).map(Node::kind) != Some(KIND) {
            return;
        }
        self.players.push(h);
        if flag(tree, h, "autoplay") {
            let _ = tree.set_property(h, "playing", Variant::Bool(true));
        }
    }

    /// Keeps the players that moved to another tree, without starting them again. What was
    /// already asked for is still to be played.
    pub(crate) fn carry(&mut self, moved: &crate::globals::Moved) {
        self.players = self
            .players
            .iter()
            .filter_map(|h| moved.get(h).copied())
            .collect();
    }

    /// Turns every `playing = true` into a request and puts the property back to `false`.
    pub(crate) fn step(&mut self, tree: &mut SceneTree) {
        self.players.retain(|h| tree.node(*h).is_some());
        for &h in &self.players {
            if !flag(tree, h, "playing") {
                continue;
            }
            let _ = tree.set_property(h, "playing", Variant::Bool(false));
            let Some(Variant::Str(stream)) = tree.property(h, "stream") else {
                continue;
            };
            if stream.is_empty() || self.pending.len() >= MAX_PENDING {
                continue;
            }
            let volume = match tree.property(h, "volume") {
                Some(Variant::Float(v)) if v.is_finite() => *v as f32,
                Some(Variant::Int(v)) => *v as f32,
                _ => 1.0,
            };
            self.pending.push(SoundRequest {
                node: tree.path_of(h).unwrap_or_default(),
                stream: stream.clone(),
                volume: volume.max(0.0),
                looping: flag(tree, h, "loop"),
            });
        }
    }

    pub(crate) fn take(&mut self) -> Vec<SoundRequest> {
        std::mem::take(&mut self.pending)
    }
}
