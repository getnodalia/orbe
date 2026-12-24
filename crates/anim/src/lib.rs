// SPDX-License-Identifier: MIT
//! Orbe's animation: keyframe [`Track`]s that drive node properties over time, grouped into an
//! [`Animation`], a [`Player`] that advances one, and [`Pose`]s, which mix several. An animation can
//! also make [`Event`]s happen: calls and sounds.
//!
//! A track targets one property of one node, named by its path from the node the animation is
//! applied to. Sampling interpolates numbers, vectors and colours; every other value holds until
//! the next key. Everything that enters an animation is validated, so applying one to any scene
//! cannot panic: tracks whose node or property cannot be found are skipped.

mod edit;
mod events;
mod pose;

pub use edit::{Clip, Happening, Lane, MIN_LENGTH};
pub use events::{Event, What};
pub use pose::{shares, Pose};

use orbe_core::{Handle, Variant};
use orbe_scene::{valid_property, Node, SceneTree};
use std::fmt;

/// Most keys one track may hold.
pub const MAX_KEYS: usize = 100_000;
/// Most tracks one animation may hold.
pub const MAX_TRACKS: usize = 10_000;
/// Longest animation, in seconds.
pub const MAX_LENGTH: f32 = 86_400.0;

/// Why an animation or track was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimError {
    /// The length is not a finite number of seconds in `(0, MAX_LENGTH]`.
    InvalidLength,
    /// The property name is not a valid property name.
    InvalidProperty,
    /// A key time is not finite, outside the animation, or not after the previous key.
    InvalidKeyTime,
    /// A track has no keys or more than [`MAX_KEYS`].
    InvalidKeyCount,
    /// The animation already has [`MAX_TRACKS`] tracks.
    TooManyTracks,
}

impl fmt::Display for AnimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AnimError::InvalidLength => "the animation length is not valid",
            AnimError::InvalidProperty => "the property name is not valid",
            AnimError::InvalidKeyTime => {
                "key times must be finite, inside the animation and increasing"
            }
            AnimError::InvalidKeyCount => {
                "a track needs between one and the maximum number of keys"
            }
            AnimError::TooManyTracks => "the animation has too many tracks",
        })
    }
}

impl std::error::Error for AnimError {}

/// How values are blended between two keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interpolation {
    /// Hold the earlier key's value until the next key.
    Step,
    /// Like [`Interpolation::Step`], and leave the property as it is until the first key.
    Jump,
    /// Blend linearly where the values allow it, otherwise hold.
    Linear,
    /// Go through the keys in a smooth curve where the values allow it, otherwise hold.
    Cubic,
}

/// A value at a time.
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    /// Seconds from the start of the animation.
    pub time: f32,
    /// The value.
    pub value: Variant,
}

/// The keys of one property of one node.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    node: String,
    property: String,
    interpolation: Interpolation,
    keys: Vec<Key>,
    /// How the way that starts at each key is eased; a key without one goes evenly.
    eases: Vec<f32>,
}

/// How far along something is after `part` of its time: above 1 it starts slowly, between 0 and 1
/// it ends slowly, below 0 it does both, and 1 is even.
pub fn eased(part: f64, ease: f32) -> f64 {
    let x = part.clamp(0.0, 1.0);
    let ease = f64::from(ease);
    if ease == 0.0 {
        0.0
    } else if ease >= 1.0 {
        x.powf(ease)
    } else if ease > 0.0 {
        1.0 - (1.0 - x).powf(1.0 / ease)
    } else if x < 0.5 {
        0.5 * (2.0 * x).powf(-ease)
    } else {
        1.0 - 0.5 * (2.0 - 2.0 * x).powf(-ease)
    }
}

impl Track {
    /// A track for `property` of the node at `node` (a path from the animated root, `.` for the
    /// root itself). Keys must be non-empty, with finite, strictly increasing times.
    pub fn new(
        node: &str,
        property: &str,
        interpolation: Interpolation,
        keys: Vec<Key>,
    ) -> Result<Track, AnimError> {
        if !valid_property(property) {
            return Err(AnimError::InvalidProperty);
        }
        if keys.is_empty() || keys.len() > MAX_KEYS {
            return Err(AnimError::InvalidKeyCount);
        }
        let mut prev = f32::NEG_INFINITY;
        for k in &keys {
            if !k.time.is_finite() || k.time < 0.0 || k.time <= prev {
                return Err(AnimError::InvalidKeyTime);
            }
            prev = k.time;
        }
        Ok(Track {
            node: node.to_string(),
            property: property.to_string(),
            interpolation,
            keys,
            eases: Vec::new(),
        })
    }

    /// The same track with the way from each key to the next eased, in the order of the keys
    /// (see [`eased`]). A value that is not finite goes evenly.
    #[must_use]
    pub fn with_eases(mut self, eases: Vec<f32>) -> Track {
        self.eases = eases
            .into_iter()
            .map(|e| if e.is_finite() { e } else { 1.0 })
            .collect();
        self
    }

    /// Path of the animated node.
    pub fn node(&self) -> &str {
        &self.node
    }

    /// The animated property.
    pub fn property(&self) -> &str {
        &self.property
    }

    /// The keys.
    pub fn keys(&self) -> &[Key] {
        &self.keys
    }

    /// The value at time `t`: the first key's before it, the last key's after the last. `None` before
    /// the first key of a track that jumps.
    pub fn sample(&self, t: f32) -> Option<Variant> {
        let first = self.keys.first()?;
        let last = self.keys.last()?;
        if self.interpolation == Interpolation::Jump && t < first.time {
            return None;
        }
        if !t.is_finite() || t <= first.time {
            return Some(first.value.clone());
        }
        if t >= last.time {
            return Some(last.value.clone());
        }
        // The first key strictly after `t`; there is always one before it.
        let after = self.keys.partition_point(|k| k.time <= t);
        let (a, b) = (self.keys.get(after.checked_sub(1)?)?, self.keys.get(after)?);
        let span = b.time - a.time;
        if matches!(
            self.interpolation,
            Interpolation::Linear | Interpolation::Cubic
        ) && span > 0.0
        {
            let part = f64::from((t - a.time) / span);
            let ease = self.eases.get(after - 1).copied().unwrap_or(1.0);
            let part = eased(part, ease);
            let blended = match self.interpolation {
                Interpolation::Cubic => self.curve(after, part),
                _ => pose::sum(&[(&a.value, 1.0 - part), (&b.value, part)]),
            };
            if let Some(v) = blended {
                return Some(v);
            }
        }
        Some(a.value.clone())
    }

    /// The point `part` of the way from the key before `after` to that key, on the Catmull-Rom curve
    /// through the four keys around it, spaced as their times are: straight lines through each pair
    /// of keys, and mixes of those, by the pyramid of Barry and Goldman.
    /// At the ends, where there is no key to come from or to go to, it starts and stops gently.
    fn curve(&self, after: usize, part: f64) -> Option<Variant> {
        let from = after.checked_sub(1)?;
        let (a, b) = (self.keys.get(from)?, self.keys.get(after)?);
        let before = from.checked_sub(1).and_then(|i| self.keys.get(i));
        let before = before.unwrap_or(a);
        let next = self.keys.get(after + 1).unwrap_or(b);
        let gap = |from: &Key, to: &Key| f64::from(to.time) - f64::from(from.time);
        let (early, span, late) = (gap(before, a), gap(a, b), gap(b, next));
        let t = part * span;
        // How far along each line is. Without a neighbour there is no line, only its key.
        let first = if early > 0.0 { t / early } else { 0.0 };
        let last = if late > 0.0 { (t - span) / late } else { 0.0 };
        let low = (1.0 - part) * (1.0 - (t + early) / (span + early));
        let high = part * t / (span + late);
        let middle = 1.0 - low - high;
        pose::sum(&[
            (&before.value, -first * low),
            (&a.value, (1.0 + first) * low + (1.0 - part) * middle),
            (&b.value, part * middle + (1.0 - last) * high),
            (&next.value, last * high),
        ])
    }
}

/// A named set of tracks and events of a given length.
#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    name: String,
    length: f32,
    looping: bool,
    tracks: Vec<Track>,
    events: Vec<Event>,
}

impl Animation {
    /// An empty animation of `length` seconds.
    pub fn new(name: &str, length: f32, looping: bool) -> Result<Animation, AnimError> {
        if !length.is_finite() || length <= 0.0 || length > MAX_LENGTH {
            return Err(AnimError::InvalidLength);
        }
        Ok(Animation {
            name: name.to_string(),
            length,
            looping,
            tracks: Vec::new(),
            events: Vec::new(),
        })
    }

    /// The name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Length in seconds.
    pub fn length(&self) -> f32 {
        self.length
    }

    /// Whether playback wraps around at the end.
    pub fn looping(&self) -> bool {
        self.looping
    }

    /// The tracks.
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// Adds a track. Its keys must fall inside the animation.
    pub fn add_track(&mut self, track: Track) -> Result<(), AnimError> {
        if self.tracks.len() >= MAX_TRACKS {
            return Err(AnimError::TooManyTracks);
        }
        if track.keys.last().is_some_and(|k| k.time > self.length) {
            return Err(AnimError::InvalidKeyTime);
        }
        self.tracks.push(track);
        Ok(())
    }

    /// Maps a playback time to a time inside the animation: wrapped when looping, clamped
    /// otherwise.
    pub fn wrap(&self, t: f32) -> f32 {
        if !t.is_finite() {
            return 0.0;
        }
        if self.looping {
            t.rem_euclid(self.length)
        } else {
            t.clamp(0.0, self.length)
        }
    }

    /// Sets every animated property of the tree, below `root`, to its value at time `t`. Returns
    /// how many properties were set; tracks whose node cannot be found are skipped.
    pub fn apply(&self, tree: &mut SceneTree, root: Handle<Node>, t: f32) -> usize {
        let t = self.wrap(t);
        let mut applied = 0;
        for track in &self.tracks {
            let Some(node) = tree.find(root, &track.node) else {
                continue;
            };
            let Some(value) = track.sample(t) else {
                continue;
            };
            if tree.set_property(node, &track.property, value).is_ok() {
                applied += 1;
            }
        }
        applied
    }
}

/// Plays one animation: holds the time and advances it.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    animation: Animation,
    time: f32,
    speed: f32,
    playing: bool,
    finished: bool,
}

impl Player {
    /// A stopped player at the start of `animation`.
    pub fn new(animation: Animation) -> Player {
        Player {
            animation,
            time: 0.0,
            speed: 1.0,
            playing: false,
            finished: false,
        }
    }

    /// The animation.
    pub fn animation(&self) -> &Animation {
        &self.animation
    }

    /// The current time inside the animation.
    pub fn time(&self) -> f32 {
        self.time
    }

    /// Whether it is advancing.
    pub fn playing(&self) -> bool {
        self.playing
    }

    /// Sets the playback speed (negative plays backwards). A non-finite value is ignored.
    pub fn set_speed(&mut self, speed: f32) {
        if speed.is_finite() {
            self.speed = speed.clamp(-1000.0, 1000.0);
        }
    }

    /// The playback speed.
    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// Starts or resumes playback from the current time.
    pub fn play(&mut self) {
        self.playing = true;
        self.finished = false;
    }

    /// Stops and rewinds.
    pub fn stop(&mut self) {
        self.playing = false;
        self.time = 0.0;
        self.finished = false;
    }

    /// Jumps to a time inside the animation.
    pub fn seek(&mut self, t: f32) {
        self.time = self.animation.wrap(t);
    }

    /// Advances by `dt` seconds. Returns `true` on the step a non-looping animation reaches its end.
    pub fn advance(&mut self, dt: f32) -> bool {
        if !self.playing || !dt.is_finite() || dt < 0.0 {
            return false;
        }
        let next = self.time + dt * self.speed;
        if self.animation.looping() {
            self.time = self.animation.wrap(next);
            return false;
        }
        self.time = self.animation.wrap(next);
        let at_end = (self.speed >= 0.0 && next >= self.animation.length())
            || (self.speed < 0.0 && next <= 0.0);
        if at_end && !self.finished {
            self.finished = true;
            self.playing = false;
            return true;
        }
        false
    }

    /// Applies the current time to the scene; see [`Animation::apply`].
    pub fn apply(&self, tree: &mut SceneTree, root: Handle<Node>) -> usize {
        self.animation.apply(tree, root, self.time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_math::{Color, Vec2};

    #[test]
    fn a_smooth_track_goes_through_its_keys_without_corners() {
        let keys = floats(&[(0.0, 0.0), (1.0, 4.0), (3.0, 4.0), (4.0, 0.0)]);
        let t = Track::new(".", "x", Interpolation::Cubic, keys).unwrap();
        let at = |s: f32| match t.sample(s) {
            Some(Variant::Float(f)) => f,
            other => panic!("{other:?}"),
        };
        for (s, v) in [(0.0, 0.0), (1.0, 4.0), (3.0, 4.0), (4.0, 0.0)] {
            assert!((at(s) - v).abs() < 1e-6);
        }
        // Even about the middle, above the straight line, and with one slope at a key.
        assert!(at(2.0) > 4.3 && (at(1.5) - at(2.5)).abs() < 1e-6);
        let slope = |s: f32| (at(s + 1e-3) - at(s)) / 1e-3;
        assert!((slope(0.999) - slope(1.0)).abs() < 0.05);
        // Keys on a line stay on it, between two others.
        let line = floats(&[(0.0, 0.0), (1.0, 1.0), (4.0, 4.0), (6.0, 6.0)]);
        let line = Track::new(".", "x", Interpolation::Cubic, line).unwrap();
        for s in [1.3, 2.7, 3.9] {
            let Some(Variant::Float(v)) = line.sample(s) else {
                panic!("no number");
            };
            assert!((v - f64::from(s)).abs() < 1e-5);
        }
    }

    fn key(time: f32, value: Variant) -> Key {
        Key { time, value }
    }

    fn floats(points: &[(f32, f64)]) -> Vec<Key> {
        points
            .iter()
            .map(|&(t, v)| key(t, Variant::Float(v)))
            .collect()
    }

    #[test]
    fn an_eased_way_starts_or_ends_slowly() {
        let keys = floats(&[(0.0, 0.0), (1.0, 100.0), (2.0, 0.0)]);
        let track = Track::new(".", "x", Interpolation::Linear, keys)
            .unwrap()
            .with_eases(vec![2.0, f32::NAN]);
        assert_eq!(track.sample(0.5), Some(Variant::Float(25.0)));
        // A value that is not a number, and a key without one, go evenly.
        assert_eq!(track.sample(1.5), Some(Variant::Float(50.0)));
        assert_eq!(eased(0.5, 0.5), 0.75);
        assert_eq!(eased(0.25, -2.0), 0.125);
        assert_eq!(eased(0.5, 1.0), 0.5);
    }

    #[test]
    fn linear_and_step_sampling() {
        let lin = Track::new(
            ".",
            "x",
            Interpolation::Linear,
            floats(&[(0.0, 0.0), (2.0, 10.0), (4.0, 0.0)]),
        )
        .unwrap();
        assert_eq!(lin.sample(-1.0), Some(Variant::Float(0.0)));
        assert_eq!(lin.sample(1.0), Some(Variant::Float(5.0)));
        assert_eq!(lin.sample(3.0), Some(Variant::Float(5.0)));
        assert_eq!(lin.sample(9.0), Some(Variant::Float(0.0)));
        let step = Track::new(
            ".",
            "x",
            Interpolation::Step,
            floats(&[(0.0, 1.0), (1.0, 2.0)]),
        )
        .unwrap();
        assert_eq!(step.sample(0.99), Some(Variant::Float(1.0)));
        assert_eq!(step.sample(1.0), Some(Variant::Float(2.0)));
        assert_eq!(step.sample(f32::NAN), Some(Variant::Float(1.0)));
    }

    #[test]
    fn vectors_colours_ints_and_holds() {
        let v = Track::new(
            ".",
            "position",
            Interpolation::Linear,
            vec![
                key(0.0, Variant::Vec2(Vec2::new(0.0, 0.0))),
                key(1.0, Variant::Vec2(Vec2::new(10.0, -10.0))),
            ],
        )
        .unwrap();
        assert_eq!(v.sample(0.5), Some(Variant::Vec2(Vec2::new(5.0, -5.0))));
        let c = Track::new(
            ".",
            "color",
            Interpolation::Linear,
            vec![
                key(0.0, Variant::Color(Color::new(0.0, 0.0, 0.0, 1.0))),
                key(1.0, Variant::Color(Color::new(1.0, 1.0, 1.0, 1.0))),
            ],
        )
        .unwrap();
        assert_eq!(
            c.sample(0.5),
            Some(Variant::Color(Color::new(0.5, 0.5, 0.5, 1.0)))
        );
        let i = Track::new(
            ".",
            "n",
            Interpolation::Linear,
            vec![key(0.0, Variant::Int(0)), key(1.0, Variant::Int(10))],
        )
        .unwrap();
        assert_eq!(i.sample(0.5), Some(Variant::Int(5)));
        // Strings cannot be blended: they hold.
        let s = Track::new(
            ".",
            "text",
            Interpolation::Linear,
            vec![key(0.0, "a".into()), key(1.0, "b".into())],
        )
        .unwrap();
        assert_eq!(s.sample(0.5), Some(Variant::from("a")));
    }

    #[test]
    fn tracks_and_animations_are_validated() {
        assert_eq!(
            Track::new(".", "bad name", Interpolation::Step, floats(&[(0.0, 0.0)])),
            Err(AnimError::InvalidProperty)
        );
        assert_eq!(
            Track::new(".", "x", Interpolation::Step, vec![]),
            Err(AnimError::InvalidKeyCount)
        );
        assert_eq!(
            Track::new(
                ".",
                "x",
                Interpolation::Step,
                floats(&[(1.0, 0.0), (1.0, 1.0)])
            ),
            Err(AnimError::InvalidKeyTime)
        );
        assert_eq!(
            Track::new(".", "x", Interpolation::Step, floats(&[(f32::NAN, 0.0)])),
            Err(AnimError::InvalidKeyTime)
        );
        assert_eq!(
            Track::new(".", "x", Interpolation::Step, floats(&[(-1.0, 0.0)])),
            Err(AnimError::InvalidKeyTime)
        );
        assert_eq!(
            Animation::new("a", 0.0, false),
            Err(AnimError::InvalidLength)
        );
        assert_eq!(
            Animation::new("a", f32::INFINITY, false),
            Err(AnimError::InvalidLength)
        );
        let mut a = Animation::new("a", 1.0, false).unwrap();
        let late = Track::new(".", "x", Interpolation::Step, floats(&[(2.0, 0.0)])).unwrap();
        assert_eq!(a.add_track(late), Err(AnimError::InvalidKeyTime));
    }

    #[test]
    fn applying_to_a_scene() {
        let mut tree = SceneTree::new("Root", "Node2D").unwrap();
        let root = tree.root();
        let child = tree.add_child(root, "Child", "Node2D").unwrap();
        let mut a = Animation::new("slide", 2.0, true).unwrap();
        a.add_track(
            Track::new(
                "Child",
                "x",
                Interpolation::Linear,
                floats(&[(0.0, 0.0), (2.0, 100.0)]),
            )
            .unwrap(),
        )
        .unwrap();
        a.add_track(
            Track::new("Missing", "x", Interpolation::Step, floats(&[(0.0, 1.0)])).unwrap(),
        )
        .unwrap();
        assert_eq!(a.apply(&mut tree, root, 1.0), 1);
        assert_eq!(tree.property(child, "x"), Some(&Variant::Float(50.0)));
        // Looping wraps: 3.0 is 1.0 into the second run.
        a.apply(&mut tree, root, 3.0);
        assert_eq!(tree.property(child, "x"), Some(&Variant::Float(50.0)));
        assert_eq!(a.wrap(f32::NAN), 0.0);
    }

    #[test]
    fn player_advances_loops_and_finishes() {
        let mut a = Animation::new("a", 1.0, false).unwrap();
        a.add_track(
            Track::new(
                ".",
                "x",
                Interpolation::Linear,
                floats(&[(0.0, 0.0), (1.0, 1.0)]),
            )
            .unwrap(),
        )
        .unwrap();
        let mut p = Player::new(a.clone());
        assert!(!p.advance(0.5), "a stopped player does not move");
        assert_eq!(p.time(), 0.0);
        p.play();
        assert!(!p.advance(0.4));
        assert!((p.time() - 0.4).abs() < 1e-6);
        assert!(p.advance(0.8), "reaching the end is reported once");
        assert_eq!(p.time(), 1.0);
        assert!(!p.playing());
        assert!(!p.advance(0.1));
        p.set_speed(-1.0);
        p.play();
        assert!(p.advance(2.0));
        assert_eq!(p.time(), 0.0);

        let mut looped = Player::new(Animation::new("l", 1.0, true).unwrap());
        looped.play();
        assert!(!looped.advance(2.25));
        assert!((looped.time() - 0.25).abs() < 1e-5);
        looped.seek(f32::NAN);
        assert_eq!(looped.time(), 0.0);
        looped.set_speed(f32::NAN);
        assert!(!looped.advance(f32::NAN) && !looped.advance(-1.0));
        looped.stop();
        assert!(!looped.playing());
    }
}
