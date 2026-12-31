// SPDX-License-Identifier: MIT

use super::super::Root;
use super::*;

fn at(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

fn turned(axis: Vec3, by: f32) -> Quat {
    Quat::from_axis_angle(axis, by).unwrap()
}

/// A rig of bones given by name, the one they hang from, and where they are in the world. Each is
/// turned by `inside`, which only its own axes tell.
fn rig(bones: &[(&str, &str, Vec3)], inside: Quat) -> Rig {
    let find = |name: &str| bones.iter().position(|(n, _, _)| *n == name);
    let mut out = Rig::default();
    for (i, (name, up, place)) in bones.iter().enumerate() {
        let up = find(up);
        let from = up.map_or(Vec3::ZERO, |p| bones[p].2);
        out.names.push((*name).to_string());
        out.parent.push(up);
        out.order.push(i);
        let first = up.is_none();
        out.rest.push(Rest {
            translation: if first {
                *place
            } else {
                inside.conjugate().rotate(*place - from)
            },
            rotation: if first { inside } else { Quat::IDENTITY },
            scale: at(1.0, 1.0, 1.0),
            matrix: None,
        });
    }
    out
}

fn channel(rig: &Rig, name: &str, path: Path, keys: &[[f32; 4]]) -> Channel {
    Channel {
        node: rig.node_named(name).unwrap(),
        path,
        between: Between::Linear,
        times: (0..keys.len()).map(|i| i as f32).collect(),
        values: keys.to_vec(),
    }
}

fn keys(turns: &[Quat]) -> Vec<[f32; 4]> {
    turns.iter().map(|q| [q.x, q.y, q.z, q.w]).collect()
}

/// It rests with its arms out, looking along +Z.
fn wide() -> Rig {
    let mut out = rig(
        &[
            ("mixamorig:Hips", "", at(0.0, 1.0, 0.0)),
            ("mixamorig:Spine", "mixamorig:Hips", at(0.0, 1.1, 0.0)),
            ("mixamorig:Spine1", "mixamorig:Spine", at(0.0, 1.25, 0.0)),
            ("mixamorig:Spine2", "mixamorig:Spine1", at(0.0, 1.4, 0.0)),
            ("mixamorig:LeftArm", "mixamorig:Spine2", at(0.2, 1.4, 0.0)),
            (
                "mixamorig:LeftForeArm",
                "mixamorig:LeftArm",
                at(0.5, 1.4, 0.0),
            ),
            (
                "mixamorig:LeftHand",
                "mixamorig:LeftForeArm",
                at(0.8, 1.4, 0.0),
            ),
            ("mixamorig:LeftUpLeg", "mixamorig:Hips", at(0.1, 0.9, 0.0)),
            (
                "mixamorig:LeftLeg",
                "mixamorig:LeftUpLeg",
                at(0.1, 0.5, 0.0),
            ),
            ("mixamorig:LeftFoot", "mixamorig:LeftLeg", at(0.1, 0.0, 0.0)),
            ("mixamorig:RightUpLeg", "mixamorig:Hips", at(-0.1, 0.9, 0.0)),
        ],
        Quat::IDENTITY,
    );
    let still = Quat::IDENTITY;
    let bend = turned(Vec3::Y, -1.2);
    let kick = turned(Vec3::X, -0.8);
    let channels = vec![
        channel(
            &out,
            "mixamorig:LeftForeArm",
            Path::Rotation,
            &keys(&[still, bend]),
        ),
        channel(
            &out,
            "mixamorig:LeftUpLeg",
            Path::Rotation,
            &keys(&[still, kick]),
        ),
        channel(
            &out,
            "mixamorig:Hips",
            Path::Translation,
            &[[0.0, 1.0, 0.0, 0.0], [0.0, 0.9, 0.6, 0.0]],
        ),
    ];
    out.clips.push(Clip {
        name: "mixamo.com".into(),
        duration: 1.0,
        channels,
        shapes: Vec::new(),
    });
    out
}

/// Twice as tall, with its arms down, looking along -Z, and bones that point elsewhere inside.
fn tall() -> Rig {
    rig(
        &[
            ("root", "", at(0.0, 0.0, 0.0)),
            ("pelvis", "root", at(0.0, 2.0, 0.0)),
            ("spine_01", "pelvis", at(0.0, 2.3, 0.0)),
            ("spine_02", "spine_01", at(0.0, 2.8, 0.0)),
            ("upperarm_l", "spine_02", at(-0.4, 2.8, 0.0)),
            ("upperarm_twist_01_l", "upperarm_l", at(-0.5, 2.6, 0.0)),
            ("lowerarm_l", "upperarm_l", at(-0.7, 2.2, 0.0)),
            ("hand_l", "lowerarm_l", at(-0.9, 1.6, 0.0)),
            ("thigh_l", "pelvis", at(-0.2, 1.8, 0.0)),
            ("calf_l", "thigh_l", at(-0.3, 1.0, 0.0)),
            ("foot_l", "calf_l", at(-0.3, 0.0, 0.0)),
            ("thigh_r", "pelvis", at(0.2, 1.8, 0.0)),
        ],
        turned(at(1.0, 2.0, -0.5), 1.1),
    )
}

fn along(rig: &Rig, clip: &str, time: f32, from: &str, to: &str) -> Vec3 {
    let places = places(&rig.worlds_at(clip, time, false).unwrap());
    let at = |name| places[rig.node_named(name).unwrap()];
    (at(to) - at(from)).normalized().unwrap()
}

#[track_caller]
fn same(a: Vec3, b: Vec3) {
    assert!((a - b).length() < 2e-3, "{a:?} {b:?}");
}

#[test]
fn bones_are_known_by_the_names_of_many_programs() {
    use Side::{Left, Right};
    for (role, names) in [
        (
            Role::Hips,
            &["mixamorig:Hips", "pelvis", "Bip01 Pelvis", "J_Bip_C_Hips"][..],
        ),
        (
            Role::Thigh(Left),
            &[
                "mixamorig:LeftUpLeg",
                "thigh_l",
                "DEF-thigh.L",
                "Bip01 L Thigh",
                "leftUpperLeg",
            ],
        ),
        (
            Role::Shin(Right),
            &["RightLeg", "calf_r", "shin.R", "rightLowerLeg", "R_Knee"],
        ),
        (
            Role::UpperArm(Left),
            &["LeftArm", "upper_arm.L", "upperarm_l", "J_Bip_L_UpperArm"],
        ),
        (
            Role::LowerArm(Right),
            &["mixamorigRightForeArm", "lowerarm_r", "forearm.R"],
        ),
        (
            Role::Spine,
            &["Spine2", "spine.003", "UpperChest", "spine_02"],
        ),
        (
            Role::Finger(Left, 1),
            &["LeftHandIndex1", "index_01_l", "f_index.01.L"],
        ),
        (
            Role::Finger(Right, 4),
            &["RightHandPinky3", "rightLittleDistal"],
        ),
        (Role::Toe(Left), &["LeftToeBase", "ball_l", "toe.L"]),
    ] {
        for name in names {
            assert_eq!(self::role(name), Some(role), "{name}");
        }
    }
    for name in [
        "upperarm_twist_01_l",
        "LeftToe_End",
        "ik_foot_l",
        "Cube",
        "",
        "Tail",
    ] {
        assert_eq!(self::role(name), None, "{name}");
    }
}

#[test]
fn an_animation_is_done_by_a_body_of_another_size_and_rest() {
    let (mut own, other) = (tall(), wide());
    let did = own.borrow(&other, "walk");
    assert_eq!(did.clips, 1);
    // All but the root and the twist, which the other has none of.
    assert_eq!(did.bones, 10);
    // Alone in its file it is called as the file.
    let clip = own.clip("walk").unwrap();
    assert_eq!(clip.duration, 1.0);
    let behind = |v: Vec3| at(-v.x, v.y, -v.z);
    let limbs = [
        (("upperarm_l", "lowerarm_l"), ("LeftArm", "LeftForeArm")),
        (("lowerarm_l", "hand_l"), ("LeftForeArm", "LeftHand")),
        (("thigh_l", "calf_l"), ("LeftUpLeg", "LeftLeg")),
        (("calf_l", "foot_l"), ("LeftLeg", "LeftFoot")),
    ];
    for time in [0.0, 0.5, 1.0] {
        for ((a, b), (c, d)) in limbs {
            let name = |n| format!("mixamorig:{n}");
            let there = along(&other, "mixamo.com", time, &name(c), &name(d));
            // Moved by it or not: the arm that is still is held out as the other's.
            same(along(&own, "walk", time, a, b), behind(there));
        }
    }
    // The hips go twice as far, the other way.
    let hips = |time| {
        let worlds = own.worlds_at("walk", time, false).unwrap();
        places(&worlds)[own.node_named("pelvis").unwrap()]
    };
    same(hips(0.0), at(0.0, 2.0, 0.0));
    same(hips(1.0), at(0.0, 1.8, -1.2));
    let root = Root {
        name: "pelvis",
        turns: false,
    };
    let went = own.carried("walk", &root, 1.0).unwrap();
    same(went.transform_point(Vec3::ZERO), at(0.0, 0.0, -1.2));
}

#[test]
fn an_arm_with_no_hand_lies_as_far_as_it_is_known() {
    let (own, mut other) = (wide(), tall());
    let hand = other.node_named("hand_l").unwrap();
    other.names[hand] = "tip".into();
    let still = keys(&[Quat::IDENTITY, turned(Vec3::X, 0.5)]);
    let channels = ["upperarm_l", "lowerarm_l"];
    let channels = channels.map(|name| channel(&other, name, Path::Rotation, &still));
    other.clips.push(Clip {
        name: "bend".into(),
        duration: 1.0,
        channels: channels.to_vec(),
        shapes: Vec::new(),
    });
    let mut own = own;
    assert_eq!(own.borrow(&other, "bend").clips, 1);
    let bone = |n| format!("mixamorig:{n}");
    let (arm, fore, hand) = (bone("LeftArm"), bone("LeftForeArm"), bone("LeftHand"));
    // At its start both rest: the arm hangs as the other's does, and the forearm goes on with it.
    let upper = along(&own, "bend", 0.0, &arm, &fore);
    same(upper, along(&own, "bend", 0.0, &fore, &hand));
    let there = along(&other, "bend", 0.0, "upperarm_l", "lowerarm_l");
    same(upper, at(-there.x, there.y, -there.z));
}

#[test]
fn the_same_skeleton_takes_the_very_same_keys() {
    let other = wide();
    let mut own = wide();
    let was = own.clips[0].clone();
    assert_eq!(own.borrow(&other, "walk").clips, 1);
    assert_eq!(own.clips[1].channels, was.channels);
    // A name that is taken gets that of the file, and one more a number.
    let two = Rig {
        clips: vec![
            was.clone(),
            Clip {
                name: "run".into(),
                ..was
            },
        ],
        ..other
    };
    assert_eq!(own.borrow(&two, "more").clips, 2);
    assert_eq!(own.borrow(&two, "more").clips, 2);
    let names: Vec<&str> = own.clips.iter().map(|c| c.name.as_str()).collect();
    let all = [
        "mixamo.com",
        "walk",
        "more mixamo.com",
        "run",
        "more mixamo.com 2",
        "more run",
    ];
    assert_eq!(names, all);
}

#[test]
fn what_is_no_body_is_matched_by_name_and_what_is_not_alike_takes_nothing() {
    let crane = |first: &str, length: f32| {
        rig(
            &[
                (first, "", at(0.0, 0.0, 0.0)),
                ("Boom", first, at(0.0, length, 0.0)),
                ("Hook", "Boom", at(length, length, 0.0)),
            ],
            Quat::IDENTITY,
        )
    };
    let mut other = crane("Tower", 1.0);
    let swing = channel(
        &other,
        "Boom",
        Path::Rotation,
        &keys(&[Quat::IDENTITY, turned(Vec3::Y, 1.0)]),
    );
    other.clips.push(Clip {
        name: "swing".into(),
        duration: 1.0,
        channels: vec![swing],
        shapes: Vec::new(),
    });
    let mut own = crane("Base", 3.0);
    let did = own.borrow(&other, "crane");
    assert_eq!((did.clips, did.bones), (1, 2));
    let there = along(&other, "swing", 0.7, "Boom", "Hook");
    same(along(&own, "crane", 0.7, "Boom", "Hook"), there);
    let mut body = tall();
    let did = body.borrow(&other, "crane");
    assert_eq!((did.clips, did.bones), (0, 0));
    assert_eq!(Rig::default().borrow(&other, "crane"), Borrowed::default());
    assert_eq!(body.borrow(&Rig::default(), "none"), Borrowed::default());
}

#[test]
fn a_body_says_which_way_it_faces_and_what_it_stands_on() {
    let ahead = |v: Vec3, z: f32| (v - Vec3::new(0.0, 0.0, z)).length() < 1e-4;
    assert!(ahead(wide().front(), 1.0) && ahead(tall().front(), -1.0));
    let legs = |rig: &Rig| rig.feet().iter().map(|f| f.to_string()).collect::<Vec<_>>();
    assert_eq!(legs(&tall()), ["foot_l"]);
    assert!(legs(&Rig::default()).is_empty());
}
