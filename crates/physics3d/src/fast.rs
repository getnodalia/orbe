// SPDX-License-Identifier: MIT
//! Bodies so fast that they would pass each other between one step and the next: where they
//! meet on the way counts as a contact already, so that the solver lets them come just that far.

use crate::collide::Manifold;
use crate::query::meets;
use crate::shape::{joined, meet, Placed};
use crate::world::{Body, BodyKind};
use orbe_math::Vec3;

/// Two shapes of two bodies that touch, or that will before the step is over.
pub(crate) struct Met {
    pub(crate) manifold: Manifold,
    /// How far they are from each other yet, along the normal.
    pub(crate) away: f32,
    /// How far each body goes before they meet.
    pub(crate) gone: (Vec3, Vec3),
}

impl Met {
    pub(crate) fn now(manifold: Manifold) -> Met {
        Met {
            manifold,
            away: 0.0,
            gone: (Vec3::ZERO, Vec3::ZERO),
        }
    }

    /// Where two bodies that do not touch, each with its shapes, first meet in the next `dt`
    /// seconds; `None` when they are slow enough to be seen touching by then.
    pub(crate) fn ahead(
        (a, pa): (&Body, &[Placed]),
        (b, pb): (&Body, &[Placed]),
        dt: f32,
    ) -> Option<Met> {
        // Something that stays put stops what is fast by itself: see `World::free_way`.
        if a.kind() != BodyKind::Dynamic || b.kind() != BodyKind::Dynamic {
            return None;
        }
        let (by_a, by_b) = (a.way(dt), b.way(dt));
        let motion = by_a - by_b;
        if !motion.is_finite() || motion.length() <= a.slim.min(b.slim) * 0.5 {
            return None;
        }
        let mut best: Option<(f32, crate::collide::Gap)> = None;
        for p in pa {
            let own = p.bounds();
            let swept = joined(own, (own.0 + motion, own.1 + motion));
            for q in pb.iter().filter(|q| meet(swept, q.bounds())) {
                let hit = meets(p, motion, q, 0.0);
                best = best.filter(|b| hit.is_none_or(|h| b.0 <= h.0)).or(hit);
            }
        }
        let (part, gap) = best?;
        // `gap` was found as if only the first one moved.
        let point = gap.point + gap.normal * gap.distance.max(0.0) + by_b * part;
        Some(Met {
            manifold: Manifold::reached(gap.normal, point)?,
            away: (motion.dot(gap.normal) * part).max(0.0),
            gone: (by_a * part, by_b * part),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{BodyDef, BodyId, BodyKind, Piece, Shape, Traits, World};
    use orbe_math::{Quat, Vec3};

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    const BALL: Shape = Shape::Sphere { radius: 0.1 };

    fn put(w: &mut World, shape: Shape, at: Vec3, speed: Vec3, bouncy: f32) -> BodyId {
        let mut def = BodyDef::new(BodyKind::Dynamic, vec![Piece::new(shape).unwrap()], at);
        def.linear_velocity = speed;
        def.traits = Traits {
            restitution: bouncy,
            ..Traits::default()
        };
        w.add_body(def).unwrap()
    }

    fn carried(w: &World, ids: &[BodyId]) -> Vec3 {
        ids.iter()
            .filter_map(|&id| w.body(id))
            .fold(Vec3::ZERO, |sum, b| sum + b.linear_velocity() * b.mass())
    }

    #[test]
    fn two_fast_bodies_do_not_pass_through_each_other() {
        for (one, two) in [(300.0, -300.0), (300.0, 0.0), (0.0, -900.0), (500.0, 100.0)] {
            for bouncy in [0.0, 1.0] {
                let mut w = World::new(Vec3::ZERO);
                let a = put(&mut w, BALL, v(-10.0, 0.0, 0.0), v(one, 0.0, 0.0), bouncy);
                let b = put(&mut w, BALL, v(10.0, 0.0, 0.0), v(two, 0.0, 0.0), bouncy);
                let before = carried(&w, &[a, b]);
                let mut touched = false;
                for _ in 0..30 {
                    w.step(1.0 / 60.0);
                    touched |= !w.contacts().is_empty();
                }
                let (xa, xb) = (w.body(a).unwrap(), w.body(b).unwrap());
                let what = format!("{one} {two} {bouncy}");
                assert!(touched, "{what}");
                assert!(xa.position().x < xb.position().x, "{what}");
                assert!((carried(&w, &[a, b]) - before).length() < 0.01, "{what}");
                let apart = xb.linear_velocity().x - xa.linear_velocity().x;
                let wanted = (one - two) * bouncy;
                assert!(
                    (apart - wanted).abs() < 0.02 * (one - two),
                    "{what}: {apart}"
                );
            }
        }
    }

    #[test]
    fn a_bullet_knocks_over_a_thin_plate_and_wakes_it() {
        let mut w = World::new(v(0.0, -10.0, 0.0));
        let ground = Piece::new(Shape::Box {
            half: v(50.0, 1.0, 50.0),
        });
        w.add_body(BodyDef::new(
            BodyKind::Static,
            vec![ground.unwrap()],
            v(0.0, -1.0, 0.0),
        ))
        .unwrap();
        let plate = Shape::Box {
            half: v(0.05, 1.0, 1.0),
        };
        let plate = put(&mut w, plate, v(0.0, 1.0, 0.0), Vec3::ZERO, 0.0);
        for _ in 0..200 {
            w.step(1.0 / 60.0);
        }
        assert!(w.body(plate).unwrap().rotation().rotate(Vec3::Y).y > 0.99);
        let bullet = put(&mut w, BALL, v(-20.0, 1.8, 0.0), v(900.0, 0.0, 0.0), 0.0);
        for _ in 0..120 {
            w.step(1.0 / 60.0);
        }
        let plate = w.body(plate).unwrap();
        assert!(plate.rotation().rotate(Vec3::Y).y < 0.5, "{plate:?}");
        assert!(w.body(bullet).unwrap().linear_velocity().x < 400.0);
    }

    #[test]
    fn bodies_that_only_come_near_do_not_touch() {
        let mut w = World::new(Vec3::ZERO);
        let a = put(&mut w, BALL, v(-10.0, 0.0, 0.0), v(300.0, 0.0, 0.0), 0.0);
        let b = put(&mut w, BALL, v(10.0, 0.25, 0.0), v(-300.0, 0.0, 0.0), 0.0);
        for _ in 0..30 {
            w.step(1.0 / 60.0);
            assert!(w.contacts().is_empty());
        }
        assert_eq!(w.body(a).unwrap().linear_velocity(), v(300.0, 0.0, 0.0));
        assert_eq!(w.body(b).unwrap().linear_velocity(), v(-300.0, 0.0, 0.0));
    }

    /// The turning a body carries, which nothing changes when nothing pushes it.
    fn spin(w: &World, id: BodyId, half: Vec3) -> (Vec3, f32) {
        let b = w.body(id).unwrap();
        let m = b.mass() / 3.0;
        let (x, y, z) = (half.x * half.x, half.y * half.y, half.z * half.z);
        let own = b.rotation().conjugate().rotate(b.angular_velocity());
        let held = v(
            own.x * m * (y + z),
            own.y * m * (x + z),
            own.z * m * (x + y),
        );
        (b.rotation().rotate(held), held.dot(own) * 0.5)
    }

    #[test]
    fn a_racket_turns_over_and_a_top_does_not() {
        let half = v(1.0, 0.1, 0.4);
        // Around its longest and shortest sides it is steady; around the one in between, not.
        for (axis, turns_over) in [(Vec3::X, false), (Vec3::Z, true), (Vec3::Y, false)] {
            let mut w = World::new(Vec3::ZERO);
            let id = put(&mut w, Shape::Box { half }, Vec3::ZERO, Vec3::ZERO, 0.0);
            let nudge = v(0.05, 0.05, 0.05);
            assert!(w.set_angular_velocity(id, axis * 8.0 + nudge));
            let (held, energy) = spin(&w, id, half);
            let mut least = 1.0_f32;
            for _ in 0..600 {
                w.step(1.0 / 60.0);
                let now = w.body(id).unwrap().rotation().rotate(axis);
                least = least.min(now.dot(axis));
            }
            assert_eq!(least < -0.8, turns_over, "{axis:?} {least}");
            let (after, left) = spin(&w, id, half);
            assert!((after - held).length() < held.length() * 0.15, "{axis:?}");
            assert!(
                left <= energy * 1.01 && left > energy * 0.7,
                "{axis:?} {left} {energy}"
            );
        }
        // A ball has no longer side to turn over.
        let mut w = World::new(Vec3::ZERO);
        let id = put(&mut w, BALL, Vec3::ZERO, Vec3::ZERO, 0.0);
        assert!(w.set_angular_velocity(id, v(3.0, 4.0, 5.0)));
        w.step(1.0 / 60.0);
        let w = w.body(id).unwrap();
        assert!((w.angular_velocity() - v(3.0, 4.0, 5.0)).length() < 1e-4);
        assert_ne!(w.rotation(), Quat::IDENTITY);
    }
}
