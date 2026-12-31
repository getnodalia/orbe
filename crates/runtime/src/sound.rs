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
//! | `loop` | Whether the sound repeats until it is stopped, `false` by default |
//! | `autoplay` | Whether it starts with the game, `false` by default |
//! | `playing` | Set it to `true` (from a script, an animation, the editor) to start the sound; it reads `false` again once the request is made |
//! | `stream_paused` | Holds what is playing where it is |
//! | `max_polyphony` | How many of its sounds are heard at once: one more ends the oldest. Unset, all are |
//!
//! `volume`, `pitch` and the place of the node count while a sound plays, not only when it
//! starts. Scripts also have `play_sound(path[, seconds to fade in])`,
//! `stop_sound(path[, seconds to fade out])` and `sound_playing(path)`; a sound that comes to its
//! end calls the player's `_sound_finished()`, which is a signal too. When a player is removed,
//! or its scene is left, its repeating sounds stop and the others play to their end.
//!
//! An `AudioStreamPlayer2D` is also heard from where it stands, by the current `AudioListener2D`
//! or as the middle of what shows listens: it fades to nothing at `max_distance` (`2000` by
//! default) along the curve set by `attenuation` (`1` is a straight line), and leans to the side
//! it is on.
//!
//! An `AudioStreamPlayer3D` is heard by the current `AudioListener3D`, or by the first active
//! `Camera3D`: at full volume within `unit_size` (`10` by default) and fading beyond it as
//! `attenuation_model` says (`0` one over the distance, `1` over its square, `2` by a logarithm,
//! `3` not at all), to nothing at `max_distance` when that is above zero, leaning to the side of
//! the listener it is on. `doppler` (`0` by default, `1` as in air) raises it as the two come
//! closer and lowers it as they part.
//!
//! `panning_strength` says how much both lean, and `occlusion` (`0` by default, up to `1`) how
//! much a solid body in between muffles them.
//!
//! Each request becomes a [`SoundRequest`] that [`crate::Game::take_sounds`] hands to the front
//! end, which owns the output device; what happens to it later comes from
//! [`crate::Game::take_sound_changes`], and the front end says with
//! [`crate::Game::sound_ended`] which sounds are over. Players a script brings in with `spawn`
//! are watched too.

use orbe_audio::{Effect, Heard};
use orbe_core::{Handle, Variant};
use orbe_math::{Mat4, Vec2, Vec3};
use orbe_scene::{Node, SceneTree};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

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

/// Most sounds followed while they play.
const MAX_LIVE: usize = 256;

/// The speed of sound in air, in metres a second.
const SOUND_SPEED: f32 = 343.0;

/// Something that covers more metres a second than this was put there, not moved.
const FASTEST: f32 = 300.0;

/// How long a change of pitch by movement, or of what is in between, takes to settle, in seconds.
const SETTLING: f32 = 0.08;

/// How much of the loudness of a sound a wall in between takes away.
const WALL_LOSS: f32 = 0.6;

/// How long the repeating sounds of a player that is gone take to go quiet, in seconds.
const LAST_FADE: f32 = 0.05;

/// One sound to start.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundRequest {
    /// What the sound is known by from now on; no two of a game share it.
    pub voice: u64,
    /// Path of the player node.
    pub node: String,
    /// The `stream` value, as written in the scene.
    pub stream: String,
    /// How it is heard as it starts.
    pub heard: Heard,
    /// Seconds it takes to be heard in full.
    pub fade_in: f32,
    /// Whether the sound repeats.
    pub looping: bool,
    /// The bus it plays on; empty for the master one.
    pub bus: String,
}

/// What happens to a sound that plays.
#[derive(Clone, Debug, PartialEq)]
pub enum SoundChange {
    /// It is heard differently from now on.
    Heard {
        /// The sound.
        voice: u64,
        /// How it is heard.
        heard: Heard,
    },
    /// It is to stop.
    Stop {
        /// The sound.
        voice: u64,
        /// Seconds it takes to go quiet.
        fade: f32,
    },
}

/// What says whether something solid stands between two places, but for the nodes on the way
/// from either of the two given to the top of the scene.
pub(crate) trait Walls {
    fn between_2d(
        &self,
        tree: &SceneTree,
        from: Vec2,
        to: Vec2,
        but: [Option<Handle<Node>>; 2],
    ) -> bool;
    fn between_3d(
        &self,
        tree: &SceneTree,
        from: Vec3,
        to: Vec3,
        but: [Option<Handle<Node>>; 2],
    ) -> bool;
}

/// Where the ears of a game are in an update.
struct Ears {
    flat: Option<(Vec2, f32, Option<Handle<Node>>)>,
    deep: Option<(Mat4, Vec3, Handle<Node>)>,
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

impl Ears {
    /// The ears of `tree`: in 2D the current listener or the middle of what shows, in 3D the
    /// current listener or the camera, `was` telling where that one was `dt` seconds ago.
    fn of(
        tree: &SceneTree,
        view: Option<(Vec2, Vec2)>,
        was: Option<(Handle<Node>, Vec3)>,
        dt: f32,
    ) -> Ears {
        let flat = view.map(|(least, most)| {
            let listener = marked(tree, "AudioListener2D");
            let at = listener.map_or_else(
                || Vec2::new((least.x + most.x) / 2.0, (least.y + most.y) / 2.0),
                |l| orbe_collision::world_transform(tree, l).origin,
            );
            (at, (most.x - least.x) / 2.0, listener)
        });
        let deep = marked(tree, "AudioListener3D")
            .or_else(|| listener(tree))
            .map(|h| {
                let ear = orbe_collision::space::world_transform(tree, h);
                let at = ear.transform_point(Vec3::ZERO);
                let before = was.and_then(|(who, was)| (who == h).then_some(was));
                (ear, speed(before, at, dt), h)
            });
        Ears { flat, deep }
    }
}

/// How fast something that was at `before` moves; still when that is not known.
fn speed(before: Option<Vec3>, at: Vec3, dt: f32) -> Vec3 {
    let Some(before) = before.filter(|_| dt > 0.0) else {
        return Vec3::ZERO;
    };
    let v = (at - before) * (1.0 / dt);
    if v.is_finite() && v.length_squared() < FASTEST * FASTEST {
        v
    } else {
        Vec3::ZERO
    }
}

/// How loud (from `0` to `1`) and to which side a 2D player is heard; full and centred when
/// nothing says what shows.
fn placed(tree: &SceneTree, h: Handle<Node>, ears: &Ears) -> (f32, f32) {
    let Some((ear, half, _)) = ears.flat else {
        return (1.0, 0.0);
    };
    let at = orbe_collision::world_transform(tree, h).origin;
    let (dx, dy) = (at.x - ear.x, at.y - ear.y);
    let distance = dx.hypot(dy);
    let reach = number(tree, h, "max_distance", DEFAULT_REACH);
    let curve = number(tree, h, "attenuation", 1.0).clamp(0.0, 16.0);
    if !distance.is_finite() || reach <= 0.0 || distance >= reach {
        return (0.0, 0.0);
    }
    let gain = (1.0 - distance / reach).powf(curve);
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

/// How loud (from `0` to `1`) and to which side a 3D player at `at` is heard; full and centred
/// when nobody hears.
fn placed_3d(tree: &SceneTree, h: Handle<Node>, at: Vec3, ears: &Ears) -> (f32, f32) {
    let Some((ear, _, _)) = &ears.deep else {
        return (1.0, 0.0);
    };
    let origin = ear.transform_point(Vec3::ZERO);
    let right = ear.transform_vector(Vec3::new(1.0, 0.0, 0.0));
    let away = at - origin;
    let distance = away.length();
    let reach = number(tree, h, "max_distance", 0.0);
    let unit = number(tree, h, "unit_size", DEFAULT_UNIT).max(0.0);
    if !distance.is_finite() || (reach > 0.0 && distance >= reach) {
        return (0.0, 0.0);
    }
    let near = if distance > unit {
        unit / distance
    } else {
        1.0
    };
    let mut gain = match tree.property(h, "attenuation_model") {
        Some(Variant::Int(1)) => near * near,
        // Three decibels less each time the distance doubles, give or take.
        Some(Variant::Int(2)) => near.sqrt(),
        Some(Variant::Int(3)) => 1.0,
        _ => near,
    };
    if reach > 0.0 {
        gain *= 1.0 - distance / reach;
    }
    let width = right.length() * distance;
    let pan = if width > 1e-6 {
        (away.dot(right) / width).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    (gain, pan)
}

/// How much higher a sound at `at` that moves at `speed` is heard, `strength` times as in air.
fn bend(at: Vec3, speed: Vec3, ears: &Ears, strength: f32) -> f32 {
    let Some((ear, ear_speed, _)) = &ears.deep else {
        return 1.0;
    };
    let away = at - ear.transform_point(Vec3::ZERO);
    let distance = away.length();
    if strength <= 0.0 || distance < 1e-3 || !distance.is_finite() {
        return 1.0;
    }
    let away = away * (1.0 / distance);
    let towards = SOUND_SPEED + strength * ear_speed.dot(away);
    let parting = SOUND_SPEED + strength * speed.dot(away);
    if parting <= 0.0 {
        return 2.0;
    }
    (towards / parting).clamp(0.5, 2.0)
}

/// A sound that plays.
struct Live {
    voice: u64,
    player: Handle<Node>,
    looping: bool,
    /// How the front end was last told it is heard.
    told: Heard,
    /// Where it was, for one in a 3D scene, and what its movement and the walls do to it now.
    was: Option<Vec3>,
    bend: f32,
    wall: f32,
}

impl Live {
    /// How it is heard now, `dt` seconds after the last time; zero for one that starts.
    fn hear(&mut self, tree: &SceneTree, ears: &Ears, walls: &dyn Walls, dt: f32) -> Heard {
        let h = self.player;
        let kind = tree.node(h).map(Node::kind);
        let hidden = number(tree, h, "occlusion", 0.0).clamp(0.0, 1.0);
        let mut bent = 1.0;
        let (gain, pan, walled) = match kind {
            Some(KIND_2D) => {
                let (gain, pan) = placed(tree, h, ears);
                let walled = hidden > 0.0
                    && ears.flat.is_some_and(|(ear, _, listener)| {
                        let at = orbe_collision::world_transform(tree, h).origin;
                        walls.between_2d(tree, ear, at, [Some(h), listener])
                    });
                (gain, pan, walled)
            }
            Some(KIND_3D) => {
                let at =
                    orbe_collision::space::world_transform(tree, h).transform_point(Vec3::ZERO);
                let speed = speed(self.was.replace(at), at, dt);
                bent = bend(
                    at,
                    speed,
                    ears,
                    number(tree, h, "doppler", 0.0).clamp(0.0, 8.0),
                );
                let (gain, pan) = placed_3d(tree, h, at, ears);
                let walled = hidden > 0.0
                    && ears.deep.as_ref().is_some_and(|(ear, _, listener)| {
                        let ear = ear.transform_point(Vec3::ZERO);
                        walls.between_3d(tree, ear, at, [Some(h), Some(*listener)])
                    });
                (gain, pan, walled)
            }
            _ => (1.0, 0.0, false),
        };
        let wall = if walled { hidden } else { 0.0 };
        let ease = if dt > 0.0 {
            1.0 - (-dt / SETTLING).exp()
        } else {
            1.0
        };
        self.bend += (bent - self.bend) * ease;
        self.wall += (wall - self.wall) * ease;
        if self.wall < 1e-3 {
            self.wall = 0.0;
        }
        let volume = number(tree, h, "volume", 1.0).max(0.0);
        let lean = number(tree, h, "panning_strength", 1.0).clamp(0.0, 1.0);
        Heard {
            volume: volume * gain * (1.0 - WALL_LOSS * self.wall),
            pan: pan * lean,
            pitch: number(tree, h, "pitch", 1.0) * self.bend,
            muffle: self.wall,
        }
    }
}

/// Whether the difference between the two can be heard.
fn differs(a: &Heard, b: &Heard) -> bool {
    (a.volume - b.volume).abs() > 1e-3
        || (a.pan - b.pan).abs() > 2e-3
        || (a.pitch - b.pitch).abs() > 2e-4
        || (a.muffle - b.muffle).abs() > 2e-3
}

/// The players of a running game.
#[derive(Default)]
pub(crate) struct Sounds {
    players: Vec<Handle<Node>>,
    pending: Vec<SoundRequest>,
    /// The sounds that play, oldest first, and what the next one is known by.
    live: Vec<Live>,
    next: u64,
    /// What happened to them since the front end last asked.
    changes: Vec<SoundChange>,
    /// The players whose sounds ended and whose scripts do not know yet.
    ended: Vec<Handle<Node>>,
    /// Seconds the next sound of a player takes to be heard in full.
    fades: HashMap<Handle<Node>, f32>,
    /// Who hears in 3D, and where they were.
    ear: Option<(Handle<Node>, Vec3)>,
    buses: BTreeMap<String, f32>,
    /// Bus volumes set since the front end last asked.
    changed: BTreeSet<String>,
    /// Bus effects set since the front end last asked.
    effects: Vec<(String, Effect, f32)>,
}

pub(crate) fn flag(tree: &SceneTree, h: Handle<Node>, key: &str) -> bool {
    matches!(tree.property(h, key), Some(Variant::Bool(true)))
}

/// Lets go of a sound whose player is gone: one that repeats would never end.
fn leave(live: &Live, changes: &mut Vec<SoundChange>) {
    if live.looping {
        stop(live.voice, LAST_FADE, changes);
    }
}

fn stop(voice: u64, fade: f32, changes: &mut Vec<SoundChange>) {
    // How it was to be heard no longer matters, and a front end that never asks does not make
    // this grow past what can play.
    changes.retain(|c| !matches!(c, SoundChange::Heard { voice: v, .. } if *v == voice));
    if changes.len() >= MAX_CHANGES * 2 {
        changes.remove(0);
    }
    changes.push(SoundChange::Stop { voice, fade });
}

fn tell(voice: u64, now: Heard, changes: &mut Vec<SoundChange>) {
    for change in changes.iter_mut() {
        if let SoundChange::Heard { voice: v, heard } = change {
            if *v == voice {
                *heard = now;
                return;
            }
        }
    }
    changes.push(SoundChange::Heard { voice, heard: now });
}

impl Sounds {
    /// Watches the node at `h` if it is a sound player.
    pub(crate) fn watch(&mut self, tree: &mut SceneTree, h: Handle<Node>) {
        if !Self::is_player(tree, h) {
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
        self.ear = None;
        self.fades.clear();
        self.ended.clear();
        let changes = &mut self.changes;
        self.live.retain_mut(|l| match moved.get(&l.player) {
            Some(h) => {
                l.player = *h;
                true
            }
            None => {
                leave(l, changes);
                false
            }
        });
    }

    /// The players whose sounds came to their end since the last call.
    pub(crate) fn take_ended(&mut self) -> Vec<Handle<Node>> {
        std::mem::take(&mut self.ended)
    }

    /// Notes that a sound is over, or could not be played.
    pub(crate) fn over(&mut self, voice: u64) {
        if let Some(i) = self.live.iter().position(|l| l.voice == voice) {
            self.ended.push(self.live.remove(i).player);
        }
    }

    /// What happened to the sounds that play since the last call.
    pub(crate) fn take_changes(&mut self) -> Vec<SoundChange> {
        std::mem::take(&mut self.changes)
    }

    /// The players of the scene.
    pub(crate) fn players(&self) -> &[Handle<Node>] {
        &self.players
    }

    /// Whether `h` is a sound player.
    fn is_player(tree: &SceneTree, h: Handle<Node>) -> bool {
        matches!(tree.node(h).map(Node::kind), Some(KIND | KIND_2D | KIND_3D))
    }

    /// Does what a script asks of the sounds of a player; `None` when `name` is none of its
    /// functions.
    pub(crate) fn call(
        &mut self,
        tree: &mut SceneTree,
        from: Handle<Node>,
        name: &str,
        args: &[Variant],
    ) -> Option<Result<Variant, String>> {
        if !matches!(name, "play_sound" | "stop_sound" | "sound_playing") {
            return None;
        }
        let seconds = match args.get(1) {
            None => Some(0.0),
            Some(Variant::Float(v)) if v.is_finite() && *v >= 0.0 => Some(*v as f32),
            Some(Variant::Int(v)) if *v >= 0 => Some(*v as f32),
            Some(_) => None,
        };
        let most = if name == "sound_playing" { 1 } else { 2 };
        let (Some(Variant::Str(path)), Some(seconds), true) =
            (args.first(), seconds, args.len() <= most)
        else {
            return Some(Err(format!("{name}: wrong arguments")));
        };
        let Some(h) = tree.find(from, path).filter(|h| Self::is_player(tree, *h)) else {
            return Some(Err(format!("{name}: no sound player at `{path}`")));
        };
        Some(Ok(match name {
            "play_sound" => {
                let _ = tree.set_property(h, "playing", Variant::Bool(true));
                self.fades.insert(h, seconds);
                Variant::Nil
            }
            "stop_sound" => {
                let _ = tree.set_property(h, "playing", Variant::Bool(false));
                let changes = &mut self.changes;
                self.live.retain(|l| {
                    if l.player == h {
                        stop(l.voice, seconds, changes);
                    }
                    l.player != h
                });
                Variant::Nil
            }
            _ => Variant::Bool(flag(tree, h, "playing") || self.live.iter().any(|l| l.player == h)),
        }))
    }

    /// Starts a sound of `h`, unless it has none or the front end is not listening.
    fn start(&mut self, tree: &SceneTree, h: Handle<Node>, ears: &Ears, walls: &dyn Walls) {
        let fade_in = self.fades.remove(&h).unwrap_or(0.0);
        let Some(Variant::Str(stream)) = tree.property(h, "stream") else {
            return;
        };
        if stream.is_empty() || self.pending.len() >= MAX_PENDING {
            return;
        }
        if let Some(Variant::Int(most)) = tree.property(h, "max_polyphony") {
            let most = usize::try_from(*most).unwrap_or(0);
            let playing = self.live.iter().filter(|l| l.player == h).count();
            if most > 0 && playing >= most {
                self.drop_first(|l| l.player == h);
            }
        }
        if self.live.len() >= MAX_LIVE && !self.drop_first(|l| !l.looping) {
            self.drop_first(|_| true);
        }
        let mut live = Live {
            voice: self.next,
            player: h,
            looping: flag(tree, h, "loop"),
            told: Heard::default(),
            was: None,
            bend: 1.0,
            wall: 0.0,
        };
        self.next += 1;
        live.told = live.hear(tree, ears, walls, 0.0);
        self.pending.push(SoundRequest {
            voice: live.voice,
            node: tree.path_of(h).unwrap_or_default(),
            stream: stream.clone(),
            heard: live.told,
            fade_in,
            looping: live.looping,
            bus: match tree.property(h, "bus") {
                Some(Variant::Str(bus)) => bus.clone(),
                _ => String::new(),
            },
        });
        self.live.push(live);
    }

    /// Stops the oldest sound that is `one`. Whether there was any.
    fn drop_first(&mut self, one: impl Fn(&Live) -> bool) -> bool {
        let Some(i) = self.live.iter().position(one) else {
            return false;
        };
        stop(self.live.remove(i).voice, 0.0, &mut self.changes);
        true
    }

    /// Turns every `playing = true` into a request and puts the property back to `false`, and
    /// follows the sounds that play. A node in `still` starts its sound once it moves on again.
    pub(crate) fn step(
        &mut self,
        tree: &mut SceneTree,
        view: Option<(Vec2, Vec2)>,
        still: &HashSet<Handle<Node>>,
        walls: &dyn Walls,
        dt: f64,
    ) {
        self.players.retain(|h| tree.node(*h).is_some());
        let due: Vec<Handle<Node>> = self
            .players
            .iter()
            .copied()
            .filter(|h| !still.contains(h) && flag(tree, *h, "playing"))
            .collect();
        if due.is_empty() && self.live.is_empty() {
            self.ear = None;
            return;
        }
        let dt = if dt.is_finite() {
            dt.max(0.0) as f32
        } else {
            0.0
        };
        let ears = Ears::of(tree, view, self.ear, dt);
        self.ear = ears
            .deep
            .as_ref()
            .map(|(ear, _, h)| (*h, ear.transform_point(Vec3::ZERO)));
        let changes = &mut self.changes;
        self.live.retain_mut(|l| {
            if tree.node(l.player).is_none() {
                leave(l, changes);
                return false;
            }
            let heard = l.hear(tree, &ears, walls, dt);
            if differs(&heard, &l.told) {
                l.told = heard;
                tell(l.voice, heard, changes);
            }
            true
        });
        for h in due {
            let _ = tree.set_property(h, "playing", Variant::Bool(false));
            self.start(tree, h, &ears, walls);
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

#[cfg(test)]
mod tests {
    use super::{SoundChange, SoundRequest};
    use crate::Game;
    use orbe_core::{Handle, Variant};
    use orbe_input::InputMap;
    use orbe_math::Vec3;
    use orbe_scene::{Node, SceneTree};

    const DT: f64 = 1.0 / 60.0;

    fn at(x: f32, y: f32, z: f32) -> Variant {
        Variant::Vec3(Vec3::new(x, y, z))
    }

    fn put(t: &mut SceneTree, h: Handle<Node>, values: &[(&str, Variant)]) {
        for (key, value) in values {
            t.set_property(h, key, value.clone()).unwrap();
        }
    }

    /// A player of `kind` that starts with the game, under a root with `script`.
    fn scene(kind: &str, script: &str, values: &[(&str, Variant)]) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let root = t.root();
        put(&mut t, root, &[("script", Variant::Str(script.into()))]);
        let p = t.add_child(root, "Horn", kind).unwrap();
        put(
            &mut t,
            p,
            &[
                ("stream", Variant::Str("horn.wav".into())),
                ("autoplay", Variant::Bool(true)),
                ("loop", Variant::Bool(true)),
            ],
        );
        put(&mut t, p, values);
        (t, p)
    }

    /// How a sound was last said to be heard.
    fn last(changes: &[SoundChange]) -> orbe_audio::Heard {
        let heard = changes.iter().rev().find_map(|c| match c {
            SoundChange::Heard { heard, .. } => Some(*heard),
            SoundChange::Stop { .. } => None,
        });
        heard.expect("it is heard differently")
    }

    fn started(game: &mut Game) -> SoundRequest {
        let mut sounds = game.take_sounds();
        assert_eq!(sounds.len(), 1, "{sounds:?}");
        sounds.remove(0)
    }

    #[test]
    fn what_plays_follows_the_volume_and_the_pitch_of_its_player() {
        let (t, p) = scene("AudioStreamPlayer", "", &[]);
        let mut game = Game::new(t, InputMap::new());
        game.update(DT);
        let voice = started(&mut game).voice;
        game.update(DT);
        assert!(game.take_sound_changes().is_empty(), "nothing changed");
        let set = [
            ("volume", Variant::Float(0.25)),
            ("pitch", Variant::Float(2.0)),
        ];
        put(game.tree_mut(), p, &set);
        game.update(DT);
        let changes = game.take_sound_changes();
        assert!(matches!(changes.as_slice(), [SoundChange::Heard { voice: v, .. }] if *v == voice));
        assert_eq!((last(&changes).volume, last(&changes).pitch), (0.25, 2.0));
        // Many changes before anyone asks are one.
        for i in 0..50 {
            put(
                game.tree_mut(),
                p,
                &[("volume", Variant::Float(0.5 + f64::from(i) / 100.0))],
            );
            game.update(DT);
        }
        assert_eq!(game.take_sound_changes().len(), 1);
    }

    #[test]
    fn a_script_stops_a_sound_and_knows_whether_it_plays() {
        let script = r#"
            let frame = 0
            fn _process(dt) {
                frame = frame + 1
                if frame == 2 {
                    print(sound_playing("Horn"))
                    stop_sound("Horn", 0.5)
                }
                if frame == 3 {
                    print(sound_playing("Horn"))
                    play_sound("Horn", 2)
                }
                if frame == 4 { stop_sound("Nobody") }
            }
        "#;
        let (t, _) = scene("AudioStreamPlayer", script, &[]);
        let mut game = Game::new(t, InputMap::new());
        game.update(DT);
        let voice = started(&mut game).voice;
        game.update(DT);
        assert_eq!(
            game.take_sound_changes(),
            [SoundChange::Stop { voice, fade: 0.5 }]
        );
        game.update(DT);
        let next = started(&mut game);
        assert_eq!(next.fade_in, 2.0);
        assert_ne!(next.voice, voice);
        assert_eq!(game.log(), ["true", "false"]);
        game.update(DT);
        let error = &game.failures()[0].error.message;
        assert!(error.contains("no sound player at `Nobody`"), "{error}");
    }

    #[test]
    fn a_player_is_told_when_its_sound_ends_and_not_when_it_is_stopped() {
        let (mut t, p) = scene("AudioStreamPlayer", "", &[("loop", Variant::Bool(false))]);
        let script = "fn _sound_finished() { print(\"over\") }";
        put(&mut t, p, &[("script", Variant::Str(script.into()))]);
        let mut game = Game::new(t, InputMap::new());
        game.update(DT);
        let voice = started(&mut game).voice;
        game.sound_ended(voice);
        game.sound_ended(voice);
        game.sound_ended(9999);
        game.update(DT);
        game.update(DT);
        assert_eq!(game.log(), ["over"]);
    }

    #[test]
    fn a_player_taken_away_leaves_no_sound_that_repeats() {
        for looping in [true, false] {
            let (t, p) = scene("AudioStreamPlayer", "", &[("loop", Variant::Bool(looping))]);
            let mut game = Game::new(t, InputMap::new());
            game.update(DT);
            let voice = started(&mut game).voice;
            game.tree_mut().remove(p).unwrap();
            game.update(DT);
            let stopped = game
                .take_sound_changes()
                .iter()
                .any(|c| matches!(c, SoundChange::Stop { voice: v, .. } if *v == voice));
            assert_eq!(stopped, looping);
        }
    }

    #[test]
    fn one_more_than_may_be_heard_at_once_ends_the_oldest() {
        let (t, p) = scene(
            "AudioStreamPlayer",
            "",
            &[("max_polyphony", Variant::Int(2))],
        );
        let mut game = Game::new(t, InputMap::new());
        for _ in 0..3 {
            put(game.tree_mut(), p, &[("playing", Variant::Bool(true))]);
            game.update(DT);
        }
        let voices: Vec<u64> = game.take_sounds().iter().map(|s| s.voice).collect();
        assert_eq!(voices.len(), 3);
        assert_eq!(
            game.take_sound_changes(),
            [SoundChange::Stop {
                voice: voices[0],
                fade: 0.0
            }]
        );
    }

    #[test]
    fn a_paused_player_is_held() {
        let (t, p) = scene("AudioStreamPlayer", "", &[]);
        let mut game = Game::new(t, InputMap::new());
        game.update(DT);
        assert!(game.held_sounds().is_empty());
        put(
            game.tree_mut(),
            p,
            &[("stream_paused", Variant::Bool(true))],
        );
        assert_eq!(game.held_sounds(), ["Horn"]);
    }

    /// The pitch heard of a horn that passes by the camera at `speed`, before and after.
    fn passing(speed: f32, doppler: f64) -> (f32, f32) {
        let (mut t, p) = scene(
            "AudioStreamPlayer3D",
            "",
            &[("doppler", Variant::Float(doppler))],
        );
        let root = t.root();
        t.add_child(root, "Eye", "Camera3D").unwrap();
        let mut game = Game::new(t, InputMap::new());
        let place = |i: i32| (i as f32 - 60.5) * speed * DT as f32;
        let mut heard = orbe_audio::Heard::default();
        let mut coming = 0.0;
        for i in 0..121 {
            put(
                game.tree_mut(),
                p,
                &[("position", at(place(i), 0.0, -0.01))],
            );
            game.update(DT);
            game.take_sounds();
            if let Some(SoundChange::Heard { heard: h, .. }) = game.take_sound_changes().last() {
                heard = *h;
            }
            if i == 55 {
                coming = heard.pitch;
            }
        }
        (coming, heard.pitch)
    }

    #[test]
    fn a_horn_that_passes_by_is_higher_as_it_comes_and_lower_as_it_goes() {
        let (coming, going) = passing(34.3, 1.0);
        // A tenth of the speed of sound: 1 / 0.9 and 1 / 1.1.
        assert!((coming - 1.0 / 0.9).abs() < 0.01, "{coming}");
        assert!((going - 1.0 / 1.1).abs() < 0.01, "{going}");
        assert_eq!(passing(34.3, 0.0), (1.0, 1.0), "none unless asked for");
        assert_eq!(passing(100_000.0, 1.0), (1.0, 1.0), "that is no movement");
    }

    #[test]
    fn a_wall_muffles_what_is_behind_it_but_its_own_body_does_not() {
        let values = [
            ("occlusion", Variant::Float(1.0)),
            ("position", at(0.0, 0.0, -8.0)),
        ];
        let (mut t, p) = scene("AudioStreamPlayer3D", "", &values);
        let root = t.root();
        t.add_child(root, "Eye", "Camera3D").unwrap();
        // The horn is on a car, which is no wall for it.
        let car = t.add_child(root, "Car", "StaticBody3D").unwrap();
        put(&mut t, car, &[("position", at(0.0, 0.0, -8.0))]);
        t.reparent(p, car).unwrap();
        put(&mut t, p, &[("position", at(0.0, 0.0, 0.0))]);
        let wall = t.add_child(root, "Wall", "StaticBody3D").unwrap();
        put(&mut t, wall, &[("position", at(20.0, 0.0, -4.0))]);
        for body in [car, wall] {
            let shape = t.add_child(body, "Shape", "CollisionShape3D").unwrap();
            put(
                &mut t,
                shape,
                &[
                    ("shape", Variant::Str("box".into())),
                    ("size", at(2.0, 2.0, 2.0)),
                ],
            );
        }
        let mut game = Game::new(t, InputMap::new());
        game.update(DT);
        let open = started(&mut game).heard;
        assert_eq!((open.volume, open.muffle), (1.0, 0.0));
        put(game.tree_mut(), wall, &[("position", at(0.0, 0.0, -4.0))]);
        for _ in 0..60 {
            game.update(DT);
        }
        let behind = last(&game.take_sound_changes());
        assert!(behind.muffle > 0.99, "{behind:?}");
        assert!((behind.volume - 0.4).abs() < 0.01, "{behind:?}");
    }

    #[test]
    fn the_ways_to_fade_with_distance_differ() {
        let loud = |model: i64| {
            let values = [
                ("attenuation_model", Variant::Int(model)),
                ("position", at(0.0, 0.0, -40.0)),
            ];
            let (mut t, _) = scene("AudioStreamPlayer3D", "", &values);
            let root = t.root();
            t.add_child(root, "Eye", "Camera3D").unwrap();
            let mut game = Game::new(t, InputMap::new());
            game.update(DT);
            started(&mut game).heard.volume
        };
        assert_eq!([0, 1, 2, 3].map(loud), [0.25, 0.0625, 0.5, 1.0]);
    }
}
