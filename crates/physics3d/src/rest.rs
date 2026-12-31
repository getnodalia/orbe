// SPDX-License-Identifier: MIT
//! Bodies at rest: they fall asleep together with all they lean on, cost next to nothing, and wake
//! when something reaches them.

use crate::world::{Body, BodyId, BodyKind, World};
use orbe_core::Groups;
use std::collections::HashMap;

/// How long bodies have to be calm before they fall asleep, in seconds.
const CALM: f32 = 0.5;
/// How fast a calm body may still go, as the seconds gravity takes to give it that speed.
const SLOW: f32 = 0.005;
/// The same as a share of its size per second, where there is no gravity.
const CREEP: f32 = 0.005;
/// How fast a calm body may still turn, in radians per second.
const TURN: f32 = 0.05;

/// How near to sleep a body is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rest {
    /// For how long it has been calm.
    calm: f32,
    asleep: bool,
    /// Whether something that forces do not move was put where it is since the last step.
    stirred: bool,
}

impl Body {
    /// Whether it is at rest and left out of the simulation until something reaches it.
    pub fn asleep(&self) -> bool {
        self.rest.asleep
    }

    /// Whether forces move it now.
    pub(crate) fn awake(&self) -> bool {
        self.kind() == BodyKind::Dynamic && !self.rest.asleep
    }

    /// Whether it can change anything for others now.
    pub(crate) fn active(&self) -> bool {
        match self.kind() {
            BodyKind::Dynamic => !self.rest.asleep,
            BodyKind::Kinematic => self.rest.stirred || !self.stopped(),
            BodyKind::Static => self.rest.stirred,
        }
    }

    /// Lets it move again, or take part again when forces do not move it.
    pub(crate) fn rouse(&mut self) {
        self.rest = Rest {
            stirred: self.kind() != BodyKind::Dynamic,
            ..Rest::default()
        };
    }

    fn sleep(&mut self) {
        self.stop();
        self.rest = Rest {
            asleep: true,
            ..Rest::default()
        };
    }
}

impl World {
    /// Lets a sleeping body move again; whatever leans on it wakes with it at the next step.
    /// Whatever changes a body wakes it by itself.
    pub fn wake(&mut self, id: BodyId) {
        if let Some(b) = self.bodies.get_mut(id) {
            b.rouse();
        }
    }

    /// Stops a body that forces move and puts it to sleep, until something that moves touches it.
    /// Returns whether it was applied.
    pub fn sleep(&mut self, id: BodyId) -> bool {
        match self.bodies.get_mut(id) {
            Some(b) if b.kind() == BodyKind::Dynamic => {
                b.sleep();
                true
            }
            _ => false,
        }
    }

    /// Wakes a body and what touches it, because it is no longer what it was.
    pub(crate) fn disturb(&mut self, id: BodyId) {
        self.wake(id);
        for (a, b, _) in &self.contacts {
            let other = match (*a == id, *b == id) {
                (true, _) => *b,
                (_, true) => *a,
                _ => continue,
            };
            if let Some(b) = self.bodies.get_mut(other).filter(|b| b.asleep()) {
                b.rouse();
            }
        }
    }

    pub(crate) fn wake_all(&mut self) {
        let all: Vec<BodyId> = self.bodies.iter().map(|(h, _)| h).collect();
        for h in all {
            if let Some(b) = self.bodies.get_mut(h).filter(|b| b.asleep()) {
                b.rouse();
            }
        }
    }

    /// The bodies that touch or are tied, two by two.
    fn ties(&self) -> impl Iterator<Item = (BodyId, BodyId)> + '_ {
        let touching = self.contacts.iter().map(|(a, b, _)| (*a, *b));
        touching.chain(self.joints.iter().filter_map(|(_, j)| j.a.zip(j.b)))
    }

    /// Wakes the sleepers that something active touches or is tied to, and all that lean on them.
    /// Returns whether there were any.
    pub(crate) fn wake_reached(&mut self) -> bool {
        let is = |id: BodyId, what: fn(&Body) -> bool| self.bodies.get(id).is_some_and(what);
        let mut woken: Vec<BodyId> = Vec::new();
        for (a, b) in self.ties() {
            if is(a, Body::active) && is(b, Body::asleep) {
                woken.push(b);
            } else if is(b, Body::active) && is(a, Body::asleep) {
                woken.push(a);
            }
        }
        if woken.is_empty() {
            return false;
        }
        let mut beside: HashMap<BodyId, Vec<BodyId>> = HashMap::new();
        for (a, b) in self.ties() {
            if is(a, Body::asleep) && is(b, Body::asleep) {
                beside.entry(a).or_default().push(b);
                beside.entry(b).or_default().push(a);
            }
        }
        while let Some(id) = woken.pop() {
            if let Some(b) = self.bodies.get_mut(id).filter(|b| b.asleep()) {
                b.rouse();
                woken.extend(beside.remove(&id).into_iter().flatten());
            }
        }
        true
    }

    /// After a step of `dt` seconds, puts to sleep the bodies that have been calm for a while and
    /// lean on nothing that is not. `places` says where each of the `handles` is among them.
    pub(crate) fn settle(&mut self, handles: &[BodyId], places: &HashMap<BodyId, usize>, dt: f32) {
        let mut groups = Groups::new(handles.len());
        // Something in the air is never calm, however slow: it may be drifting on purpose.
        let mut held = vec![false; handles.len()];
        let mut restless = vec![false; handles.len()];
        let mark = |list: &mut Vec<bool>, at: usize| {
            if let Some(slot) = list.get_mut(at) {
                *slot = true;
            }
        };
        let state = |id: BodyId| {
            let body = self.bodies.get(id)?;
            Some((*places.get(&id)?, body.awake(), body.active()))
        };
        for (a, b) in self.ties() {
            let (Some((i, a_awake, a_active)), Some((j, b_awake, b_active))) = (state(a), state(b))
            else {
                continue;
            };
            mark(&mut held, i);
            mark(&mut held, j);
            match (a_awake, b_awake) {
                (true, true) => groups.join(i, j),
                (true, false) if b_active => mark(&mut restless, i),
                (false, true) if a_active => mark(&mut restless, j),
                _ => {}
            }
        }
        for (_, j) in self.joints.iter() {
            for at in [j.a, j.b]
                .into_iter()
                .flatten()
                .filter_map(|id| places.get(&id))
            {
                mark(&mut held, *at);
                if j.driven() {
                    mark(&mut restless, *at);
                }
            }
        }

        let pull = self.gravity().length();
        let mut calm = vec![f32::INFINITY; handles.len()];
        for (i, &h) in handles.iter().enumerate() {
            let Some(b) = self.bodies.get_mut(h) else {
                continue;
            };
            b.rest.stirred = false;
            if !b.awake() {
                continue;
            }
            let of = |list: &[bool]| list.get(i).copied().unwrap_or_default();
            let creep = if b.slim.is_finite() { b.slim } else { 0.0 } * CREEP;
            let (speed, turn) = b.pace();
            let slow = of(&held) && speed <= (pull * SLOW).max(creep) && turn <= TURN;
            b.rest.calm = if b.traits().sleeps && !of(&restless) && (slow || b.stopped()) {
                b.rest.calm + dt
            } else {
                0.0
            };
            if let Some(least) = calm.get_mut(groups.of(i)) {
                *least = least.min(b.rest.calm);
            }
        }
        for (i, &h) in handles.iter().enumerate() {
            let rests = calm.get(groups.of(i)).is_some_and(|c| *c >= CALM);
            if let Some(b) = self.bodies.get_mut(h).filter(|b| rests && b.awake()) {
                b.sleep();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BodyDef, Piece, Shape, Traits};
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
