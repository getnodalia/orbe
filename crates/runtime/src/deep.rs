// SPDX-License-Identifier: MIT
//! The 3D side of the game's physics: how nodes in space are put in `orbe-physics3d`.

use crate::bodies::{bits, STEP};
use crate::space::{readers, shared, Found, Motion, Space, Walked};
use orbe_collision::space::{fingerprint, pieces, put, vector, world_transform, Pose};
use orbe_collision::{digest, flag, number};
use orbe_core::{Handle, Variant};
use orbe_math::{Quat, Vec3};
use orbe_physics3d::{
    Axis, BodyDef, BodyId, BodyKind, JointDef, JointId, Motor, Spring, Travel, Volume, World,
};
use orbe_scene::{Node, SceneTree};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
use std::hash::DefaultHasher;

const GRAVITY: Vec3 = Vec3 {
    x: 0.0,
    y: -9.8,
    z: 0.0,
};
const AXES: [&str; 3] = ["x", "y", "z"];

readers!(orbe_physics3d, Vec3, Vec3::Y);

/// Every way of saying a turn is as near as any other.
fn nearest(turn: Quat, _near: Quat) -> Quat {
    turn
}

fn definition(tree: &SceneTree, h: Handle<Node>, kind: BodyKind, at: Pose) -> BodyDef {
    let mut def = BodyDef::new(kind, pieces(tree, h), at.position);
    def.rotation = at.rotation;
    let still = flag(tree, h, "lock_rotation", false);
    let locked = |way: &str| AXES.map(|a| flag(tree, h, &format!("axis_lock_{way}_{a}"), false));
    def.locks.linear = locked("linear");
    def.locks.angular = locked("angular").map(|l| l || still);
    if number(tree, h, "center_of_mass_mode") == Some(1.0) {
        def.middle = vector(tree, h, "center_of_mass");
    }
    def
}

/// From the lower to the upper end; no limit when they are the wrong way round.
fn between(lower: f32, upper: f32) -> Travel {
    if lower <= upper {
        Travel::Between(lower, upper)
    } else {
        Travel::Free
    }
}

/// The three axes of one kind of a joint that has them all.
fn generic_axes(tree: &SceneTree, h: Handle<Node>, way: &str, unit: &str) -> [Axis; 3] {
    AXES.map(|a| {
        let get = |what: &str, key: &str, default: f32| {
            number(tree, h, &format!("{way}_{what}_{a}/{key}")).unwrap_or(default)
        };
        let on = |what: &str, default| flag(tree, h, &format!("{way}_{what}_{a}/enabled"), default);
        Axis {
            travel: if on("limit", true) {
                between(
                    get("limit", &format!("lower_{unit}"), 0.0),
                    get("limit", &format!("upper_{unit}"), 0.0),
                )
            } else {
                Travel::Free
            },
            motor: on("motor", false).then(|| Motor {
                speed: get("motor", "target_velocity", 0.0),
                strength: get(
                    "motor",
                    "force_limit",
                    if way == "linear" { 0.0 } else { 300.0 },
                ),
            }),
            spring: on("spring", false).then(|| Spring {
                rest: get("spring", "equilibrium_point", 0.0),
                stiffness: get("spring", "stiffness", 0.01),
                damping: get("spring", "damping", 0.01),
            }),
        }
    })
}

/// What a joint node lets its bodies do, along its axes and around them, and how wide they swing.
fn freedom(tree: &SceneTree, h: Handle<Node>) -> Option<([Axis; 3], [Axis; 3], Option<f32>)> {
    let set = |key: &str, default: f32| number(tree, h, key).unwrap_or(default);
    let held = [Axis::default(); 3];
    let along = |travel| Axis {
        travel,
        ..Axis::FREE
    };
    Some(match tree.node(h)?.kind() {
        "PinJoint3D" => (held, [Axis::FREE; 3], None),
        "HingeJoint3D" => {
            let turn = Axis {
                travel: if flag(tree, h, "angular_limit/enable", false) {
                    between(
                        set("angular_limit/lower", -FRAC_PI_2),
                        set("angular_limit/upper", FRAC_PI_2),
                    )
                } else {
                    Travel::Free
                },
                motor: flag(tree, h, "motor/enable", false).then(|| Motor {
                    speed: set("motor/target_velocity", 1.0),
                    strength: set("motor/max_impulse", 1.0) / STEP as f32,
                }),
                spring: None,
            };
            (held, [Axis::default(), Axis::default(), turn], None)
        }
        "SliderJoint3D" => {
            let slide = along(between(
                set("linear_limit/lower_distance", -1.0),
                set("linear_limit/upper_distance", 1.0),
            ));
            let turn = along(between(
                set("angular_limit/lower_angle", 0.0),
                set("angular_limit/upper_angle", 0.0),
            ));
            let rest = Axis::default();
            ([slide, rest, rest], [turn, rest, rest], None)
        }
        "ConeTwistJoint3D" => {
            let twist = set("twist_span", PI);
            let turn = along(between(-twist, twist));
            let swing = set("swing_span", FRAC_PI_4);
            (held, [turn, Axis::FREE, Axis::FREE], Some(swing))
        }
        "Generic6DOFJoint3D" => (
            generic_axes(tree, h, "linear", "distance"),
            generic_axes(tree, h, "angular", "angle"),
            None,
        ),
        _ => return None,
    })
}

impl Space for World {
    shared!(orbe_physics3d, Vec3, rotation);

    type Spin = Vec3;
    type Pose = Pose;
    type Region = Volume;
    type Extra = ();

    const ENDING: &'static str = "3D";
    const MADE_FROM: &'static [&'static str] = &[
        "mass",
        "density",
        "center_of_mass",
        "center_of_mass_mode",
        "lock_rotation",
        "axis_lock_linear_x",
        "axis_lock_linear_y",
        "axis_lock_linear_z",
        "axis_lock_angular_x",
        "axis_lock_angular_y",
        "axis_lock_angular_z",
    ];

    fn spin(tree: &SceneTree, h: Handle<Node>, key: &str) -> Vec3 {
        vector(tree, h, key).unwrap_or(Vec3::ZERO)
    }

    fn spin_value(spin: Vec3) -> Variant {
        Variant::Vec3(spin)
    }

    fn point(tree: &SceneTree, h: Handle<Node>, local: Self::Vector) -> Self::Vector {
        world_transform(tree, h).transform_point(local)
    }

    fn pose(tree: &SceneTree, h: Handle<Node>) -> Option<Pose> {
        Pose::of(tree, h)
    }

    fn is_joint(kind: &str) -> bool {
        matches!(
            kind,
            "PinJoint3D"
                | "HingeJoint3D"
                | "SliderJoint3D"
                | "ConeTwistJoint3D"
                | "Generic6DOFJoint3D"
        )
    }

    fn joint_print(tree: &SceneTree, h: Handle<Node>, hasher: &mut DefaultHasher) {
        for key in [
            "exclude_nodes_from_collision",
            "angular_limit/enable",
            "angular_limit/lower",
            "angular_limit/upper",
            "linear_limit/lower_distance",
            "linear_limit/upper_distance",
            "angular_limit/lower_angle",
            "angular_limit/upper_angle",
            "swing_span",
            "twist_span",
        ] {
            digest(tree.property(h, key), hasher);
        }
        for a in AXES {
            for key in [
                "linear_limit_@/enabled",
                "linear_limit_@/lower_distance",
                "linear_limit_@/upper_distance",
                "angular_limit_@/enabled",
                "angular_limit_@/lower_angle",
                "angular_limit_@/upper_angle",
                "linear_spring_@/enabled",
                "linear_spring_@/stiffness",
                "linear_spring_@/damping",
                "linear_spring_@/equilibrium_point",
                "angular_spring_@/enabled",
                "angular_spring_@/stiffness",
                "angular_spring_@/damping",
                "angular_spring_@/equilibrium_point",
            ] {
                digest(tree.property(h, &key.replace('@', a)), hasher);
            }
        }
    }

    fn tie(
        &mut self,
        tree: &SceneTree,
        h: Handle<Node>,
        a: Option<BodyId>,
        b: Option<BodyId>,
    ) -> Result<JointId, String> {
        let (linear, angular, cone) = freedom(tree, h).ok_or("it is not a joint")?;
        let at = Pose::of(tree, h).ok_or("its place in the scene is not a place")?;
        self.add_joint(JointDef {
            turn: at.rotation,
            linear,
            angular,
            cone,
            collide: !flag(tree, h, "exclude_nodes_from_collision", true),
            ..JointDef::weld(a, b, at.position)
        })
        .map_err(|e| e.to_string())
    }

    fn drive_joint(&mut self, joint: JointId, tree: &SceneTree, h: Handle<Node>) {
        if let Some((linear, angular, _)) = freedom(tree, h) {
            for (i, axis) in linear.iter().chain(&angular).enumerate() {
                self.drive(joint, i, axis.motor);
            }
        }
    }

    fn region(tree: &SceneTree, h: Handle<Node>) -> Option<Volume> {
        let at = Pose::of(tree, h)?;
        Volume::new(pieces(tree, h), at.position, at.rotation)
    }

    fn overlap(a: &Volume, b: &Volume) -> bool {
        a.overlaps(b)
    }

    fn look(
        &self,
        tree: &SceneTree,
        h: Handle<Node>,
        shape: bool,
        mask: u32,
        skip: &[BodyId],
    ) -> Option<Found<Self>> {
        let world = world_transform(tree, h);
        let target = vector(tree, h, "target_position").unwrap_or(-Vec3::Y);
        let from = world.transform_point(Vec3::ZERO);
        if !shape {
            if orbe_collision::flag(tree, h, "hit_from_inside", false) {
                if let Some(body) = self.around(from, mask, skip) {
                    return Some(Found {
                        body,
                        fraction: 0.0,
                        point: from,
                        normal: Self::ZERO,
                    });
                }
            }
            return Space::ray(self, from, world.transform_point(target), mask, skip);
        }
        let at = Pose::of(tree, h)?;
        let way = world.transform_vector(target);
        self.cast(&pieces(tree, h), from, at.rotation, way, mask, skip)
            .map(found)
    }
}
