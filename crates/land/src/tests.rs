// SPDX-License-Identifier: MIT
use super::*;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 2e-3
}

#[test]
fn a_terrain_is_written_and_read_back_the_same() {
    for form in Form::ALL {
        let mut land = Land::made(form, 64, 100.0, 30.0, 1.0, 5);
        land.round();
        let text = land.encode();
        assert_eq!(Land::decode(&text), Some(land));
    }
    assert_eq!(Land::flat(64).encode(), "");
    // Most of this one is flat, and takes no room.
    let mut land = Land::flat(512);
    let stroke = Stroke {
        at: Vec3::ZERO,
        radius: 4.0,
        tool: Tool::Raise(2.0),
    };
    assert!(land.brush(&stroke, 512.0));
    assert!(land.encode().len() < 1000, "{}", land.encode().len());
}

#[test]
fn a_large_terrain_takes_a_few_letters_for_each_point() {
    let land = Land::made(Form::Mountains, 256, 256.0, 60.0, 1.0, 1);
    let each = land.encode().len() as f32 / (257.0 * 257.0);
    assert!(each < 4.0, "{each}");
}

#[test]
fn what_is_not_a_terrain_is_not_read() {
    let good = Land::made(Form::Hills, 64, 64.0, 9.0, 1.0, 2).encode();
    let cut = &good[..good.len() / 2];
    for text in [
        "",
        "1",
        "2;64;AA;AA;AA;AA",
        "1;65;AA;AA;AA;AA",
        "1;999999999999;A",
        "1;64;A!;A;A;A",
        "1;64;////////////////;A;A;A",
        "1;64;+/+/+/B;A;A;A",
        cut,
    ] {
        assert_eq!(Land::decode(text), None, "{text:.20}");
    }
    // A run longer than the ground is no more than the ground.
    assert!(Land::decode("1;64;A/////B;A/////B;A/////B;A/////B").is_some());
}

#[test]
fn brushes_shape_only_what_they_reach() {
    let mut land = Land::flat(64);
    let dab = |tool| Stroke {
        at: Vec3::new(8.0, 0.0, -8.0),
        radius: 6.0,
        tool,
    };
    let at = Vec3::new(8.0, 0.0, -8.0);
    assert!(land.brush(&dab(Tool::Raise(3.0)), 64.0));
    assert!(near(land.height(at, 64.0).unwrap(), 3.0));
    assert_eq!(land.height(Vec3::new(15.0, 0.0, -8.0), 64.0), Some(0.0));
    assert_eq!(land.height(Vec3::new(33.0, 0.0, 0.0), 64.0), None);
    let peak = land.height(at, 64.0).unwrap();
    land.brush(&dab(Tool::Smooth(1.0)), 64.0);
    assert!(land.height(at, 64.0).unwrap() < peak);
    for _ in 0..40 {
        land.brush(&dab(Tool::Flatten { to: 5.0, by: 0.5 }), 64.0);
    }
    assert!(near(land.height(at, 64.0).unwrap(), 5.0));
    // Nothing that is not a number gets in, nor goes past the end.
    for bad in [f32::NAN, f32::INFINITY, 1e30] {
        land.brush(&dab(Tool::Raise(bad)), 64.0);
        land.brush(&dab(Tool::Flatten { to: bad, by: bad }), 64.0);
        let wild = Stroke {
            at: Vec3::new(bad, 0.0, 0.0),
            radius: bad,
            tool: Tool::Raise(1.0),
        };
        land.brush(&wild, 64.0);
    }
    assert!(land.heights().iter().all(|h| h.abs() <= TALLEST));
}

#[test]
fn a_layer_covers_the_others_little_by_little() {
    let mut land = Land::flat(64);
    let dab = |layer, by| Stroke {
        at: Vec3::ZERO,
        radius: 5.0,
        tool: Tool::Paint { layer, by },
    };
    assert_eq!(land.layer(Vec3::ZERO, 64.0), Some(0));
    for _ in 0..30 {
        land.brush(&dab(2, 0.2), 64.0);
    }
    assert_eq!(land.layer(Vec3::ZERO, 64.0), Some(2));
    land.brush(&dab(3, 1.0), 64.0);
    assert_eq!(land.layer(Vec3::ZERO, 64.0), Some(3));
    land.brush(&dab(0, 1.0), 64.0);
    assert_eq!(land.layer(Vec3::ZERO, 64.0), Some(0));
    assert_eq!(land.layer(Vec3::new(20.0, 0.0, 0.0), 64.0), Some(0));
    for l in land.layers() {
        assert!(l.iter().map(|v| u32::from(*v)).sum::<u32>() <= 258, "{l:?}");
    }
}

#[test]
fn landscapes_are_as_tall_as_asked_and_always_the_same() {
    for form in Form::ALL {
        let land = Land::made(form, 128, 128.0, 40.0, 1.0, 9);
        let (low, high) = land.reach();
        assert!(high > 15.0 && high < 55.0, "{form:?} {low} {high}");
        assert_eq!(land, Land::made(form, 128, 128.0, 40.0, 1.0, 9));
        assert_ne!(land, Land::made(form, 128, 128.0, 40.0, 1.0, 10));
        if form == Form::Island {
            // The sea goes all around it.
            let edge = (0..=128).flat_map(|i| [(i, 0), (i, 128), (0, i), (128, i)]);
            assert!(edge.into_iter().all(|(x, z)| land.point(x, z) < 0.0));
        }
    }
}

#[test]
fn rain_moves_ground_and_makes_none() {
    let mut land = Land::made(Form::Mountains, 64, 64.0, 20.0, 1.0, 3);
    let before = land.clone();
    let sum = |l: &Land| l.heights().iter().map(|h| f64::from(*h)).sum::<f64>();
    land.wear(64.0, 8000, 1);
    assert_ne!(land, before);
    let (was, is) = (sum(&before), sum(&land));
    assert!((was - is).abs() / was < 0.1, "{was} {is}");
    let (low, high) = land.reach();
    let (least, most) = before.reach();
    assert!(
        low > least - 4.0 && high < most + 1.0,
        "{low} {high} of {least} {most}"
    );
}

#[test]
fn a_ray_meets_the_ground_from_above() {
    let land = Land::made(Form::Hills, 64, 100.0, 20.0, 1.0, 4);
    let down = Vec3::new(0.3, -1.0, 0.2);
    let from = Vec3::new(-10.0, 60.0, 5.0);
    let hit = land.hit(from, down, 100.0).unwrap();
    assert!(near(hit.y, land.height(hit, 100.0).unwrap()));
    let straight = land
        .hit(Vec3::new(3.0, 90.0, 3.0), -Vec3::Y, 100.0)
        .unwrap();
    assert!(near(straight.y, land.height(straight, 100.0).unwrap()));
    for (from, way) in [
        (from, Vec3::Y),
        (Vec3::new(0.0, -90.0, 0.0), Vec3::Y),
        (Vec3::new(500.0, 60.0, 0.0), -Vec3::Y),
        (Vec3::new(f32::NAN, 60.0, 0.0), -Vec3::Y),
        (from, Vec3::ZERO),
    ] {
        assert_eq!(land.hit(from, way, 100.0), None, "{from:?} {way:?}");
    }
}

#[test]
fn a_node_says_how_large_and_how_fine_it_is() {
    let mut t = SceneTree::new("World", "Node3D").unwrap();
    let root = t.root();
    let h = t.add_child(root, "Ground", KIND).unwrap();
    assert_eq!((side(&t, h), of(&t, h).cells()), (SIDE, DETAIL));
    let land = Land::made(Form::Hills, 128, 128.0, 10.0, 1.0, 1);
    let middle = land.height(Vec3::ZERO, 128.0).unwrap();
    t.set_property(h, LAND, kept(land)).unwrap();
    assert!(near(of(&t, h).height(Vec3::ZERO, 128.0).unwrap(), middle));
    // More cells keep the ground as it was.
    t.set_property(h, "detail", Variant::Int(300)).unwrap();
    let fine = of(&t, h);
    assert_eq!(fine.cells(), 256);
    assert!(near(fine.height(Vec3::ZERO, 128.0).unwrap(), middle));
    for (key, value) in [
        ("side", Variant::Float(f64::NAN)),
        ("detail", Variant::Int(-4)),
        (LAND, Variant::Str("no".into())),
    ] {
        t.set_property(h, key, value).unwrap();
    }
    assert_eq!(side(&t, h), SIDE);
    assert!(of(&t, h).is_bare());
}

#[test]
fn a_picture_becomes_the_ground() {
    // A slope that rises from left to right, with more dots than there are points.
    let (wide, long) = (513, 257);
    let values: Vec<f32> = (0..wide * long)
        .map(|i| (i % wide) as f32 / (wide - 1) as f32)
        .collect();
    let mut land = Land::flat(64);
    land.layers[5] = [9, 0, 0];
    assert!(land.lay(&values, wide, 0.0, 50.0));
    for z in [0, 20, 64] {
        assert!(land.point(0, z) < 0.3 && land.point(64, z) > 49.7);
        assert!((land.point(32, z) - 25.0).abs() < 1e-3);
    }
    // What was painted stays.
    assert_eq!(land.layers()[5], [9, 0, 0]);
    // Fewer dots than points are joined up.
    let mut land = Land::flat(64);
    assert!(land.lay(&[0.0, 1.0, 0.0, 1.0], 2, 0.0, 8.0));
    assert!((land.point(16, 40) - 2.0).abs() < 1e-3);
    assert!(!land.lay(&[], 0, 0.0, 8.0) && !land.lay(&[1.0], 1, 0.0, 8.0));
    assert!(land.lay(&[f32::NAN; 4], 2, 0.0, 8.0) && land.point(3, 3) == 0.0);
}

#[test]
fn a_picture_of_few_greys_leaves_no_terraces() {
    let step = 1.0 / 255.0;
    // A gentle slope: each grey covers about 8 points.
    let values: Vec<f32> = (0..129 * 129)
        .map(|i| ((i % 129) as f32 / 8.0).floor() * step)
        .collect();
    let mut land = Land::flat(128);
    assert!(land.lay(&values, 129, step, 255.0));
    let steepest = (1..128).map(|x| (land.point(x, 60) - land.point(x - 1, 60)).abs());
    let steepest = steepest.fold(0.0, f32::max);
    assert!(steepest < 0.5, "{steepest}");
    for x in 0..=128 {
        let was = (x as f32 / 8.0).floor();
        assert!((land.point(x, 60) - was).abs() <= 0.501);
    }
}
