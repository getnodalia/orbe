// SPDX-License-Identifier: MIT
//! Water (`Water3D`): a stretch of it around its node, and the waves that run over it. Its
//! surface is drawn and things float on it by the same waves, worked out here.
//!
//! Waves roll as they do at sea: each point of the surface goes round in a circle, so crests are
//! sharper than troughs, and long waves are faster than short ones.

use orbe_core::{Handle, Variant};
use orbe_math::{Color, Vec2, Vec3};
use orbe_scene::{Node, SceneTree};

/// The kind of the nodes that are water.
pub const WATER: &str = "Water3D";
/// How many waves run over a stretch of water at once.
pub const WAVES: usize = 8;
/// Longest a side of a stretch of water may be, in metres.
pub const WIDEST: f32 = 16_384.0;

/// How long each wave is beside the longest, and how many degrees it turns from the wind.
const MIX: [(f32, f32); WAVES] = [
    (1.0, 0.0),
    (0.79, 23.0),
    (0.61, -31.0),
    (0.48, 47.0),
    (0.36, -13.0),
    (0.27, 68.0),
    (0.2, -56.0),
    (0.14, 34.0),
];
/// Where each begins, so they do not all meet at the middle.
const BEGIN: [f32; WAVES] = [0.0, 2.1, 4.4, 1.3, 5.6, 3.2, 0.7, 4.9];
/// How fast things fall, which is what moves waves.
const FALL: f32 = 9.81;

/// The waves of a stretch of water. Each is at `across · x + along · z - beat · time + begin`
/// turns of a circle, in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Waves {
    /// How many radians of each go by along a metre of x.
    pub across: [f32; WAVES],
    /// And along a metre of z.
    pub along: [f32; WAVES],
    /// How high the crest of each is over still water.
    pub tall: [f32; WAVES],
    /// How many radians of each go by in a second.
    pub beat: [f32; WAVES],
    /// Where each begins.
    pub begin: [f32; WAVES],
    /// How far points go to the sides, beside how far they go up and down.
    pub round: f32,
}

impl Waves {
    /// Waves `height` metres from the lowest trough to the highest crest, the longest `length`
    /// metres long, that run towards `toward` degrees from x to z. With a `speed` of 1 they are as
    /// fast as at sea; `sharp` goes from 0, for a gentle swell, to 1.
    pub fn new(height: f32, length: f32, toward: f32, speed: f32, sharp: f32) -> Waves {
        let whole: f32 = MIX.iter().map(|(long, _)| long).sum();
        let mut waves = Waves {
            across: [0.0; WAVES],
            along: [0.0; WAVES],
            tall: [0.0; WAVES],
            beat: [0.0; WAVES],
            begin: BEGIN,
            round: 0.0,
        };
        let mut steep = 0.0;
        let to = (waves.across.iter_mut().zip(&mut waves.along))
            .zip(waves.tall.iter_mut().zip(&mut waves.beat));
        for (((across, along), (tall, beat)), (long, turn)) in to.zip(MIX) {
            let turns = std::f32::consts::TAU / (length * long);
            let (sin, cos) = (toward + turn).to_radians().sin_cos();
            (*across, *along) = (cos * turns, sin * turns);
            *tall = height * 0.5 * long / whole;
            *beat = (FALL * turns).sqrt() * speed;
            steep += *tall * turns;
        }
        // Any further and the crests would fold over themselves.
        waves.round = sharp * (1.0 / steep.max(1e-6)).min(1.0);
        waves
    }

    /// Waves that `flow` carries along, in metres each second.
    pub fn carried(mut self, flow: Vec3) -> Waves {
        let ways = self.across.iter().zip(&self.along);
        for (beat, (across, along)) in self.beat.iter_mut().zip(ways) {
            *beat += across * flow.x + along * flow.z;
        }
        self
    }

    /// Where the point of still water at `(x, z)` is at `time` seconds: how far to the sides and
    /// up it has gone.
    pub fn moved(&self, x: f32, z: f32, time: f32) -> Vec3 {
        let mut out = Vec3::ZERO;
        let all = (self.across.iter().zip(&self.along))
            .zip(self.tall.iter().zip(&self.beat))
            .zip(self.begin);
        for (((across, along), (tall, beat)), begin) in all {
            let (sin, cos) = (across * x + along * z - beat * time + begin).sin_cos();
            let aside = tall * self.round * sin / across.hypot(*along).max(1e-9);
            out = out - Vec3::new(across * aside, -tall * cos, along * aside);
        }
        out
    }

    /// How high the surface is over still water at a place, at `time` seconds.
    pub fn height(&self, x: f32, z: f32, time: f32) -> f32 {
        // Which point of still water has come here?
        let (mut from_x, mut from_z) = (x, z);
        for _ in 0..6 {
            let moved = self.moved(from_x, from_z, time);
            (from_x, from_z) = (x - moved.x, z - moved.z);
        }
        self.moved(from_x, from_z, time).y
    }

    /// Furthest any point goes from its place.
    pub fn reach(&self) -> f32 {
        self.tall.iter().sum::<f32>() * self.round.max(1.0) * 1.5
    }
}

/// What a `Water3D` node says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Water {
    /// How long it is along x and along z, in metres.
    pub size: Vec2,
    /// How far down it goes.
    pub depth: f32,
    /// See [`Waves::new`].
    pub height: f32,
    /// How long the longest waves are, in metres.
    pub length: f32,
    /// Where waves go, in degrees from x to z.
    pub toward: f32,
    /// How fast they are, 1 as at sea.
    pub speed: f32,
    /// How sharp their crests are, from 0 to 1.
    pub sharp: f32,
    /// The colour of little water and that of much.
    pub colors: [Color; 2],
    /// How many metres of it can be seen through.
    pub clarity: f32,
    /// How much it bends what is under it, how much small ripples show and how much foam there
    /// is, from 0 to 1.
    pub bends: f32,
    /// See `bends`.
    pub ripples: f32,
    /// See `bends`.
    pub foam: f32,
    /// Whether things float.
    pub floats: bool,
    /// How much it pushes up what is under it: with 1, things float half in it.
    pub push: f32,
    /// Whether what falls in it throws it up.
    pub splashes: bool,
    /// How much it slows what moves through it.
    pub drag: f32,
    /// Where it takes what floats, in metres each second, in its own space.
    pub flow: Vec3,
    /// The layers whose bodies float, one per bit.
    pub mask: u32,
}

impl Default for Water {
    fn default() -> Water {
        Water {
            size: Vec2::new(100.0, 100.0),
            depth: 10.0,
            height: 0.35,
            length: 12.0,
            toward: 30.0,
            speed: 1.0,
            sharp: 0.6,
            colors: [
                Color::new(0.0509, 0.2918, 0.2961, 1.0),
                Color::new(0.0052, 0.0452, 0.0685, 1.0),
            ],
            clarity: 4.0,
            bends: 0.4,
            ripples: 0.5,
            foam: 0.5,
            floats: true,
            push: 1.0,
            splashes: true,
            drag: 1.0,
            flow: Vec3::ZERO,
            mask: 1,
        }
    }
}

impl Water {
    /// What the node `h` says.
    pub fn of(tree: &SceneTree, h: Handle<Node>) -> Water {
        let usual = Water::default();
        let number = |key: &str, or: f32, low: f32, high: f32| {
            let said = match tree.property(h, key) {
                Some(Variant::Float(f)) => *f as f32,
                Some(Variant::Int(i)) => *i as f32,
                _ => or,
            };
            if said.is_finite() {
                said.clamp(low, high)
            } else {
                or
            }
        };
        let color = |key: &str, or: Color| match tree.property(h, key) {
            Some(Variant::Color(c)) => *c,
            _ => or,
        };
        let size = match tree.property(h, "size") {
            Some(Variant::Vec2(s)) if s.x.is_finite() && s.y.is_finite() => {
                Vec2::new(s.x.abs().clamp(0.01, WIDEST), s.y.abs().clamp(0.01, WIDEST))
            }
            _ => usual.size,
        };
        let [shallow, deep] = usual.colors;
        Water {
            size,
            depth: number("depth", usual.depth, 0.0, WIDEST),
            height: number("wave_height", usual.height, 0.0, 100.0),
            length: number("wave_length", usual.length, 0.1, 1000.0),
            toward: number("wave_direction", usual.toward, -3600.0, 3600.0),
            speed: number("wave_speed", usual.speed, 0.0, 10.0),
            sharp: number("wave_sharpness", usual.sharp, 0.0, 1.0),
            colors: [color("shallow_color", shallow), color("deep_color", deep)],
            clarity: number("clarity", usual.clarity, 0.01, 1000.0),
            bends: number("refraction", usual.bends, 0.0, 1.0),
            ripples: number("ripples", usual.ripples, 0.0, 1.0),
            foam: number("foam", usual.foam, 0.0, 1.0),
            floats: !matches!(tree.property(h, "floats"), Some(Variant::Bool(false))),
            splashes: !matches!(tree.property(h, "splashes"), Some(Variant::Bool(false))),
            push: number("buoyancy", usual.push, 0.0, 100.0),
            drag: number("drag", usual.drag, 0.0, 100.0),
            flow: match tree.property(h, "flow") {
                Some(Variant::Vec3(v)) if v.is_finite() => *v,
                _ => usual.flow,
            },
            mask: match tree.property(h, "collision_mask") {
                Some(Variant::Int(m)) => *m as u32,
                _ => usual.mask,
            },
        }
    }

    /// Its waves.
    pub fn waves(&self) -> Waves {
        Waves::new(
            self.height,
            self.length,
            self.toward,
            self.speed,
            self.sharp,
        )
    }

    /// Whether it is over or under a place in its own space.
    pub fn covers(&self, at: Vec3) -> bool {
        at.x.abs() <= self.size.x * 0.5 && at.z.abs() <= self.size.y * 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sea() -> Waves {
        Waves::new(2.0, 30.0, 20.0, 1.0, 1.0)
    }

    #[test]
    fn waves_stay_within_their_height_and_come_close_to_it() {
        let waves = sea();
        let (mut low, mut high) = (0.0f32, 0.0f32);
        for i in 0..4000 {
            let y = waves.height(i as f32 * 1.7, i as f32 * 0.9, i as f32 * 0.3);
            (low, high) = (low.min(y), high.max(y));
        }
        assert!(low >= -1.001 && high <= 1.001, "{low} {high}");
        assert!(low < -0.5 && high > 0.5, "{low} {high}");
    }

    #[test]
    fn the_height_is_that_of_the_point_that_has_come_there() {
        let waves = sea();
        for i in 0..200 {
            let (x, z, t) = (i as f32 * 0.7, i as f32 * -0.4, i as f32 * 0.1);
            let moved = waves.moved(x, z, t);
            let seen = waves.height(x + moved.x, z + moved.z, t);
            assert!((seen - moved.y).abs() < 0.03, "{i}: {seen} {}", moved.y);
        }
    }

    #[test]
    fn long_waves_are_faster_and_go_where_they_are_told() {
        let waves = Waves::new(1.0, 20.0, 90.0, 1.0, 0.0);
        let speed = |i: usize| waves.beat[i] / waves.across[i].hypot(waves.along[i]);
        assert!(speed(0) > speed(3) && speed(3) > speed(7));
        // As at sea: the speed of a wave of 20 metres is 5.6 metres each second.
        assert!((speed(0) - 5.59).abs() < 0.02, "{}", speed(0));
        assert!(waves.across[0].abs() < 1e-5 && waves.along[0] > 0.0);
        assert_eq!(waves.round, 0.0);
        let (flow, t) = (Vec3::new(1.5, 0.0, -0.5), 3.0);
        let here = waves.height(4.0, 7.0, t);
        let there = waves.carried(flow).height(4.0 + 1.5 * t, 7.0 - 0.5 * t, t);
        assert!((here - there).abs() < 1e-3, "{here} {there}");
    }

    #[test]
    fn odd_numbers_make_no_odd_water() {
        let mut tree = SceneTree::new("Root", "Node3D").unwrap();
        let h = tree.add_child(tree.root(), "Water", WATER).unwrap();
        assert_eq!(Water::of(&tree, h), Water::default());
        let odd = [
            ("size", Variant::Vec2(Vec2::new(-4.0, 1e30))),
            ("wave_length", Variant::Float(0.0)),
            ("wave_height", Variant::Int(-3)),
            ("clarity", Variant::Float(0.0)),
        ];
        for (key, value) in odd {
            tree.set_property(h, key, value).unwrap();
        }
        let water = Water::of(&tree, h);
        assert_eq!(water.size, Vec2::new(4.0, WIDEST));
        assert!(water.covers(Vec3::new(-2.0, 50.0, 8000.0)));
        assert!(!water.covers(Vec3::new(2.1, 0.0, 0.0)));
        let waves = water.waves();
        assert!(waves.height(3.0, 4.0, 1e6).is_finite());
        assert_eq!(waves.height(3.0, 4.0, 2.0), 0.0);
    }
}
