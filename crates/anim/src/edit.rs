// SPDX-License-Identifier: MIT
//! Editing the animations an `AnimationPlayer` keeps in its scene, without losing what an editor
//! does not show: a [`Clip`] is read from the stored value, changed, and written back.

use crate::pose::with_number;
use crate::{Interpolation, Key, Side, Track, MAX_KEYS, MAX_LENGTH, MAX_TRACKS};
use orbe_core::Variant;
use std::collections::BTreeMap;

impl Side {
    /// The two, as they come in time.
    pub const BOTH: [Side; 2] = [Side::Into, Side::Out];

    /// What a key calls how steep the curve is on this side of it.
    pub fn field(self) -> &'static str {
        match self {
            Side::Into => "slope_in",
            Side::Out => "slope_out",
        }
    }
}

/// A way for a curve to go through a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bend {
    /// As the keys around it ask.
    Smooth,
    /// Flat.
    Level,
    /// Straight to the keys on both sides.
    Corner,
}

impl Interpolation {
    /// The one a scene calls `name`; straight for a name that is none.
    pub fn named(name: &str) -> Interpolation {
        match name {
            "step" => Interpolation::Step,
            "jump" => Interpolation::Jump,
            "cubic" => Interpolation::Cubic,
            _ => Interpolation::Linear,
        }
    }
}

/// Two keys closer than this are one key.
const SAME: f32 = 0.0005;
/// The shortest animation an editor makes.
pub const MIN_LENGTH: f32 = 0.1;

type Fields = BTreeMap<String, Variant>;

/// One animation as an editor sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    length: f32,
    looping: bool,
    lanes: Vec<Lane>,
    rest: Fields,
}

/// Something a key of a row of calls and sounds does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Happening<'a> {
    /// Call the function of this name in the script of the row's node.
    Call(&'a str),
    /// Play this sound file.
    Play(&'a str),
}

impl Happening<'_> {
    fn field(self) -> (&'static str, Variant) {
        match self {
            Happening::Call(name) => ("call", Variant::Str(name.to_string())),
            Happening::Play(stream) => ("play", Variant::Str(stream.to_string())),
        }
    }
}

/// One row of a timeline: the keys of one property of a node, or the things that happen to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    keys: Vec<(f32, Fields)>,
    rest: Fields,
}

fn number(v: Option<&Variant>) -> Option<f32> {
    match v {
        Some(Variant::Float(f)) if f.is_finite() => Some(*f as f32),
        Some(Variant::Int(i)) => Some(*i as f32),
        _ => None,
    }
}

fn text<'a>(fields: &'a Fields, key: &str) -> Option<&'a str> {
    match fields.get(key) {
        Some(Variant::Str(s)) => Some(s),
        _ => None,
    }
}

/// A time kept to the millisecond and inside what an animation may last.
fn tidy(time: f32) -> f32 {
    if time.is_finite() {
        (time.clamp(0.0, MAX_LENGTH) * 1000.0).round() / 1000.0
    } else {
        0.0
    }
}

fn stored(time: f32) -> Variant {
    // Through the decimal text, so 0.1 is written as 0.1 and not as the nearest `f32`.
    Variant::Float(format!("{time}").parse().unwrap_or(0.0))
}

impl Lane {
    /// The path of the node, from the parent of the player.
    pub fn node(&self) -> &str {
        text(&self.rest, "node").unwrap_or(".")
    }

    /// The animated property; `None` for a row of calls and sounds.
    pub fn property(&self) -> Option<&str> {
        text(&self.rest, "property")
    }

    /// How values go from one key to the next: `linear`, `cubic`, `step` or `jump`.
    pub fn interpolation(&self) -> &str {
        text(&self.rest, "interpolation").unwrap_or("linear")
    }

    /// The times of the keys, in order.
    pub fn times(&self) -> impl Iterator<Item = f32> + '_ {
        self.keys.iter().map(|k| k.0)
    }

    /// The value of the key at `index`, for a property row.
    pub fn value(&self, index: usize) -> Option<&Variant> {
        self.keys.get(index)?.1.get("value")
    }

    /// What a key of a row of calls and sounds does.
    pub fn happening(&self, index: usize) -> Option<Happening<'_>> {
        let fields = &self.keys.get(index)?.1;
        match (text(fields, "call"), text(fields, "play")) {
            (Some(name), _) => Some(Happening::Call(name)),
            (None, stream) => stream.map(Happening::Play),
        }
    }

    /// The arguments a key that calls a function passes to it.
    pub fn arguments(&self, index: usize) -> &[Variant] {
        match self.keys.get(index).and_then(|(_, k)| k.get("args")) {
            Some(Variant::Array(args)) => args,
            _ => &[],
        }
    }

    /// How the way that starts at a key is eased (see [`crate::eased`]); 1 is even.
    pub fn ease(&self, index: usize) -> f32 {
        self.keys
            .get(index)
            .and_then(|(_, k)| number(k.get("transition")))
            .unwrap_or(1.0)
    }

    /// The row as it plays; `None` for a row of calls and sounds, or one that cannot play.
    pub fn track(&self) -> Option<Track> {
        self.track_as(Interpolation::named(self.interpolation()))
    }

    fn track_as(&self, how: Interpolation) -> Option<Track> {
        let mut keys = Vec::with_capacity(self.keys.len());
        let (mut eases, mut slopes) = (Vec::new(), Vec::new());
        for (time, fields) in &self.keys {
            let Some(value) = fields.get("value").cloned() else {
                continue;
            };
            keys.push(Key { time: *time, value });
            eases.push(number(fields.get("transition")).unwrap_or(1.0));
            slopes.push(Side::BOTH.map(|side| fields.get(side.field()).cloned()));
        }
        let track = Track::new(self.node(), self.property()?, how, keys).ok()?;
        Some(track.with_eases(eases).with_slopes(slopes))
    }

    /// How much the value changes in a second on one side of a key, where that was set by hand.
    pub fn slope(&self, index: usize, side: Side) -> Option<&Variant> {
        self.keys.get(index)?.1.get(side.field())
    }
}

impl Clip {
    /// An empty animation of `length` seconds.
    pub fn new(length: f32) -> Clip {
        let mut clip = Clip {
            length: MIN_LENGTH,
            looping: false,
            lanes: Vec::new(),
            rest: Fields::new(),
        };
        clip.set_length(length);
        clip
    }

    /// Reads a stored animation; `None` when it is not one.
    pub fn read(value: &Variant) -> Option<Clip> {
        let Variant::Dict(fields) = value else {
            return None;
        };
        let mut rest = fields.clone();
        let length = number(rest.remove("length").as_ref())?;
        let looping = matches!(rest.remove("loop"), Some(Variant::Bool(true)));
        let tracks = match rest.remove("tracks") {
            Some(Variant::Array(tracks)) => tracks,
            _ => Vec::new(),
        };
        let lanes = tracks
            .into_iter()
            .take(MAX_TRACKS)
            .filter_map(|t| {
                let Variant::Dict(mut fields) = t else {
                    return None;
                };
                let keys = match fields.remove("keys") {
                    Some(Variant::Array(keys)) => keys,
                    _ => Vec::new(),
                };
                let mut keys: Vec<(f32, Fields)> = keys
                    .into_iter()
                    .take(MAX_KEYS)
                    .filter_map(|k| match k {
                        Variant::Dict(k) => Some((number(k.get("time"))?, k)),
                        _ => None,
                    })
                    .collect();
                keys.sort_by(|a, b| a.0.total_cmp(&b.0));
                Some(Lane { keys, rest: fields })
            })
            .collect();
        Some(Clip {
            length: length.clamp(0.001, MAX_LENGTH),
            looping,
            lanes,
            rest,
        })
    }

    /// The value the scene stores.
    pub fn write(&self) -> Variant {
        let tracks = self
            .lanes
            .iter()
            .map(|lane| {
                let mut fields = lane.rest.clone();
                let keys = lane
                    .keys
                    .iter()
                    .map(|(time, key)| {
                        let mut key = key.clone();
                        key.insert("time".to_string(), stored(*time));
                        Variant::Dict(key)
                    })
                    .collect();
                fields.insert("keys".to_string(), Variant::Array(keys));
                Variant::Dict(fields)
            })
            .collect();
        let mut fields = self.rest.clone();
        fields.insert("length".to_string(), stored(self.length));
        fields.insert("loop".to_string(), Variant::Bool(self.looping));
        fields.insert("tracks".to_string(), Variant::Array(tracks));
        Variant::Dict(fields)
    }

    /// Length in seconds.
    pub fn length(&self) -> f32 {
        self.length
    }

    /// Whether it starts again at its end.
    pub fn looping(&self) -> bool {
        self.looping
    }

    /// Sets whether it starts again at its end.
    pub fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
    }

    /// The time of the last key, or 0.
    pub fn last_key(&self) -> f32 {
        self.lanes
            .iter()
            .filter_map(|l| l.keys.last().map(|k| k.0))
            .fold(0.0, f32::max)
    }

    /// Changes the length. It never ends before its last key, which would leave that row unplayed.
    pub fn set_length(&mut self, length: f32) {
        let length = tidy(length).max(MIN_LENGTH);
        self.length = length.max(self.last_key());
    }

    /// The rows.
    pub fn lanes(&self) -> &[Lane] {
        &self.lanes
    }

    /// Puts a key of `property` of `node` at `time`, adding the row when there is none and
    /// replacing the key that was at that time.
    pub fn set_key(&mut self, node: &str, property: &str, time: f32, value: Variant) {
        let time = tidy(time).min(self.length);
        let at = self
            .lanes
            .iter()
            .position(|l| l.node() == node && l.property() == Some(property));
        let lane = match at {
            Some(i) => i,
            None => {
                if self.lanes.len() >= MAX_TRACKS {
                    return;
                }
                let mut rest = Fields::new();
                rest.insert("node".to_string(), Variant::Str(node.to_string()));
                rest.insert("property".to_string(), Variant::Str(property.to_string()));
                rest.insert(
                    "interpolation".to_string(),
                    Variant::Str("linear".to_string()),
                );
                self.lanes.push(Lane {
                    keys: Vec::new(),
                    rest,
                });
                self.lanes.len() - 1
            }
        };
        let Some(lane) = self.lanes.get_mut(lane) else {
            return;
        };
        let mut key = Fields::new();
        // A key keyed again keeps how it is eased and how steep it is.
        if let Some((_, old)) = lane.keys.iter().find(|k| (k.0 - time).abs() < SAME) {
            for name in ["transition", Side::Into.field(), Side::Out.field()] {
                if let Some(kept) = old.get(name) {
                    key.insert(name.to_string(), kept.clone());
                }
            }
        }
        key.insert("value".to_string(), value);
        put(&mut lane.keys, time, key);
    }

    /// Puts a call or a sound at `time` in the row of `node`, adding the row when there is none
    /// and replacing what was at that time. Returns the row and the key.
    pub fn set_happening(
        &mut self,
        node: &str,
        time: f32,
        what: Happening<'_>,
    ) -> Option<(usize, usize)> {
        let time = tidy(time).min(self.length);
        let at = self
            .lanes
            .iter()
            .position(|l| l.node() == node && l.property().is_none());
        let lane = match at {
            Some(i) => i,
            None => {
                if self.lanes.len() >= MAX_TRACKS {
                    return None;
                }
                let mut rest = Fields::new();
                rest.insert("node".to_string(), Variant::Str(node.to_string()));
                self.lanes.push(Lane {
                    keys: Vec::new(),
                    rest,
                });
                self.lanes.len() - 1
            }
        };
        let (name, value) = what.field();
        let mut key = Fields::new();
        key.insert(name.to_string(), value);
        let index = put(&mut self.lanes.get_mut(lane)?.keys, time, key)?;
        Some((lane, index))
    }

    /// Changes what a call or sound key does, keeping what else it says.
    pub fn change_happening(&mut self, lane: usize, key: usize, what: Happening<'_>) {
        let Some((_, fields)) = self.lanes.get_mut(lane).and_then(|l| l.keys.get_mut(key)) else {
            return;
        };
        fields.remove("call");
        fields.remove("play");
        if let Happening::Play(_) = what {
            fields.remove("args");
        }
        let (name, value) = what.field();
        fields.insert(name.to_string(), value);
    }

    /// Sets what a key that calls a function passes to it. Other keys are left alone.
    pub fn set_arguments(&mut self, lane: usize, key: usize, args: Vec<Variant>) {
        let Some((_, fields)) = self.lanes.get_mut(lane).and_then(|l| l.keys.get_mut(key)) else {
            return;
        };
        if !fields.contains_key("call") {
            return;
        }
        if args.is_empty() {
            fields.remove("args");
        } else {
            fields.insert("args".to_string(), Variant::Array(args));
        }
    }

    /// Moves a key to another time, taking the place of the one there. Returns its new index.
    pub fn move_key(&mut self, lane: usize, key: usize, time: f32) -> Option<usize> {
        let time = tidy(time).min(self.length);
        let lane = self.lanes.get_mut(lane)?;
        if key >= lane.keys.len() {
            return None;
        }
        let (_, fields) = lane.keys.remove(key);
        put(&mut lane.keys, time, fields)
    }

    /// Eases the way that starts at a key; 1 goes evenly.
    pub fn set_ease(&mut self, lane: usize, key: usize, ease: f32) {
        let Some((_, fields)) = self.lanes.get_mut(lane).and_then(|l| l.keys.get_mut(key)) else {
            return;
        };
        if ease == 1.0 || !ease.is_finite() {
            fields.remove("transition");
        } else {
            fields.insert("transition".to_string(), stored(ease));
        }
    }

    /// Changes the value of a key, keeping what else it says.
    pub fn set_value(&mut self, lane: usize, key: usize, value: Variant) {
        if let Some((_, fields)) = self.lanes.get_mut(lane).and_then(|l| l.keys.get_mut(key)) {
            fields.insert("value".to_string(), value);
        }
    }

    /// Sets how much the value changes in a second on one side of a key, or lets the curve find its
    /// way there. A row of straight lines becomes one of curves that go the same way, and the way
    /// on that side is no longer eased.
    pub fn set_slope(&mut self, lane: usize, key: usize, side: Side, slope: Option<Variant>) {
        self.bend(lane);
        let Some(lane) = self.lanes.get_mut(lane) else {
            return;
        };
        let starts = match side {
            Side::Into => key.checked_sub(1),
            Side::Out => Some(key),
        };
        if let Some((_, fields)) = starts.and_then(|i| lane.keys.get_mut(i)) {
            fields.remove("transition");
        }
        if let Some((_, fields)) = lane.keys.get_mut(key) {
            match slope {
                Some(slope) => fields.insert(side.field().to_string(), slope),
                None => fields.remove(side.field()),
            };
        }
    }

    /// Has the curve go through a key in one of the ready ways.
    pub fn set_bend(&mut self, lane: usize, key: usize, bend: Bend) {
        let straight = self
            .lanes
            .get(lane)
            .and_then(|l| l.track_as(Interpolation::Linear));
        for side in Side::BOTH {
            let slope = straight.as_ref().and_then(|t| t.slope(key, side));
            let slope = match bend {
                Bend::Smooth => None,
                Bend::Corner => slope,
                Bend::Level => slope.map(|mut s| {
                    for i in 0..4 {
                        s = with_number(&s, i, 0.0);
                    }
                    s
                }),
            };
            self.set_slope(lane, key, side, slope);
        }
    }

    /// Makes a row of straight lines one of curves that look the same.
    fn bend(&mut self, lane: usize) {
        let Some(row) = self.lanes.get_mut(lane) else {
            return;
        };
        let Some(track) = row.track().filter(|_| row.interpolation() == "linear") else {
            return;
        };
        for (i, (_, fields)) in row.keys.iter_mut().enumerate() {
            for side in Side::BOTH {
                match track.slope(i, side) {
                    Some(slope) => fields.insert(side.field().to_string(), slope),
                    None => fields.remove(side.field()),
                };
            }
        }
        self.set_interpolation(lane, "cubic");
    }

    /// Takes a key away; a row left without keys goes with it.
    pub fn remove_key(&mut self, lane: usize, key: usize) {
        let Some(row) = self.lanes.get_mut(lane) else {
            return;
        };
        if key < row.keys.len() {
            row.keys.remove(key);
        }
        if row.keys.is_empty() {
            self.lanes.remove(lane);
        }
    }

    /// Takes a whole row away.
    pub fn remove_lane(&mut self, lane: usize) {
        if lane < self.lanes.len() {
            self.lanes.remove(lane);
        }
    }

    /// Sets how a row goes from key to key.
    pub fn set_interpolation(&mut self, lane: usize, how: &str) {
        if let Some(lane) = self.lanes.get_mut(lane) {
            lane.rest
                .insert("interpolation".to_string(), Variant::Str(how.to_string()));
        }
    }
}

/// Puts a key in its place in time order and returns where.
fn put(keys: &mut Vec<(f32, Fields)>, time: f32, fields: Fields) -> Option<usize> {
    if let Some(i) = keys.iter().position(|k| (k.0 - time).abs() < SAME) {
        *keys.get_mut(i)? = (time, fields);
        return Some(i);
    }
    if keys.len() >= MAX_KEYS {
        return None;
    }
    let at = keys.partition_point(|k| k.0 < time);
    keys.insert(at, (time, fields));
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(clip: &Clip, lane: usize) -> Vec<f32> {
        clip.lanes()[lane].times().collect()
    }

    #[test]
    fn a_keys_easing_is_kept_when_keyed_again_and_moved() {
        let mut c = Clip::new(2.0);
        c.set_key(".", "x", 0.0, Variant::Float(1.0));
        c.set_key(".", "x", 1.0, Variant::Float(2.0));
        assert_eq!(c.lanes()[0].ease(0), 1.0);
        c.set_ease(0, 0, 2.0);
        c.set_key(".", "x", 0.0, Variant::Float(5.0));
        let moved = c.move_key(0, 0, 0.5).unwrap();
        let read = Clip::read(&c.write()).unwrap();
        assert_eq!(read.lanes()[0].ease(moved), 2.0);
        c.set_ease(0, moved, 1.0);
        assert_eq!(c.lanes()[0].ease(moved), 1.0);
        c.set_ease(7, 7, 2.0);
    }

    #[test]
    fn calls_and_sounds_share_a_row_and_can_be_changed() {
        let mut c = Clip::new(2.0);
        c.set_key("Caja", "x", 0.0, Variant::Float(1.0));
        let call = c.set_happening("Caja", 1.0, Happening::Call("go")).unwrap();
        let sound = c
            .set_happening("Caja", 0.5, Happening::Play("a.wav"))
            .unwrap();
        assert_eq!((call, sound), ((1, 0), (1, 0)));
        c.change_happening(1, 1, Happening::Play("b.ogg"));
        let read = Clip::read(&c.write()).unwrap();
        let row = &read.lanes()[1];
        assert_eq!(row.property(), None);
        assert_eq!(row.happening(0), Some(Happening::Play("a.wav")));
        assert_eq!(row.happening(1), Some(Happening::Play("b.ogg")));
        assert_eq!(read.lanes()[0].happening(0), None);
        c.change_happening(9, 9, Happening::Call("x"));
    }

    #[test]
    fn keys_are_set_moved_and_removed() {
        let mut c = Clip::new(2.0);
        c.set_key("Box", "rotation", 1.0, Variant::Float(1.0));
        c.set_key("Box", "rotation", 0.0, Variant::Float(0.0));
        c.set_key("Box", "rotation", 1.0, Variant::Float(2.0));
        assert_eq!(times(&c, 0), [0.0, 1.0]);
        assert_eq!(c.lanes()[0].value(1), Some(&Variant::Float(2.0)));
        assert_eq!(c.move_key(0, 0, 1.5), Some(1));
        assert_eq!(times(&c, 0), [1.0, 1.5]);
        // Past the end it stops at the end, and the length never cuts a key off.
        c.move_key(0, 1, 9.0);
        c.set_length(0.5);
        assert_eq!(c.length(), 2.0);
        c.remove_key(0, 1);
        c.remove_key(0, 0);
        assert!(c.lanes().is_empty());
    }

    #[test]
    fn what_is_not_shown_survives_a_round_trip() {
        let stored = Variant::parse(
            "{\"length\": 1.5, \"loop\": true, \"note\": \"kept\", \"tracks\": [{\"node\": \".\", \
             \"keys\": [{\"time\": 0.5, \"call\": \"boom\", \"args\": [1]}]}]}",
        )
        .unwrap();
        let clip = Clip::read(&stored).unwrap();
        assert_eq!(clip.lanes()[0].property(), None);
        assert_eq!(Clip::read(&clip.write()), Some(clip.clone()));
        assert_eq!(clip.write(), stored);
    }

    #[test]
    fn what_is_written_plays() {
        let mut c = Clip::new(1.0);
        c.set_key(".", "rotation", 0.0, Variant::Float(0.0));
        c.set_key(".", "rotation", 1.0, Variant::Float(2.0));
        c.set_interpolation(0, "step");
        assert_eq!(c.lanes()[0].interpolation(), "step");
        assert!(Clip::read(&Variant::Int(1)).is_none());
    }

    #[test]
    fn a_call_keeps_its_arguments_until_it_becomes_a_sound() {
        let mut c = Clip::new(1.0);
        c.set_happening(".", 0.0, Happening::Call("hit"));
        c.set_arguments(0, 0, vec![Variant::Int(5)]);
        assert_eq!(c.lanes()[0].arguments(0), [Variant::Int(5)]);
        c.change_happening(0, 0, Happening::Call("hurt"));
        assert_eq!(c.lanes()[0].arguments(0), [Variant::Int(5)]);
        c.change_happening(0, 0, Happening::Play("a.wav"));
        assert!(c.lanes()[0].arguments(0).is_empty());
        c.set_arguments(0, 0, vec![Variant::Int(5)]);
        assert!(c.lanes()[0].arguments(0).is_empty());
    }

    fn play(clip: &Clip, time: f32) -> Variant {
        clip.lanes()[0].track().unwrap().sample(time).unwrap()
    }

    #[test]
    fn a_straight_row_bends_only_where_it_is_pulled() {
        let mut clip = Clip::new(3.0);
        for (time, value) in [(0.0, 0.0), (1.0, 10.0), (2.0, 0.0), (3.0, 6.0)] {
            clip.set_key("A", "size", time, Variant::Float(value));
        }
        clip.set_ease(0, 1, 2.0);
        clip.set_slope(0, 1, Side::Into, Some(Variant::Float(0.0)));
        let row = &clip.lanes()[0];
        assert_eq!(row.interpolation(), "cubic");
        assert_eq!(row.slope(1, Side::Into), Some(&Variant::Float(0.0)));
        assert_eq!(row.slope(1, Side::Out), Some(&Variant::Float(-10.0)));
        assert_eq!(row.ease(1), 2.0);
        // Leaves the first key as it did and reaches the second level.
        assert_eq!(play(&clip, 0.5), Variant::Float(5.0 + 10.0 * 0.125));
        // The others go on as straight as they were, eased where they were.
        assert_eq!(play(&clip, 1.5), Variant::Float(7.5));
        assert_eq!(play(&clip, 2.25), Variant::Float(1.5));
        // Pulling that side takes the easing away.
        clip.set_slope(0, 1, Side::Out, None);
        assert_eq!(clip.lanes()[0].ease(1), 1.0);
        assert_eq!(clip.lanes()[0].slope(1, Side::Out), None);
    }

    #[test]
    fn a_key_is_made_smooth_level_or_a_corner() {
        let mut clip = Clip::new(3.0);
        for (time, value) in [(0.0, 0.0), (1.0, 10.0), (3.0, 20.0)] {
            clip.set_key("A", "size", time, Variant::Float(value));
        }
        let sides = |clip: &Clip| {
            let track = clip.lanes()[0].track().unwrap();
            Side::BOTH.map(|side| match track.slope(1, side) {
                Some(Variant::Float(f)) => (f * 1000.0).round() / 1000.0,
                other => panic!("{other:?}"),
            })
        };
        clip.set_bend(0, 1, Bend::Level);
        assert_eq!(sides(&clip), [0.0, 0.0]);
        clip.set_bend(0, 1, Bend::Corner);
        assert_eq!(sides(&clip), [10.0, 5.0]);
        clip.set_bend(0, 1, Bend::Smooth);
        assert_eq!(sides(&clip), [8.333, 8.333]);
        assert_eq!(clip.lanes()[0].slope(1, Side::Into), None);
    }

    #[test]
    fn a_key_keyed_again_keeps_its_slopes_and_they_are_written() {
        let mut clip = Clip::new(1.0);
        clip.set_key("A", "size", 0.0, Variant::Int(0));
        clip.set_key("A", "size", 1.0, Variant::Int(8));
        clip.set_slope(0, 0, Side::Out, Some(Variant::Float(32.0)));
        clip.set_key("A", "size", 0.0, Variant::Int(4));
        clip.set_value(0, 1, Variant::Int(4));
        let read = Clip::read(&clip.write()).unwrap();
        assert_eq!(read.write(), clip.write());
        let row = &read.lanes()[0];
        assert_eq!(row.slope(0, Side::Out), Some(&Variant::Float(32.0)));
        // Whole numbers stay whole on the way: 4 + (32 - 8) / 8.
        assert!(matches!(play(&read, 0.5), Variant::Int(7)));
    }
}
