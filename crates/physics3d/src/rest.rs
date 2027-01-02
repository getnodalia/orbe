// SPDX-License-Identifier: MIT
//! Rest uses the same contact and joint rules in both dimensions.

#[path = "../../physics-common/rest.rs"]
mod shared;
pub(crate) use shared::Rest;

#[cfg(test)]
mod tests {
    use crate::{BodyDef, BodyId, BodyKind, Piece, Shape, Traits, World};
    use orbe_math::{Quat, Vec3};

    const DT: f32 = 1.0 / 60.0;

    fn at(x: f32, y: f32) -> Vec3 {
        Vec3::new(x, y, 0.0)
    }

    fn solid(shape: Shape) -> Vec<Piece> {
        vec![Piece::new(shape).unwrap()]
    }

    /// Boxes one unit across on a floor whose top is at no height, from the lowest up.
    fn pile(count: usize) -> (World, BodyId, Vec<BodyId>) {
        let mut w = World::new(at(0.0, -9.8));
        let floor = BodyDef::new(
            BodyKind::Static,
            solid(Shape::Box {
                half: Vec3::new(80.0, 0.5, 20.0),
            }),
            at(0.0, -0.5),
        );
        let floor = w.add_body(floor).unwrap();
        let boxes = (0..count)
            .map(|i| {
                let place = at(0.0, 0.5 + i as f32);
                w.add_body(BodyDef::new(
                    BodyKind::Dynamic,
                    solid(Shape::Box {
                        half: Vec3::new(0.5, 0.5, 0.5),
                    }),
                    place,
                ))
                .unwrap()
            })
            .collect();
        (w, floor, boxes)
    }

    fn run(w: &mut World, seconds: f32) {
        for _ in 0..(seconds / DT) as usize {
            w.step(DT);
        }
    }

    fn sleepers(w: &World, of: &[BodyId]) -> usize {
        let asleep = |id: &&BodyId| w.body(**id).unwrap().asleep();
        of.iter().filter(asleep).count()
    }

    #[test]
    fn a_pile_falls_asleep_and_then_does_not_move_at_all() {
        let (mut w, _, boxes) = pile(5);
        run(&mut w, 0.3);
        assert_eq!(sleepers(&w, &boxes), 0, "not at once");
        run(&mut w, 4.0);
        assert_eq!(sleepers(&w, &boxes), 5);
        let before: Vec<_> = boxes
            .iter()
            .map(|b| w.body(*b).unwrap().position())
            .collect();
        let touching = w.contacts().len();
        run(&mut w, 5.0);
        for (b, was) in boxes.iter().zip(before) {
            assert_eq!(w.body(*b).unwrap().position(), was);
        }
        assert!(
            touching >= 5 && w.contacts().len() == touching,
            "still known to touch"
        );
    }

    #[test]
    fn what_hits_one_wakes_the_whole_pile_and_nothing_beside_it() {
        let (mut w, _, boxes) = pile(3);
        let far = BodyDef::new(
            BodyKind::Dynamic,
            solid(Shape::Box {
                half: Vec3::new(0.5, 0.5, 0.5),
            }),
            at(8.0, 0.5),
        );
        let far = w.add_body(far).unwrap();
        run(&mut w, 4.0);
        assert_eq!(sleepers(&w, &boxes), 3);
        let mut ball = BodyDef::new(
            BodyKind::Dynamic,
            solid(Shape::Sphere { radius: 0.3 }),
            at(-3.0, 2.5),
        );
        ball.linear_velocity = at(12.0, 0.0);
        w.add_body(ball).unwrap();
        run(&mut w, 0.1);
        assert_eq!(sleepers(&w, &boxes), 3, "not reached yet");
        run(&mut w, 0.3);
        assert_eq!(sleepers(&w, &boxes), 0);
        assert!(
            w.body(boxes[2]).unwrap().position().x > 0.05,
            "it was pushed"
        );
        assert!(w.body(far).unwrap().asleep());
    }

    #[test]
    fn what_was_held_falls_when_what_held_it_goes() {
        let (mut w, floor, boxes) = pile(3);
        run(&mut w, 4.0);
        w.remove_body(boxes[1]);
        run(&mut w, 2.0);
        let top = w.body(boxes[2]).unwrap().position().y;
        assert!((top - 1.5).abs() < 0.05, "{top}");
        run(&mut w, 2.0);
        assert!(w.body(boxes[2]).unwrap().asleep());
        // The floor moved away under them.
        w.place(floor, at(100.0, -0.5), Quat::IDENTITY);
        run(&mut w, 1.0);
        assert!(w.body(boxes[2]).unwrap().position().y < -2.0);
    }

    #[test]
    fn a_change_wakes_and_saying_the_same_again_does_not() {
        let (mut w, _, boxes) = pile(2);
        run(&mut w, 4.0);
        let same = Traits::default();
        for b in &boxes {
            w.set_traits(*b, same);
            w.set_linear_velocity(*b, Vec3::ZERO);
            w.apply_impulse(*b, Vec3::ZERO);
        }
        w.set_gravity(at(0.0, -9.8));
        w.step(DT);
        assert_eq!(sleepers(&w, &boxes), 2);
        w.apply_impulse(boxes[1], at(3.0, 0.0));
        w.step(DT);
        assert_eq!(sleepers(&w, &boxes), 0);
        run(&mut w, 5.0);
        assert_eq!(sleepers(&w, &boxes), 2);
        w.set_gravity(at(0.0, 9.8));
        run(&mut w, 1.0);
        assert!(w.body(boxes[1]).unwrap().position().y > 4.0, "it fell up");
    }

    #[test]
    fn what_rides_or_drifts_or_may_not_sleep_stays_awake() {
        let (mut w, _, boxes) = pile(1);
        let lift = BodyDef::new(
            BodyKind::Kinematic,
            solid(Shape::Box {
                half: Vec3::new(0.5, 0.5, 0.5),
            }),
            at(5.0, 0.5),
        );
        let lift = w.add_body(lift).unwrap();
        let rider = BodyDef::new(
            BodyKind::Dynamic,
            solid(Shape::Box {
                half: Vec3::new(0.5, 0.5, 0.5),
            }),
            at(5.0, 1.5),
        );
        let rider = w.add_body(rider).unwrap();
        let mut slow = BodyDef::new(
            BodyKind::Dynamic,
            solid(Shape::Sphere { radius: 0.3 }),
            at(-9.0, 9.0),
        );
        slow.traits.gravity_scale = 0.0;
        slow.linear_velocity = at(0.01, 0.0);
        let slow = w.add_body(slow).unwrap();
        w.set_traits(
            boxes[0],
            Traits {
                sleeps: false,
                ..Traits::default()
            },
        );
        for i in 1..=300 {
            // A centimetre a second.
            let y = 0.5 + 0.01 * DT * i as f32;
            assert!(w.move_to(lift, at(5.0, y), Quat::IDENTITY, DT));
            w.step(DT);
        }
        for b in [rider, slow, boxes[0]] {
            assert!(!w.body(b).unwrap().asleep());
        }
        assert!((w.body(slow).unwrap().position().x + 8.95).abs() < 0.001);
        assert!(w.body(rider).unwrap().position().y > 1.53);
        // It stops, and so does what is on it; when it goes on, both do.
        w.halt(lift);
        run(&mut w, 2.0);
        assert!(w.body(rider).unwrap().asleep());
        let up = w.body(lift).unwrap().position() + at(0.0, 0.05);
        w.move_to(lift, up, Quat::IDENTITY, DT);
        w.step(DT);
        assert!(!w.body(rider).unwrap().asleep());
    }

    #[test]
    fn sleep_can_be_asked_for_and_ended() {
        let (mut w, floor, boxes) = pile(1);
        let mut high = BodyDef::new(
            BodyKind::Dynamic,
            solid(Shape::Box {
                half: Vec3::new(0.5, 0.5, 0.5),
            }),
            at(20.0, 9.0),
        );
        high.linear_velocity = at(0.0, 2.0);
        let high = w.add_body(high).unwrap();
        assert!(w.sleep(high) && !w.sleep(floor));
        run(&mut w, 1.0);
        assert_eq!(w.body(high).unwrap().position(), at(20.0, 9.0));
        w.wake(high);
        run(&mut w, 0.5);
        assert!(w.body(high).unwrap().position().y < 9.0);
        assert!(!w.body(boxes[0]).unwrap().stopped() || w.body(boxes[0]).unwrap().asleep());
    }

    /// `cargo test -p orbe-physics3d --release -- --ignored --nocapture resting`
    #[test]
    #[ignore = "prints times"]
    fn how_much_resting_saves() {
        let (mut w, _, _) = pile(0);
        for i in 0..1000 {
            let place = at((i % 100) as f32 * 1.5 - 75.0, 0.5 + (i / 100) as f32);
            w.add_body(BodyDef::new(
                BodyKind::Dynamic,
                solid(Shape::Box {
                    half: Vec3::new(0.5, 0.5, 0.5),
                }),
                place,
            ))
            .unwrap();
        }
        let time = |w: &mut World| {
            let start = std::time::Instant::now();
            run(w, 1.0);
            start.elapsed().as_secs_f64() * 1000.0 / 60.0
        };
        println!("awake: {:.2} ms a step", time(&mut w));
        run(&mut w, 8.0);
        let all: Vec<BodyId> = w.bodies.iter().map(|(h, _)| h).collect();
        println!(
            "asleep: {} of {}, {:.3} ms a step",
            sleepers(&w, &all),
            all.len() - 1,
            time(&mut w)
        );
    }
}
