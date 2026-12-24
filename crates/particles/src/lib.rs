// SPDX-License-Identifier: MIT
//! `CPUParticles2D` and `CPUParticles3D` emitters as a pure function of time. `GPUParticles2D` and
//! `GPUParticles3D` nodes are simulated the same way, with the settings on the node itself.
//!
//! An emitter node keeps two runtime properties, written by [`advance`]: `emitter_time` (seconds it
//! has been running, speed-scaled, starting at `preprocess`) and `emit_stop` (the time emission
//! stopped, or `-1` while it goes on). [`Emitter::particles`] turns the node's properties and
//! `emitter_time` into the live particles, so drawing needs no hidden state and the same time always
//! gives the same picture.
//!
//! Particle `i` is born every `lifetime` seconds, `i * lifetime / amount * (1 - explosiveness)` after
//! the cycle starts; each birth draws its random numbers from a hash of the seed, `i` and the
//! cycle, so runs repeat exactly.
//!
//! Supported properties: `emitting`, `amount`, `lifetime`, `one_shot`, `preprocess`, `speed_scale`,
//! `explosiveness`, `lifetime_randomness`, `seed`, `emission_shape` (point, sphere, sphere surface,
//! rectangle, ring), `emission_sphere_radius`, `emission_rect_extents`, `emission_ring_radius`,
//! `emission_ring_inner_radius`, `direction`, `spread`, `gravity`, `initial_velocity_min/max`,
//! `angle_min/max`, `angular_velocity_min/max` (degrees), `scale_amount_min/max` and `color`.
//! `color_ramp`, `color_initial_ramp` and `scale_amount_curve` (see `ramp`).
//! Not yet: textures, accelerations, hue variation, animation,
//! emission from point lists, and world-space trails (particles always follow the node).
//! Everything read is hostile: numbers are clamped and `amount` is capped.

use orbe_core::{Handle, Variant};
use orbe_math::{Color, Vec2};
use orbe_scene::{Node, SceneTree};

mod ramp;
mod three;
use ramp::{tint, Curve, Ramp};
pub use three::{live_3d, Particle3d, KIND_3D};
/// The 2D emitter meant for the graphics card, simulated like [`KIND`].
pub const GPU_KIND: &str = "GPUParticles2D";
/// The 3D emitter meant for the graphics card, simulated like [`KIND_3D`].
pub const GPU_KIND_3D: &str = "GPUParticles3D";

/// Whether a node of this kind is a 2D emitter.
pub fn is_2d(kind: &str) -> bool {
    kind == KIND || kind == GPU_KIND
}

/// Whether a node of this kind is a 3D emitter.
pub fn is_3d(kind: &str) -> bool {
    kind == KIND_3D || kind == GPU_KIND_3D
}

/// The node kind this crate simulates.
pub const KIND: &str = "CPUParticles2D";
/// Most particles one emitter makes.
pub const MAX_PARTICLES: usize = 5_000;
/// Smallest lifetime, in seconds.
pub const MIN_LIFETIME: f64 = 0.001;

/// One live particle, relative to its emitter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    /// Where it is.
    pub position: Vec2,
    /// Rotation in radians.
    pub rotation: f32,
    /// Scale factor (1 is the default size).
    pub scale: f32,
    /// Colour.
    pub color: Color,
}

/// An emitter's settings.
#[derive(Clone, Debug)]
pub struct Emitter {
    amount: usize,
    lifetime: f64,
    one_shot: bool,
    explosiveness: f64,
    lifetime_randomness: f64,
    seed: u64,
    shape: i64,
    sphere_radius: f32,
    rect_extents: Vec2,
    ring_radius: f32,
    ring_inner: f32,
    direction: Vec2,
    spread: f32,
    gravity: Vec2,
    velocity: (f32, f32),
    angle: (f32, f32),
    angular: (f32, f32),
    scale: (f32, f32),
    color: Color,
    /// The colour a particle has turned into when it dies.
    color_end: Option<Color>,
    /// How many times its size a particle has become when it dies.
    scale_end: f32,
    ramp: Ramp,
    born: Ramp,
    curve: Curve,
    damping: (f32, f32),
}

fn num(tree: &SceneTree, h: Handle<Node>, key: &str, default: f64) -> f64 {
    let v = match tree.property(h, key) {
        Some(Variant::Float(f)) => *f,
        Some(Variant::Int(i)) => *i as f64,
        _ => default,
    };
    if v.is_finite() {
        v.clamp(-1.0e9, 1.0e9)
    } else {
        default
    }
}

fn flag(tree: &SceneTree, h: Handle<Node>, key: &str, default: bool) -> bool {
    match tree.property(h, key) {
        Some(Variant::Bool(b)) => *b,
        _ => default,
    }
}

fn vec2(tree: &SceneTree, h: Handle<Node>, key: &str, default: Vec2) -> Vec2 {
    match tree.property(h, key) {
        Some(Variant::Vec2(v)) if v.is_finite() => {
            Vec2::new(v.x.clamp(-1.0e9, 1.0e9), v.y.clamp(-1.0e9, 1.0e9))
        }
        _ => default,
    }
}

fn pair(tree: &SceneTree, h: Handle<Node>, min: &str, max: &str, default: f64) -> (f32, f32) {
    (
        num(tree, h, min, default) as f32,
        num(tree, h, max, default) as f32,
    )
}

/// SplitMix64: a cheap, well-mixed hash.
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// The `n`th random number in `[0, 1)` of one birth.
fn rand(seed: u64, i: u64, cycle: u64, n: u64) -> f32 {
    let h = mix(mix(mix(seed ^ i.wrapping_mul(0xA24B_AED4_963E_E407)) ^ cycle) ^ n);
    ((h >> 40) as f32) / (1u64 << 24) as f32
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Emitter {
    /// Reads the settings of the emitter `h`, when it is one.
    pub fn read(tree: &SceneTree, h: Handle<Node>) -> Option<Emitter> {
        if !is_2d(tree.node(h)?.kind()) {
            return None;
        }
        let dir = vec2(tree, h, "direction", Vec2::new(1.0, 0.0));
        Some(Emitter {
            amount: num(tree, h, "amount", 8.0).clamp(0.0, MAX_PARTICLES as f64) as usize,
            lifetime: num(tree, h, "lifetime", 1.0).clamp(MIN_LIFETIME, 1.0e6),
            one_shot: flag(tree, h, "one_shot", false),
            explosiveness: num(tree, h, "explosiveness", 0.0).clamp(0.0, 1.0),
            lifetime_randomness: num(tree, h, "lifetime_randomness", 0.0).clamp(0.0, 1.0),
            seed: num(tree, h, "seed", 1_190_364_549.0) as i64 as u64,
            shape: num(tree, h, "emission_shape", 0.0) as i64,
            sphere_radius: num(tree, h, "emission_sphere_radius", 1.0).max(0.0) as f32,
            rect_extents: {
                let e = vec2(tree, h, "emission_rect_extents", Vec2::new(1.0, 1.0));
                Vec2::new(e.x.abs(), e.y.abs())
            },
            ring_radius: num(tree, h, "emission_ring_radius", 1.0).max(0.0) as f32,
            ring_inner: num(tree, h, "emission_ring_inner_radius", 0.8).max(0.0) as f32,
            direction: dir,
            spread: num(tree, h, "spread", 45.0).clamp(0.0, 180.0) as f32,
            gravity: vec2(tree, h, "gravity", Vec2::new(0.0, 980.0)),
            velocity: pair(tree, h, "initial_velocity_min", "initial_velocity_max", 0.0),
            angle: pair(tree, h, "angle_min", "angle_max", 0.0),
            angular: pair(tree, h, "angular_velocity_min", "angular_velocity_max", 0.0),
            scale: pair(tree, h, "scale_amount_min", "scale_amount_max", 1.0),
            color: match tree.property(h, "color") {
                Some(Variant::Color(c)) if [c.r, c.g, c.b, c.a].iter().all(|x| x.is_finite()) => *c,
                _ => Color::new(1.0, 1.0, 1.0, 1.0),
            },
            color_end: match tree.property(h, "color_end") {
                Some(Variant::Color(c)) if [c.r, c.g, c.b, c.a].iter().all(|x| x.is_finite()) => {
                    Some(*c)
                }
                _ => None,
            },
            scale_end: num(tree, h, "scale_end", 1.0).clamp(0.0, 1000.0) as f32,
            ramp: Ramp::read(tree, h, "color_ramp"),
            born: Ramp::read(tree, h, "color_initial_ramp"),
            curve: Curve::read(tree, h, "scale_amount_curve"),
            damping: pair(tree, h, "damping_min", "damping_max", 0.0),
        })
    }

    /// How long one cycle lasts, in seconds.
    pub fn lifetime(&self) -> f64 {
        self.lifetime
    }

    /// Whether the emitter fires once.
    pub fn one_shot(&self) -> bool {
        self.one_shot
    }

    fn spawn_point(&self, seed: u64, i: u64, cycle: u64) -> Vec2 {
        let (a, b) = (rand(seed, i, cycle, 10), rand(seed, i, cycle, 11));
        let angle = a * std::f32::consts::TAU;
        match self.shape {
            1 => {
                let r = self.sphere_radius * b.sqrt();
                Vec2::new(angle.cos() * r, angle.sin() * r)
            }
            2 => Vec2::new(
                angle.cos() * self.sphere_radius,
                angle.sin() * self.sphere_radius,
            ),
            3 => Vec2::new(
                (a * 2.0 - 1.0) * self.rect_extents.x,
                (b * 2.0 - 1.0) * self.rect_extents.y,
            ),
            6 => {
                let (lo, hi) = (
                    self.ring_inner.min(self.ring_radius),
                    self.ring_radius.max(self.ring_inner),
                );
                let r = lerp(lo, hi, b);
                Vec2::new(angle.cos() * r, angle.sin() * r)
            }
            _ => Vec2::ZERO,
        }
    }

    /// The live particles at `time`. `stop` is the time emission stopped, when it did (nothing is
    /// born after it; what was already born lives out its life).
    pub fn particles(&self, time: f64, stop: Option<f64>) -> Vec<Particle> {
        let mut out = Vec::new();
        if self.amount == 0 || !time.is_finite() || time < 0.0 {
            return out;
        }
        let n = self.amount as f64;
        let base = self.direction.y.atan2(self.direction.x);
        for i in 0..self.amount {
            let offset = i as f64 * self.lifetime / n * (1.0 - self.explosiveness);
            // The newest birth at or before `time`, then older ones that may still be alive.
            let newest = ((time - offset) / self.lifetime).floor();
            if newest < 0.0 {
                continue;
            }
            let newest = newest as u64;
            let oldest = newest.saturating_sub(1);
            for cycle in oldest..=newest {
                let born = cycle as f64 * self.lifetime + offset;
                if born > time || stop.is_some_and(|s| born > s) {
                    continue;
                }
                if self.one_shot && cycle > 0 {
                    continue;
                }
                let u = |k| rand(self.seed, i as u64, cycle, k);
                let life = self.lifetime * (1.0 - self.lifetime_randomness * f64::from(u(3)));
                let age = time - born;
                if age >= life {
                    continue;
                }
                let age = age as f32;
                let angle = base + (u(0) * 2.0 - 1.0) * self.spread.to_radians();
                let speed = lerp(self.velocity.0, self.velocity.1, u(1));
                let start = self.spawn_point(self.seed, i as u64, cycle);
                // Damping takes speed away from the launch until it stops; gravity goes on.
                let brake = lerp(self.damping.0, self.damping.1, u(7)).max(0.0);
                let travel = if brake > 0.0 && speed != 0.0 {
                    let t = age.min(speed.abs() / brake);
                    (speed.abs() * t - 0.5 * brake * t * t).copysign(speed)
                } else {
                    speed * age
                };
                let position = Vec2::new(
                    start.x + angle.cos() * travel + 0.5 * self.gravity.x * age * age,
                    start.y + angle.sin() * travel + 0.5 * self.gravity.y * age * age,
                );
                let rotation = lerp(self.angle.0, self.angle.1, u(4)).to_radians()
                    + lerp(self.angular.0, self.angular.1, u(5)).to_radians() * age;
                let lived = (f64::from(age) / life).clamp(0.0, 1.0) as f32;
                let scale = lerp(self.scale.0, self.scale.1, u(6)).max(0.0)
                    * lerp(1.0, self.scale_end, lived)
                    * self.curve.at(lived);
                let color = self.color_end.map_or(self.color, |end| {
                    Color::new(
                        lerp(self.color.r, end.r, lived),
                        lerp(self.color.g, end.g, lived),
                        lerp(self.color.b, end.b, lived),
                        lerp(self.color.a, end.a, lived),
                    )
                });
                let color = tint(tint(color, self.ramp.at(lived)), self.born.at(u(8)));
                if position.is_finite() && rotation.is_finite() {
                    out.push(Particle {
                        position,
                        rotation,
                        scale,
                        color,
                    });
                }
            }
        }
        out
    }
}

/// The emitter's running time and when it stopped, as [`advance`] wrote them.
pub fn clock(tree: &SceneTree, h: Handle<Node>) -> (f64, Option<f64>) {
    let t = num(tree, h, "emitter_time", 0.0).max(0.0);
    let stop = num(tree, h, "emit_stop", -1.0);
    (t, (stop >= 0.0).then_some(stop))
}

/// The particles of emitter `h` right now, from its properties and clock.
pub fn live(tree: &SceneTree, h: Handle<Node>) -> Vec<Particle> {
    let Some(e) = Emitter::read(tree, h) else {
        return Vec::new();
    };
    let (t, stop) = clock(tree, h);
    e.particles(t, stop)
}

/// Advances the clock of emitter `h` by `dt` real seconds: starts it at `preprocess`, scales time by
/// `speed_scale`, stops emission when `emitting` turns off or a one-shot cycle ends, and restarts
/// when `emitting` turns on again.
pub fn advance(tree: &mut SceneTree, h: Handle<Node>, dt: f64) {
    if !tree
        .node(h)
        .is_some_and(|n| is_2d(n.kind()) || is_3d(n.kind()))
    {
        return;
    }
    let lifetime = num(tree, h, "lifetime", 1.0).clamp(MIN_LIFETIME, 1.0e6);
    let one_shot = flag(tree, h, "one_shot", false);
    let emitting = flag(tree, h, "emitting", true);
    let started = tree.property(h, "emitter_time").is_some();
    let (mut t, mut stop) = clock(tree, h);
    if !started {
        t = num(tree, h, "preprocess", 0.0).clamp(0.0, 1.0e6);
        stop = None;
    }
    if emitting && stop.is_some() {
        // Turned on again after stopping: begin a new run.
        t = num(tree, h, "preprocess", 0.0).clamp(0.0, 1.0e6);
        stop = None;
    }
    t += dt.max(0.0) * num(tree, h, "speed_scale", 1.0).clamp(0.0, 1.0e3);
    if emitting && one_shot && t >= lifetime {
        stop = Some(lifetime);
        let _ = tree.set_property(h, "emitting", Variant::Bool(false));
    } else if !emitting && stop.is_none() {
        stop = Some(t);
    }
    // The run is over once every particle has died: keep the clock bounded.
    let end = stop.map_or(f64::INFINITY, |s| s + lifetime * 2.0);
    t = t.min(end).min(1.0e9);
    let _ = tree.set_property(h, "emitter_time", Variant::Float(t));
    let _ = tree.set_property(h, "emit_stop", Variant::Float(stop.unwrap_or(-1.0)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emitter(extra: &[(&str, Variant)]) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let r = t.root();
        let p = t.add_child(r, "P", KIND).unwrap();
        for (k, v) in extra {
            t.set_property(p, k, v.clone()).unwrap();
        }
        (t, p)
    }

    fn f(v: f64) -> Variant {
        Variant::Float(v)
    }

    fn still(amount: i64) -> Vec<(&'static str, Variant)> {
        vec![
            ("amount", Variant::Int(amount)),
            ("lifetime", f(1.0)),
            ("spread", f(0.0)),
            ("gravity", Variant::Vec2(Vec2::ZERO)),
            ("initial_velocity_min", f(100.0)),
            ("initial_velocity_max", f(100.0)),
        ]
    }

    #[test]
    fn a_particle_brakes_stops_and_changes_colour_and_size_as_it_lives() {
        let mut settings = still(1);
        settings.extend([
            ("damping_min", f(200.0)),
            ("damping_max", f(200.0)),
            ("color_end", Variant::Color(Color::new(1.0, 0.0, 0.0, 0.0))),
            ("scale_end", f(3.0)),
        ]);
        let (t, p) = emitter(&settings);
        let e = Emitter::read(&t, p).unwrap();
        let [q] = e.particles(0.25, None)[..] else {
            panic!()
        };
        // 100 per second losing 200 per second each second: it stops at 25 after half a second.
        assert!((q.position.x - 18.75).abs() < 1.0e-3, "{q:?}");
        assert!((q.scale - 1.5).abs() < 1.0e-3);
        assert!((q.color.g - 0.75).abs() < 1.0e-3 && (q.color.a - 0.75).abs() < 1.0e-3);
        let [q] = e.particles(0.75, None)[..] else {
            panic!()
        };
        assert!((q.position.x - 25.0).abs() < 1.0e-3, "{q:?}");
    }

    #[test]
    fn particles_travel_along_the_direction_and_die_after_their_lifetime() {
        let (t, p) = emitter(&still(4));
        let e = Emitter::read(&t, p).unwrap();
        // At 0.5 s: particle 0 is 0.5 s old and has gone 50 px; the last, born at 0.75, is not born yet.
        let a = e.particles(0.5, None);
        assert_eq!(a.len(), 3);
        assert!((a[0].position.x - 50.0).abs() < 1e-3 && a[0].position.y.abs() < 1e-3);
        // Four are alive at any moment once running: births are evenly spread over the lifetime.
        assert_eq!(e.particles(2.3, None).len(), 4);
    }

    #[test]
    fn gravity_bends_the_path_and_the_same_time_gives_the_same_picture() {
        let mut props = still(1);
        props.push(("gravity", Variant::Vec2(Vec2::new(0.0, 200.0))));
        let (t, p) = emitter(&props);
        let e = Emitter::read(&t, p).unwrap();
        let a = e.particles(0.5, None);
        assert!((a[0].position.y - 25.0).abs() < 1e-3);
        assert_eq!(a, e.particles(0.5, None));
    }

    #[test]
    fn explosive_emitters_release_everything_together_and_spread_is_bounded() {
        let mut props = still(10);
        props.push(("explosiveness", f(1.0)));
        props.push(("spread", f(30.0)));
        let (t, p) = emitter(&props);
        let e = Emitter::read(&t, p).unwrap();
        let a = e.particles(0.2, None);
        assert_eq!(a.len(), 10);
        for q in a {
            let angle = q.position.y.atan2(q.position.x).to_degrees();
            assert!(angle.abs() <= 30.0 + 1e-3, "{angle}");
        }
        assert!(e.particles(1.2, None).len() == 10);
    }

    #[test]
    fn emission_shapes_place_particles() {
        let mut props = still(20);
        props.push(("initial_velocity_max", f(0.0)));
        props.push(("initial_velocity_min", f(0.0)));
        props.push(("explosiveness", f(1.0)));
        props.push(("emission_shape", Variant::Int(3)));
        props.push(("emission_rect_extents", Variant::Vec2(Vec2::new(10.0, 2.0))));
        let (t, p) = emitter(&props);
        let a = Emitter::read(&t, p).unwrap().particles(0.1, None);
        assert!(a
            .iter()
            .all(|q| q.position.x.abs() <= 10.0 && q.position.y.abs() <= 2.0));
        assert!(a.iter().any(|q| q.position.x.abs() > 3.0));
    }

    #[test]
    fn advance_starts_stops_and_restarts_and_a_one_shot_ends_itself() {
        let (mut t, p) = emitter(&still(4));
        advance(&mut t, p, 0.25);
        assert_eq!(clock(&t, p), (0.25, None));
        t.set_property(p, "emitting", Variant::Bool(false)).unwrap();
        advance(&mut t, p, 0.25);
        assert_eq!(clock(&t, p), (0.5, Some(0.5)));
        // Already-born particles live on, none are born after the stop.
        let late = live(&t, p);
        advance(&mut t, p, 0.25);
        assert!(live(&t, p).len() <= late.len());
        t.set_property(p, "emitting", Variant::Bool(true)).unwrap();
        advance(&mut t, p, 0.1);
        assert_eq!(clock(&t, p), (0.1, None));

        let mut props = still(4);
        props.push(("one_shot", Variant::Bool(true)));
        let (mut t, p) = emitter(&props);
        for _ in 0..5 {
            advance(&mut t, p, 0.3);
        }
        assert_eq!(t.property(p, "emitting"), Some(&Variant::Bool(false)));
        let (_, stop) = clock(&t, p);
        assert_eq!(stop, Some(1.0));
        // Everything dies within two lifetimes, and the clock stays bounded.
        for _ in 0..100 {
            advance(&mut t, p, 0.3);
        }
        assert!(live(&t, p).is_empty());
        assert!(clock(&t, p).0 <= 3.0);
    }

    #[test]
    fn preprocess_and_speed_scale_and_hostile_values() {
        let mut props = still(4);
        props.push(("preprocess", f(2.0)));
        props.push(("speed_scale", f(2.0)));
        let (mut t, p) = emitter(&props);
        advance(&mut t, p, 0.5);
        assert_eq!(clock(&t, p).0, 3.0);

        let (t, p) = emitter(&[
            ("amount", Variant::Int(i64::MAX)),
            ("lifetime", f(f64::NAN)),
            ("spread", f(f64::INFINITY)),
            ("gravity", Variant::Vec2(Vec2::new(f32::NAN, 1.0))),
        ]);
        let e = Emitter::read(&t, p).unwrap();
        assert!(e.particles(1.0e12, None).len() <= MAX_PARTICLES * 2);
        assert!(e.particles(f64::NAN, None).is_empty());
        assert!(Emitter::read(&t, t.root()).is_none());
    }
}
