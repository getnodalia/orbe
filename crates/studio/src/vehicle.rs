// SPDX-License-Identifier: MIT
//! Vehicles in the editor: what the inspector shows of them and their wheels, the wheels drawn in
//! the 3D view, a set of four made to the size of a body, and the script one starts with.

use crate::inspector::{spec, Field, Item, Section, Spec};
use crate::physical::{angle, number, signed, switch, titled};
use orbe_collision::space::{figure, sources, world_transform};
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Quat, Vec3};
use orbe_scene::{Node, SceneError, SceneTree};
use std::f32::consts::{FRAC_PI_2, TAU};

pub const BODY: &str = "VehicleBody3D";
pub const WHEEL: &str = "VehicleWheel3D";

/// What the script of a new vehicle starts with. It asks of each unit of mass, so that a heavy one
/// drives as a light one does.
pub const SCRIPT: &str = "# Drives with the arrows or WASD, and brakes with Space.\nfn _physics_process(delta) {\n    let mass = get(\".\", \"mass\")\n    let go = axis(\"ui_down\", \"ui_up\")\n    let turn = axis(\"ui_right\", \"ui_left\")\n    if get(\".\", \"engine_torque\") > 0 {\n        # It has an engine with gears: this is its pedal.\n        set(\".\", \"throttle\", go)\n    } else {\n        set(\".\", \"engine_force\", go * mass * 4)\n    }\n    # Turning little by little is easier to drive.\n    let steering = get(\".\", \"steering\")\n    set(\".\", \"steering\", steering + (turn * 0.5 - steering) * 0.1)\n    if pressed(\"ui_accept\") {\n        set(\".\", \"brake\", mass * 0.05)\n    } else {\n        # It slows down by itself when nobody drives.\n        set(\".\", \"brake\", mass * 0.002)\n    }\n}\n";

/// How the vehicle itself is driven.
pub fn driving() -> [Section; 2] {
    let gears = [3.6, 2.1, 1.4, 1.0, 0.8].map(Variant::Float).to_vec();
    [
        titled(
            "Vehicle",
            vec![
                signed("engine_force", "Engine", 0.5, 0.0),
                number("brake", "Brake", 1.0e6, 0.01, 0.0),
                angle("steering", "Steering", 0.0),
                number("rolling_resistance", "Rolling drag", 1.0, 0.001, 0.015),
            ],
        ),
        titled(
            "Engine and gears",
            vec![
                number("engine_torque", "Torque", 1.0e6, 1.0, 0.0),
                number("idle_rpm", "Idle rpm", 1.0e5, 10.0, 900.0),
                number("max_rpm", "Top rpm", 1.0e5, 10.0, 6500.0),
                switch("automatic", "Automatic", true),
                spec(
                    "gears",
                    "Gears",
                    Field::List(Item::Float),
                    Variant::Array(gears),
                ),
                number("reverse_gear", "Reverse", 100.0, 0.01, 3.4),
                number("final_drive", "Final drive", 100.0, 0.01, 3.7),
                number("shift_time", "Shift time", 10.0, 0.01, 0.2),
            ],
        ),
    ]
}

/// What the inspector shows of a wheel.
pub fn wheel() -> Vec<Section> {
    let size = |key, label, value| number(key, label, 1.0e3, 0.005, value);
    let share: fn(&'static str, &'static str, f64) -> Spec =
        |key, label, value| number(key, label, 1.0, 0.005, value);
    vec![
        titled(
            "Wheel",
            vec![
                size("wheel_radius", "Radius", 0.5),
                switch("use_as_traction", "Driven", false),
                switch("use_as_steering", "Steers", false),
                number("wheel_friction_slip", "Grip", 1.0e3, 0.01, 10.5),
                share("wheel_roll_influence", "Body roll", 0.1),
                switch("skid_marks", "Skid marks", false),
                size("tread_width", "Tread", 0.2),
            ],
        ),
        titled(
            "Suspension",
            vec![
                size("wheel_rest_length", "Length", 0.15),
                size("suspension_travel", "Travel", 0.2),
                number("suspension_stiffness", "Firmness", 1.0e4, 0.1, 5.88),
                number("damping_compression", "Damps going in", 1.0e4, 0.01, 0.83),
                number("damping_relaxation", "Damps going out", 1.0e4, 0.01, 0.88),
                number("suspension_max_force", "Strength", 1.0e9, 10.0, 6000.0),
            ],
        ),
        titled(
            "On its own",
            vec![
                signed("engine_force", "Engine", 0.5, 0.0),
                number("brake", "Brake", 1.0e6, 0.01, 0.0),
                spec("steering", "Steering", Field::Angle, Variant::Float(0.0)),
            ],
        ),
    ]
}

/// Whether the vehicle `h` has a wheel.
pub fn rolls(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h).is_some_and(|node| {
        let mut children = node.children().iter();
        children.any(|c| tree.node(*c).map(Node::kind) == Some(WHEEL))
    })
}

/// The rim of a wheel where the scene has it, and how far down its spring lets it go: to the short
/// line at rest, to the long one at most.
pub fn lines(tree: &SceneTree, h: Handle<Node>) -> Vec<(Vec3, Vec3)> {
    const STEPS: u8 = 32;
    let read = |key, or| orbe_collision::number(tree, h, key).unwrap_or(or);
    let radius = read("wheel_radius", 0.5).max(0.01);
    let rest = read("wheel_rest_length", 0.15).max(0.0);
    let travel = read("suspension_travel", 0.2).max(0.0);
    let turn = Quat::from_axis_angle(Vec3::Y, read("steering", 0.0)).unwrap_or(Quat::IDENTITY);
    let world = world_transform(tree, h);
    let rim = |i: u8, aside: f32| {
        let (s, c) = (f32::from(i) / f32::from(STEPS) * TAU).sin_cos();
        turn.rotate(Vec3::new(aside, c * radius, s * radius))
    };
    let half = radius * 0.25;
    let mut all = Vec::new();
    for aside in [-half, half] {
        all.extend((0..STEPS).map(|i| (rim(i, aside), rim(i + 1, aside))));
    }
    all.extend((0..STEPS).step_by(8).map(|i| (rim(i, -half), rim(i, half))));
    let tick = turn.rotate(Vec3::X) * (radius * 0.1);
    let (still, low) = (-Vec3::Y * rest, -Vec3::Y * (rest + travel));
    all.push((Vec3::ZERO, low));
    all.push((still - tick, still + tick));
    all.push((low - tick * 2.0, low + tick * 2.0));
    let at = |p: Vec3| world.transform_point(p);
    let placed = all.into_iter().map(|(a, b)| (at(a), at(b)));
    placed
        .filter(|(a, b)| a.is_finite() && b.is_finite())
        .collect()
}

/// The least and the most of the shapes of `body`, in its own space.
fn extent(tree: &SceneTree, body: Handle<Node>) -> Option<(Vec3, Vec3)> {
    let back = world_transform(tree, body).inverse()?;
    let mut found: Option<(Vec3, Vec3)> = None;
    for shape in sources(tree, body) {
        let by = back * world_transform(tree, shape);
        for (a, b) in figure(tree, shape).lines() {
            for p in [by.transform_point(a), by.transform_point(b)] {
                if !p.is_finite() {
                    continue;
                }
                let (low, high) = found.unwrap_or((p, p));
                found = Some((
                    Vec3::new(low.x.min(p.x), low.y.min(p.y), low.z.min(p.z)),
                    Vec3::new(high.x.max(p.x), high.y.max(p.y), high.z.max(p.z)),
                ));
            }
        }
    }
    found.filter(|(low, high)| (*high - *low).length() > 1.0e-3)
}

/// Four wheels, with a tyre and a spoke to see them turn, for the body `body`: those ahead (+Z)
/// steer and those behind drive. They are the children of the root of what is given back.
pub fn wheels(tree: &SceneTree, body: Handle<Node>) -> Result<SceneTree, SceneError> {
    let half = Vec3::new(0.5, 0.5, 0.5);
    let (low, high) = extent(tree, body).unwrap_or((-half, half));
    let size = high - low;
    let radius = (size.z * 0.18).min(size.y * 0.6).max(0.05);
    let wide = radius * 0.6;
    let rest = radius * 0.4;
    let mass = f64::from(orbe_collision::number(tree, body, "mass").unwrap_or(1.0));
    let mut set = SceneTree::new("Wheels", "Node3D")?;
    let root = set.root();
    let float = |v: f32| Variant::Float((f64::from(v) * 1000.0).round() / 1000.0);
    let grey = |v: f32| Variant::Color(Color::new(v, v, v, 1.0));
    // The front of a vehicle is its +Z, which leaves +X on its left.
    for (name, left, ahead) in [
        ("FrontLeft", true, true),
        ("FrontRight", false, true),
        ("BackLeft", true, false),
        ("BackRight", false, false),
    ] {
        let x = if left {
            high.x + wide * 0.5
        } else {
            low.x - wide * 0.5
        };
        let z = if ahead {
            high.z - radius * 1.1
        } else {
            low.z + radius * 1.1
        };
        let wheel = set.add_child(root, name, WHEEL)?;
        for (key, value) in [
            ("position", Variant::Vec3(Vec3::new(x, low.y + rest, z))),
            ("wheel_radius", float(radius)),
            ("wheel_rest_length", float(rest)),
            ("suspension_travel", float(rest * 0.9)),
            ("suspension_stiffness", Variant::Float(40.0)),
            ("damping_compression", Variant::Float(4.0)),
            ("damping_relaxation", Variant::Float(5.0)),
            (
                "suspension_max_force",
                Variant::Float((mass * 60.0).max(6000.0)),
            ),
            ("wheel_friction_slip", Variant::Float(2.0)),
            ("use_as_traction", Variant::Bool(!ahead)),
            ("use_as_steering", Variant::Bool(ahead)),
            ("skid_marks", Variant::Bool(true)),
            ("tread_width", float(wide)),
        ] {
            set.set_property(wheel, key, value)?;
        }
        let tyre = set.add_child(wheel, "Tyre", "MeshInstance3D")?;
        for (key, value) in [
            ("mesh", Variant::Str("cylinder".into())),
            ("radius", float(radius)),
            ("height", float(wide)),
            ("rotation", Variant::Vec3(Vec3::new(0.0, 0.0, FRAC_PI_2))),
            ("albedo", grey(0.02)),
        ] {
            set.set_property(tyre, key, value)?;
        }
        let spoke = set.add_child(wheel, "Spoke", "MeshInstance3D")?;
        let across = Vec3::new(wide * 1.06, radius * 1.3, radius * 0.3);
        for (key, value) in [
            ("mesh", Variant::Str("cube".into())),
            ("size", Variant::Vec3(across)),
            ("albedo", grey(0.55)),
        ] {
            set.set_property(spoke, key, value)?;
        }
    }
    Ok(set)
}
