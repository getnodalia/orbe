// SPDX-License-Identifier: MIT
//! `CPUParticles3D` emitters: the same pure function of time as the 2D ones, in three dimensions.
//!
//! Supported properties: `emitting`, `amount`, `lifetime`, `one_shot`, `preprocess`, `speed_scale`,
//! `explosiveness`, `lifetime_randomness`, `seed`, `emission_shape` (point, sphere, sphere surface,
//! box), `emission_sphere_radius`, `emission_box_extents`, `direction`, `spread`, `gravity`,
//! `initial_velocity_min/max`, `damping_min/max`, `angle_min/max`, `angular_velocity_min/max`, `scale_amount_min/max`, `scale_end`, `color` and
//! `color_end`. Not yet: emission from meshes or rings, and
//! world-space trails.

use orbe_core::{Handle, Variant};
use orbe_math::{Color, Vec3};
use orbe_scene::{Node, SceneTree};

use super::ramp::{tint, Curve, Ramp};
use super::{clock, flag, lerp, num, pair, rand, MAX_PARTICLES, MIN_LIFETIME};

/// The node kind this module simulates.
pub const KIND_3D: &str = "CPUParticles3D";

/// One live 3D particle, relative to its emitter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle3d {
    /// Where it is.
    pub position: Vec3,
    /// Scale factor (1 is the default size).
    pub scale: f32,
    /// How far it is turned, in radians.
    pub rotation: f32,
    /// How much of its life has gone by, from 0 to 1.
    pub lived: f32,
    /// Colour.
    pub color: Color,
}

fn vec3(tree: &SceneTree, h: Handle<Node>, key: &str, default: Vec3) -> Vec3 {
    match tree.property(h, key) {
        Some(Variant::Vec3(v)) if [v.x, v.y, v.z].iter().all(|x| x.is_finite()) => Vec3::new(
            v.x.clamp(-1.0e9, 1.0e9),
            v.y.clamp(-1.0e9, 1.0e9),
            v.z.clamp(-1.0e9, 1.0e9),
        ),
        _ => default,
    }
}

fn color(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<Color> {
    match tree.property(h, key) {
        Some(Variant::Color(c)) if [c.r, c.g, c.b, c.a].iter().all(|x| x.is_finite()) => Some(*c),
        _ => None,
    }
}

/// A unit direction within `spread` radians of `axis`, picked evenly over the cap from `a` and `b`.
fn cone(axis: Vec3, spread: f32, a: f32, b: f32) -> Vec3 {
    let helper = if axis.x.abs() < 0.9 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let side = axis.cross(helper).normalized().unwrap_or(helper);
    let up = axis.cross(side);
    let cos = 1.0 - a * (1.0 - spread.cos());
    let sin = (1.0 - cos * cos).max(0.0).sqrt();
    let turn = b * std::f32::consts::TAU;
    let (x, y) = (sin * turn.cos(), sin * turn.sin());
    Vec3::new(
        axis.x * cos + side.x * x + up.x * y,
        axis.y * cos + side.y * x + up.y * y,
        axis.z * cos + side.z * x + up.z * y,
    )
}

/// The particles of the 3D emitter `h` right now, from its properties and clock. Empty when `h` is
/// not one.
pub fn live_3d(tree: &SceneTree, h: Handle<Node>) -> Vec<Particle3d> {
    let mut out = Vec::new();
    if !tree.node(h).is_some_and(|n| super::is_3d(n.kind())) {
        return out;
    }
    let (mut time, stop) = clock(tree, h);
    let amount = num(tree, h, "amount", 8.0).clamp(0.0, MAX_PARTICLES as f64) as usize;
    let lifetime = num(tree, h, "lifetime", 1.0).clamp(MIN_LIFETIME, 1.0e6);
    let one_shot = flag(tree, h, "one_shot", false);
    // An emitter that never ran (as in the editor) shows one full cycle, so its shape can be seen.
    if tree.property(h, "emitter_time").is_none() {
        time = lifetime * 0.999;
    }
    let explosiveness = num(tree, h, "explosiveness", 0.0).clamp(0.0, 1.0);
    let randomness = num(tree, h, "lifetime_randomness", 0.0).clamp(0.0, 1.0);
    let seed = num(tree, h, "seed", 1_190_364_549.0) as i64 as u64;
    let shape = num(tree, h, "emission_shape", 0.0) as i64;
    let radius = num(tree, h, "emission_sphere_radius", 1.0).max(0.0) as f32;
    let extents = vec3(tree, h, "emission_box_extents", Vec3::ONE);
    let axis = vec3(tree, h, "direction", Vec3::new(0.0, 1.0, 0.0))
        .normalized()
        .unwrap_or(Vec3::new(0.0, 1.0, 0.0));
    let spread = (num(tree, h, "spread", 45.0).clamp(0.0, 180.0) as f32).to_radians();
    let gravity = vec3(tree, h, "gravity", Vec3::new(0.0, -9.8, 0.0));
    let velocity = pair(tree, h, "initial_velocity_min", "initial_velocity_max", 0.0);
    let angle = pair(tree, h, "angle_min", "angle_max", 0.0);
    let angular = pair(tree, h, "angular_velocity_min", "angular_velocity_max", 0.0);
    let damping = pair(tree, h, "damping_min", "damping_max", 0.0);
    let scale = pair(tree, h, "scale_amount_min", "scale_amount_max", 1.0);
    let scale_end = num(tree, h, "scale_end", 1.0).clamp(0.0, 1000.0) as f32;
    let start_color = color(tree, h, "color").unwrap_or(Color::new(1.0, 1.0, 1.0, 1.0));
    let end_color = color(tree, h, "color_end").unwrap_or(start_color);
    let ramp = Ramp::read(tree, h, "color_ramp");
    let born_ramp = Ramp::read(tree, h, "color_initial_ramp");
    let curve = Curve::read(tree, h, "scale_amount_curve");

    for i in 0..amount {
        let offset = i as f64 * lifetime / amount as f64 * (1.0 - explosiveness);
        let newest = ((time - offset) / lifetime).floor();
        if newest < 0.0 {
            continue;
        }
        let newest = newest as u64;
        for cycle in newest.saturating_sub(1)..=newest {
            let born = cycle as f64 * lifetime + offset;
            if born > time || stop.is_some_and(|s| born > s) || (one_shot && cycle > 0) {
                continue;
            }
            let u = |k| rand(seed, i as u64, cycle, k);
            let life = lifetime * (1.0 - randomness * f64::from(u(3)));
            let age = time - born;
            if age >= life {
                continue;
            }
            let age = age as f32;
            let lived = (f64::from(age) / life).clamp(0.0, 1.0) as f32;
            let start = match shape {
                1 | 2 => {
                    let r = if shape == 1 {
                        radius * u(10).cbrt()
                    } else {
                        radius
                    };
                    let d = cone(Vec3::new(0.0, 1.0, 0.0), std::f32::consts::PI, u(11), u(12));
                    Vec3::new(d.x * r, d.y * r, d.z * r)
                }
                3 => Vec3::new(
                    (u(10) * 2.0 - 1.0) * extents.x,
                    (u(11) * 2.0 - 1.0) * extents.y,
                    (u(12) * 2.0 - 1.0) * extents.z,
                ),
                _ => Vec3::ZERO,
            };
            let way = cone(axis, spread, u(0), u(2));
            let speed = lerp(velocity.0, velocity.1, u(1));
            let brake = lerp(damping.0, damping.1, u(7)).max(0.0);
            let travel = if brake > 0.0 && speed != 0.0 {
                let t = age.min(speed.abs() / brake);
                (speed.abs() * t - 0.5 * brake * t * t).copysign(speed)
            } else {
                speed * age
            };
            let fall = 0.5 * age * age;
            let position = Vec3::new(
                start.x + way.x * travel + gravity.x * fall,
                start.y + way.y * travel + gravity.y * fall,
                start.z + way.z * travel + gravity.z * fall,
            );
            let rotation = lerp(angle.0, angle.1, u(4)).to_radians()
                + lerp(angular.0, angular.1, u(5)).to_radians() * age;
            if [position.x, position.y, position.z, rotation]
                .iter()
                .all(|x| x.is_finite())
            {
                out.push(Particle3d {
                    position,
                    rotation,
                    lived,
                    scale: lerp(scale.0, scale.1, u(6)).max(0.0)
                        * lerp(1.0, scale_end, lived)
                        * curve.at(lived),
                    color: tint(
                        tint(
                            Color::new(
                                lerp(start_color.r, end_color.r, lived),
                                lerp(start_color.g, end_color.g, lived),
                                lerp(start_color.b, end_color.b, lived),
                                lerp(start_color.a, end_color.a, lived),
                            ),
                            ramp.at(lived),
                        ),
                        born_ramp.at(u(8)),
                    ),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emitter(extra: &[(&str, Variant)]) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let p = t.add_child(t.root(), "P", KIND_3D).unwrap();
        for (k, v) in extra {
            t.set_property(p, k, v.clone()).unwrap();
        }
        (t, p)
    }

    #[test]
    fn ramps_and_curves_change_a_particle_over_its_life() {
        let c = |r, g| Variant::Color(Color::new(r, g, 1.0, 1.0));
        let points = [
            orbe_math::Vec2::new(0.0, 2.0),
            orbe_math::Vec2::new(1.0, 0.0),
        ]
        .map(Variant::Vec2);
        let (mut t, p) = emitter(&[
            ("amount", Variant::Int(1)),
            ("color_ramp", Variant::Array(vec![c(1.0, 0.0), c(0.0, 1.0)])),
            ("color_initial_ramp", Variant::Array(vec![c(0.5, 0.5)])),
            ("scale_amount_curve", Variant::Array(points.to_vec())),
        ]);
        crate::advance(&mut t, p, 0.25);
        let q = live_3d(&t, p)[0];
        assert!((q.color.r - 0.375).abs() < 1.0e-3, "{q:?}");
        assert!((q.color.g - 0.125).abs() < 1.0e-3 && q.color.b == 1.0);
        assert!((q.scale - 1.5).abs() < 1.0e-3);
    }

    #[test]
    fn particles_fly_up_fall_and_repeat_exactly() {
        let (mut t, p) = emitter(&[
            ("amount", Variant::Int(1)),
            ("spread", Variant::Float(0.0)),
            ("initial_velocity_min", Variant::Float(10.0)),
            ("initial_velocity_max", Variant::Float(10.0)),
        ]);
        crate::advance(&mut t, p, 0.5);
        let [q] = live_3d(&t, p)[..] else { panic!() };
        // Ten up for half a second, less the fall of 9.8 over it.
        assert!((q.position.y - 3.775).abs() < 1.0e-3, "{q:?}");
        assert!(q.position.x.abs() < 1.0e-4 && q.position.z.abs() < 1.0e-4);
        assert_eq!(live_3d(&t, p), live_3d(&t, p));
        assert!(live_3d(&t, t.root()).is_empty());
    }

    #[test]
    fn directions_stay_in_the_cone_and_shapes_in_their_bounds() {
        let (mut t, p) = emitter(&[
            ("amount", Variant::Int(200)),
            ("explosiveness", Variant::Float(1.0)),
            ("spread", Variant::Float(30.0)),
            ("gravity", Variant::Vec3(Vec3::ZERO)),
            ("initial_velocity_min", Variant::Float(10.0)),
            ("initial_velocity_max", Variant::Float(10.0)),
        ]);
        crate::advance(&mut t, p, 0.5);
        let all = live_3d(&t, p);
        assert_eq!(all.len(), 200);
        for q in &all {
            let angle = (q.position.y / q.position.length()).acos().to_degrees();
            assert!(angle <= 30.01, "{angle}");
        }
        t.set_property(p, "emission_shape", Variant::Int(3))
            .unwrap();
        t.set_property(p, "initial_velocity_min", Variant::Float(0.0))
            .unwrap();
        t.set_property(p, "initial_velocity_max", Variant::Float(0.0))
            .unwrap();
        for q in live_3d(&t, p) {
            assert!(q.position.x.abs() <= 1.0 && q.position.y.abs() <= 1.0);
        }
    }
}
