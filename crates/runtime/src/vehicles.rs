// SPDX-License-Identifier: MIT
//! `VehicleBody3D`: a rigid body on wheels that do not collide. Each `VehicleWheel3D` child looks
//! down along the body for the ground and, when it finds it, holds the body up with its spring,
//! grips it sideways and drives or brakes it. The body's front is its +Z.
//!
//! The wheel's place is where its spring hangs from; while the game runs it is drawn that much
//! lower, as far as the spring is stretched, and turned by the steering.

use crate::bodies::{bits, Bodies, STEP};
use orbe_collision::space::Pose;
use orbe_collision::{flag, number};
use orbe_core::{Handle, Variant};
use orbe_math::{Quat, Vec3};
use orbe_physics3d::{BodyId, World};
use orbe_scene::{Node, SceneTree};

const BODY: &str = "VehicleBody3D";
const WHEEL: &str = "VehicleWheel3D";
/// Most wheels of one vehicle.
const MAX_WHEELS: usize = 32;
/// Where a wheel hangs from, as the scene placed it.
const HOME: &str = "wheel_home";

fn value(tree: &SceneTree, h: Handle<Node>, key: &str, default: f32) -> f32 {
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
    let count = wheels.len().max(1) as f32;
    // Every wheel is worked out from the same motion, so that none goes first.
    let mut pushes = Vec::new();
    for wheel in wheels {
        wheel_step(bodies, tree, h, id, wheel, count, &mut pushes);
    }
    for (impulse, at) in pushes {
        bodies.push(tree, h, impulse, Some(at));
    }
}

fn wheel_step(
    bodies: &Bodies<World>,
    tree: &mut SceneTree,
    h: Handle<Node>,
    id: BodyId,
    wheel: Handle<Node>,
    count: f32,
    pushes: &mut Vec<(Vec3, Vec3)>,
) {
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
    let radius = value(tree, wheel, "wheel_radius", 0.5).max(0.01);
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
    show(tree, wheel, home - Vec3::Y * length, steering);
    let Some(hit) = hit else {
        return;
    };

    // How fast the vehicle goes over what the wheel stands on.
    let ground = bodies
        .world
        .body(hit.body)
        .map_or(Vec3::ZERO, |b| b.velocity_at(hit.point));
    let Some(velocity) = bodies.world.body(id).map(|b| b.velocity_at(hit.point)) else {
        return;
    };
    let velocity = velocity - ground;
    let normal = hit.normal;
    let lean = normal.dot(up);
    if lean <= 0.1 {
        return;
    }
    let dt = STEP as f32;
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
        return;
    };
    let Some(side) = normal.cross(ahead).normalized() else {
        return;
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
    let brake = own(tree, "brake").max(value(tree, h, "brake", 0.0));
    let mut along = if brake > 0.0 {
        (-velocity.dot(ahead) * met(ahead)).clamp(-brake, brake)
    } else {
        0.0
    };
    if flag(tree, wheel, "use_as_traction", false) {
        let body = value(tree, h, "engine_force", 0.0);
        let engine = match own(tree, "engine_force") {
            0.0 => body,
            f => f,
        };
        along += engine * dt;
    }
    // A tyre holds only so much: past it, it slides.
    let grip = value(tree, wheel, "wheel_friction_slip", 10.5).max(0.0) * force * dt;
    let asked = (across * across + along * along).sqrt();
    if asked > grip && asked > 0.0 {
        across *= grip / asked;
        along *= grip / asked;
    }
    let at = point - pose.position;
    pushes.push((side * across + ahead * along, at));
}

/// Draws the wheel where its spring holds it.
fn show(tree: &mut SceneTree, wheel: Handle<Node>, at: Vec3, steering: f32) {
    let _ = tree.set_property(wheel, "position", Variant::Vec3(at));
    let mut turn = place(tree, wheel, "rotation").unwrap_or(Vec3::ZERO);
    turn.y = steering;
    let _ = tree.set_property(wheel, "rotation", Variant::Vec3(turn));
}
