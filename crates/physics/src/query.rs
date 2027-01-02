// SPDX-License-Identifier: MIT
//! Asking the world what is where, and moving a character through it.

use crate::collide::{gap, Gap};
use crate::shape::{Piece, Placed, Shape};
use crate::world::{bounds_of, finite_vec, meet, Body, BodyId, BodyKind, World};
use orbe_math::Vec2;

/// Most tries to find where a moving shape first touches another.
const TRIES: usize = 32;
/// How close to touching counts as touching.
const NEAR: f32 = 1e-3;

/// What a ray or a moving shape met.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The body.
    pub body: BodyId,
    /// How much of the way was free, from 0 to 1.
    pub fraction: f32,
    /// Where they touch.
    pub point: Vec2,
    /// Unit vector out of the body met.
    pub normal: Vec2,
}

/// How a character moves in [`World::walk`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walk {
    /// The way up; `None` for a game seen from above, where every surface is a wall.
    pub up: Option<Vec2>,
    /// The steepest slope that counts as floor, in radians.
    pub steepest: f32,
    /// How far below its feet it looks for the floor it was on, to follow it down a slope.
    pub snap: f32,
    /// The distance it keeps from everything.
    pub margin: f32,
    /// Most surfaces it slides along in one move.
    pub slides: u32,
    /// Whether it stays where it is on a slope while it does not walk.
    pub stays: bool,
    /// Whether it walks at the same speed uphill and downhill.
    pub steady: bool,
    /// Whether a ceiling only turns it aside instead of stopping it.
    pub glances: bool,
}

impl Default for Walk {
    fn default() -> Walk {
        Walk {
            up: Some(Vec2::new(0.0, -1.0)),
            steepest: std::f32::consts::FRAC_PI_4,
            snap: 1.0,
            margin: 0.08,
            slides: 4,
            stays: true,
            steady: false,
            glances: true,
        }
    }
}

/// How a move of [`World::walk`] ended.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Walked {
    /// The speed left after what it met.
    pub velocity: Vec2,
    /// The floor it stands on: the body and the way out of it.
    pub floor: Option<(BodyId, Vec2)>,
    /// The way out of the wall it touches.
    pub wall: Option<Vec2>,
    /// Whether it touches a ceiling.
    pub ceiling: bool,
    /// Everything it met, in order.
    pub hits: Vec<Hit>,
}

/// How far along `motion` the shape goes before it is `skin` away from `other`: the share of the
/// way and the gap there. `None` when it never comes that close, or is moving away.
pub(crate) fn meets(shape: &Placed, motion: Vec2, other: &Placed, skin: f32) -> Option<(f32, Gap)> {
    let long = motion.length();
    let mut t = 0.0_f32;
    for _ in 0..TRIES {
        let g = gap(&shape.moved(motion * t), other)?;
        // How much closer it gets over the whole way, towards where the other is now.
        let closing = motion.dot(g.normal);
        if closing <= long * 1e-4 {
            return None;
        }
        if t == 0.0 {
            let stops = other.one_way.is_none_or(|w| {
                motion.dot(w.direction) > 0.0
                    && g.normal.dot(w.direction) > 0.0
                    && g.distance >= -w.margin.max(NEAR)
            });
            if !stops {
                return None;
            }
        }
        if g.distance <= skin + NEAR {
            return Some((t, g));
        }
        t += (g.distance - skin) / closing;
        if t > 1.0 {
            return None;
        }
    }
    let g = gap(&shape.moved(motion * t), other)?;
    Some((t, g))
}

impl World {
    /// The first body on the layers of `mask` that the shapes of `placed` meet on their way along
    /// `motion`, when `keep` allows it. They stop `skin` away from it.
    fn sweep(
        &self,
        placed: &[Placed],
        motion: Vec2,
        skin: f32,
        mask: u32,
        keep: &dyn Fn(BodyId, &Body) -> bool,
    ) -> Option<Hit> {
        if !motion.is_finite() || motion.length() <= 0.0 {
            return None;
        }
        let (lo, hi) = bounds_of(placed.iter().copied());
        let (pad, least, most) = (
            Vec2::new(skin + NEAR, skin + NEAR),
            Vec2::new(motion.x.min(0.0), motion.y.min(0.0)),
            Vec2::new(motion.x.max(0.0), motion.y.max(0.0)),
        );
        let swept = (lo + least - pad, hi + most + pad);
        let mut best: Option<Hit> = None;
        for (id, body) in self.bodies.iter() {
            if body.traits().layer & mask == 0 || !keep(id, body) {
                continue;
            }
            for other in body.placed() {
                if !meet(swept, other.bounds()) {
                    continue;
                }
                for shape in placed {
                    let Some((t, g)) = meets(shape, motion, &other, skin) else {
                        continue;
                    };
                    if best.is_none_or(|h| t < h.fraction) {
                        best = Some(Hit {
                            body: id,
                            fraction: t.clamp(0.0, 1.0),
                            point: g.point + g.normal * g.distance.max(0.0),
                            normal: -g.normal,
                        });
                    }
                }
            }
        }
        best
    }

    /// The share of `motion` a dynamic body can move before it is `deep` inside one that stays
    /// put, for the next step to push it out.
    pub(crate) fn free_way(&self, id: BodyId, body: &Body, motion: Vec2, deep: f32) -> f32 {
        let placed: Vec<Placed> = body.placed().collect();
        let mask = body.traits().mask;
        // Touching already is the solver's business; this is for what is still ahead.
        self.sweep(&placed, motion, -deep, mask, &|other, b| {
            other != id && b.kind() != BodyKind::Dynamic && !touches(&placed, b)
        })
        .map_or(1.0, |h| h.fraction)
    }

    /// The first body on the layers of `mask` on the straight way from `from` to `to`, other than
    /// those in `skip`. Bodies that `from` is inside of are not seen.
    pub fn ray(&self, from: Vec2, to: Vec2, mask: u32, skip: &[BodyId]) -> Option<Hit> {
        if !finite_vec(from) || !finite_vec(to) {
            return None;
        }
        let point = Placed::new(&Piece::from(Shape::Circle { radius: 0.0 }), from, 0.0);
        self.sweep(&[point], to - from, 0.0, mask, &|id, b| {
            !skip.contains(&id) && !touches(&[point], b)
        })
    }

    /// A body on the layers of `mask` that `at` is inside of, other than those in `skip`.
    pub fn around(&self, at: Vec2, mask: u32, skip: &[BodyId]) -> Option<BodyId> {
        if !finite_vec(at) {
            return None;
        }
        let point = [Placed::new(
            &Piece::from(Shape::Circle { radius: 0.0 }),
            at,
            0.0,
        )];
        self.bodies
            .iter()
            .find(|(id, b)| {
                b.traits().layer & mask != 0 && !skip.contains(id) && touches(&point, b)
            })
            .map(|(id, _)| id)
    }

    /// The first body on the layers of `mask` that `pieces`, standing at `position` turned by
    /// `angle`, meet when they move along `motion`, other than those in `skip`.
    pub fn cast(
        &self,
        pieces: &[Piece],
        position: Vec2,
        angle: f32,
        motion: Vec2,
        mask: u32,
        skip: &[BodyId],
    ) -> Option<Hit> {
        let placed: Vec<Placed> = pieces
            .iter()
            .map(|p| Placed::new(p, position, angle))
            .collect();
        self.sweep(&placed, motion, 0.0, mask, &|id, _| !skip.contains(&id))
    }

    /// Moves a kinematic body by `velocity` for `dt` seconds, sliding along what stops it.
    /// `floor` is what it stood on after the last move, whose own movement it follows.
    /// `None` when there is no such body or a number is not usable.
    pub fn walk(
        &mut self,
        id: BodyId,
        velocity: Vec2,
        dt: f32,
        floor: Option<BodyId>,
        how: &Walk,
    ) -> Option<Walked> {
        let body = self
            .bodies
            .get(id)
            .filter(|b| b.kind() == BodyKind::Kinematic)?;
        if !velocity.is_finite() || !dt.is_finite() || dt <= 0.0 {
            return None;
        }
        let up = how.up.and_then(Vec2::normalized);
        let (mask, start) = (body.traits().mask, body.position());
        let margin = if how.margin.is_finite() {
            how.margin.clamp(NEAR, 100.0)
        } else {
            NEAR
        };
        let mut shapes: Vec<Placed> = body.placed().collect();
        let mut at = start;
        let mut shift = |by: Vec2, shapes: &mut Vec<Placed>| {
            at = at + by;
            for s in shapes.iter_mut() {
                *s = s.moved(by);
            }
        };

        // What carries it goes first.
        let ridden = floor.filter(|_| up.is_some()).and_then(|f| {
            let b = self.bodies.get(f)?;
            Some((f, b.velocity_at(start) * dt))
        });
        if let Some((under, by)) = ridden {
            let hit = self.sweep(&shapes, by, margin, mask, &|o, _| o != id && o != under);
            shift(by * hit.map_or(1.0, |h| h.fraction), &mut shapes);
        }
        for _ in 0..4 {
            let Some(out) = self.way_out(id, &shapes, mask, margin) else {
                break;
            };
            shift(out, &mut shapes);
        }

        let mut done = Walked {
            velocity,
            ..Walked::default()
        };
        let mut left = velocity * dt;
        let mut met: Vec<Vec2> = Vec::new();
        for turn in 0..how.slides.clamp(1, 32) {
            let Some(hit) = self.sweep(&shapes, left, margin, mask, &|o, _| o != id) else {
                shift(left, &mut shapes);
                break;
            };
            shift(left * hit.fraction, &mut shapes);
            left = left * (1.0 - hit.fraction);
            done.hits.push(hit);
            let n = hit.normal;
            let slide = |v: Vec2| v - n * v.dot(n).min(0.0);
            let tilt = up.map(|u| n.dot(u).clamp(-1.0, 1.0).acos());
            match (up, tilt) {
                (Some(u), Some(tilt)) if tilt <= how.steepest + 0.01 => {
                    done.floor = Some((hit.body, n));
                    let across = |v: Vec2| v - u * v.dot(u);
                    if done.velocity.dot(u) <= 0.0 {
                        done.velocity = across(done.velocity);
                        let level = across(left);
                        left = if level.length() > 1e-5 {
                            // Along the slope, as far as the walk goes or as far as it is level.
                            let slope = level - n * level.dot(n);
                            match slope.normalized().filter(|_| how.steady) {
                                Some(dir) => dir * level.length(),
                                None => slope,
                            }
                        } else if how.stays && (turn == 0 || across(velocity).length() < 1e-3) {
                            Vec2::ZERO
                        } else {
                            slide(left)
                        };
                    } else {
                        left = slide(left);
                    }
                }
                (Some(u), Some(tilt)) if tilt >= std::f32::consts::PI - how.steepest - 0.01 => {
                    done.ceiling = true;
                    if how.glances {
                        done.velocity = slide(done.velocity);
                        left = slide(left);
                    } else {
                        done.velocity = done.velocity - u * done.velocity.dot(u).max(0.0);
                        left = Vec2::ZERO;
                    }
                }
                (up, _) => {
                    done.wall = Some(n);
                    // Walking into a steep slope does not climb it.
                    let along = |v: Vec2| {
                        let turned = slide(v);
                        match up.filter(|u| v.dot(*u) <= 1e-5) {
                            Some(u) => turned - u * turned.dot(u).max(0.0),
                            None => turned,
                        }
                    };
                    done.velocity = along(done.velocity);
                    left = along(left);
                }
            }
            // Between two surfaces there is no way on.
            if met.iter().any(|m| left.dot(*m) < -1e-5) || left.length() <= 1e-5 {
                break;
            }
            met.push(n);
        }

        // Follow the floor down instead of flying off it.
        if let Some(u) = up.filter(|u| {
            done.floor.is_none() && floor.is_some() && how.snap > 0.0 && velocity.dot(*u) <= 1e-3
        }) {
            let snap = u * -how.snap.min(1.0e4);
            if let Some(hit) = self.sweep(&shapes, snap, margin, mask, &|o, _| o != id) {
                if hit.normal.dot(u).clamp(-1.0, 1.0).acos() <= how.steepest + 0.01 {
                    shift(snap * hit.fraction, &mut shapes);
                    done.floor = Some((hit.body, hit.normal));
                    done.velocity = done.velocity - u * done.velocity.dot(u);
                }
            }
        }
        let angle = self.bodies.get(id)?.angle();
        self.move_to(id, at, angle, dt).then_some(done)
    }

    /// The shortest way out of the body the shapes are deepest inside of.
    fn way_out(&self, id: BodyId, shapes: &[Placed], mask: u32, margin: f32) -> Option<Vec2> {
        let around = bounds_of(shapes.iter().copied());
        let mut worst: Option<Gap> = None;
        for (other, body) in self.bodies.iter() {
            if other == id || body.traits().layer & mask == 0 || !meet(around, body.bounds()) {
                continue;
            }
            for p in body.placed().filter(|p| p.one_way.is_none()) {
                for g in shapes.iter().filter_map(|s| gap(s, &p)) {
                    if g.distance < 0.0 && worst.is_none_or(|w| g.distance < w.distance) {
                        worst = Some(g);
                    }
                }
            }
        }
        worst.map(|g| g.normal * (g.distance - margin))
    }
}

/// Whether any of the shapes overlaps the body.
fn touches(shapes: &[Placed], body: &Body) -> bool {
    body.placed().any(|p| {
        shapes
            .iter()
            .any(|s| gap(s, &p).is_some_and(|g| g.distance < 0.0))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::{Hull, OneWay};
    use crate::world::BodyDef;

    const DT: f32 = 1.0 / 60.0;

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    fn put(w: &mut World, kind: BodyKind, shape: Shape, at: Vec2) -> BodyId {
        w.add_body(BodyDef::new(kind, shape, at)).unwrap()
    }

    fn boxed(x: f32, y: f32) -> Shape {
        Shape::Box { half: v(x, y) }
    }

    /// A character of 20 by 40 with round ends.
    fn hero(w: &mut World, at: Vec2) -> BodyId {
        let shape = Shape::Capsule {
            a: v(0.0, -10.0),
            b: v(0.0, 10.0),
            radius: 10.0,
        };
        put(w, BodyKind::Kinematic, shape, at)
    }

    /// Walks for `frames` with gravity, at `speed` to the right.
    fn go(w: &mut World, id: BodyId, speed: f32, frames: usize, how: &Walk) -> Walked {
        let mut last = Walked::default();
        for _ in 0..frames {
            let vel = v(speed, last.velocity.y + 980.0 * DT);
            let floor = last.floor.map(|f| f.0);
            last = w.walk(id, vel, DT, floor, how).unwrap();
        }
        last
    }

    #[test]
    fn a_ray_finds_the_nearest_body_and_its_side() {
        let mut w = World::new(Vec2::ZERO);
        let near = put(&mut w, BodyKind::Static, boxed(1.0, 5.0), v(10.0, 0.0));
        let far = put(&mut w, BodyKind::Static, boxed(1.0, 5.0), v(20.0, 0.0));
        let hit = w.ray(v(0.0, 1.0), v(30.0, 1.0), 1, &[]).unwrap();
        assert_eq!(hit.body, near);
        assert!((hit.point - v(9.0, 1.0)).length() < 0.01, "{hit:?}");
        assert!((hit.normal - v(-1.0, 0.0)).length() < 1e-4);
        assert!((hit.fraction - 0.3).abs() < 1e-3);
        assert_eq!(
            w.ray(v(0.0, 1.0), v(30.0, 1.0), 1, &[near]).unwrap().body,
            far
        );
        assert!(w.ray(v(0.0, 1.0), v(8.0, 1.0), 1, &[]).is_none());
        assert!(w.ray(v(0.0, 9.0), v(30.0, 9.0), 1, &[]).is_none());
        assert!(w.ray(v(0.0, 1.0), v(30.0, 1.0), 2, &[]).is_none());
        // From inside one, it sees the next.
        assert_eq!(w.ray(v(10.0, 0.0), v(30.0, 0.0), 1, &[]).unwrap().body, far);
        assert!(w.ray(v(f32::NAN, 0.0), v(30.0, 0.0), 1, &[]).is_none());
        assert!(w.ray(v(1.0, 0.0), v(1.0, 0.0), 1, &[]).is_none());
    }

    #[test]
    fn a_moving_shape_stops_where_it_first_touches() {
        let mut w = World::new(Vec2::ZERO);
        let ball = put(
            &mut w,
            BodyKind::Static,
            Shape::Circle { radius: 2.0 },
            v(10.0, 0.0),
        );
        let probe = [Piece::from(Shape::Circle { radius: 1.0 })];
        let hit = w
            .cast(&probe, v(0.0, 0.0), 0.0, v(20.0, 0.0), 1, &[])
            .unwrap();
        assert_eq!(hit.body, ball);
        assert!((hit.fraction - 0.35).abs() < 1e-3);
        // Off centre: radii of 3 meet 1.8 aside, at 2.4 before the centre.
        let hit = w
            .cast(&probe, v(0.0, 1.8), 0.0, v(20.0, 0.0), 1, &[])
            .unwrap();
        assert!((hit.fraction * 20.0 - 7.6).abs() < 0.01, "{hit:?}");
        assert!((hit.normal - v(-0.8, 0.6)).length() < 1e-2);
        assert!(w
            .cast(&probe, v(0.0, 3.1), 0.0, v(20.0, 0.0), 1, &[])
            .is_none());
    }

    #[test]
    fn a_character_falls_stands_and_is_stopped_by_a_wall() {
        let mut w = World::new(Vec2::ZERO);
        let ground = put(&mut w, BodyKind::Static, boxed(500.0, 10.0), v(0.0, 110.0));
        put(&mut w, BodyKind::Static, boxed(10.0, 100.0), v(100.0, 0.0));
        let id = hero(&mut w, v(0.0, 0.0));
        let how = Walk::default();
        let end = go(&mut w, id, 0.0, 60, &how);
        assert_eq!(end.floor.unwrap().0, ground);
        assert_eq!(end.velocity, Vec2::ZERO);
        let p = w.body(id).unwrap().position();
        assert!((p.y - 80.0).abs() < 0.2 && p.x.abs() < 1e-3, "{p:?}");
        let end = go(&mut w, id, 200.0, 60, &how);
        let p = w.body(id).unwrap().position();
        assert!(
            (p.x - 80.0).abs() < 0.2 && (p.y - 80.0).abs() < 0.2,
            "{p:?}"
        );
        assert!(end.floor.is_some());
        assert!((end.wall.unwrap() - v(-1.0, 0.0)).length() < 1e-3);
        assert!(end.velocity.x.abs() < 1e-3);
    }

    #[test]
    fn a_character_walks_up_a_slope_but_not_a_steep_one() {
        for (rise, climbs) in [(50.0, true), (200.0, false)] {
            let mut w = World::new(Vec2::ZERO);
            put(&mut w, BodyKind::Static, boxed(500.0, 10.0), v(0.0, 110.0));
            let hull =
                Hull::new(&[v(50.0, 100.0), v(150.0, 100.0 - rise), v(150.0, 100.0)]).unwrap();
            put(&mut w, BodyKind::Static, Shape::Polygon(hull), Vec2::ZERO);
            let id = hero(&mut w, v(0.0, 79.0));
            let how = Walk::default();
            let end = go(&mut w, id, 120.0, 60, &how);
            let p = w.body(id).unwrap().position();
            assert_eq!(p.x > 90.0, climbs, "{p:?}");
            assert_eq!(p.y < 65.0, climbs, "{p:?}");
            assert!(end.floor.is_some(), "{end:?}");
            // Standing still, it does not slide down.
            go(&mut w, id, 0.0, 60, &how);
            let q = w.body(id).unwrap().position();
            assert!((p - q).length() < 0.5, "{p:?} {q:?}");
            // And it follows the slope down without leaving it.
            if climbs {
                let how = Walk { snap: 8.0, ..how };
                let mut last = go(&mut w, id, 0.0, 2, &how);
                for _ in 0..30 {
                    let vel = v(-150.0, last.velocity.y + 980.0 * DT);
                    last = w.walk(id, vel, DT, last.floor.map(|f| f.0), &how).unwrap();
                    assert!(last.floor.is_some());
                }
            }
        }
    }

    #[test]
    fn a_character_rides_a_lift_and_jumps_through_a_ledge() {
        let mut w = World::new(Vec2::ZERO);
        let lift = put(&mut w, BodyKind::Kinematic, boxed(50.0, 5.0), v(0.0, 100.0));
        let id = hero(&mut w, v(0.0, 70.0));
        let how = Walk::default();
        let mut last = go(&mut w, id, 0.0, 30, &how);
        for i in 1..=60 {
            let t = i as f32;
            assert!(w.move_to(lift, v(t, 100.0 - t), 0.0, DT));
            let vel = v(0.0, last.velocity.y + 980.0 * DT);
            last = w.walk(id, vel, DT, last.floor.map(|f| f.0), &how).unwrap();
        }
        let p = w.body(id).unwrap().position();
        assert!((p - v(60.0, 15.0)).length() < 0.5, "{p:?}");
        assert_eq!(last.floor.unwrap().0, lift);

        let ledge = Piece {
            one_way: Some(OneWay {
                direction: v(0.0, 1.0),
                margin: 1.0,
            }),
            ..Piece::from(boxed(50.0, 2.0))
        };
        let def = BodyDef::of(BodyKind::Static, vec![ledge], v(60.0, -40.0));
        let ledge = w.add_body(def).unwrap();
        w.halt(lift);
        let mut vel = v(0.0, -450.0);
        let mut floor = None;
        for _ in 0..120 {
            vel.y += 980.0 * DT;
            let step = w.walk(id, vel, DT, floor, &how).unwrap();
            vel = step.velocity;
            floor = step.floor.map(|f| f.0);
        }
        assert_eq!(floor, Some(ledge));
        assert!((w.body(id).unwrap().position().y + 62.0).abs() < 0.3);
    }

    #[test]
    fn a_character_bumps_its_head_and_gets_out_of_what_covers_it() {
        let mut w = World::new(Vec2::ZERO);
        put(&mut w, BodyKind::Static, boxed(500.0, 10.0), v(0.0, -60.0));
        let id = hero(&mut w, Vec2::ZERO);
        let how = Walk::default();
        let end = w.walk(id, v(60.0, -6_000.0), DT, None, &how).unwrap();
        assert!(end.ceiling && end.velocity.y.abs() < 1e-3);
        let p = w.body(id).unwrap().position();
        assert!((p.y + 30.0).abs() < 0.2 && p.x > 0.5, "{p:?}");
        put(
            &mut w,
            BodyKind::Static,
            boxed(10.0, 10.0),
            p + v(15.0, 0.0),
        );
        w.walk(id, Vec2::ZERO, DT, None, &how).unwrap();
        assert!(w.body(id).unwrap().position().x < p.x - 4.9);
    }

    #[test]
    fn from_above_every_surface_is_a_wall_to_slide_along() {
        let mut w = World::new(Vec2::ZERO);
        put(&mut w, BodyKind::Static, boxed(500.0, 10.0), v(0.0, 40.0));
        let id = hero(&mut w, Vec2::ZERO);
        let how = Walk {
            up: None,
            ..Walk::default()
        };
        let mut end = Walked::default();
        for _ in 0..60 {
            end = w.walk(id, v(100.0, 100.0), DT, None, &how).unwrap();
        }
        let p = w.body(id).unwrap().position();
        assert!(
            (p.x - 100.0).abs() < 0.5 && (p.y - 10.0).abs() < 0.2,
            "{p:?}"
        );
        assert!(end.floor.is_none() && end.wall.is_some());
    }

    #[test]
    fn a_corner_holds_a_character_still() {
        let mut w = World::new(Vec2::ZERO);
        // A funnel of two slopes too steep to stand on.
        for (a, b) in [
            (v(-100.0, -100.0), v(0.0, 100.0)),
            (v(0.0, 100.0), v(100.0, -100.0)),
        ] {
            let shape = Shape::Capsule { a, b, radius: 1.0 };
            put(&mut w, BodyKind::Static, shape, Vec2::ZERO);
        }
        let id = hero(&mut w, v(0.0, 0.0));
        let how = Walk::default();
        go(&mut w, id, 0.0, 120, &how);
        let p = w.body(id).unwrap().position();
        go(&mut w, id, 0.0, 120, &how);
        let q = w.body(id).unwrap().position();
        assert!((p - q).length() < 0.1, "{p:?} {q:?}");
        assert!(q.y < 80.0);
    }

    #[test]
    fn hostile_moves_are_refused() {
        let mut w = World::new(Vec2::ZERO);
        let id = hero(&mut w, Vec2::ZERO);
        let ball = put(
            &mut w,
            BodyKind::Dynamic,
            Shape::Circle { radius: 1.0 },
            v(90.0, 0.0),
        );
        let how = Walk::default();
        assert!(w.walk(id, v(f32::NAN, 0.0), DT, None, &how).is_none());
        assert!(w.walk(id, Vec2::ZERO, 0.0, None, &how).is_none());
        assert!(w.walk(ball, Vec2::ZERO, DT, None, &how).is_none());
        let odd = Walk {
            up: Some(v(f32::NAN, 0.0)),
            steepest: f32::NAN,
            snap: f32::INFINITY,
            margin: f32::NAN,
            slides: u32::MAX,
            ..how
        };
        let _ = w.walk(id, v(1e30, 1e30), DT, Some(ball), &odd);
        let _ = w.walk(id, v(500.0, 0.0), DT, Some(id), &odd);
        assert!(w.body(id).unwrap().position().is_finite());
    }
}
