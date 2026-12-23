// SPDX-License-Identifier: MIT
//! Movers that pass each other without touching.

use orbe_math::Vec2;
use orbe_navigation::{safe_velocity, Mover, Wish};

const DT: f32 = 1.0 / 60.0;

fn mover(position: Vec2, velocity: Vec2, priority: f32) -> Mover {
    Mover {
        position,
        velocity,
        radius: 10.0,
        priority,
        layers: 1,
        yields: true,
    }
}

fn wish(velocity: Vec2) -> Wish {
    Wish {
        velocity,
        max_speed: 100.0,
        horizon: 1.0,
        distance: 500.0,
        neighbours: 10,
        mask: 1,
    }
}

/// Two going at each other for 150 steps: how close they got and where they ended.
fn cross(offset: f32, priorities: [f32; 2]) -> (f32, [Vec2; 2]) {
    let mut at = [Vec2::new(0.0, 0.0), Vec2::new(100.0, offset)];
    let want = [Vec2::new(50.0, 0.0), Vec2::new(-50.0, 0.0)];
    let mut speed = [Vec2::ZERO; 2];
    let mut closest = f32::MAX;
    for _ in 0..150 {
        let movers = [
            mover(at[0], speed[0], priorities[0]),
            mover(at[1], speed[1], priorities[1]),
        ];
        let next = [
            safe_velocity(&movers[0], &wish(want[0]), &[movers[1]], DT),
            safe_velocity(&movers[1], &wish(want[1]), &[movers[0]], DT),
        ];
        speed = next;
        at = [at[0] + next[0] * DT, at[1] + next[1] * DT];
        closest = closest.min((at[0] - at[1]).length());
    }
    (closest, at)
}

#[test]
fn two_that_meet_go_round_each_other() {
    for offset in [0.0, 1.0, -4.0] {
        let (closest, end) = cross(offset, [1.0, 1.0]);
        assert!(closest > 19.9, "{offset}: {closest}");
        assert!(end[0].x > 100.0 && end[1].x < 0.0, "{offset}: {end:?}");
    }
}

#[test]
fn the_one_of_higher_priority_does_not_turn() {
    let (closest, end) = cross(1.0, [1.0, 0.5]);
    assert!(closest > 19.9, "{closest}");
    assert!(end[0].y.abs() < 1e-3 && (end[0].x - 125.0).abs() < 0.01);
    assert!(end[1].y.abs() > 15.0, "{end:?}");
}

#[test]
fn what_is_not_in_the_mask_is_ignored_and_what_stands_is_gone_round() {
    let me = mover(Vec2::ZERO, Vec2::new(50.0, 0.0), 1.0);
    let mut post = mover(Vec2::new(40.0, 1.0), Vec2::ZERO, f32::MAX);
    post.yields = false;
    let turned = safe_velocity(&me, &wish(Vec2::new(50.0, 0.0)), &[post], DT);
    assert!(turned.y < -1.0, "{turned:?}");
    post.layers = 2;
    let straight = safe_velocity(&me, &wish(Vec2::new(50.0, 0.0)), &[post], DT);
    assert!((straight - Vec2::new(50.0, 0.0)).length() < 1e-3);
}

#[test]
fn overlapping_and_hostile_movers_stay_finite() {
    let me = mover(Vec2::ZERO, Vec2::ZERO, 1.0);
    let on_top = safe_velocity(&me, &wish(Vec2::ZERO), &[me], DT);
    assert!(on_top.is_finite() && on_top.length() <= 100.001);
    let crowd: Vec<Mover> = (0..40)
        .map(|i| mover(Vec2::new((i % 5) as f32, (i / 5) as f32), Vec2::ZERO, 1.0))
        .collect();
    let out = safe_velocity(&me, &wish(Vec2::new(50.0, 0.0)), &crowd, DT);
    assert!(out.is_finite() && out.length() <= 100.001);
    let mut wild = wish(Vec2::new(f32::NAN, 0.0));
    assert_eq!(safe_velocity(&me, &wild, &crowd, DT), Vec2::ZERO);
    wild = wish(Vec2::new(1.0, 0.0));
    wild.max_speed = f32::INFINITY;
    wild.horizon = f32::NAN;
    assert!(safe_velocity(&me, &wild, &crowd, f32::NAN).is_finite());
}
