// SPDX-License-Identifier: MIT
//! Ways across small maps, with the points the C++ editor gives for the same ones.
#![allow(clippy::unwrap_used)]

use orbe_math::Vec3;
use orbe_navigation::{length, Agent, Area, Event, Goal, Link, Map, Margins, Shape};

const MARGINS: Margins = Margins {
    edges: 0.25,
    links: 1.0,
};

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

fn area(corners: &[[f32; 3]], polygons: &[&[usize]], at: Vec3) -> Area {
    Area {
        vertices: corners.iter().map(|c| v(c[0], c[1], c[2]) + at).collect(),
        polygons: polygons.iter().map(|p| p.to_vec()).collect(),
        ..Area::default()
    }
}

/// A corridor that goes along x and then along z.
fn bend() -> Area {
    area(
        &[
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [4.0, 0.0, 2.0],
            [0.0, 0.0, 2.0],
            [6.0, 0.0, 0.0],
            [6.0, 0.0, 2.0],
            [6.0, 0.0, 8.0],
            [4.0, 0.0, 8.0],
        ],
        &[&[0, 1, 2, 3], &[1, 4, 5, 2], &[2, 5, 6, 7]],
        Vec3::ZERO,
    )
}

fn square(side: f32, at: Vec3) -> Area {
    let s = side;
    area(
        &[[0.0, 0.0, 0.0], [s, 0.0, 0.0], [s, 0.0, s], [0.0, 0.0, s]],
        &[&[0, 1, 2, 3]],
        at,
    )
}

/// The bend, a ramp from its end to a floor three units higher, a floor nothing leads to and one
/// that a gap of a tenth keeps from the start of the bend.
fn world() -> Map {
    let ramp = area(
        &[
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 3.0, 4.0],
            [0.0, 3.0, 4.0],
            [-6.0, 3.0, 4.0],
            [-6.0, 3.0, 8.0],
            [0.0, 3.0, 8.0],
            [2.0, 3.0, 8.0],
        ],
        &[&[0, 1, 2, 3], &[3, 2, 7, 6], &[4, 3, 6, 5]],
        v(4.0, 0.0, 8.0),
    );
    let near = area(
        &[
            [-3.1, 0.0, 2.0],
            [-3.1, 0.0, 0.0],
            [-0.1, 0.0, 0.0],
            [-0.1, 0.0, 2.0],
        ],
        &[&[0, 1, 2, 3]],
        Vec3::ZERO,
    );
    let far = square(2.0, v(20.0, 0.0, 0.0));
    Map::new(&[bend(), ramp, far, near], &[], MARGINS)
}

#[track_caller]
fn same(way: &[Vec3], wanted: &[[f32; 3]]) {
    let near = way.len() == wanted.len()
        && way
            .iter()
            .zip(wanted)
            .all(|(p, w)| (*p - v(w[0], w[1], w[2])).length() < 2e-3);
    assert!(near, "{way:?}\nwanted {wanted:?}");
}

#[test]
fn a_way_is_tight_and_follows_the_ground() {
    let map = world();
    let way = |a, b| map.way(a, b, 1, Shape::Corners);
    same(
        &way(v(1.0, 0.0, 1.0), v(5.0, 0.0, 7.0)),
        &[[1.0, 0.0, 1.0], [4.0, 0.0, 2.0], [5.0, 0.0, 7.0]],
    );
    // Up the ramp and round the corner at its top.
    same(
        &way(v(1.0, 0.0, 1.0), v(0.0, 3.0, 15.0)),
        &[
            [1.0, 0.0, 1.0],
            [4.0, 0.0, 2.0],
            [4.0, 0.0, 8.0],
            [4.0, 3.0, 12.0],
            [0.0, 3.0, 15.0],
        ],
    );
    // Straight from above, with a point where the ramp starts and one where it ends.
    same(
        &way(v(5.0, 0.0, 7.0), v(4.5, 3.0, 13.0)),
        &[
            [5.0, 0.0, 7.0],
            [4.9167, 0.0, 8.0],
            [4.5833, 3.0, 12.0],
            [4.5, 3.0, 13.0],
        ],
    );
    // Over the gap between two areas, by its middle.
    let over = way(v(-2.0, 0.0, 1.0), v(5.0, 0.0, 5.0));
    same(&over, &[[-2.0, 0.0, 1.0], [4.0, 0.0, 2.0], [5.0, 0.0, 5.0]]);
    assert!((length(&over) - (37.0f32.sqrt() + 10.0f32.sqrt())).abs() < 1e-3);
}

#[test]
fn both_ends_are_moved_onto_the_ground() {
    let map = world();
    let way = |a, b| map.way(a, b, 1, Shape::Corners);
    same(
        &way(v(1.0, 2.0, 1.0), v(2.0, 0.0, 6.0)),
        &[[1.0, 0.0, 1.0], [4.0, 0.0, 2.0], [4.0, 0.0, 6.0]],
    );
    // Nothing leads to the far floor: the way ends as near to it as it can.
    same(
        &way(v(1.0, 0.0, 1.0), v(21.0, 0.0, 1.0)),
        &[[1.0, 0.0, 1.0], [6.0, 0.0, 1.0]],
    );
    for (from, to) in [
        ([1.0, 5.0, 1.0], [1.0, 0.0, 1.0]),
        ([10.0, 0.0, 10.0], [6.0, 0.96, 9.28]),
        ([2.0, 1.0, 7.0], [4.0, 0.0, 7.0]),
        ([5.0, 1.0, 10.0], [5.0, 1.32, 9.76]),
    ] {
        let p = map.closest(v(from[0], from[1], from[2]), 1).unwrap();
        same(&[p], &[to]);
    }
}

#[test]
fn a_way_can_go_through_the_middles() {
    let map = world();
    same(
        &map.way(v(1.0, 0.0, 1.0), v(4.5, 3.0, 13.0), 1, Shape::Middles),
        &[
            [1.0, 0.0, 1.0],
            [4.0, 0.0, 1.0],
            [5.0, 0.0, 2.0],
            [5.0, 0.0, 8.0],
            [5.0, 3.0, 12.0],
            [4.5, 3.0, 13.0],
        ],
    );
}

#[test]
fn two_areas_that_touch_at_a_point_are_not_joined() {
    let map = Map::new(
        &[square(2.0, Vec3::ZERO), square(2.0, v(2.0, 0.0, 2.0))],
        &[],
        MARGINS,
    );
    same(
        &map.way(v(1.0, 0.0, 1.0), v(3.0, 0.0, 3.0), 1, Shape::Corners),
        &[[1.0, 0.0, 1.0], [2.0, 0.0, 2.0]],
    );
}

#[test]
fn layers_and_costs_choose_the_way() {
    // Two ways round a hole: straight over the middle one, or round by the long one.
    let strip = |z: f32, cost: f32, layers: u32| Area {
        travel_cost: cost,
        layers,
        ..area(
            &[
                [2.0, 0.0, z],
                [8.0, 0.0, z],
                [8.0, 0.0, z + 1.0],
                [2.0, 0.0, z + 1.0],
            ],
            &[&[0, 1, 2, 3]],
            Vec3::ZERO,
        )
    };
    let end = |x: f32| {
        area(
            &[
                [x, 0.0, 0.0],
                [x + 2.0, 0.0, 0.0],
                [x + 2.0, 0.0, 6.0],
                [x, 0.0, 6.0],
            ],
            &[&[0, 1, 2, 3]],
            Vec3::ZERO,
        )
    };
    let across = |cost: f32, layers: u32, walker: u32| {
        let map = Map::new(
            &[
                end(0.0),
                strip(0.0, cost, layers),
                strip(5.0, 1.0, 3),
                end(8.0),
            ],
            &[],
            MARGINS,
        );
        let way = map.way(v(1.0, 0.0, 0.5), v(9.0, 0.0, 0.5), walker, Shape::Corners);
        way.iter().any(|p| p.z > 4.0)
    };
    assert!(!across(1.0, 1, 1));
    assert!(across(10.0, 1, 1), "a costly area is gone round");
    assert!(!across(1.0, 2, 3));
    assert!(
        across(1.0, 4, 3),
        "an area of other layers is not walked on"
    );
}

#[test]
fn a_link_is_taken_by_its_ends() {
    let floors = [square(4.0, Vec3::ZERO), square(4.0, v(6.0, 1.0, 0.0))];
    let link = |start, end, both_ways, travel_cost| Link {
        start,
        end,
        both_ways,
        layers: 1,
        enter_cost: 0.0,
        travel_cost,
    };
    let way = |both_ways: bool, cost: f32, a: Vec3, b: Vec3| {
        let links = [
            link(v(4.5, 0.0, 1.0), v(5.5, 1.0, 1.0), both_ways, cost),
            link(v(3.0, 0.0, 3.5), v(7.0, 1.0, 3.5), both_ways, 1.0),
        ];
        Map::new(&floors, &links, MARGINS).way(a, b, 1, Shape::Corners)
    };
    let (here, there) = (v(1.0, 0.0, 1.0), v(9.0, 1.0, 1.0));
    let by_edge = [
        [1.0, 0.0, 1.0],
        [4.0, 0.0, 1.0],
        [6.0, 1.0, 1.0],
        [9.0, 1.0, 1.0],
    ];
    same(&way(true, 1.0, here, there), &by_edge);
    same(
        &way(true, 5.0, here, there),
        &[
            [1.0, 0.0, 1.0],
            [3.0, 0.0, 3.5],
            [7.0, 1.0, 3.5],
            [9.0, 1.0, 1.0],
        ],
    );
    same(
        &way(true, 1.0, v(9.0, 1.0, 3.0), v(1.0, 0.0, 2.0)),
        &[
            [9.0, 1.0, 3.0],
            [7.0, 1.0, 3.5],
            [3.0, 0.0, 3.5],
            [1.0, 0.0, 2.0],
        ],
    );
    // One way only.
    same(&way(false, 1.0, here, there), &by_edge);
    same(
        &way(false, 1.0, v(9.0, 1.0, 3.0), v(1.0, 0.0, 2.0)),
        &[[9.0, 1.0, 3.0], [6.0, 1.0, 2.0]],
    );
    // One that ends too far from anything leads nowhere.
    let lost = link(v(4.5, 0.0, 1.0), v(5.5, 9.0, 1.0), true, 1.0);
    let map = Map::new(&floors, &[lost], MARGINS);
    assert_eq!(map.way(here, there, 1, Shape::Corners).len(), 2);
}

#[test]
fn hostile_areas_do_no_harm() {
    let wild = |polygons: &[&[usize]]| Area {
        travel_cost: f32::NAN,
        enter_cost: -4.0,
        ..area(
            &[
                [0.0, 0.0, 0.0],
                [f32::NAN, 0.0, 0.0],
                [1.0, 0.0, 1.0],
                [0.0, 0.0, 1.0],
            ],
            polygons,
            Vec3::ZERO,
        )
    };
    let map = Map::new(&[wild(&[&[0, 1, 2], &[0, 9, 3], &[0], &[]])], &[], MARGINS);
    assert!(map.is_empty());
    assert!(map.way(Vec3::ZERO, Vec3::ONE, 1, Shape::Corners).is_empty());
    // The same corner over and over, and a polygon that shares its edge with itself.
    let map = Map::new(
        &[wild(&[&[0, 0, 0], &[0, 2, 0, 2], &[0, 2, 3]])],
        &[],
        Margins {
            edges: f32::NAN,
            links: f32::INFINITY,
        },
    );
    assert!(!map.way(Vec3::ZERO, Vec3::ONE, 1, Shape::Corners).is_empty());
    assert!(map
        .way(v(f32::NAN, 0.0, 0.0), Vec3::ONE, 1, Shape::Corners)
        .is_empty());
}

fn goal(target: Vec3) -> Goal {
    Goal {
        target,
        near_point: 1.0,
        near_target: 1.0,
        astray: 5.0,
        lift: 0.0,
        layers: 1,
        shape: Shape::Corners,
    }
}

/// Walks half a unit a step towards the next point, and says at which steps what happened.
fn walk(
    goal: Goal,
    steps: usize,
    mut other: impl FnMut(usize, &mut Vec3, &mut Goal),
) -> Vec<(usize, Event)> {
    let map = Map::new(&[bend()], &[], MARGINS);
    let (mut agent, mut at, mut goal) = (Agent::default(), v(1.0, 0.0, 1.0), goal);
    let mut said = Vec::new();
    for i in 0..steps {
        other(i, &mut at, &mut goal);
        said.extend(agent.step(&map, 1, at, goal).into_iter().map(|e| (i, e)));
        if let Some(to) = agent.next().filter(|_| !agent.is_finished()) {
            let way = to - at;
            at = at + way * (0.5 / way.length()).min(1.0);
        }
    }
    said
}

#[test]
fn an_agent_says_what_happens_when_the_cpp_editor_does() {
    use Event::{Changed, Finished, Passed, Reached};
    let (start, corner, end) = (v(1.0, 0.0, 1.0), v(4.0, 0.0, 2.0), v(5.0, 0.0, 7.0));
    let still = |_: usize, _: &mut Vec3, _: &mut Goal| {};
    assert_eq!(
        walk(goal(end), 26, still),
        [
            (0, Changed),
            (0, Passed(start)),
            (5, Passed(corner)),
            (14, Passed(end)),
            (14, Reached),
            (14, Finished)
        ]
    );
    let close = Goal {
        near_point: 0.3,
        near_target: 0.3,
        ..goal(end)
    };
    assert_eq!(
        walk(close, 26, still)[2..],
        [
            (6, Passed(corner)),
            (16, Passed(end)),
            (16, Reached),
            (16, Finished)
        ]
    );
    // The way is lower than the agent, and the target is not.
    let high = Goal {
        lift: 0.5,
        ..goal(end)
    };
    assert_eq!(
        walk(high, 26, still)[2..],
        [
            (5, Passed(corner)),
            (14, Passed(end)),
            (15, Reached),
            (15, Finished)
        ]
    );
    // A target that cannot be reached is never reached, but the way does end.
    let edge = v(6.0, 0.0, 5.0);
    assert_eq!(
        walk(goal(v(20.0, 0.0, 5.0)), 26, still)[2..],
        [(5, Passed(corner)), (12, Passed(edge)), (12, Finished)]
    );
}

#[test]
fn an_agent_looks_for_another_way_when_it_has_to() {
    use Event::{Changed, Finished, Passed, Reached};
    let end = v(5.0, 0.0, 7.0);
    // Pushed far off its way.
    let pushed = v(5.5, 0.0, 7.5);
    let said = walk(goal(end), 26, |i, at, _| {
        if i == 5 {
            *at = pushed;
        }
    });
    assert_eq!(
        said[2..],
        [
            (5, Changed),
            (5, Passed(pushed)),
            (5, Passed(end)),
            (5, Reached),
            (5, Finished)
        ]
    );
    // Sent somewhere else once it was there.
    let said = walk(goal(end), 26, |i, _, goal| {
        if i == 22 {
            goal.target = v(0.5, 0.0, 0.5);
        }
    });
    assert!(said.contains(&(22, Changed)), "{said:?}");
    assert_eq!(said.iter().filter(|(_, e)| *e == Finished).count(), 1);
}

#[test]
fn an_agent_put_at_its_target_is_there_whatever_corners_were_left() {
    use Event::{Finished, Reached};
    let end = v(5.0, 0.0, 7.0);
    let far = Goal {
        astray: 100.0,
        ..goal(end)
    };
    let said = walk(far, 6, |i, at, _| {
        if i >= 2 {
            *at = end;
        }
    });
    assert_eq!(said[2..], [(2, Reached), (2, Finished)]);
}
