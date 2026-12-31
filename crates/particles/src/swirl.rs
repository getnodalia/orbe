// SPDX-License-Identifier: MIT
//! Turbulence: a push that turns from place to place, as in moving air. It is a sum of a few waves,
//! each of which pushes across the way it runs, so particles are stirred and never pile up.

use std::f64::consts::TAU;

use orbe_core::Handle;
use orbe_math::Vec3;
use orbe_scene::{Node, SceneTree};

use crate::{flag, num, rand};

/// How many times finer than the first each wave is.
const FINER: [f64; 6] = [1.0, 1.27, 1.63, 2.11, 2.77, 3.61];

/// One wave.
#[derive(Clone, Copy, Debug)]
struct Wave {
    /// The way it runs, times how much it turns in a unit.
    along: Vec3,
    /// The way it pushes, as strongly as it does.
    push: Vec3,
    /// Where it starts, and how much it turns in a second.
    phase: f64,
    rate: f64,
}

/// The turbulence an emitter's particles fly through.
#[derive(Clone, Debug)]
pub(crate) struct Swirl(Vec<Wave>);

/// The unit vector picked by `a` and `b`, evenly over a ball.
fn any_way(a: f32, b: f32) -> Vec3 {
    let z = a * 2.0 - 1.0;
    let (sin, cos) = (b * std::f32::consts::TAU).sin_cos();
    let r = (1.0 - z * z).max(0.0).sqrt();
    Vec3::new(r * cos, r * sin, z)
}

impl Swirl {
    /// What the emitter `h` says; `None` when its air is still.
    pub(crate) fn read(tree: &SceneTree, h: Handle<Node>, flat: bool) -> Option<Swirl> {
        let (push, size) = if flat { (200.0, 100.0) } else { (4.0, 1.0) };
        let strength = num(tree, h, "turbulence_strength", push);
        if !flag(tree, h, "turbulence_enabled", false) || strength == 0.0 {
            return None;
        }
        let size = num(tree, h, "turbulence_size", size).clamp(1.0e-3, 1.0e6);
        let speed = num(tree, h, "turbulence_speed", 0.5).clamp(-100.0, 100.0);
        // Each wave is weaker the finer it is; together they push with the strength asked for.
        let whole: f64 = FINER.iter().map(|f| 0.5 / (f * f)).sum::<f64>().sqrt();
        let waves = FINER.iter().zip(0..).map(|(finer, n)| {
            let u = |k| rand(0x5719, n, 0, k);
            let (along, push) = if flat {
                // A wave each way round, so that no direction is left out.
                let turn = (n as f32 + u(0)) / FINER.len() as f32 * std::f32::consts::PI;
                let (sin, cos) = turn.sin_cos();
                (Vec3::new(cos, sin, 0.0), Vec3::new(-sin, cos, 0.0))
            } else {
                let along = any_way(u(0), u(1));
                let across = along.cross(any_way(u(2), u(3))).normalized();
                (along, across.unwrap_or(Vec3::ZERO))
            };
            Wave {
                along: along * (TAU / size * finer) as f32,
                push: push * (strength / (finer * whole)) as f32,
                phase: f64::from(u(4)) * TAU,
                rate: speed * finer * TAU,
            }
        });
        Some(Swirl(waves.collect()))
    }

    /// The acceleration it gives a particle at `p` when the emitter has run for `time` seconds.
    pub(crate) fn at(&self, p: Vec3, time: f64) -> Vec3 {
        self.0.iter().fold(Vec3::ZERO, |sum, w| {
            let turn = f64::from(p.dot(w.along)) + w.phase + w.rate * time;
            sum + w.push * (turn % TAU).sin() as f32
        })
    }
}
