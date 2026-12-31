// SPDX-License-Identifier: MIT
//! `VehicleBody3D`: a rigid body on wheels that do not collide. Each `VehicleWheel3D` child looks
//! down along the body for the ground and, when it finds it, holds the body up with its spring,
//! grips it sideways and drives or brakes it. The body's front is its +Z.
//!
//! The wheel's place is where its spring hangs from; while the game runs it is drawn that much
//! lower, as far as the spring is stretched, turned by the steering and rolling as fast as the
//! ground goes by. A wheel the brakes lock stops turning, one with more engine than grip spins
//! faster than it rolls, and one in the air keeps its spin for a while.
//!
//! Each wheel says how it goes in properties a script reads: `on_ground`, `rpm` (turns a minute,
//! less than zero backwards) and `skid`, from 0 when it holds to 1 when it only slides. With
//! `skid_marks` it leaves marks as wide as `tread_width` where it slides.
//!
//! `engine_force` pushes each driven wheel as it is; [`crate::gearbox`] is an engine with gears.
//! `rolling_resistance` slows the vehicle down by itself, as a part of what its wheels carry.

use crate::bodies::{bits, Bodies, STEP};
use crate::gearbox::{self, Going, Shaft};
use crate::skids::{self, Touch};
use orbe_collision::space::Pose;
use orbe_collision::{flag, number};
use orbe_core::{Handle, Variant};
use orbe_math::{Quat, Vec3};
use orbe_physics3d::{BodyId, World};
use orbe_scene::{Node, SceneTree};
use std::f32::consts::{PI, TAU};

const BODY: &str = "VehicleBody3D";
const WHEEL: &str = "VehicleWheel3D";
/// Most wheels of one vehicle.
const MAX_WHEELS: usize = 32;
/// Where a wheel hangs from, as the scene placed it.
const HOME: &str = "wheel_home";
/// How fast a wheel turns, in radians a second.
const SPIN: &str = "wheel_spin";
/// The fastest an engine turns a wheel that does not hold, in radians a second.
const FASTEST: f32 = 120.0;
/// How heavy a wheel is, as a part of what it carries.
const LIGHT: f32 = 0.1;
/// How much of its spin a wheel in the air loses in a second.
const DRAG: f32 = 0.4;

pub(crate) fn value(tree: &SceneTree, h: Handle<Node>, key: &str, default: f32) -> f32 {
    number(tree, h, key)
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}

fn place(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<Vec3> {
    match tree.property(h, key) {
        Some(Variant::Vec3(v)) if v.is_finite() => Some(*v),
        _ => None,
    }
}

/// Pushes every vehicle of the scene for the step about to run.
pub(crate) fn drive(bodies: &mut Bodies<World>, tree: &mut SceneTree) {
    for h in tree.subtree(tree.root()) {
        if tree.node(h).is_some_and(|n| n.kind() == BODY) {
            drive_one(bodies, tree, h);
        }
    }
}

fn drive_one(bodies: &mut Bodies<World>, tree: &mut SceneTree, h: Handle<Node>) {
    let wheels: Vec<Handle<Node>> = tree
        .node(h)
        .map(|n| n.children().to_vec())
        .unwrap_or_default()
        .into_iter()
        .filter(|c| tree.node(*c).is_some_and(|n| n.kind() == WHEEL))
        .take(MAX_WHEELS)
        .collect();
    let Some(id) = bodies.body_of(tree, h) else {
        return;
    };
    let share = Share {
        count: wheels.len().max(1) as f32,
        shaft: engine(bodies, tree, h, id, &wheels),
    };
    // Every wheel is worked out from the same motion, so that none goes first.
    let mut pushes = Vec::new();
    for wheel in wheels {
        wheel_step(bodies, tree, (h, id), wheel, &share, &mut pushes);
    }
    for (impulse, at) in pushes {
        bodies.push(tree, h, impulse, Some(at));
    }
}

/// What the wheels of a vehicle have in common.
struct Share {
    /// How many there are.
    count: f32,
    /// What the engine does, when it has gears.
    shaft: Option<Shaft>,
}

/// Runs the engine of `h`, if it has one with gears.
fn engine(
    bodies: &Bodies<World>,
    tree: &mut SceneTree,
    h: Handle<Node>,
    id: BodyId,
    wheels: &[Handle<Node>],
) -> Option<Shaft> {
    let body = bodies.world.body(id)?;
    let ahead = Pose::of(tree, h)?.rotation.rotate(Vec3::Z);
    let speed = body.velocity_at(body.centre()).dot(ahead);
    let driven: Vec<(f32, f32)> = wheels
        .iter()
        .filter(|w| flag(tree, **w, "use_as_traction", false))
        .map(|w| (value(tree, *w, SPIN, 0.0), size(tree, *w)))
        .collect();
    let count = driven.len().max(1) as f32;
    let (spin, radius) = driven
        .iter()
        .fold((0.0, 0.0), |all, w| (all.0 + w.0, all.1 + w.1));
    let going = Going {
        speed,
        spin: spin / count,
        radius: (radius / count).max(0.01),
        driven: count,
        dt: STEP as f32,
    };
    gearbox::turn(tree, h, &going)
}

/// The radius of a wheel.
fn size(tree: &SceneTree, wheel: Handle<Node>) -> f32 {
    value(tree, wheel, "wheel_radius", 0.5).max(0.01)
}

fn wheel_step(
    bodies: &Bodies<World>,
    tree: &mut SceneTree,
    (h, id): (Handle<Node>, BodyId),
    wheel: Handle<Node>,
    share: &Share,
    pushes: &mut Vec<(Vec3, Vec3)>,
) {
    let count = share.count;
    let Some(pose) = Pose::of(tree, h) else {
        return;
    };
    let Some((mass, centre)) = bodies.world.body(id).map(|b| (b.mass(), b.centre())) else {
        return;
    };
    let home = place(tree, wheel, HOME)
        .or_else(|| place(tree, wheel, "position"))
        .unwrap_or(Vec3::ZERO);
    let _ = tree.set_property(wheel, HOME, Variant::Vec3(home));

    let rest = value(tree, wheel, "wheel_rest_length", 0.15).max(0.0);
    let travel = value(tree, wheel, "suspension_travel", 0.2).max(0.0);
    let radius = size(tree, wheel);
    let own = |tree: &SceneTree, key: &str| value(tree, wheel, key, 0.0);
    let steering = if flag(tree, wheel, "use_as_steering", false) {
        value(tree, h, "steering", 0.0)
    } else {
        own(tree, "steering")
    };
    let up = pose.rotation.rotate(Vec3::Y);
    let anchor = pose.position + pose.rotation.rotate(home);
    let end = anchor - up * (rest + travel + radius);
    let mask = bits(tree, h, "collision_mask");
    let hit = bodies.world.ray(anchor, end, mask, &[id]);
    let length = hit.map_or(rest, |hit| {
        let reach = (hit.point - anchor).length() - radius;
        reach.clamp(rest - travel, rest + travel)
    });
    let _ = tree.set_property(wheel, "position", Variant::Vec3(home - Vec3::Y * length));
    let dt = STEP as f32;
    let mut brake = own(tree, "brake").max(value(tree, h, "brake", 0.0));
    if let Some(shaft) = &share.shaft {
        // The pedal all the way back brakes about as hard as a tyre on a dry road holds.
        brake = brake.max(shaft.brake * mass / count * 9.0 * dt);
    }
    let engine = if flag(tree, wheel, "use_as_traction", false) {
        match (own(tree, "engine_force"), &share.shaft) {
            (0.0, Some(shaft)) => shaft.torque / radius,
            (0.0, None) => value(tree, h, "engine_force", 0.0),
            (f, _) => f,
        }
    } else {
        0.0
    };
    // What a push at its rim adds to how fast it turns.
    let ease = 2.0 / (mass * LIGHT / count * radius).max(1.0e-6);
    let was = value(tree, wheel, SPIN, 0.0);
    let loose = Turning {
        steering,
        spin: slowed(was + engine * dt * ease, brake * ease) * (1.0 - DRAG * dt),
        skid: 0.0,
        on_ground: false,
    };
    let Some(hit) = hit else {
        return show(tree, wheel, &loose);
    };

    // How fast the vehicle goes over what the wheel stands on.
    let ground = bodies
        .world
        .body(hit.body)
        .map_or(Vec3::ZERO, |b| b.velocity_at(hit.point));
    let Some(velocity) = bodies.world.body(id).map(|b| b.velocity_at(hit.point)) else {
        return show(tree, wheel, &loose);
    };
    let velocity = velocity - ground;
    let normal = hit.normal;
    let lean = normal.dot(up);
    if lean <= 0.1 {
        return show(tree, wheel, &loose);
    }
    let closing = velocity.dot(normal);
    let damping = if closing < 0.0 {
        value(tree, wheel, "damping_compression", 0.83)
    } else {
        value(tree, wheel, "damping_relaxation", 0.88)
    };
    let stiffness = value(tree, wheel, "suspension_stiffness", 5.88);
    let most = value(tree, wheel, "suspension_max_force", 6000.0).max(0.0);
    let spring = (stiffness * (rest - length) - damping * closing) / lean;
    let force = (spring * mass).clamp(0.0, most);
    let support = normal * (force * dt);
    pushes.push((support, hit.point - pose.position));

    let turn = Quat::from_axis_angle(Vec3::Y, steering).unwrap_or(Quat::IDENTITY);
    let ahead = pose.rotation.rotate(turn.rotate(Vec3::Z));
    let Some(ahead) = (ahead - normal * ahead.dot(normal)).normalized() else {
        return show(tree, wheel, &loose);
    };
    let Some(side) = normal.cross(ahead).normalized() else {
        return show(tree, wheel, &loose);
    };
    // The sideways push acts nearer the height of the middle, so turns roll the body less.
    let roll = value(tree, wheel, "wheel_roll_influence", 0.1).clamp(0.0, 1.0);
    let height = up * (centre - hit.point).dot(up) * (1.0 - roll);
    let point = hit.point + height;
    // Each wheel answers for its part of what the body gives way there, so that all of them
    // together never push back more than it moves.
    let met = |way: Vec3| {
        let body = bodies.world.body(id);
        body.map_or(0.0, |b| b.mass_met(point, way)) / count
    };
    let mut across = -velocity.dot(side) * met(side);
    let held = if brake > 0.0 {
        (-velocity.dot(ahead) * met(ahead)).clamp(-brake, brake)
    } else {
        0.0
    };
    // The tyre gives a little as it rolls, which slows the vehicle down.
    let dull = value(tree, h, "rolling_resistance", 0.015).max(0.0) * force * dt;
    let rolled = (-velocity.dot(ahead) * met(ahead) - held).clamp(-dull, dull);
    let mut along = held + rolled + engine * dt;
    // A tyre holds only so much: past it, it slides.
    let grip = value(tree, wheel, "wheel_friction_slip", 10.5).max(0.0) * force * dt;
    let asked = (across * across + along * along).sqrt();
    let kept = if asked > grip { grip / asked } else { 1.0 };
    across *= kept;
    along *= kept;
    let at = point - pose.position;
    pushes.push((side * across + ahead * along, at));

    // What the ground does not take goes to the wheel itself; the more it holds, the sooner the
    // wheel turns as the ground goes by.
    let lost = 1.0 - kept;
    let rolling = velocity.dot(ahead) / radius;
    let spin = slowed(was + engine * dt * lost * ease, held.abs() * lost * ease);
    let turning = Turning {
        steering,
        spin: spin + (rolling - spin) * 0.5 * kept,
        skid: lost,
        on_ground: true,
    };
    show(tree, wheel, &turning);
    // What moves would leave its marks behind.
    let still = ground.length() < 1.0e-3;
    let sliding = velocity - normal * velocity.dot(normal);
    let touch = Touch {
        at: hit.point,
        normal,
        way: if sliding.length() > 0.5 {
            sliding
        } else {
            ahead
        },
        skid: lost,
        wide: value(tree, wheel, "tread_width", 0.2).max(0.01),
    };
    skids::mark(tree, wheel, still.then_some(touch));
}

/// How a wheel goes in one step.
struct Turning {
    steering: f32,
    spin: f32,
    skid: f32,
    on_ground: bool,
}

/// `spin` with `by` taken off it, which can stop it and not turn it back.
fn slowed(spin: f32, by: f32) -> f32 {
    spin.signum() * (spin.abs() - by).max(0.0)
}

/// Turns the wheel for the step and says how it goes.
fn show(tree: &mut SceneTree, wheel: Handle<Node>, how: &Turning) {
    if !how.on_ground {
        skids::mark(tree, wheel, None);
    }
    // One that rolls goes as fast as its vehicle; only what slides or hangs has a limit.
    let free = how.skid > 0.0 || !how.on_ground;
    let was = value(tree, wheel, SPIN, 0.0).abs();
    let most = if free { FASTEST.max(was) } else { f32::MAX };
    let spin = if how.spin.is_finite() {
        how.spin.clamp(-most, most)
    } else {
        0.0
    };
    // Around x first and then y, which is the order of the angles: it rolls, and steers.
    let mut turn = place(tree, wheel, "rotation").unwrap_or(Vec3::ZERO);
    turn.x = (turn.x + spin * STEP as f32 + PI).rem_euclid(TAU) - PI;
    turn.y = how.steering;
    let rpm = f64::from(spin / TAU * 60.0);
    for (key, value) in [
        ("rotation", Variant::Vec3(turn)),
        (SPIN, Variant::Float(f64::from(spin))),
        ("rpm", Variant::Float(rpm)),
        ("skid", Variant::Float(f64::from(how.skid))),
        ("on_ground", Variant::Bool(how.on_ground)),
    ] {
        let _ = tree.set_property(wheel, key, value);
    }
}
