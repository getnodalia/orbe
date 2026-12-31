// SPDX-License-Identifier: MIT
//! Bodies so fast that they would pass each other between one step and the next: where they
//! meet on the way counts as a contact already, so that the solver lets them come just that far.

use crate::collide::{Gap, Manifold};
use crate::query::meets;
use crate::shape::Placed;
use crate::world::{meet, Body, BodyKind};
use orbe_math::Vec2;

/// Two shapes of two bodies that touch, or that will before the step is over.
pub(crate) struct Met {
    pub(crate) manifold: Manifold,
    /// How far they are from each other yet, along the normal.
    pub(crate) away: f32,
    /// How far each body goes before they meet.
    pub(crate) gone: (Vec2, Vec2),
}

/// A shape and its bounds.
type Bounded = (Placed, (Vec2, Vec2));

impl Met {
    pub(crate) fn now(manifold: Manifold) -> Met {
        Met {
            manifold,
            away: 0.0,
            gone: (Vec2::ZERO, Vec2::ZERO),
        }
    }

    /// Where two bodies that do not touch, each with its shapes, first meet in the next `dt`
    /// seconds; `None` when they are slow enough to be seen touching by then.
    pub(crate) fn ahead(
        (a, pa): (&Body, &[Bounded]),
        (b, pb): (&Body, &[Bounded]),
        dt: f32,
    ) -> Option<Met> {
        // Something that stays put stops what is fast by itself: see `World::free_way`.
        if a.kind() != BodyKind::Dynamic || b.kind() != BodyKind::Dynamic {
            return None;
        }
        let (by_a, by_b) = (a.way(dt), b.way(dt));
        let motion = by_a - by_b;
        if !(motion.x.is_finite() && motion.y.is_finite())
            || motion.length() <= a.slim.min(b.slim) * 0.5
        {
            return None;
        }
        let (least, most) = (
            Vec2::new(motion.x.min(0.0), motion.y.min(0.0)),
            Vec2::new(motion.x.max(0.0), motion.y.max(0.0)),
        );
        let mut best: Option<(f32, Gap)> = None;
        // What stops one way only is seen from the side of what comes to it.
        for (p, own) in pa.iter().filter(|(p, _)| p.one_way.is_none()) {
            let swept = (own.0 + least, own.1 + most);
            for (q, _) in pb.iter().filter(|(_, other)| meet(swept, *other)) {
                let hit = meets(p, motion, q, 0.0);
                best = best.filter(|b| hit.is_none_or(|h| b.0 <= h.0)).or(hit);
            }
        }
        let (part, gap) = best?;
        // `gap` was found as if only the first one moved.
        let point = gap.point + gap.normal * gap.distance.max(0.0) + by_b * part;
        Some(Met {
            manifold: Manifold::one(gap.normal, point, 0.0),
            away: (motion.dot(gap.normal) * part).max(0.0),
            gone: (by_a * part, by_b * part),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{BodyDef, BodyId, BodyKind, Shape, World};
    use orbe_math::Vec2;

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    const BALL: Shape = Shape::Circle { radius: 3.0 };

    fn put(w: &mut World, shape: Shape, at: Vec2, speed: Vec2, bouncy: f32) -> BodyId {
        let mut def = BodyDef::new(BodyKind::Dynamic, shape, at);
        def.linear_velocity = speed;
        def.traits.restitution = bouncy;
        w.add_body(def).unwrap()
    }

    #[test]
    fn two_fast_bodies_do_not_pass_through_each_other() {
        for (one, two) in [(4e3, -4e3), (4e3, 0.0), (0.0, -9e3), (6e3, 1e3)] {
            for bouncy in [0.0, 1.0] {
                let mut w = World::new(Vec2::ZERO);
                let a = put(&mut w, BALL, v(-200.0, 0.0), v(one, 0.0), bouncy);
                let b = put(&mut w, BALL, v(200.0, 0.0), v(two, 0.0), bouncy);
                let mut touched = false;
                for _ in 0..30 {
                    w.step(1.0 / 60.0);
                    touched |= !w.contacts().is_empty();
                }
                let (xa, xb) = (w.body(a).unwrap(), w.body(b).unwrap());
                let what = format!("{one} {two} {bouncy}");
                assert!(touched, "{what}");
                assert!(xa.position().x < xb.position().x, "{what}");
                let (va, vb) = (xa.linear_velocity().x, xb.linear_velocity().x);
                // Both weigh the same: what they carry together stays.
                assert!((va + vb - one - two).abs() < 1.0, "{what}");
                let wanted = (one - two) * bouncy;
                assert!((vb - va - wanted).abs() < 0.02 * (one - two), "{what}");
            }
        }
    }

    #[test]
    fn a_bullet_wakes_and_knocks_over_a_thin_plank() {
        let mut w = World::new(v(0.0, 900.0));
        let ground = Shape::Box {
            half: v(500.0, 10.0),
        };
        w.add_body(BodyDef::new(BodyKind::Static, ground, v(0.0, 10.0)))
            .unwrap();
        let plank = Shape::Box { half: v(3.0, 40.0) };
        let plank = put(&mut w, plank, v(0.0, -40.0), Vec2::ZERO, 0.0);
        for _ in 0..200 {
            w.step(1.0 / 60.0);
        }
        assert!(w.body(plank).unwrap().asleep());
        put(&mut w, BALL, v(-300.0, -70.0), v(9e3, 0.0), 0.0);
        for _ in 0..90 {
            w.step(1.0 / 60.0);
        }
        assert!(w.body(plank).unwrap().angle().abs() > 1.0);
    }

    #[test]
    fn bodies_that_only_come_near_do_not_touch() {
        let mut w = World::new(Vec2::ZERO);
        let a = put(&mut w, BALL, v(-200.0, 0.0), v(4e3, 0.0), 0.0);
        put(&mut w, BALL, v(200.0, 7.0), v(-4e3, 0.0), 0.0);
        for _ in 0..30 {
            w.step(1.0 / 60.0);
            assert!(w.contacts().is_empty());
        }
        assert_eq!(w.body(a).unwrap().linear_velocity(), v(4e3, 0.0));
    }
}
