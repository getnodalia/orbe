// SPDX-License-Identifier: MIT
//! Asking the world what is where, and moving a character through it.

use crate::collide::{gap, touch, Gap};
use crate::shape::{joined, meet, Bounds, Piece, Placed, Region, NOWHERE};
use crate::world::{finite_vec, Body, BodyId, BodyKind, World};
use orbe_math::{Quat, Vec3};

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
    pub point: Vec3,
    /// Unit vector out of the body met.
    pub normal: Vec3,
}

/// How a character moves in [`World::walk`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walk {
    /// The way up; `None` for one that flies, to whom every surface is a wall.
    pub up: Option<Vec3>,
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
            up: Some(Vec3::Y),
            steepest: std::f32::consts::FRAC_PI_4,
            snap: 0.1,
            margin: 0.001,
            slides: 6,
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
    pub velocity: Vec3,
    /// The floor it stands on: the body and the way out of it.
    pub floor: Option<(BodyId, Vec3)>,
    /// The way out of the wall it touches.
    pub wall: Option<Vec3>,
    /// Whether it touches a ceiling.
    pub ceiling: bool,
    /// Everything it met, in order.
    pub hits: Vec<Hit>,
}

/// How far along `motion` the shape goes before it is `skin` away from `other`: the share of the
/// way and the gap there. `None` when it never comes that close, or is moving away.
pub(crate) fn meets(shape: &Placed, motion: Vec3, other: &Placed, skin: f32) -> Option<(f32, Gap)> {
    let long = motion.length();
    let (mut t, mut moving) = (0.0_f32, shape.clone());
    let mut last: Option<Gap> = None;
    for _ in 0..TRIES {
        let Some(g) = gap(&moving, other) else {
            // A hair past the front of a surface that has no back.
            return last.map(|g| (t, g));
        };
        // How much closer it gets over the whole way, towards where the other is now.
        let closing = motion.dot(g.normal);
        if closing <= long * 1e-4 {
            return None;
        }
        if g.distance <= skin + NEAR {
            return Some((t, g));
        }
        let next = t + (g.distance - skin) / closing;
        if next > 1.0 {
            return None;
        }
        moving = shape.clone();
        moving.shift(motion * next);
        last = Some(Gap {
            distance: skin,
            point: g.point + motion * (next - t),
            ..g
        });
        t = next;
    }
    gap(&moving, other).or(last).map(|g| (t, g))
}

fn bounds_of(placed: &[Placed]) -> Bounds {
    placed.iter().fold(NOWHERE, |b, p| joined(b, p.bounds()))
}

fn wider((lo, hi): Bounds, by: f32) -> Bounds {
    let pad = Vec3::new(by, by, by);
    (lo - pad, hi + pad)
}

/// Whether any of the shapes overlaps the body.
fn touches(shapes: &[Placed], body: &Body) -> bool {
    let near = body.placed(&bounds_of(shapes).into());
    let inside = |s: &Placed, p: &Placed| gap(s, p).is_some_and(|g| g.distance < 0.0);
    near.iter().any(|p| shapes.iter().any(|s| inside(s, p)))
}

/// Some shapes where they stand, in a world or not, to ask what they overlap.
#[derive(Clone, Debug)]
pub struct Volume {
    pieces: Vec<Piece>,
    position: Vec3,
    rotation: Quat,
    bounds: Bounds,
}

impl Volume {
    /// These shapes at `position`, turned by `rotation`. `None` without shapes or when a number is
    /// not usable.
    pub fn new(pieces: Vec<Piece>, position: Vec3, rotation: Quat) -> Option<Volume> {
        let rotation = rotation.normalized().filter(|_| finite_vec(position))?;
        let bounds = pieces
            .iter()
            .fold(NOWHERE, |b, p| joined(b, p.bounds(position, rotation)));
        (!pieces.is_empty()).then_some(Volume {
            pieces,
            position,
            rotation,
            bounds,
        })
    }

    /// Whether any of its shapes overlaps one of `other`.
    pub fn overlaps(&self, other: &Volume) -> bool {
        meet(self.bounds, other.bounds) && {
            let (a, b) = (self.placed(other.bounds), other.placed(self.bounds));
            a.iter().any(|p| b.iter().any(|q| touch(p, q).is_some()))
        }
    }

    fn placed(&self, within: Bounds) -> Vec<Placed> {
        let mut out = Vec::new();
        for p in &self.pieces {
            p.put(self.position, self.rotation, &within.into(), &mut out);
        }
        out
    }
}

impl World {
    /// The first body on the layers of `mask` that the shapes of `placed` meet on their way along
    /// `motion`, when `keep` allows it. They stop `skin` away from it.
    fn sweep(
        &self,
        placed: &[Placed],
        motion: Vec3,
        skin: f32,
        mask: u32,
        keep: &dyn Fn(BodyId, &Body) -> bool,
    ) -> Option<Hit> {
        if !motion.is_finite() || motion.length() <= 0.0 || placed.is_empty() {
            return None;
        }
        let mut region = Region {
            bounds: wider(bounds_of(placed), skin.max(0.0) + NEAR),
            motion,
        };
        let mut best: Option<Hit> = None;
        for (id, body) in self.bodies.iter() {
            if body.traits().layer & mask == 0 || !region.reaches(body.bounds()) || !keep(id, body)
            {
                continue;
            }
            for other in body.placed(&region) {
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
                        // What is further away no longer matters.
                        region.motion = motion * t.clamp(0.0, 1.0);
                    }
                }
            }
        }
        best
    }

    /// The share of `motion` a dynamic body can move before it is `deep` inside one that stays
    /// put, for the next step to push it out.
    pub(crate) fn free_way(&self, id: BodyId, body: &Body, motion: Vec3, deep: f32) -> f32 {
        let placed = body.whole();
        let mask = body.traits().mask;
        // Touching already is the solver's business; this is for what is still ahead.
        self.sweep(&placed, motion, -deep, mask, &|other, b| {
            other != id && b.kind() != BodyKind::Dynamic && !touches(&placed, b)
        })
        .map_or(1.0, |h| h.fraction)
    }

    /// The first body on the layers of `mask` on the straight way from `from` to `to`, other than
    /// those in `skip`. Bodies that `from` is inside of are not seen.
    pub fn ray(&self, from: Vec3, to: Vec3, mask: u32, skip: &[BodyId]) -> Option<Hit> {
        if !finite_vec(from) || !finite_vec(to) {
            return None;
        }
        let point = [Placed::point(from)];
        self.sweep(&point, to - from, 0.0, mask, &|id, b| {
            !skip.contains(&id) && !touches(&point, b)
        })
    }

    /// A body on the layers of `mask` that `at` is inside of, other than those in `skip`.
    pub fn around(&self, at: Vec3, mask: u32, skip: &[BodyId]) -> Option<BodyId> {
        if !finite_vec(at) {
            return None;
        }
        let point = [Placed::point(at)];
        self.bodies
            .iter()
            .find(|(id, b)| {
                b.traits().layer & mask != 0 && !skip.contains(id) && touches(&point, b)
            })
            .map(|(id, _)| id)
    }

    /// The first body on the layers of `mask` that `pieces`, standing at `position` turned by
    /// `rotation`, meet when they move along `motion`, other than those in `skip`.
    pub fn cast(
        &self,
        pieces: &[Piece],
        position: Vec3,
        rotation: Quat,
        motion: Vec3,
        mask: u32,
        skip: &[BodyId],
    ) -> Option<Hit> {
        let rotation = rotation.normalized().filter(|_| finite_vec(position))?;
        let mut placed = Vec::new();
        for p in pieces.iter().filter(|p| p.solid()) {
            let all = p.bounds(position, rotation).into();
            p.put(position, rotation, &all, &mut placed);
        }
        self.sweep(&placed, motion, 0.0, mask, &|id, _| !skip.contains(&id))
    }

    /// Moves a kinematic body by `velocity` for `dt` seconds, sliding along what stops it.
    /// `floor` is what it stood on after the last move, whose own movement it follows.
    /// `None` when there is no such body or a number is not usable.
    pub fn walk(
        &mut self,
        id: BodyId,
        velocity: Vec3,
        dt: f32,
        floor: Option<BodyId>,
        how: &Walk,
    ) -> Option<Walked> {
        let body = self
            .bodies
            .get(id)
            .filter(|b| b.kind() == BodyKind::Kinematic && b.pieces().iter().all(Piece::solid))?;
        if !velocity.is_finite() || !dt.is_finite() || dt <= 0.0 {
            return None;
        }
        let up = how.up.and_then(Vec3::normalized);
        let (mask, start, rotation) = (body.traits().mask, body.position(), body.rotation());
        let margin = if how.margin.is_finite() {
            how.margin.clamp(NEAR, 100.0)
        } else {
            NEAR
        };
        let mut shapes = body.whole();
        let mut at = start;
        let mut shift = |by: Vec3, shapes: &mut Vec<Placed>| {
            at = at + by;
            for s in shapes.iter_mut() {
                s.shift(by);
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
        let mut met: Vec<Vec3> = Vec::new();
        for turn in 0..how.slides.clamp(1, 32) {
            let Some(hit) = self.sweep(&shapes, left, margin, mask, &|o, _| o != id) else {
                shift(left, &mut shapes);
                break;
            };
            shift(left * hit.fraction, &mut shapes);
            left = left * (1.0 - hit.fraction);
            done.hits.push(hit);
            let n = hit.normal;
            let slide = |v: Vec3| v - n * v.dot(n).min(0.0);
            let tilt = up.map(|u| n.dot(u).clamp(-1.0, 1.0).acos());
            match (up, tilt) {
                (Some(u), Some(tilt)) if tilt <= how.steepest + 0.01 => {
                    done.floor = Some((hit.body, n));
                    let across = |v: Vec3| v - u * v.dot(u);
                    if done.velocity.dot(u) <= 0.0 {
                        done.velocity = across(done.velocity);
                        let level = across(left);
                        left = if level.length() > 1e-6 {
                            // Along the slope, as far as the walk goes or as far as it is level.
                            // Straight over the slope: it climbs without turning aside.
                            let slope = level - u * (level.dot(n) / n.dot(u));
                            let long = level.length();
                            match slope.normalized() {
                                Some(dir) if how.steady => dir * long,
                                Some(dir) => dir * dir.dot(level),
                                None => slope,
                            }
                        } else if how.stays && (turn == 0 || across(velocity).length() < 1e-3) {
                            Vec3::ZERO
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
                        left = Vec3::ZERO;
                    }
                }
                (up, _) => {
                    done.wall = Some(n);
                    // Walking into a steep slope does not climb it.
                    let along = |v: Vec3| {
                        let turned = slide(v);
                        match up {
                            Some(u) if v.dot(u) <= 1e-6 && turned.dot(u) > 0.0 => {
                                let level = (n - u * n.dot(u)).normalized().unwrap_or(n);
                                v - level * v.dot(level).min(0.0)
                            }
                            _ => turned,
                        }
                    };
                    done.velocity = along(done.velocity);
                    left = along(left);
                }
            }
            // Between two surfaces the only way on is along both.
            if let Some(m) = met.iter().find(|m| left.dot(**m) < -1e-6) {
                let Some(both) = n.cross(*m).normalized() else {
                    break;
                };
                left = both * left.dot(both);
            }
            let into = |m: &Vec3| left.dot(*m) < -1e-6;
            if met.iter().any(into) || left.length() <= 1e-6 {
                break;
            }
            met.push(n);
        }

        // Follow the floor down instead of flying off it.
        if let Some(u) = up.filter(|u| {
            done.floor.is_none() && floor.is_some() && how.snap > 0.0 && velocity.dot(*u) <= 1e-3
        }) {
            let snap = u * -(how.snap.min(1.0e4) + margin);
            if let Some(hit) = self.sweep(&shapes, snap, margin, mask, &|o, _| o != id) {
                if hit.normal.dot(u).clamp(-1.0, 1.0).acos() <= how.steepest + 0.01 {
                    shift(snap * hit.fraction, &mut shapes);
                    done.floor = Some((hit.body, hit.normal));
                    done.velocity = done.velocity - u * done.velocity.dot(u);
                }
            }
        }
        self.move_to(id, at, rotation, dt).then_some(done)
    }

    /// The shortest way out of the body the shapes are deepest inside of.
    fn way_out(&self, id: BodyId, shapes: &[Placed], mask: u32, margin: f32) -> Option<Vec3> {
        let around = bounds_of(shapes);
        let mut worst: Option<Gap> = None;
        for (other, body) in self.bodies.iter() {
            if other == id || body.traits().layer & mask == 0 || !meet(around, body.bounds()) {
                continue;
            }
            for p in body.placed(&around.into()) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BodyDef, Mesh, Shape};
    use std::sync::Arc;

    const DT: f32 = 1.0 / 60.0;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn add(world: &mut World, kind: BodyKind, shape: Shape, at: Vec3) -> BodyId {
        let piece = Piece::new(shape).unwrap();
        world.add_body(BodyDef::new(kind, vec![piece], at)).unwrap()
    }

    fn block(world: &mut World, half: Vec3, at: Vec3) -> BodyId {
        add(world, BodyKind::Static, Shape::Box { half }, at)
    }

    fn hero(world: &mut World, at: Vec3) -> BodyId {
        let shape = Shape::Capsule {
            radius: 0.3,
            half: 0.5,
        };
        add(world, BodyKind::Kinematic, shape, at)
    }

    fn at(world: &World, id: BodyId) -> Vec3 {
        world.body(id).unwrap().position()
    }

    /// Walks for so many steps with gravity, and says how it ended.
    fn stroll(world: &mut World, id: BodyId, way: Vec3, steps: usize, how: &Walk) -> Walked {
        follow(world, id, way, steps, how, Walked::default())
    }

    fn follow(
        world: &mut World,
        id: BodyId,
        way: Vec3,
        steps: usize,
        how: &Walk,
        mut last: Walked,
    ) -> Walked {
        let mut fall = last.velocity.y;
        for _ in 0..steps {
            fall -= 10.0 * DT;
            let speed = v(way.x, fall, way.z);
            let floor = last.floor.map(|f| f.0);
            last = world.walk(id, speed, DT, floor, how).unwrap();
            fall = last.velocity.y;
        }
        last
    }

    #[test]
    fn rays_find_the_nearest_body() {
        let mut w = World::new(Vec3::ZERO);
        let ball = Shape::Sphere { radius: 1.0 };
        let near = add(&mut w, BodyKind::Dynamic, ball, v(0.0, 0.0, -5.0));
        let far = block(&mut w, v(1.0, 1.0, 1.0), v(0.0, 0.0, -10.0));
        let to = v(0.0, 0.0, -100.0);
        let hit = w.ray(Vec3::ZERO, to, 1, &[]).unwrap();
        assert_eq!(hit.body, near);
        assert!((hit.point - v(0.0, 0.0, -4.0)).length() < 1e-2);
        assert!((hit.normal - Vec3::Z).length() < 1e-3);
        let hit = w.ray(Vec3::ZERO, to, 1, &[near]).unwrap();
        assert_eq!(hit.body, far);
        assert!((hit.fraction - 0.09).abs() < 1e-4);
        // Too short, elsewhere, on other layers, from inside, or nonsense.
        assert!(w.ray(Vec3::ZERO, v(0.0, 0.0, -3.0), 1, &[]).is_none());
        assert!(w.ray(Vec3::ZERO, v(0.0, 9.0, 0.0), 1, &[]).is_none());
        assert!(w.ray(Vec3::ZERO, to, 2, &[]).is_none());
        assert!(w
            .ray(v(0.0, 0.0, -5.0), v(9.0, 0.0, -5.0), 1, &[])
            .is_none());
        assert!(w.ray(Vec3::ZERO, v(f32::NAN, 0.0, 0.0), 1, &[]).is_none());
        assert!(w.ray(Vec3::ZERO, Vec3::ZERO, 1, &[]).is_none());
    }

    #[test]
    fn a_long_ray_finds_the_ground_of_a_terrain() {
        let mut w = World::new(Vec3::ZERO);
        let heights: Vec<f32> = (0..33 * 33)
            .map(|i| ((i % 33) as f32 * 0.4).sin())
            .collect();
        let ground = Mesh::heights(33, &heights).unwrap();
        let id = add(
            &mut w,
            BodyKind::Static,
            Shape::Mesh(Arc::new(ground)),
            Vec3::ZERO,
        );
        for i in 0..33 {
            let x = i as f32 - 16.0;
            let x = x.clamp(-15.9, 15.9);
            let hit = w.ray(v(x, 500.0, 0.3), v(x, -500.0, 0.3), 1, &[]);
            let hit = hit.unwrap_or_else(|| panic!("{x}"));
            assert_eq!(hit.body, id);
            let (from, part) = ((x + 16.0).floor(), (x + 16.0).fract());
            let h = |i: f32| (i * 0.4).sin();
            let want = h(from) * (1.0 - part) + h(from + 1.0) * part;
            assert!((hit.point.y - want).abs() < 0.01, "{x} {hit:?} {want}");
            assert!(hit.normal.y > 0.8);
        }
    }

    #[test]
    fn a_cast_stops_where_the_shape_touches() {
        let mut w = World::new(Vec3::ZERO);
        block(&mut w, v(1.0, 5.0, 5.0), v(10.0, 0.0, 0.0));
        let half = v(0.5, 0.5, 0.5);
        let piece = [Piece::new(Shape::Box { half }).unwrap()];
        let turn = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_4).unwrap();
        let hit = w
            .cast(&piece, Vec3::ZERO, turn, v(20.0, 0.0, 0.0), 1, &[])
            .unwrap();
        // Its corner leads, half a diagonal ahead.
        let want = (9.0 - 0.5f32.sqrt()) / 20.0;
        assert!((hit.fraction - want).abs() < 1e-3, "{hit:?}");
        assert!((hit.normal + Vec3::X).length() < 1e-3);
        assert!((hit.point - v(9.0, 0.0, hit.point.z)).length() < 1e-2);
    }

    #[test]
    fn a_character_stands_walks_and_slides_along_a_wall() {
        let mut w = World::new(Vec3::ZERO);
        let ground = block(&mut w, v(50.0, 1.0, 50.0), v(0.0, -1.0, 0.0));
        block(&mut w, v(1.0, 5.0, 50.0), v(5.0, 5.0, 0.0));
        let h = hero(&mut w, v(0.0, 2.0, 0.0));
        let how = Walk::default();
        let end = stroll(&mut w, h, Vec3::ZERO, 120, &how);
        assert_eq!(end.floor.unwrap().0, ground);
        assert!((at(&w, h) - v(0.0, 0.8, 0.0)).length() < 0.01);
        let end = stroll(&mut w, h, v(4.0, 0.0, 2.0), 120, &how);
        assert!((end.wall.unwrap() + Vec3::X).length() < 1e-3);
        let p = at(&w, h);
        assert!((p - v(3.7, 0.8, 4.0)).length() < 0.05, "{p:?}");
    }

    #[test]
    fn a_character_climbs_a_gentle_slope_and_not_a_steep_one() {
        for (tilt, climbs) in [(0.5f32, true), (1.1, false)] {
            let mut w = World::new(Vec3::ZERO);
            block(&mut w, v(50.0, 1.0, 50.0), v(0.0, -1.0, 0.0));
            let ramp = block(&mut w, v(20.0, 1.0, 20.0), Vec3::ZERO);
            let turn = Quat::from_axis_angle(Vec3::Z, tilt).unwrap();
            let top = turn.rotate(v(-20.0, 1.0, 0.0));
            w.place(ramp, v(2.0, 0.0, 0.0) - top, turn);
            let h = hero(&mut w, v(0.0, 0.8, 0.0));
            let how = Walk::default();
            stroll(&mut w, h, v(3.0, 0.0, 0.0), 180, &how);
            let p = at(&w, h);
            assert_eq!(p.y > 2.0, climbs, "{tilt} {p:?}");
            if climbs {
                // Standing on it, it does not slide back.
                let end = stroll(&mut w, h, Vec3::ZERO, 120, &how);
                assert!((at(&w, h) - p).length() < 0.02, "{:?} {p:?}", at(&w, h));
                assert!(end.floor.is_some());
                // Going down it stays on the slope.
                let (mut on, mut end) = (0, end);
                for _ in 0..60 {
                    end = follow(&mut w, h, v(-3.0, 0.0, 0.0), 1, &how, end);
                    on += usize::from(end.floor.is_some());
                }
                assert!(on >= 55, "{on}");
            } else {
                assert!(p.y < 1.0);
            }
        }
    }

    #[test]
    fn a_character_does_not_catch_on_a_floor_of_triangles() {
        let mut w = World::new(Vec3::ZERO);
        let ground = Mesh::heights(65, &[0.0; 65 * 65]).unwrap();
        add(
            &mut w,
            BodyKind::Static,
            Shape::Mesh(Arc::new(ground)),
            Vec3::ZERO,
        );
        let h = hero(&mut w, v(-10.0, 0.81, 0.2));
        let end = stroll(&mut w, h, v(5.0, 0.0, 0.7), 240, &Walk::default());
        let p = at(&w, h);
        assert!((p - v(10.0, 0.8, 3.0)).length() < 0.05, "{p:?}");
        assert!(end.floor.is_some() && end.wall.is_none());
    }

    #[test]
    fn a_character_rides_a_platform() {
        let mut w = World::new(Vec3::ZERO);
        let half = v(2.0, 0.5, 2.0);
        let lift = add(
            &mut w,
            BodyKind::Kinematic,
            Shape::Box { half },
            v(0.0, -0.5, 0.0),
        );
        let h = hero(&mut w, v(0.0, 0.81, 0.0));
        let how = Walk::default();
        let mut floor = stroll(&mut w, h, Vec3::ZERO, 30, &how).floor;
        for i in 1..=120 {
            let t = i as f32 * DT;
            w.move_to(lift, v(t * 2.0, -0.5 + t, 0.0), Quat::IDENTITY, DT);
            let down = v(0.0, -0.1, 0.0);
            floor = w.walk(h, down, DT, floor.map(|f| f.0), &how).unwrap().floor;
        }
        let p = at(&w, h);
        assert!((p - v(4.0, 2.8, 0.0)).length() < 0.05, "{p:?}");
    }

    #[test]
    fn a_character_in_a_corner_stays_in_it() {
        let mut w = World::new(Vec3::ZERO);
        block(&mut w, v(50.0, 1.0, 50.0), v(0.0, -1.0, 0.0));
        block(&mut w, v(1.0, 5.0, 50.0), v(3.0, 5.0, 0.0));
        block(&mut w, v(50.0, 5.0, 1.0), v(0.0, 5.0, 3.0));
        let h = hero(&mut w, v(0.0, 0.81, 0.0));
        stroll(&mut w, h, v(5.0, 0.0, 4.0), 240, &Walk::default());
        let p = at(&w, h);
        assert!((p - v(1.7, 0.8, 1.7)).length() < 0.03, "{p:?}");
        // One that starts inside a wall comes out of it.
        w.place(h, v(1.9, 0.8, 0.0), Quat::IDENTITY);
        stroll(&mut w, h, Vec3::ZERO, 2, &Walk::default());
        assert!(at(&w, h).x < 1.71, "{:?}", at(&w, h));
        assert!(w
            .walk(h, v(f32::NAN, 0.0, 0.0), DT, None, &Walk::default())
            .is_none());
    }

    #[test]
    fn volumes_overlap_where_their_shapes_do() {
        let ball = |x: f32| {
            let piece = Piece::new(Shape::Sphere { radius: 1.0 }).unwrap();
            Volume::new(vec![piece], Vec3::X * x, Quat::IDENTITY).unwrap()
        };
        assert!(ball(0.0).overlaps(&ball(1.9)) && !ball(0.0).overlaps(&ball(2.1)));
        // A box turned an eighth of a turn reaches further than its half size.
        let half = Vec3::ONE;
        let turn = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_4).unwrap();
        let block = |q| {
            Volume::new(
                vec![Piece::new(Shape::Box { half }).unwrap()],
                Vec3::ZERO,
                q,
            )
        };
        assert!(!block(Quat::IDENTITY).unwrap().overlaps(&ball(2.3)));
        assert!(block(turn).unwrap().overlaps(&ball(2.3)));
        let floor = Shape::Floor {
            normal: Vec3::Y,
            offset: -0.5,
        };
        let floor = Volume::new(vec![Piece::new(floor).unwrap()], Vec3::ZERO, turn).unwrap();
        assert!(floor.overlaps(&ball(500.0)) && !floor.overlaps(&ball(-500.0)));
        assert!(Volume::new(Vec::new(), Vec3::ZERO, Quat::IDENTITY).is_none());
    }
}
