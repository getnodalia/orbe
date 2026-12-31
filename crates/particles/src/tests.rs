// SPDX-License-Identifier: MIT
use super::*;
use orbe_math::Vec2;

/// The particles of `h` with nothing around, its emitter at the origin.
fn shown(tree: &SceneTree, h: Handle<Node>) -> Vec<Particle> {
    live(tree, h, &Mat4::IDENTITY, &Surroundings::default())
}

fn emitter_3d(extra: &[(&str, Variant)]) -> (SceneTree, Handle<Node>) {
    let mut t = SceneTree::new("Root", "Node3D").unwrap();
    let p = t.add_child(t.root(), "P", KIND_3D).unwrap();
    for (k, v) in extra {
        t.set_property(p, k, v.clone()).unwrap();
    }
    (t, p)
}

fn emitter(extra: &[(&str, Variant)]) -> (SceneTree, Handle<Node>) {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let r = t.root();
    let p = t.add_child(r, "P", KIND).unwrap();
    for (k, v) in extra {
        t.set_property(p, k, v.clone()).unwrap();
    }
    (t, p)
}

fn f(v: f64) -> Variant {
    Variant::Float(v)
}

fn still(amount: i64) -> Vec<(&'static str, Variant)> {
    vec![
        ("amount", Variant::Int(amount)),
        ("lifetime", f(1.0)),
        ("spread", f(0.0)),
        ("gravity", Variant::Vec2(Vec2::ZERO)),
        ("initial_velocity_min", f(100.0)),
        ("initial_velocity_max", f(100.0)),
    ]
}

#[test]
fn a_particle_brakes_stops_and_changes_colour_and_size_as_it_lives() {
    let mut settings = still(1);
    settings.extend([
        ("damping_min", f(200.0)),
        ("damping_max", f(200.0)),
        ("color_end", Variant::Color(Color::new(1.0, 0.0, 0.0, 0.0))),
        ("scale_end", f(3.0)),
    ]);
    let (t, p) = emitter(&settings);
    let e = Emitter::read(&t, p).unwrap();
    let [q] = &e.particles(0.25, None, &Mat4::IDENTITY, &Surroundings::default())[..] else {
        panic!()
    };
    // 100 per second losing 200 per second each second: it stops at 25 after half a second.
    assert!((q.position.x - 18.75).abs() < 1.0e-3, "{q:?}");
    assert!((q.scale - 1.5).abs() < 1.0e-3);
    assert!((q.color.g - 0.75).abs() < 1.0e-3 && (q.color.a - 0.75).abs() < 1.0e-3);
    let [q] = &e.particles(0.75, None, &Mat4::IDENTITY, &Surroundings::default())[..] else {
        panic!()
    };
    assert!((q.position.x - 25.0).abs() < 1.0e-3, "{q:?}");
}

#[test]
fn particles_travel_along_the_direction_and_die_after_their_lifetime() {
    let (t, p) = emitter(&still(4));
    let e = Emitter::read(&t, p).unwrap();
    // At 0.5 s: particle 0 is 0.5 s old and has gone 50 px; the last, born at 0.75, is not born yet.
    let a = e.particles(0.5, None, &Mat4::IDENTITY, &Surroundings::default());
    assert_eq!(a.len(), 3);
    assert!((a[0].position.x - 50.0).abs() < 1e-3 && a[0].position.y.abs() < 1e-3);
    // Four are alive at any moment once running: births are evenly spread over the lifetime.
    assert_eq!(
        e.particles(2.3, None, &Mat4::IDENTITY, &Surroundings::default())
            .len(),
        4
    );
}

#[test]
fn gravity_bends_the_path_and_the_same_time_gives_the_same_picture() {
    let mut props = still(1);
    props.push(("gravity", Variant::Vec2(Vec2::new(0.0, 200.0))));
    let (t, p) = emitter(&props);
    let e = Emitter::read(&t, p).unwrap();
    let a = e.particles(0.5, None, &Mat4::IDENTITY, &Surroundings::default());
    assert!((a[0].position.y - 25.0).abs() < 1e-3);
    assert_eq!(
        a,
        e.particles(0.5, None, &Mat4::IDENTITY, &Surroundings::default())
    );
}

#[test]
fn explosive_emitters_release_everything_together_and_spread_is_bounded() {
    let mut props = still(10);
    props.push(("explosiveness", f(1.0)));
    props.push(("spread", f(30.0)));
    let (t, p) = emitter(&props);
    let e = Emitter::read(&t, p).unwrap();
    let a = e.particles(0.2, None, &Mat4::IDENTITY, &Surroundings::default());
    assert_eq!(a.len(), 10);
    for q in a {
        let angle = q.position.y.atan2(q.position.x).to_degrees();
        assert!(angle.abs() <= 30.0 + 1e-3, "{angle}");
    }
    assert!(
        e.particles(1.2, None, &Mat4::IDENTITY, &Surroundings::default())
            .len()
            == 10
    );
}

#[test]
fn emission_shapes_place_particles() {
    let mut props = still(20);
    props.push(("initial_velocity_max", f(0.0)));
    props.push(("initial_velocity_min", f(0.0)));
    props.push(("explosiveness", f(1.0)));
    props.push(("emission_shape", Variant::Int(3)));
    props.push(("emission_rect_extents", Variant::Vec2(Vec2::new(10.0, 2.0))));
    let (t, p) = emitter(&props);
    let a = Emitter::read(&t, p).unwrap().particles(
        0.1,
        None,
        &Mat4::IDENTITY,
        &Surroundings::default(),
    );
    assert!(a
        .iter()
        .all(|q| q.position.x.abs() <= 10.0 && q.position.y.abs() <= 2.0));
    assert!(a.iter().any(|q| q.position.x.abs() > 3.0));
}

#[test]
fn advance_starts_stops_and_restarts_and_a_one_shot_ends_itself() {
    let (mut t, p) = emitter(&still(4));
    advance(&mut t, p, 0.25, &Mat4::IDENTITY);
    assert_eq!(clock(&t, p), (0.25, None));
    t.set_property(p, "emitting", Variant::Bool(false)).unwrap();
    advance(&mut t, p, 0.25, &Mat4::IDENTITY);
    assert_eq!(clock(&t, p), (0.5, Some(0.5)));
    // Already-born particles live on, none are born after the stop.
    let late = shown(&t, p);
    advance(&mut t, p, 0.25, &Mat4::IDENTITY);
    assert!(shown(&t, p).len() <= late.len());
    t.set_property(p, "emitting", Variant::Bool(true)).unwrap();
    advance(&mut t, p, 0.1, &Mat4::IDENTITY);
    assert_eq!(clock(&t, p), (0.1, None));

    let mut props = still(4);
    props.push(("one_shot", Variant::Bool(true)));
    let (mut t, p) = emitter(&props);
    for _ in 0..5 {
        advance(&mut t, p, 0.3, &Mat4::IDENTITY);
    }
    assert_eq!(t.property(p, "emitting"), Some(&Variant::Bool(false)));
    let (_, stop) = clock(&t, p);
    assert_eq!(stop, Some(1.0));
    // Everything dies within two lifetimes, and the clock stays bounded.
    for _ in 0..100 {
        advance(&mut t, p, 0.3, &Mat4::IDENTITY);
    }
    assert!(shown(&t, p).is_empty());
    assert!(clock(&t, p).0 <= 3.0);
}

#[test]
fn preprocess_and_speed_scale_and_hostile_values() {
    let mut props = still(4);
    props.push(("preprocess", f(2.0)));
    props.push(("speed_scale", f(2.0)));
    let (mut t, p) = emitter(&props);
    advance(&mut t, p, 0.5, &Mat4::IDENTITY);
    assert_eq!(clock(&t, p).0, 3.0);

    let (t, p) = emitter(&[
        ("amount", Variant::Int(i64::MAX)),
        ("lifetime", f(f64::NAN)),
        ("spread", f(f64::INFINITY)),
        ("gravity", Variant::Vec2(Vec2::new(f32::NAN, 1.0))),
    ]);
    let e = Emitter::read(&t, p).unwrap();
    assert!(
        e.particles(1.0e12, None, &Mat4::IDENTITY, &Surroundings::default())
            .len()
            <= MAX_PARTICLES * 2
    );
    assert!(e
        .particles(f64::NAN, None, &Mat4::IDENTITY, &Surroundings::default())
        .is_empty());
    assert!(Emitter::read(&t, t.root()).is_none());
}

#[test]
fn ramps_and_curves_change_a_particle_over_its_life() {
    let c = |r, g| Variant::Color(Color::new(r, g, 1.0, 1.0));
    let points = [Vec2::new(0.0, 2.0), Vec2::new(1.0, 0.0)].map(Variant::Vec2);
    let (mut t, p) = emitter_3d(&[
        ("amount", Variant::Int(1)),
        ("color_ramp", Variant::Array(vec![c(1.0, 0.0), c(0.0, 1.0)])),
        ("color_initial_ramp", Variant::Array(vec![c(0.5, 0.5)])),
        ("scale_amount_curve", Variant::Array(points.to_vec())),
    ]);
    advance(&mut t, p, 0.25, &Mat4::IDENTITY);
    let q = &shown(&t, p)[0];
    assert!((q.color.r - 0.375).abs() < 1.0e-3, "{q:?}");
    assert!((q.color.g - 0.125).abs() < 1.0e-3 && q.color.b == 1.0);
    assert!((q.scale - 1.5).abs() < 1.0e-3);
}

#[test]
fn particles_fly_up_fall_and_repeat_exactly() {
    let (mut t, p) = emitter_3d(&[
        ("amount", Variant::Int(1)),
        ("spread", Variant::Float(0.0)),
        ("initial_velocity_min", Variant::Float(10.0)),
        ("initial_velocity_max", Variant::Float(10.0)),
    ]);
    advance(&mut t, p, 0.5, &Mat4::IDENTITY);
    let [q] = &shown(&t, p)[..] else { panic!() };
    // Ten up for half a second, less the fall of 9.8 over it.
    assert!((q.position.y - 3.775).abs() < 1.0e-3, "{q:?}");
    assert!(q.position.x.abs() < 1.0e-4 && q.position.z.abs() < 1.0e-4);
    assert_eq!(shown(&t, p), shown(&t, p));
    assert!(shown(&t, t.root()).is_empty());
}

#[test]
fn directions_stay_in_the_cone_and_shapes_in_their_bounds() {
    let (mut t, p) = emitter_3d(&[
        ("amount", Variant::Int(200)),
        ("explosiveness", Variant::Float(1.0)),
        ("spread", Variant::Float(30.0)),
        ("gravity", Variant::Vec3(Vec3::ZERO)),
        ("initial_velocity_min", Variant::Float(10.0)),
        ("initial_velocity_max", Variant::Float(10.0)),
    ]);
    advance(&mut t, p, 0.5, &Mat4::IDENTITY);
    let all = shown(&t, p);
    assert_eq!(all.len(), 200);
    for q in &all {
        let angle = (q.position.y / q.position.length()).acos().to_degrees();
        assert!(angle <= 30.01, "{angle}");
    }
    t.set_property(p, "emission_shape", Variant::Int(3))
        .unwrap();
    t.set_property(p, "initial_velocity_min", Variant::Float(0.0))
        .unwrap();
    t.set_property(p, "initial_velocity_max", Variant::Float(0.0))
        .unwrap();
    for q in shown(&t, p) {
        assert!(q.position.x.abs() <= 1.0 && q.position.y.abs() <= 1.0);
    }
}

fn at(x: f32, y: f32, z: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(x, y, z))
}

/// One 3D particle that is born at once, stands still and falls with nothing.
fn resting() -> Vec<(&'static str, Variant)> {
    vec![
        ("amount", Variant::Int(1)),
        ("lifetime", f(4.0)),
        ("spread", f(0.0)),
        ("gravity", Variant::Vec3(Vec3::ZERO)),
    ]
}

fn around(kind: &str, place: Vec3, extra: &[(&str, Variant)]) -> Surroundings {
    let mut t = SceneTree::new("Root", "Node3D").unwrap();
    let h = t.add_child(t.root(), "It", kind).unwrap();
    for (k, v) in extra {
        t.set_property(h, k, v.clone()).unwrap();
    }
    Surroundings::read(&t, |_| Mat4::from_translation(place))
}

#[test]
fn particles_stay_where_they_were_let_go_unless_they_follow() {
    let mut settings = resting();
    settings[0].1 = Variant::Int(4);
    let (mut t, p) = emitter_3d(&settings);
    // It moves a unit a second; one is born every second.
    for i in 0..=35 {
        let along = i as f32 * 0.1;
        advance(
            &mut t,
            p,
            if i == 0 { 0.0 } else { 0.1 },
            &at(along, 0.0, 0.0),
        );
    }
    let places = |t: &SceneTree| -> Vec<f32> {
        live(t, p, &at(3.5, 0.0, 0.0), &Surroundings::default())
            .iter()
            .map(|q| q.position.x)
            .collect()
    };
    let left = places(&t);
    assert_eq!(left.len(), 4);
    for (x, born) in left.iter().zip([0.0, 1.0, 2.0, 3.0]) {
        assert!((x - born).abs() < 0.02, "{left:?}");
    }
    t.set_property(p, "local_coords", Variant::Bool(true))
        .unwrap();
    assert_eq!(places(&t), [3.5; 4]);
    advance(&mut t, p, 0.0, &at(3.5, 0.0, 0.0));
    assert!(t.property(p, "emitter_path").is_none());
}

#[test]
fn the_places_remembered_are_few_and_hostile_ones_are_skipped() {
    let (mut t, p) = emitter_3d(&resting());
    for i in 0..5_000 {
        advance(&mut t, p, 0.01, &at(i as f32, 0.0, 0.0));
    }
    let Some(Variant::Array(kept)) = t.property(p, "emitter_path") else {
        panic!()
    };
    assert!((50..200).contains(&kept.len()), "{}", kept.len());
    let odd = vec![
        Variant::Int(3),
        Variant::Array(vec![f(f64::NAN); 5]),
        Variant::Array(Vec::new()),
    ];
    t.set_property(p, "emitter_path", Variant::Array(odd))
        .unwrap();
    assert_eq!(shown(&t, p).len(), 1);
}

#[test]
fn particles_bounce_on_a_floor_slide_and_vanish_on_it() {
    let floor = around(
        "GPUParticlesCollisionBox3D",
        Vec3::new(0.0, -2.0, 0.0),
        &[("size", Variant::Vec3(Vec3::new(10.0, 2.0, 10.0)))],
    );
    let mut settings = resting();
    settings[3].1 = Variant::Vec3(Vec3::new(0.0, -10.0, 0.0));
    settings.extend([
        ("direction", Variant::Vec3(Vec3::X)),
        ("initial_velocity_min", f(1.0)),
        ("initial_velocity_max", f(1.0)),
        ("collision_base_size", f(0.0)),
    ]);
    let (mut t, p) = emitter_3d(&settings);
    let place = |t: &SceneTree, time: f64| {
        let e = Emitter::read(t, p).unwrap();
        let all = e.particles(time, None, &Mat4::IDENTITY, &floor);
        all.first().map(|q| q.position)
    };
    // Without a collision mode it falls through.
    assert!(place(&t, 2.0).unwrap().y < -15.0);
    t.set_property(p, "collision_mode", Variant::Int(1))
        .unwrap();
    let rest = place(&t, 2.0).unwrap();
    assert!(
        (rest.y + 1.0).abs() < 0.02 && (rest.x - 2.0).abs() < 0.02,
        "{rest:?}"
    );
    // It lands after about 0.45 s and, with a full bounce, is up again as long after.
    t.set_property(p, "collision_bounce", f(1.0)).unwrap();
    assert!(place(&t, 0.9).unwrap().y > -0.3);
    t.set_property(p, "collision_friction", f(1.0)).unwrap();
    assert!(place(&t, 2.0).unwrap().x < 0.6);
    t.set_property(p, "collision_mode", Variant::Int(2))
        .unwrap();
    assert!(place(&t, 0.4).is_some() && place(&t, 0.6).is_none());
}

#[test]
fn particles_land_on_slopes_and_never_go_through_thin_ground() {
    // A sheet that leans down towards +x, met at sixty metres a second.
    let v = Vec3::new;
    let sheet = [
        [
            v(-50.0, 40.0, -50.0),
            v(-50.0, 40.0, 50.0),
            v(50.0, -60.0, 0.0),
        ],
        [
            v(50.0, -60.0, -99.0),
            v(-50.0, 40.0, -50.0),
            v(50.0, -60.0, 0.0),
        ],
        [
            v(50.0, -60.0, 0.0),
            v(-50.0, 40.0, 50.0),
            v(50.0, -60.0, 99.0),
        ],
    ];
    let mesh = orbe_physics3d::Mesh::new(&sheet, false).unwrap();
    let shape = orbe_physics3d::Shape::Mesh(std::sync::Arc::new(mesh));
    let piece = orbe_physics3d::Piece::new(shape).unwrap();
    let form = std::sync::Arc::new(orbe_physics3d::Form::new(&[piece]));
    let land = orbe_physics3d::Still::new([(form, Vec3::ZERO, orbe_math::Quat::IDENTITY)]);
    let land = Surroundings::default().on_land(land);
    let mut settings = resting();
    settings.extend([
        ("direction", Variant::Vec3(-Vec3::Y)),
        ("initial_velocity_min", f(60.0)),
        ("initial_velocity_max", f(60.0)),
        ("collision_base_size", f(0.1)),
        ("collision_bounce", f(1.0)),
        ("collision_friction", f(0.0)),
    ]);
    let (mut t, p) = emitter_3d(&settings);
    let place = |t: &SceneTree, time: f64| {
        let e = Emitter::read(t, p).unwrap();
        let all = e.particles(time, None, &Mat4::IDENTITY, &land);
        all.first().map(|q| q.position)
    };
    assert!(place(&t, 0.5).unwrap().y < -29.0);
    t.set_property(p, "collision_mode", Variant::Int(1))
        .unwrap();
    // It comes back level, down the slope: the ground turns it by a right angle.
    let q = place(&t, 0.5).unwrap();
    assert!(
        (q.y + 10.0).abs() < 0.2 && (q.x - 20.0).abs() < 0.4,
        "{q:?}"
    );
    // Without a bounce it slides along it, as far over the sheet as it is wide.
    t.set_property(p, "collision_bounce", f(0.0)).unwrap();
    let q = place(&t, 0.6).unwrap();
    assert!(
        q.x > 10.0 && (q.x + q.y + 10.0 - 0.0707).abs() < 0.01,
        "{q:?}"
    );
    t.set_property(p, "collision_mode", Variant::Int(2))
        .unwrap();
    assert!(place(&t, 0.1).is_some() && place(&t, 0.3).is_none());
}

#[test]
fn many_particles_that_meet_nothing_fly_as_if_there_were_no_ground() {
    let far = around(
        "GPUParticlesCollisionBox3D",
        Vec3::new(0.0, -900.0, 0.0),
        &[],
    );
    let floor = orbe_physics3d::Shape::Floor {
        normal: Vec3::Y,
        offset: -900.0,
    };
    let piece = orbe_physics3d::Piece::new(floor).unwrap();
    let form = std::sync::Arc::new(orbe_physics3d::Form::new(&[piece]));
    let floor = orbe_physics3d::Still::new([(form, Vec3::ZERO, orbe_math::Quat::IDENTITY)]);
    let floor = Surroundings::default().on_land(floor);
    let mut settings = resting();
    settings[0].1 = Variant::Int(700);
    settings[3].1 = Variant::Vec3(Vec3::new(0.0, -10.0, 0.0));
    settings.extend([
        ("spread", f(180.0)),
        ("initial_velocity_min", f(1.0)),
        ("initial_velocity_max", f(5.0)),
    ]);
    let (mut t, p) = emitter_3d(&settings);
    let all = |t: &SceneTree, around: &Surroundings| {
        let e = Emitter::read(t, p).unwrap();
        e.particles(5.0, None, &Mat4::IDENTITY, around)
    };
    let free = all(&t, &floor);
    t.set_property(p, "collision_mode", Variant::Int(1))
        .unwrap();
    for (around, off) in [(&floor, 5.0e-3), (&far, 0.5)] {
        let same = all(&t, around);
        assert_eq!((free.len(), same.len()), (700, 700));
        for (a, b) in free.iter().zip(&same) {
            assert!((a.position - b.position).length() < off, "{a:?} {b:?}");
        }
    }
}

#[test]
fn a_ball_and_the_inside_of_a_box_push_particles_out() {
    let mut settings = resting();
    settings.push(("collision_mode", Variant::Int(1)));
    let (t, p) = emitter_3d(&settings);
    let e = Emitter::read(&t, p).unwrap();
    let ball = around(
        "GPUParticlesCollisionSphere3D",
        Vec3::new(0.0, -0.5, 0.0),
        &[("radius", f(2.0))],
    );
    let y = e.particles(0.5, None, &Mat4::IDENTITY, &ball)[0].position.y;
    assert!((y - 1.505).abs() < 1.0e-3, "{y}");
    // Out through the side it is nearest to.
    let wall = around("GPUParticlesCollisionBox3D", Vec3::new(0.8, 0.0, 0.0), &[]);
    let x = e.particles(0.5, None, &Mat4::IDENTITY, &wall)[0].position.x;
    assert!((x + 0.205).abs() < 1.0e-3, "{x}");
}

#[test]
fn attractors_pull_what_is_inside_them() {
    let (mut t, p) = emitter_3d(&resting());
    let pull = around(
        "GPUParticlesAttractorSphere3D",
        Vec3::new(2.0, 0.0, 0.0),
        &[("radius", f(4.0)), ("strength", f(5.0))],
    );
    let x = |t: &SceneTree, pull: &Surroundings| {
        let e = Emitter::read(t, p).unwrap();
        e.particles(0.5, None, &Mat4::IDENTITY, pull)[0].position.x
    };
    assert!(x(&t, &pull) > 0.2);
    let far = around(
        "GPUParticlesAttractorBox3D",
        Vec3::new(9.0, 0.0, 0.0),
        &[("strength", f(5.0))],
    );
    assert_eq!(x(&t, &far), 0.0);
    t.set_property(p, "attractor_interaction_enabled", Variant::Bool(false))
        .unwrap();
    assert_eq!(x(&t, &pull), 0.0);
}

#[test]
fn pushes_and_orbits_bend_flat_paths() {
    let push = |name: &str, much: f64, start: f64| {
        let (low, high) = (format!("{name}_min"), format!("{name}_max"));
        let mut settings = still(1);
        settings.extend([
            ("initial_velocity_min", f(start)),
            ("initial_velocity_max", f(start)),
            (low.as_str(), f(much)),
            (high.as_str(), f(much)),
        ]);
        let (t, p) = emitter(&settings);
        shown_at(&t, p, 0.5)
    };
    // 100 a second, and 100 a second faster each second: 62.5 after half a second.
    for name in ["linear_accel", "radial_accel"] {
        let q = push(name, 100.0, 100.0);
        assert!(
            (q.x - 62.5).abs() < 1.0 && q.y.abs() < 1.0e-3,
            "{name} {q:?}"
        );
    }
    assert!(push("tangential_accel", 100.0, 100.0).y.abs() > 5.0);
    // One that rests on a circle goes round it: a quarter of a turn a second, for half a second.
    let ring = |much| {
        let mut settings = still(1);
        settings.extend([
            ("initial_velocity_min", f(0.0)),
            ("initial_velocity_max", f(0.0)),
            ("emission_shape", Variant::Int(2)),
            ("emission_sphere_radius", f(10.0)),
            ("orbit_velocity_min", f(much)),
            ("orbit_velocity_max", f(much)),
        ]);
        let (t, p) = emitter(&settings);
        shown_at(&t, p, 0.5)
    };
    let (from, to) = (ring(0.0), ring(0.25));
    assert!((to.length() - 10.0).abs() < 0.01);
    let turned = from.dot(to) / 100.0;
    assert!((turned.acos().to_degrees() - 45.0).abs() < 0.5, "{to:?}");
}

fn shown_at(t: &SceneTree, p: Handle<Node>, time: f64) -> Vec3 {
    let e = Emitter::read(t, p).unwrap();
    e.particles(time, None, &Mat4::IDENTITY, &Surroundings::default())[0].position
}

#[test]
fn trails_begin_where_the_particle_was_born() {
    let mut settings = still(1);
    settings.extend([
        ("trail_enabled", Variant::Bool(true)),
        ("trail_lifetime", f(0.4)),
        ("trail_sections", Variant::Int(4)),
    ]);
    let (t, p) = emitter(&settings);
    let e = Emitter::read(&t, p).unwrap();
    let trail = |time| -> Vec<f32> {
        let all = e.particles(time, None, &Mat4::IDENTITY, &Surroundings::default());
        all[0].trail.iter().map(|v| v.x.round()).collect()
    };
    assert_eq!(trail(0.9), [80.0, 70.0, 60.0, 50.0]);
    assert_eq!(trail(0.25), [15.0, 5.0, 0.0]);
}

#[test]
fn particles_turn_their_hue_and_point_where_they_go() {
    let mut settings = still(1);
    settings.extend([
        ("direction", Variant::Vec2(Vec2::new(0.0, 1.0))),
        ("particle_flag_align_y", Variant::Bool(true)),
        ("color", Variant::Color(Color::new(1.0, 0.0, 0.0, 1.0))),
        ("hue_variation_min", f(1.0 / 3.0)),
        ("hue_variation_max", f(1.0 / 3.0)),
    ]);
    let (mut t, p) = emitter(&settings);
    advance(&mut t, p, 0.5, &Mat4::IDENTITY);
    let q = &shown(&t, p)[0];
    assert!(q.color.g > 0.99 && q.color.r < 0.01, "{:?}", q.color);
    assert!((q.basis.axes()[1] - Vec3::Y).length() < 1.0e-5);
    t.set_property(p, "direction", Variant::Vec2(Vec2::new(1.0, 0.0)))
        .unwrap();
    let q = &shown(&t, p)[0];
    assert!((q.basis.axes()[1] - Vec3::X).length() < 1.0e-5);
}

#[test]
fn hostile_pushes_never_give_a_place_that_is_not_a_number() {
    let huge = || f(1.0e300);
    let curve = Variant::Array(vec![Variant::Vec2(Vec2::new(0.0, f32::MAX))]);
    let (t, p) = emitter_3d(&[
        ("amount", Variant::Int(50)),
        ("lifetime", f(1.0e9)),
        ("radial_accel_max", huge()),
        ("linear_accel_max", f(f64::NAN)),
        ("tangential_accel_curve", curve),
        ("tangential_accel_max", huge()),
        ("damping_max", f(-1.0e300)),
        ("trail_enabled", Variant::Bool(true)),
        ("trail_sections", huge()),
        ("collision_mode", Variant::Int(i64::MIN)),
    ]);
    for q in shown(&t, p) {
        assert!(q.position.is_finite() && q.trail.iter().all(|v| v.is_finite()));
    }
}

/// A rocket that flies up for a second and `Burst`, born from it with `extra`, run for `time`.
fn rocket(extra: &[(&str, Variant)], time: f64) -> (SceneTree, Handle<Node>, Handle<Node>) {
    let (mut t, p) = emitter(&still(1));
    t.set_property(p, "one_shot", Variant::Bool(true)).unwrap();
    let b = t.add_child(t.root(), "Burst", KIND).unwrap();
    let mut settings = still(6);
    settings.push(("born_from", Variant::Str("../P".into())));
    settings.extend(extra.iter().map(|(k, v)| (*k, v.clone())));
    for (k, v) in settings {
        t.set_property(b, k, v).unwrap();
    }
    let steps = (time / 0.05).round() as usize;
    for _ in 0..steps {
        for h in [p, b] {
            advance(&mut t, h, 0.05, &Mat4::IDENTITY);
        }
    }
    (t, p, b)
}

#[test]
fn a_burst_is_born_where_the_rocket_dies_and_lives_its_own_life() {
    let (t, _, b) = rocket(&[], 0.5);
    assert!(shown(&t, b).is_empty(), "the rocket still flies");
    let (t, p, b) = rocket(&[], 1.5);
    assert!(shown(&t, p).is_empty());
    let all = shown(&t, b);
    assert_eq!(all.len(), 6);
    // It died 100 px away, and half a second at 100 px/s has gone by.
    for q in &all {
        assert!((q.position.x - 150.0).abs() < 0.1, "{q:?}");
    }
    // The clock goes on until the burst is over, and then nothing is left.
    assert!((afterlife(&t, p) - 1.0).abs() < 1.0e-9);
    assert!(shown(&rocket(&[], 2.5).0, b).is_empty());
    assert!(clock(&rocket(&[], 9.0).0, p).0 <= 5.0);
}

#[test]
fn a_trail_of_sparks_is_let_go_along_the_way_and_keeps_part_of_the_speed() {
    let along = [
        ("born_when", Variant::Int(1)),
        ("born_speed_kept", f(0.5)),
        ("initial_velocity_min", f(0.0)),
        ("initial_velocity_max", f(0.0)),
    ];
    let (t, _, b) = rocket(&along, 0.5);
    let all = shown(&t, b);
    // Six a life, the first after a twelfth of it: three by now, 50 px/s each.
    assert_eq!(all.len(), 3);
    for (q, born) in all.iter().zip([1.0 / 12.0, 3.0 / 12.0, 5.0 / 12.0]) {
        let place = born * 100.0 + (0.5 - born) * 50.0;
        assert!((q.position.x - place).abs() < 0.1, "{q:?} {place}");
    }
}

#[test]
fn a_burst_takes_the_colour_of_what_it_comes_from() {
    let (mut t, p, b) = rocket(&[("born_tinted", Variant::Bool(true))], 1.5);
    let red = Color::new(1.0, 0.0, 0.0, 1.0);
    t.set_property(p, "color", Variant::Color(red)).unwrap();
    t.set_property(
        p,
        "color_end",
        Variant::Color(Color::new(0.0, 0.0, 0.0, 0.0)),
    )
    .unwrap();
    assert!(shown(&t, b).iter().all(|q| q.color == red));
    t.set_property(b, "born_tinted", Variant::Bool(false))
        .unwrap();
    assert!(shown(&t, b).iter().all(|q| q.color.g == 1.0));
}

#[test]
fn a_drop_splashes_where_it_touches() {
    let mut drop = resting();
    drop.extend([
        ("amount", Variant::Int(1)),
        ("lifetime", f(5.0)),
        ("gravity", Variant::Vec3(Vec3::new(0.0, -10.0, 0.0))),
        ("collision_mode", Variant::Int(2)),
        ("emitter_time", f(1.2)),
    ]);
    let (mut t, p) = emitter_3d(&drop);
    let s = t.add_child(t.root(), "Splash", KIND_3D).unwrap();
    for (k, v) in [
        ("born_from", Variant::Str("../P".into())),
        ("amount", Variant::Int(3)),
        ("gravity", Variant::Vec3(Vec3::ZERO)),
    ] {
        t.set_property(s, k, v).unwrap();
    }
    let floor = around(
        "GPUParticlesCollisionBox3D",
        Vec3::new(0.0, -6.0, 0.0),
        &[("size", Variant::Vec3(Vec3::new(10.0, 2.0, 10.0)))],
    );
    let all = live(&t, s, &Mat4::IDENTITY, &floor);
    assert_eq!(all.len(), 3, "it fell 5 m in a second");
    assert!(
        all.iter().all(|q| (q.position.y + 5.0).abs() < 0.3),
        "{all:?}"
    );
    assert!(live(&t, p, &Mat4::IDENTITY, &floor).is_empty());
}

#[test]
fn chains_that_lead_nowhere_or_round_give_nothing() {
    for name in ["../P", "../Nobody", ".", ".."] {
        let (mut t, p, b) = rocket(&[("born_from", Variant::Str(name.into()))], 1.0);
        if name == "../P" {
            t.set_property(p, "born_from", Variant::Str("../Burst".into()))
                .unwrap();
        }
        for h in [p, b, p, b, p, b] {
            advance(&mut t, h, 0.05, &Mat4::IDENTITY);
        }
        assert!(shown(&t, b).is_empty(), "{name}");
        assert!(afterlife(&t, p) <= 4.0 && afterlife(&t, b) <= 4.0);
    }
    // A thousand rockets of a thousand sparks each stay within what one emitter may show.
    let (mut t, p, b) = rocket(&[("amount", Variant::Int(1000))], 1.0);
    t.set_property(p, "amount", Variant::Int(1000)).unwrap();
    t.set_property(p, "explosiveness", f(1.0)).unwrap();
    advance(&mut t, p, 0.2, &Mat4::IDENTITY);
    assert_eq!(shown(&t, b).len(), MAX_PARTICLES);
}

#[test]
fn turbulence_stirs_particles_the_same_way_every_time() {
    for flat in [true, false] {
        let (mut t, p) = if flat {
            emitter(&still(40))
        } else {
            emitter_3d(&resting())
        };
        t.set_property(p, "emitter_time", f(2.0)).unwrap();
        let calm = shown(&t, p);
        t.set_property(p, "turbulence_enabled", Variant::Bool(true))
            .unwrap();
        let stirred = shown(&t, p);
        assert_eq!(stirred, shown(&t, p));
        assert_eq!(calm.len(), stirred.len());
        let moved = |(a, b): (&Particle, &Particle)| (a.position - b.position).length();
        assert!(calm.iter().zip(&stirred).any(|pair| moved(pair) > 0.05));
        assert!(!flat || stirred.iter().all(|q| q.position.z == 0.0));
        // It is as strong as it says, whatever its size: the mean of its square over many places.
        for (strength, size) in [(3.0, 0.5), (50.0, 20.0)] {
            t.set_property(p, "turbulence_strength", f(strength))
                .unwrap();
            t.set_property(p, "turbulence_size", f(size)).unwrap();
            let air = swirl::Swirl::read(&t, p, flat).unwrap();
            let n = 4000;
            let sum: f32 = (0..n)
                .map(|i| {
                    let at = |k| rand(3, i, 0, k) * 1000.0;
                    let push = air.at(Vec3::new(at(0), at(1), at(2)), 0.0);
                    push.dot(push)
                })
                .sum();
            let mean = f64::from((sum / n as f32).sqrt());
            assert!((mean / strength - 1.0).abs() < 0.1, "{mean} {strength}");
        }
        t.set_property(p, "turbulence_size", f(f64::NAN)).unwrap();
        t.set_property(p, "turbulence_strength", f(1.0e300))
            .unwrap();
        assert!(shown(&t, p).iter().all(|q| q.position.is_finite()));
    }
}

/// A floor whose top is at `y = 100`, for flat emitters.
fn floor() -> Surroundings {
    let half = Vec2::new(500.0, 10.0);
    let piece = orbe_physics::Piece::from(orbe_physics::Shape::Box { half });
    let placed = orbe_physics::Placed::new(&piece, Vec2::new(0.0, 110.0), 0.0);
    Surroundings::default().on(orbe_physics::Still::new(vec![placed]))
}

#[test]
fn flat_particles_bounce_on_the_ground_or_vanish_on_it() {
    let mut settings = still(1);
    settings.extend([
        ("lifetime", f(4.0)),
        ("direction", Variant::Vec2(Vec2::new(0.0, 1.0))),
        ("collision_bounce", f(1.0)),
        ("collision_friction", f(0.0)),
        ("collision_base_size", f(0.0)),
    ]);
    let (mut t, p) = emitter(&settings);
    let place = |t: &SceneTree, time: f64| {
        let e = Emitter::read(t, p).unwrap();
        let all = e.particles(time, None, &Mat4::IDENTITY, &floor());
        all.first().map(|q| q.position.y)
    };
    // Without a collision mode it goes through.
    assert!((place(&t, 2.0).unwrap() - 200.0).abs() < 1.0);
    t.set_property(p, "collision_mode", Variant::Int(1))
        .unwrap();
    assert!((place(&t, 0.5).unwrap() - 50.0).abs() < 1.0);
    // Bouncing with all its speed, it is back up at the same height below the ground.
    let back = place(&t, 1.5).unwrap();
    assert!((back - 50.0).abs() < 4.0, "{back}");
    t.set_property(p, "collision_mode", Variant::Int(2))
        .unwrap();
    assert!(place(&t, 0.5).is_some());
    assert!(place(&t, 1.5).is_none());
}

#[test]
fn particles_are_born_at_points_given_by_hand() {
    let point = |x: f32| Variant::Vec3(Vec3::new(x, 0.0, 0.0));
    let mut settings = resting();
    settings.extend([
        ("emission_shape", Variant::Int(5)),
        (
            "emission_points",
            Variant::Array(vec![point(1.0), point(5.0)]),
        ),
        (
            "emission_normals",
            Variant::Array(vec![Variant::Vec3(Vec3::Y), Variant::Vec3(Vec3::Y)]),
        ),
        (
            "emission_colors",
            Variant::Array(vec![
                Variant::Color(Color::new(1.0, 0.0, 0.0, 1.0)),
                Variant::Color(Color::new(0.0, 0.0, 1.0, 1.0)),
            ]),
        ),
        ("initial_velocity_min", f(2.0)),
        ("initial_velocity_max", f(2.0)),
        ("explosiveness", f(1.0)),
    ]);
    settings[0].1 = Variant::Int(40);
    let (mut t, p) = emitter_3d(&settings);
    let e = Emitter::read(&t, p).unwrap();
    let none = Surroundings::default();
    let all = e.particles(1.0, None, &Mat4::IDENTITY, &none);
    assert_eq!(all.len(), 40);
    let left = all.iter().filter(|q| q.position.x < 3.0).count();
    assert!((5..35).contains(&left), "{left}");
    for q in &all {
        // Each leaves along its point's way out, in its point's colour.
        assert!((q.position.y - 2.0).abs() < 0.05, "{q:?}");
        assert_eq!(q.color.r > 0.5, q.position.x < 3.0);
    }
    // Lists that make no sense fall back to the emitter itself, without a panic.
    let odd = Variant::Array(vec![Variant::Int(3), Variant::Nil, point(f32::NAN)]);
    if t.set_property(p, "emission_points", odd).is_ok() {
        let _ = shown(&t, p);
    }
}

#[test]
fn particles_are_born_all_over_the_shape_of_a_node() {
    let mut settings = resting();
    settings[0].1 = Variant::Int(200);
    settings.extend([
        ("emission_shape", Variant::Int(7)),
        ("emission_from", Variant::from("../Shape")),
        ("explosiveness", f(1.0)),
        ("emission_outwards", Variant::Bool(true)),
        ("initial_velocity_min", f(1.0)),
        ("initial_velocity_max", f(1.0)),
    ]);
    let (mut t, p) = emitter_3d(&settings);
    let node = t.add_child(t.root(), "Shape", "Node3D").unwrap();
    let place = |n| Mat4::from_translation(Vec3::X * if n == node { 10.0 } else { 0.0 });
    let green = Color::new(0.0, 1.0, 0.0, 1.0);
    let around = Surroundings::default().with_shapes(&t, place, |n| {
        assert_eq!(n, node);
        Source::new([Patch {
            out: Vec3::Y,
            color: green,
            ..Patch::triangle([Vec3::ZERO, Vec3::X * 2.0, Vec3::Z * 2.0])
        }])
    });
    let all = live(&t, p, &Mat4::IDENTITY, &around);
    assert_eq!(all.len(), 200);
    for q in &all {
        let (x, z) = (q.position.x - 10.0, q.position.z);
        assert!(x >= -0.01 && z >= -0.01 && x + z <= 2.01, "{q:?}");
        assert!(q.position.y > -0.01);
        assert_eq!(q.color, green);
    }
    // All over it, not in a corner.
    assert!(all.iter().any(|q| q.position.x > 11.0) && all.iter().any(|q| q.position.z > 1.0));
    t.set_property(p, "emission_tinted", Variant::Bool(false))
        .unwrap();
    let plain = live(&t, p, &Mat4::IDENTITY, &around);
    assert!(plain.iter().all(|q| q.color != green));
}
