// SPDX-License-Identifier: MIT
//! `AudioStreamPlayer`, `AudioStreamPlayer2D` and `AudioStreamPlayer3D` nodes: asking for a sound
//! to be played.
//!
//! The runtime makes no noise itself. A player node has these properties:
//!
//! | Property | Meaning |
//! |---|---|
//! | `stream` | The sound file, a path the front end resolves (`res://` or relative) |
//! | `volume` | Loudness, `1` by default |
//! | `pitch` | How fast it plays, and so how high: `1` by default, `2` an octave up |
//! | `bus` | The group whose volume scripts set with `set_bus_volume`, such as `Music` |
//! | `loop` | Whether the sound repeats until the game stops, `false` by default |
//! | `autoplay` | Whether it starts with the game, `false` by default |
//! | `playing` | Set it to `true` (from a script, an animation, the editor) to start the sound; it reads `false` again once the request is made |
//!
//! An `AudioStreamPlayer2D` is also heard from where it stands, as the middle of what shows
//! listens: it fades to nothing at `max_distance` (`2000` by default) along the curve set by
//! `attenuation` (`1` is a straight line), and leans to the side it is on. Both are worked out
//! when the sound starts and not again while it plays.
//!
//! An `AudioStreamPlayer3D` is heard by the first active `Camera3D`: at full volume within
//! `unit_size` (`10` by default) and fading as one over the distance beyond it, to nothing at
//! `max_distance` when that is above zero, leaning to the side of the camera it is on.
//!
//! Each request becomes a [`SoundRequest`] that [`crate::Game::take_sounds`] hands to the front
//! end, which owns the output device. Players a script brings in
//! with `spawn` are watched too.

use orbe_audio::Effect;
use orbe_core::{Handle, Variant};
use orbe_math::{Vec2, Vec3};
use orbe_scene::{Node, SceneTree};
use std::collections::{BTreeMap, BTreeSet};

/// Most sound requests kept between two calls of [`crate::Game::take_sounds`]; later ones are
/// dropped, so a front end that never listens does not grow without limit.
pub const MAX_PENDING: usize = 256;

/// Most changes of bus effects kept between two calls of [`crate::Game::take_bus_effects`].
const MAX_CHANGES: usize = 256;

/// Most buses a game gives volumes to.
const MAX_BUSES: usize = 64;

/// The node kind that plays sounds.
pub const KIND: &str = "AudioStreamPlayer";

/// The node kind that plays sounds from a place in a 2D scene.
pub const KIND_2D: &str = "AudioStreamPlayer2D";

/// The node kind that plays sounds from a place in a 3D scene.
pub const KIND_3D: &str = "AudioStreamPlayer3D";

/// The distance within which a 3D player is heard in full when it does not say.
const DEFAULT_UNIT: f32 = 10.0;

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
    /// How fast it plays; above zero, `1` as recorded.
    pub pitch: f32,
    /// Whether the sound repeats.
    pub looping: bool,
    /// The bus it plays on; empty for the master one.
    pub bus: String,
}

fn number(tree: &SceneTree, h: Handle<Node>, key: &str, unset: f32) -> f32 {
    match tree.property(h, key) {
        Some(Variant::Float(v)) if v.is_finite() => *v as f32,
        Some(Variant::Int(v)) => *v as f32,
        _ => unset,
    }
}

/// The first node of `kind` marked `current`, which hears in place of the camera.
fn marked(tree: &SceneTree, kind: &str) -> Option<Handle<Node>> {
    let mut next = vec![tree.root()];
    while let Some(h) = next.pop() {
        let node = tree.node(h)?;
        if node.kind() == kind && flag(tree, h, "current") {
            return Some(h);
        }
        next.extend(node.children().iter().rev());
    }
    None
}

/// How loud (from `0` to `1`) and to which side a 2D player is heard by the current
/// `AudioListener2D`, or by whoever stands in the middle of the view; full and centred when
/// nothing says what shows.
fn placed(tree: &SceneTree, h: Handle<Node>, view: Option<(Vec2, Vec2)>) -> (f32, f32) {
    let Some((least, most)) = view else {
        return (1.0, 0.0);
    };
    let at = orbe_collision::world_transform(tree, h).origin;
    let ear = marked(tree, "AudioListener2D").map_or_else(
        || Vec2::new((least.x + most.x) / 2.0, (least.y + most.y) / 2.0),
        |l| orbe_collision::world_transform(tree, l).origin,
    );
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

/// The first active `Camera3D` of the tree, which is who hears.
pub(crate) fn listener(tree: &SceneTree) -> Option<Handle<Node>> {
    let mut next = vec![tree.root()];
    while let Some(h) = next.pop() {
        let node = tree.node(h)?;
        if node.kind() == "Camera3D"
            && !matches!(tree.property(h, "enabled"), Some(Variant::Bool(false)))
        {
            return Some(h);
        }
        next.extend(node.children().iter().rev());
    }
    None
}

/// How loud (from `0` to `1`) and to which side a 3D player is heard by the current
/// `AudioListener3D`, or by the camera; full and centred when there is neither.
fn placed_3d(tree: &SceneTree, h: Handle<Node>) -> (f32, f32) {
    let Some(camera) = marked(tree, "AudioListener3D").or_else(|| listener(tree)) else {
        return (1.0, 0.0);
    };
    let ear = orbe_collision::space::world_transform(tree, camera);
    let at = orbe_collision::space::world_transform(tree, h).transform_point(Vec3::ZERO);
    let origin = ear.transform_point(Vec3::ZERO);
    let right = ear.transform_vector(Vec3::new(1.0, 0.0, 0.0));
    let (dx, dy, dz) = (at.x - origin.x, at.y - origin.y, at.z - origin.z);
    let distance = (dx * dx + dy * dy + dz * dz).sqrt();
    let reach = number(tree, h, "max_distance", 0.0);
    let unit = number(tree, h, "unit_size", DEFAULT_UNIT).max(0.0);
    if !distance.is_finite() || (reach > 0.0 && distance >= reach) {
        return (0.0, 0.0);
    }
    let mut gain = if distance > unit {
        unit / distance
    } else {
        1.0
    };
    if reach > 0.0 {
        gain *= 1.0 - distance / reach;
    }
    let width = (right.x * right.x + right.y * right.y + right.z * right.z).sqrt() * distance;
    let pan = if width > 1e-6 {
        ((dx * right.x + dy * right.y + dz * right.z) / width).clamp(-1.0, 1.0)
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
    buses: BTreeMap<String, f32>,
    /// Bus volumes set since the front end last asked.
    changed: BTreeSet<String>,
    /// Bus effects set since the front end last asked.
    effects: Vec<(String, Effect, f32)>,
}

fn flag(tree: &SceneTree, h: Handle<Node>, key: &str) -> bool {
    matches!(tree.property(h, key), Some(Variant::Bool(true)))
}

impl Sounds {
    /// Watches the node at `h` if it is a sound player.
    pub(crate) fn watch(&mut self, tree: &mut SceneTree, h: Handle<Node>) {
        if !matches!(tree.node(h).map(Node::kind), Some(KIND | KIND_2D | KIND_3D)) {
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
    /// A node in `still` starts its sound once it moves on again.
    pub(crate) fn step(
        &mut self,
        tree: &mut SceneTree,
        view: Option<(Vec2, Vec2)>,
        still: &std::collections::HashSet<Handle<Node>>,
    ) {
        self.players.retain(|h| tree.node(*h).is_some());
        for &h in &self.players {
            if still.contains(&h) || !flag(tree, h, "playing") {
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
            let (gain, pan) = match tree.node(h).map(Node::kind) {
                Some(KIND_2D) => placed(tree, h, view),
                Some(KIND_3D) => placed_3d(tree, h),
                _ => (1.0, 0.0),
            };
            self.pending.push(SoundRequest {
                node: tree.path_of(h).unwrap_or_default(),
                stream: stream.clone(),
                volume: volume * gain,
                pan,
                pitch: number(tree, h, "pitch", 1.0),
                looping: flag(tree, h, "loop"),
                bus: match tree.property(h, "bus") {
                    Some(Variant::Str(bus)) => bus.clone(),
                    _ => String::new(),
                },
            });
        }
    }

    /// Sets the volume of a bus, from `0` to `4`. Says why not when it cannot.
    pub(crate) fn set_bus(&mut self, name: &str, volume: f64) -> Result<(), String> {
        if name.is_empty() || !volume.is_finite() {
            return Err("a bus has a name and a finite volume".into());
        }
        if self.buses.len() >= MAX_BUSES && !self.buses.contains_key(name) {
            return Err(format!("there are {MAX_BUSES} buses at most"));
        }
        let volume = volume.clamp(0.0, 4.0) as f32;
        self.buses.insert(name.to_string(), volume);
        self.changed.insert(name.to_string());
        Ok(())
    }

    /// Puts an effect on a bus, changes it or, with zero, takes it off.
    pub(crate) fn set_effect(
        &mut self,
        name: &str,
        effect: &str,
        value: f64,
    ) -> Result<(), String> {
        if name.is_empty() || !value.is_finite() || value < 0.0 {
            return Err("a bus has a name, and an effect a value of zero or more".into());
        }
        let Some(effect) = Effect::named(effect) else {
            return Err(format!(
                "there is no effect `{effect}`: lowpass, highpass, echo or reverb"
            ));
        };
        // Only the last value of each matters.
        self.effects.retain(|(n, e, _)| n != name || *e != effect);
        if self.effects.len() >= MAX_CHANGES {
            return Err("too many bus effects at once".into());
        }
        self.effects.push((name.to_string(), effect, value as f32));
        Ok(())
    }

    /// The bus effects set since the last call.
    pub(crate) fn take_effects(&mut self) -> Vec<(String, Effect, f32)> {
        std::mem::take(&mut self.effects)
    }

    /// The volume of a bus, `1` while nothing has set it.
    pub(crate) fn bus(&self, name: &str) -> f32 {
        self.buses.get(name).copied().unwrap_or(1.0)
    }

    /// The buses whose volume changed since the last call, with their volumes.
    pub(crate) fn take_buses(&mut self) -> Vec<(String, f32)> {
        std::mem::take(&mut self.changed)
            .into_iter()
            .map(|name| {
                let volume = self.bus(&name);
                (name, volume)
            })
            .collect()
    }

    pub(crate) fn take(&mut self) -> Vec<SoundRequest> {
        std::mem::take(&mut self.pending)
    }
}
