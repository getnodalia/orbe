// SPDX-License-Identifier: MIT
//! Agents that walk over the regions of a scene.
#![allow(clippy::unwrap_used, clippy::panic)]

use super::*;
use orbe_math::Vec3;

fn v2(x: f32, y: f32) -> Variant {
    Variant::Vec2(Vec2::new(x, y))
}

fn v3(x: f32, y: f32, z: f32) -> Variant {
    Variant::Vec3(Vec3::new(x, y, z))
}

fn mesh(vertices: Vec<Variant>, polygons: &[&[i64]]) -> Variant {
    let polygons = polygons
        .iter()
        .map(|p| Variant::Array(p.iter().map(|i| Variant::Int(*i)).collect()));
    Variant::Dict(
        [
            ("vertices".to_string(), Variant::Array(vertices)),
            ("polygons".to_string(), Variant::Array(polygons.collect())),
        ]
        .into(),
    )
}

fn add(t: &mut SceneTree, of: &str, kind: &str, name: &str, set: &[(&str, Variant)]) {
    let of = t.find(t.root(), of).unwrap_or(t.root());
    let h = t.add_child(of, name, kind).unwrap();
    for (key, value) in set {
        t.set_property(h, key, value.clone()).unwrap();
    }
}

fn set(g: &mut Game, path: &str, key: &str, value: Variant) {
    let t = g.tree_mut();
    let h = t.find(t.root(), path).unwrap();
    t.set_property(h, key, value).unwrap();
}

fn get(g: &Game, path: &str, key: &str) -> Variant {
    let t = g.tree();
    let h = t.find(t.root(), path).unwrap();
    t.property(h, key).unwrap().clone()
}

/// A floor four units deep and wide, a ramp up from it and, two units away over nothing, a ledge
/// turned a quarter round. A link jumps to the ledge.
fn hills() -> SceneTree {
    let mut t = SceneTree::new("World", "Node3D").unwrap();
    let square = |s: f32| {
        vec![
            v3(0.0, 0.0, 0.0),
            v3(s, 0.0, 0.0),
            v3(s, 0.0, s),
            v3(0.0, 0.0, s),
        ]
    };
    let one: &[&[i64]] = &[&[0, 1, 2, 3]];
    let region = "NavigationRegion3D";
    add(
        &mut t,
        "",
        region,
        "Floor",
        &[("navigation_mesh", mesh(square(4.0), one))],
    );
    let ramp = vec![
        v3(0.0, 0.0, 0.0),
        v3(4.0, 2.0, 0.0),
        v3(4.0, 2.0, 4.0),
        v3(0.0, 0.0, 4.0),
    ];
    add(
        &mut t,
        "",
        region,
        "Ramp",
        &[
            ("navigation_mesh", mesh(ramp, one)),
            ("position", v3(4.1, 0.0, 0.0)),
        ],
    );
    add(
        &mut t,
        "",
        region,
        "Ledge",
        &[
            ("navigation_mesh", mesh(square(2.0), one)),
            ("position", v3(10.0, 2.0, 2.0)),
            ("rotation", v3(0.0, std::f32::consts::FRAC_PI_2, 0.0)),
        ],
    );
    add(
        &mut t,
        "",
        "NavigationLink3D",
        "Jump",
        &[
            ("start_position", v3(8.0, 2.0, 1.0)),
            ("end_position", v3(10.0, 2.0, 1.0)),
        ],
    );
    add(
        &mut t,
        "",
        "Node3D",
        "Body",
        &[("position", v3(1.0, 0.0, 1.0))],
    );
    add(&mut t, "Body", "NavigationAgent3D", "Agent", &[]);
    t
}

const AGENT: &str = "Body/Agent";

/// Walks the parent of the agent straight at the next point until it says it is done.
fn walk(g: &mut Game, by: f32) -> usize {
    for i in 0..200 {
        g.update(0.016);
        if get(g, AGENT, "navigation_finished") == Variant::Bool(true) {
            return i;
        }
        let (Variant::Vec3(at), Variant::Vec3(to)) = (
            get(g, "Body", "position"),
            get(g, AGENT, "next_path_position"),
        ) else {
            panic!("no places");
        };
        let way = to - at;
        let at = at + way * (by / way.length().max(1e-6)).min(1.0);
        set(g, "Body", "position", Variant::Vec3(at));
    }
    panic!("it never got there");
}

#[test]
fn an_agent_climbs_and_jumps_to_its_target() {
    let script = r#"
fn _path_changed() { print("new way"); }
fn _waypoint_reached(at) { print("passed"); }
fn _target_reached() { print("there"); }
fn _navigation_finished() { print("done"); }
"#;
    let mut t = hills();
    let agent = t.find(t.root(), AGENT).unwrap();
    t.set_property(agent, "script", Variant::Str(script.into()))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    set(&mut g, AGENT, "target_position", v3(11.0, 2.0, 1.0));
    g.update(0.016);
    assert_eq!(get(&g, AGENT, "target_reachable"), Variant::Bool(true));
    let Variant::Float(long) = get(&g, AGENT, "path_length") else {
        panic!("no length")
    };
    // Along the floor, up the ramp, over the gap and one unit more.
    assert!((long - (3.05 + 20.0f64.sqrt() + 2.9)).abs() < 0.1, "{long}");
    walk(&mut g, 0.5);
    let Variant::Vec3(at) = get(&g, "Body", "position") else {
        panic!("no place")
    };
    assert!((at - Vec3::new(11.0, 2.0, 1.0)).length() < 1.0, "{at:?}");
    assert_eq!(get(&g, AGENT, "target_reached"), Variant::Bool(true));
    let said: Vec<&str> = g.log().iter().map(String::as_str).collect();
    assert_eq!(said.first(), Some(&"new way"));
    assert_eq!(said[said.len() - 2..], ["there", "done"]);
    assert_eq!(said.iter().filter(|l| **l == "new way").count(), 1);
    assert!(said.iter().filter(|l| **l == "passed").count() >= 4);
    assert!(g.failures().is_empty(), "{:?}", g.failures());
}

#[test]
fn a_map_follows_what_its_nodes_say() {
    let mut g = Game::new(hills(), InputMap::new());
    // Without a target it goes nowhere.
    g.update(0.016);
    assert_eq!(get(&g, AGENT, "navigation_finished"), Variant::Bool(true));
    assert_eq!(get(&g, AGENT, "next_path_position"), v3(1.0, 0.0, 1.0));
    let ledge = v3(11.0, 2.0, 1.0);
    set(&mut g, AGENT, "target_position", ledge.clone());
    let end = |g: &mut Game| {
        g.update(0.016);
        match get(g, AGENT, "final_position") {
            Variant::Vec3(p) => p,
            other => panic!("{other:?}"),
        }
    };
    let near = |p: Vec3, x: f32, y: f32, z: f32| (p - Vec3::new(x, y, z)).length() < 1e-2;
    let p = end(&mut g);
    assert!(near(p, 11.0, 2.0, 1.0), "{p:?}");
    // No link: the top of the ramp is as near as it gets.
    set(&mut g, "Jump", "enabled", Variant::Bool(false));
    let p = end(&mut g);
    assert!(near(p, 8.1, 2.0, 1.0), "{p:?}");
    assert_eq!(get(&g, AGENT, "target_reachable"), Variant::Bool(false));
    // Edges that do not join leave it on the floor.
    set(&mut g, "Ramp", "use_edge_connections", Variant::Bool(false));
    let p = end(&mut g);
    assert!(near(p, 4.0, 0.0, 1.0), "{p:?}");
    set(&mut g, "Ramp", "use_edge_connections", Variant::Bool(true));
    assert!(end(&mut g).x > 8.0);
    // Nor may it walk where its layers do not let it.
    set(&mut g, "Ramp", "navigation_layers", Variant::Int(2));
    assert!(end(&mut g).x < 4.01);
    set(&mut g, AGENT, "navigation_layers", Variant::Int(3));
    assert!(end(&mut g).x > 8.0);
    // A region that is moved takes its ground with it.
    set(&mut g, "Ramp", "position", v3(5.0, 0.0, 0.0));
    assert!(end(&mut g).x < 4.01);
}

#[test]
fn flat_regions_turn_stretch_and_join() {
    let mut t = SceneTree::new("World", "Node2D").unwrap();
    let square = || {
        mesh(
            vec![
                v2(0.0, 0.0),
                v2(100.0, 0.0),
                v2(100.0, 100.0),
                v2(0.0, 100.0),
            ],
            &[&[0, 1, 2, 3]],
        )
    };
    let region = "NavigationRegion2D";
    add(
        &mut t,
        "",
        region,
        "Room",
        &[("navigation_polygon", square())],
    );
    // Turned a quarter and half as wide: from 100.5 to 200.5 along x and from 50 to 100 along y.
    add(
        &mut t,
        "",
        region,
        "Hall",
        &[
            ("navigation_polygon", square()),
            ("position", v2(200.5, 50.0)),
            ("rotation", Variant::Float(std::f64::consts::FRAC_PI_2)),
            ("scale", v2(0.5, 1.0)),
        ],
    );
    add(
        &mut t,
        "",
        "Node2D",
        "Body",
        &[("position", v2(50.0, 10.0))],
    );
    let target = v2(190.0, 60.0);
    let agent = "NavigationAgent2D";
    add(
        &mut t,
        "Body",
        agent,
        "Agent",
        &[("target_position", target.clone())],
    );
    let mut g = Game::new(t, InputMap::new());
    g.update(0.016);
    assert_eq!(get(&g, AGENT, "final_position"), target);
    let Variant::Vec2(next) = get(&g, AGENT, "next_path_position") else {
        panic!("no point")
    };
    // Round the corner where the hall starts.
    assert!((next - Vec2::new(100.25, 50.0)).length() < 0.6, "{next:?}");
}

#[test]
fn hostile_navigation_nodes_do_no_harm() {
    let bad = [
        Variant::Nil,
        Variant::Int(-1),
        Variant::Float(f64::NAN),
        Variant::Str("x".into()),
        v3(f32::NAN, 0.0, f32::INFINITY),
        v2(f32::MAX, f32::MIN),
        mesh(
            vec![v3(0.0, 0.0, 0.0), Variant::Nil],
            &[&[0, 1, 7], &[-1, 0, 0], &[]],
        ),
        mesh(Vec::new(), &[]),
    ];
    for value in &bad {
        for (path, keys) in [
            (
                "Floor",
                &[
                    "navigation_mesh",
                    "enter_cost",
                    "travel_cost",
                    "position",
                    "scale",
                ][..],
            ),
            ("Jump", &["start_position", "end_position", "travel_cost"]),
            (
                AGENT,
                &[
                    "target_position",
                    "path_desired_distance",
                    "target_desired_distance",
                    "path_max_distance",
                    "path_height_offset",
                    "path_postprocessing",
                    "navigation_layers",
                    "avoidance_enabled",
                    "velocity",
                    "radius",
                    "max_speed",
                    "neighbor_distance",
                    "max_neighbors",
                    "vertices",
                    "time_horizon_obstacles",
                ],
            ),
            ("Body", &["position", "scale"]),
        ] {
            for key in keys {
                let mut g = Game::new(hills(), InputMap::new());
                set(&mut g, AGENT, "target_position", v3(11.0, 2.0, 1.0));
                set(&mut g, path, key, value.clone());
                g.update(0.016);
                g.update(0.016);
            }
        }
    }
}

/// Two agents, each driven by a script that wants to go straight through the other and moves as
/// it is told.
fn head_on() -> SceneTree {
    let mut t = SceneTree::new("World", "Node2D").unwrap();
    for (name, x, speed) in [("Left", 0.0, 50.0), ("Right", 100.0, -50.0)] {
        add(&mut t, "", "Node2D", name, &[("position", v2(x, 0.0))]);
        let script = "fn _velocity_computed(v) { set(\"..\", \"position\", get(\"..\", \"position\") + v / 60.0) }";
        add(
            &mut t,
            name,
            "NavigationAgent2D",
            "Agent",
            &[
                ("avoidance_enabled", Variant::Bool(true)),
                ("velocity", v2(speed, 0.0)),
                ("script", Variant::Str(script.into())),
            ],
        );
    }
    t
}

fn x_and_y(g: &Game, path: &str) -> Vec2 {
    match get(g, path, "position") {
        Variant::Vec2(p) => p,
        other => panic!("{other:?}"),
    }
}

#[test]
fn agents_that_avoid_each_other_pass_without_touching() {
    let mut g = Game::new(head_on(), InputMap::new());
    let mut closest = f32::MAX;
    for _ in 0..180 {
        g.update(1.0 / 60.0);
        closest = closest.min((x_and_y(&g, "Left") - x_and_y(&g, "Right")).length());
    }
    assert!(closest > 19.8, "{closest}");
    assert!(x_and_y(&g, "Left").x > 100.0, "{:?}", x_and_y(&g, "Left"));
    assert!(x_and_y(&g, "Right").x < 0.0);
    assert!(g.failures().is_empty(), "{:?}", g.failures());
}

#[test]
fn an_agent_goes_round_an_obstacle_and_one_without_avoidance_is_left_alone() {
    let mut t = head_on();
    add(
        &mut t,
        "",
        "NavigationObstacle2D",
        "Post",
        &[("position", v2(30.0, 1.0)), ("radius", Variant::Float(8.0))],
    );
    let right = t.find(t.root(), "Right/Agent").unwrap();
    t.set_property(right, "avoidance_enabled", Variant::Bool(false))
        .unwrap();
    let mut g = Game::new(t, InputMap::new());
    for _ in 0..90 {
        g.update(1.0 / 60.0);
        let from_post = x_and_y(&g, "Left") - Vec2::new(30.0, 1.0);
        assert!(from_post.length() > 17.5, "{from_post:?}");
    }
    assert!(x_and_y(&g, "Left").x > 40.0, "{:?}", x_and_y(&g, "Left"));
    assert_eq!(x_and_y(&g, "Right"), Vec2::new(100.0, 0.0));
}

#[test]
fn an_agent_stops_at_the_outline_of_an_obstacle() {
    let mut t = head_on();
    let right = t.find(t.root(), "Right/Agent").unwrap();
    t.set_property(right, "avoidance_enabled", Variant::Bool(false))
        .unwrap();
    let corners = [(30.0, -40.0), (60.0, -40.0), (60.0, 40.0), (30.0, 40.0)];
    let vertices = corners.iter().map(|c| v2(c.0, c.1)).collect();
    add(
        &mut t,
        "",
        "NavigationObstacle2D",
        "Block",
        &[("vertices", Variant::Array(vertices))],
    );
    let mut g = Game::new(t, InputMap::new());
    for _ in 0..120 {
        g.update(1.0 / 60.0);
        assert!(x_and_y(&g, "Left").x < 20.5, "{:?}", x_and_y(&g, "Left"));
    }
    assert!(x_and_y(&g, "Left").x > 19.0, "{:?}", x_and_y(&g, "Left"));
    assert!(g.failures().is_empty(), "{:?}", g.failures());
}
