// SPDX-License-Identifier: MIT
//! The engine and the gears of a `VehicleBody3D` with an `engine_torque`.
//!
//! A script says how far the pedal goes with `throttle`: 1 is all the way ahead, and less than 0
//! brakes and then goes back. The engine pushes as its turns allow, through the gear it is in, and
//! holds the vehicle back when nobody pushes.
//!
//! | Property | What it is |
//! |---|---|
//! | `engine_torque` | The most the engine turns with, in newton metres; 0 leaves `engine_force` in charge |
//! | `idle_rpm`, `max_rpm` | Its turns a minute at rest and the most it reaches |
//! | `gears` | How many times it turns for each turn of the shaft, from the first gear on |
//! | `reverse_gear`, `final_drive` | The same going back, and from the shaft to the wheels |
//! | `shift_time` | Seconds without a push while a gear goes in |
//! | `automatic` | Whether the gears change by themselves |
//! | `gear` | The one in use: 1 is the first, 0 none and -1 goes back |
//! | `engine_rpm` | How fast it turns now, for its sound; written here |

use crate::vehicles::value;
use orbe_collision::flag;
use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneTree};
use std::f32::consts::TAU;

/// Seconds left until the gear is in.
const WAIT: &str = "gear_wait";
/// The gear of the step before.
const SHOWN: &str = "gear_shown";
/// What a road car has.
const GEARS: [f32; 5] = [3.6, 2.1, 1.4, 1.0, 0.8];
const MAX_GEARS: usize = 32;
/// How much of its torque the engine holds back with when nobody pushes, at its most turns.
const HOLD: f32 = 0.15;
/// Slower than this it can change between going ahead and back, in metres a second.
const STILL: f32 = 0.6;

/// What the engine does to the wheels in a step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Shaft {
    /// The torque for every driven wheel, in newton metres.
    pub(crate) torque: f32,
    /// How hard the pedal brakes, from 0 to 1.
    pub(crate) brake: f32,
}

/// How the vehicle goes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Going {
    /// How fast it goes ahead, in metres a second.
    pub(crate) speed: f32,
    /// How fast its driven wheels turn, in radians a second.
    pub(crate) spin: f32,
    /// How large they are.
    pub(crate) radius: f32,
    /// How many there are.
    pub(crate) driven: f32,
    /// The seconds of the step.
    pub(crate) dt: f32,
}

/// How much of its most torque an engine has at `part` of its most turns.
fn pull(part: f32) -> f32 {
    let off = (part - 0.6) / 0.6;
    let much = (1.0 - off * off * 0.4).max(0.0);
    // Past its most turns it stops pushing.
    much * ((1.03 - part) / 0.03).clamp(0.0, 1.0)
}

fn ratios(tree: &SceneTree, h: Handle<Node>) -> Vec<f32> {
    let own: Vec<f32> = match tree.property(h, "gears") {
        Some(Variant::Array(all)) => all
            .iter()
            .filter_map(|v| match v {
                Variant::Float(f) => Some(*f as f32),
                Variant::Int(i) => Some(*i as f32),
                _ => None,
            })
            .filter(|v| v.is_finite() && *v > 0.0)
            .take(MAX_GEARS)
            .collect(),
        _ => Vec::new(),
    };
    if own.is_empty() {
        GEARS.to_vec()
    } else {
        own
    }
}

/// The gear a driver would have at `rpm` turns for each unit of its ratio: the next one when the
/// engine turns fast, and the one before when it turns slowly, sooner the less it is pushed.
fn chosen(gears: &[f32], gear: usize, rpm: impl Fn(f32) -> f32, most: f32, push: f32) -> usize {
    let at = |g: usize| g.checked_sub(1).and_then(|i| gears.get(i)).copied();
    let Some(ratio) = at(gear) else {
        return gear.clamp(1, gears.len().max(1));
    };
    if at(gear + 1).is_some() && rpm(ratio) > most * (0.5 + 0.4 * push) {
        return gear + 1;
    }
    // Never so low that it would go up again at once.
    match at(gear.saturating_sub(1)) {
        Some(lower) if rpm(lower) < most * (0.35 + 0.3 * push) => gear - 1,
        _ => gear,
    }
}

/// Runs the engine of `h` for a step, when it has one.
pub(crate) fn turn(tree: &mut SceneTree, h: Handle<Node>, going: &Going) -> Option<Shaft> {
    let torque = value(tree, h, "engine_torque", 0.0);
    if torque <= 0.0 {
        return None;
    }
    let most = value(tree, h, "max_rpm", 6500.0).clamp(100.0, 1.0e5);
    let idle = value(tree, h, "idle_rpm", 900.0).clamp(0.0, most * 0.9);
    let last = value(tree, h, "final_drive", 3.7).max(0.01);
    let back = value(tree, h, "reverse_gear", 3.4).max(0.01);
    let pedal = value(tree, h, "throttle", 0.0).clamp(-1.0, 1.0);
    let gears = ratios(tree, h);
    let count = i32::try_from(gears.len()).unwrap_or(1);
    let was = value(tree, h, SHOWN, 0.0) as i32;
    let mut gear = (value(tree, h, "gear", 0.0).round() as i32).clamp(-1, count);
    let mut wait = (value(tree, h, WAIT, 0.0) - going.dt).max(0.0);

    let to_rpm = 60.0 / TAU * last;
    let (push, brake) = if flag(tree, h, "automatic", true) {
        let way = if gear < 0 { -1.0 } else { 1.0 };
        let turns = pedal * way < 0.0 || gear == 0;
        if pedal != 0.0 && turns && going.speed * pedal.signum() > -STILL {
            gear = if pedal > 0.0 { 1 } else { -1 };
        } else if gear > 0 && wait <= 0.0 {
            // By how fast it goes and not by its wheels, which may be spinning.
            let turning = going.speed.abs() / going.radius * to_rpm;
            let now = usize::try_from(gear).unwrap_or(1);
            let next = chosen(&gears, now, |r| turning * r, most, pedal.max(0.0));
            gear = i32::try_from(next).unwrap_or(1);
        }
        let ahead = pedal * if gear < 0 { -1.0 } else { 1.0 };
        (ahead.max(0.0), (-ahead).max(0.0))
    } else {
        (pedal.max(0.0), (-pedal).max(0.0))
    };
    if gear != was {
        // From no gear at all it goes in at once.
        wait = if was == 0 || gear == 0 {
            0.0
        } else {
            value(tree, h, "shift_time", 0.2).clamp(0.0, 10.0)
        };
    }

    let ratio = match gear {
        0 => 0.0,
        g if g < 0 => -back,
        g => usize::try_from(g - 1)
            .ok()
            .and_then(|i| gears.get(i))
            .copied()
            .unwrap_or(1.0),
    };
    let crank = going.spin * ratio * to_rpm;
    // The clutch slips while the vehicle is too slow for the engine to turn well.
    let slipping = idle + (most * 0.35 - idle).max(0.0) * push;
    let (rpm, given) = if gear == 0 {
        (idle + (most - idle) * push, 0.0)
    } else {
        let rpm = crank.max(slipping).min(most * 1.05);
        let given = if wait > 0.0 {
            0.0
        } else if push > 0.0 {
            pull(rpm / most) * push * torque
        } else {
            -HOLD * torque * (crank / most).clamp(-1.0, 1.0)
        };
        (rpm, given)
    };
    // Its turns rise and fall in a moment, not at once.
    let heard = value(tree, h, "engine_rpm", idle);
    let heard = heard + (rpm - heard) * (going.dt * 12.0).clamp(0.0, 1.0);
    let turns = Variant::Float(f64::from(heard.clamp(0.0, most)));
    for (key, v) in [
        ("engine_rpm", turns),
        ("gear", Variant::Int(i64::from(gear))),
        (SHOWN, Variant::Int(i64::from(gear))),
        (WAIT, Variant::Float(f64::from(wait))),
    ] {
        let _ = tree.set_property(h, key, v);
    }
    Some(Shaft {
        torque: given * ratio * last / going.driven.max(1.0),
        brake,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_engine_pulls_most_past_the_middle_and_not_at_all_past_its_end() {
        assert!((pull(0.6) - 1.0).abs() < 1e-6);
        assert!(pull(0.1) > 0.6 && pull(0.1) < pull(0.4) && pull(1.0) > 0.8);
        assert_eq!(pull(1.1), 0.0);
    }

    #[test]
    fn a_change_of_gear_is_never_taken_back_at_once() {
        for push in [0.0, 0.5, 1.0] {
            let mut last = 1;
            for i in 0..8000 {
                let turning = f64::from(i) as f32;
                let gear = chosen(&GEARS, last, |r| turning * r, 6500.0, push);
                assert!(gear >= last, "{gear} at {turning} pushed {push}");
                last = gear;
            }
            assert!(last >= 4, "{last}");
            for i in (0..8000).rev() {
                let turning = f64::from(i) as f32;
                let gear = chosen(&GEARS, last, |r| turning * r, 6500.0, push);
                assert!(gear <= last, "{gear} at {turning} pushed {push}");
                last = gear;
            }
            assert_eq!(last, 1);
        }
        assert_eq!(chosen(&[], 3, |r| r, 1.0, 1.0), 1);
    }
}
