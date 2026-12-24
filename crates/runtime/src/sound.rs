// SPDX-License-Identifier: MIT
//! `AudioStreamPlayer` and `AudioStreamPlayer2D` nodes: asking for a sound to be played.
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
//! An `AudioStreamPlayer2D` is also heard from where it stands, as the middle of what shows
//! listens: it fades to nothing at `max_distance` (`2000` by default) along the curve set by
//! `attenuation` (`1` is a straight line), and leans to the side it is on. Both are worked out
//! when the sound starts and not again while it plays.
//!
//! Each request becomes a [`SoundRequest`] that [`crate::Game::take_sounds`] hands to the front
//! end, which owns the output device. Players a script brings in
//! with `spawn` are watched too.

use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};

/// Most sound requests kept between two calls of [`crate::Game::take_sounds`]; later ones are
/// dropped, so a front end that never listens does not grow without limit.
pub const MAX_PENDING: usize = 256;

/// The node kind that plays sounds.
pub const KIND: &str = "AudioStreamPlayer";

/// The node kind that plays sounds from a place in a 2D scene.
pub const KIND_2D: &str = "AudioStreamPlayer2D";

/// How far a 2D player is heard when it does not say.
const DEFAULT_REACH: f32 = 2000.0;

/// One sound to start.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundRequest {
    /// Path of the player node.
    pub node: String,
    /// The `stream` value, as written in the scene.
    pub stream: String,
    /// Loudness, finite and not negative.
    pub volume: f32,
    /// Where it is heard, from `-1` (left) to `1` (right).
    pub pan: f32,
    /// Whether the sound repeats.
    pub looping: bool,
}

fn number(tree: &SceneTree, h: Handle<Node>, key: &str, unset: f32) -> f32 {
    match tree.property(h, key) {
        Some(Variant::Float(v)) if v.is_finite() => *v as f32,
        Some(Variant::Int(v)) => *v as f32,
        _ => unset,
    }
}

/// How loud (from `0` to `1`) and to which side a 2D player is heard by whoever stands in the
/// middle of the view; full and centred when nothing says what shows.
fn placed(tree: &SceneTree, h: Handle<Node>, view: Option<(Vec2, Vec2)>) -> (f32, f32) {
    let Some((least, most)) = view else {
        return (1.0, 0.0);
    };
    let at = orbe_collision::world_transform(tree, h).origin;
    let ear = Vec2::new((least.x + most.x) / 2.0, (least.y + most.y) / 2.0);
    let (dx, dy) = (at.x - ear.x, at.y - ear.y);
    let distance = dx.hypot(dy);
    let reach = number(tree, h, "max_distance", DEFAULT_REACH);
    let curve = number(tree, h, "attenuation", 1.0).clamp(0.0, 16.0);
    if !distance.is_finite() || reach <= 0.0 || distance >= reach {
        return (0.0, 0.0);
    }
    let gain = (1.0 - distance / reach).powf(curve);
    let half = (most.x - least.x) / 2.0;
    let pan = if half > 0.0 {
        (dx / half).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    (gain, pan)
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
        if !matches!(tree.node(h).map(Node::kind), Some(KIND | KIND_2D)) {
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
    pub(crate) fn step(&mut self, tree: &mut SceneTree, view: Option<(Vec2, Vec2)>) {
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
            let volume = number(tree, h, "volume", 1.0).max(0.0);
            let (gain, pan) = if tree.node(h).map(Node::kind) == Some(KIND_2D) {
                placed(tree, h, view)
            } else {
                (1.0, 0.0)
            };
            self.pending.push(SoundRequest {
                node: tree.path_of(h).unwrap_or_default(),
                stream: stream.clone(),
                volume: volume * gain,
                pan,
                looping: flag(tree, h, "loop"),
            });
        }
    }

    pub(crate) fn take(&mut self) -> Vec<SoundRequest> {
        std::mem::take(&mut self.pending)
    }
}
