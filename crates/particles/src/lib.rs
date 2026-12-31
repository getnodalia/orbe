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
//! Particles stay in the world where they were let go, so an emitter that moves leaves them behind
//! (see `path`), unless `local_coords` is on. They can be pushed, braked and turned about the emitter,
//! bounce on `GPUParticlesCollision…3D` boxes and spheres, be pulled by attractors (see `flight` and
//! `around`), leave trails, and change colour, hue, size, turn and pushes along curves (see `ramp`).
//!
//! They can be stirred by turbulence (see `swirl`), and an emitter can be born from the particles of
//! another, where they die or along their way (see `chain`).
//!
//! They are born at a point, in a simple shape, on a list of points or all over a model, a picture or a
//! polygon (see `source`). Flat ones bounce on what stands still in the scene ([`Surroundings::on`]).
//!
//! Not yet: collision of 3D particles with meshes or height fields.
//! Everything read is hostile: numbers are clamped and `amount` is capped.

mod around;
mod chain;
mod emitter;
mod flight;
mod path;
mod ramp;
mod source;
mod swirl;
#[cfg(test)]
mod tests;

use orbe_core::{Handle, Variant};
use orbe_math::{Color, Mat4, Vec3};
use orbe_scene::{Node, SceneTree};

pub use around::Surroundings;
pub use chain::afterlife;
pub use emitter::{live, live_in, Emitter, Particle};
pub use source::{Patch, Source, MAX_PATCHES};

/// The node kind of a flat emitter.
pub const KIND: &str = "CPUParticles2D";
/// The node kind of a 3D emitter.
pub const KIND_3D: &str = "CPUParticles3D";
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

/// Most particles one emitter makes.
pub const MAX_PARTICLES: usize = 5_000;
/// Smallest lifetime, in seconds.
pub const MIN_LIFETIME: f64 = 0.001;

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

fn vec2(tree: &SceneTree, h: Handle<Node>, key: &str, default: Vec3) -> Vec3 {
    match tree.property(h, key) {
        Some(Variant::Vec2(v)) if v.is_finite() => {
            Vec3::new(v.x.clamp(-1.0e9, 1.0e9), v.y.clamp(-1.0e9, 1.0e9), 0.0)
        }
        _ => default,
    }
}

fn vec3(tree: &SceneTree, h: Handle<Node>, key: &str, default: Vec3) -> Vec3 {
    match tree.property(h, key) {
        Some(Variant::Vec3(v)) if v.is_finite() => Vec3::new(
            v.x.clamp(-1.0e9, 1.0e9),
            v.y.clamp(-1.0e9, 1.0e9),
            v.z.clamp(-1.0e9, 1.0e9),
        ),
        _ => default,
    }
}

fn color(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<Color> {
    tree.property(h, key).and_then(ramp::color)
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

/// The emitter's running time and when it stopped, as [`advance`] wrote them.
pub fn clock(tree: &SceneTree, h: Handle<Node>) -> (f64, Option<f64>) {
    let t = num(tree, h, "emitter_time", 0.0).max(0.0);
    let stop = num(tree, h, "emit_stop", -1.0);
    (t, (stop >= 0.0).then_some(stop))
}

/// Advances the clock of emitter `h` by `dt` real seconds: starts it at `preprocess`, scales time by
/// `speed_scale`, stops emission when `emitting` turns off or a one-shot cycle ends, and restarts
/// when `emitting` turns on again. `world` is where the emitter is, for the particles it lets go.
pub fn advance(tree: &mut SceneTree, h: Handle<Node>, dt: f64, world: &Mat4) {
    if !tree
        .node(h)
        .is_some_and(|n| is_2d(n.kind()) || is_3d(n.kind()))
    {
        return;
    }
    let lifetime = num(tree, h, "lifetime", 1.0).clamp(MIN_LIFETIME, 1.0e6);
    chain::note(tree, h, lifetime);
    // Its particles matter for as long as what is born from them goes on.
    let whole = lifetime + chain::afterlife(tree, h);
    let one_shot = flag(tree, h, "one_shot", false);
    let emitting = flag(tree, h, "emitting", true);
    let started = tree.property(h, "emitter_time").is_some();
    let (mut t, mut stop) = clock(tree, h);
    if !started {
        t = num(tree, h, "preprocess", 0.0).clamp(0.0, 1.0e6);
        stop = None;
    }
    let mut fresh = !started;
    if emitting && stop.is_some() {
        // Turned on again after stopping: begin a new run.
        t = num(tree, h, "preprocess", 0.0).clamp(0.0, 1.0e6);
        stop = None;
        fresh = true;
    }
    t += dt.max(0.0) * num(tree, h, "speed_scale", 1.0).clamp(0.0, 1.0e3);
    if emitting && one_shot && t >= lifetime {
        stop = Some(lifetime);
        let _ = tree.set_property(h, "emitting", Variant::Bool(false));
    } else if !emitting && stop.is_none() {
        stop = Some(t);
    }
    // The run is over once every particle has died, and what was born from them: keep the clock bounded.
    let end = stop.map_or(f64::INFINITY, |s| s + whole * 2.0);
    t = t.min(end).min(1.0e9);
    let _ = tree.set_property(h, "emitter_time", Variant::Float(t));
    let _ = tree.set_property(h, "emit_stop", Variant::Float(stop.unwrap_or(-1.0)));
    path::note(tree, h, t, world, whole, fresh);
}
