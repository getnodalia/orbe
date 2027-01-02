// SPDX-License-Identifier: MIT
//! Bodies that give way: cloth, flags and jelly.
//!
//! A [`Soft`] body is the surface of a mesh whose corners are points with a mass. Each step is cut
//! into small ones; in each of them the points move on by their speed, are put back to where the
//! edges, the bends, the volume, the shape and what is in the way allow, and their new speed is how
//! far they came (position based dynamics). What they lean on is pushed back by as much.

use crate::collide::gap;
use crate::hull::Hull;
use crate::shape::{around, joined, meet, Bounds, Placed};
use crate::world::{finite_vec, Body, BodyId, BodyKind, World};
use crate::PhysicsError;
use orbe_math::{Quat, Vec3};
use std::collections::HashMap;
use std::sync::Arc;

/// Most points one soft body may have.
pub const MAX_SOFT_POINTS: usize = 8_000;
/// Most places one soft body leans on things at.
const MAX_LEANS: usize = 40_000;
/// Most small steps in one.
const MAX_PRECISION: u32 = 50;
/// How fast what starts inside of something comes out of it.
const COMES_OUT: f32 = 1.0;
/// How much faster something asleep has to get to wake.
const WAKES: f32 = 0.05;
/// How much the air weighs, in kilograms a cubic metre.
const AIR: f32 = 1.2;

/// What a soft body is like, which may change from step to step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feel {
    /// The mass of all of it.
    pub mass: f32,
    /// How hard its edges are to stretch, from 0 to 1.
    pub stiffness: f32,
    /// How hard it is to fold, from 0 to 1.
    pub bending: f32,
    /// How much a closed one goes back to the shape it had, from 0 to 1.
    pub shape: f32,
    /// How full a closed one is: 0 empty, 1 as much as its shape holds, more is a balloon.
    pub pressure: f32,
    /// The share its edges are shorter than they were drawn.
    pub shrink: f32,
    /// The share of its speed it loses in a sixtieth of a second.
    pub damping: f32,
    /// How much the air holds it back.
    pub drag: f32,
    /// How fast the air moves.
    pub wind: Vec3,
    /// How hard it slides over things.
    pub friction: f32,
    /// How far its points stay from what they lean on.
    pub thickness: f32,
    /// How gravity acts on it.
    pub gravity_scale: f32,
    /// How many small steps each one is made of.
    pub precision: u32,
    /// The layers it is on.
    pub layer: u32,
    /// The layers of what stops it.
    pub mask: u32,
    /// A body it goes through.
    pub skip: Option<BodyId>,
}

impl Default for Feel {
    fn default() -> Feel {
        Feel {
            mass: 1.0,
            stiffness: 0.5,
            bending: 0.1,
            shape: 0.0,
            pressure: 0.0,
            shrink: 0.0,
            damping: 0.01,
            drag: 0.0,
            wind: Vec3::ZERO,
            friction: 0.5,
            thickness: 0.03,
            gravity_scale: 1.0,
            precision: 5,
            layer: 1,
            mask: 1,
            skip: None,
        }
    }
}

impl Feel {
    /// The same with every number in range.
    fn sane(self) -> Feel {
        let within = |v: f32, low: f32, high: f32, usual: f32| {
            if v.is_finite() {
                v.clamp(low, high)
            } else {
                usual
            }
        };
        let share = |v| within(v, 0.0, 1.0, 0.0);
        Feel {
            mass: within(self.mass, 1e-3, 1e6, 1.0),
            stiffness: within(self.stiffness, 0.01, 1.0, 0.5),
            bending: share(self.bending),
            shape: share(self.shape),
            pressure: within(self.pressure, 0.0, 4.0, 0.0),
            shrink: within(self.shrink, -1.0, 0.95, 0.0),
            damping: share(self.damping),
            drag: within(self.drag, 0.0, 100.0, 0.0),
            wind: if finite_vec(self.wind) {
                self.wind
            } else {
                Vec3::ZERO
            },
            friction: within(self.friction, 0.0, 10.0, 0.5),
            thickness: within(self.thickness, 1e-3, 10.0, 0.03),
            gravity_scale: within(self.gravity_scale, -100.0, 100.0, 1.0),
            precision: self.precision.clamp(1, MAX_PRECISION),
            ..self
        }
    }
}

/// Two points and how far apart they are at rest.
#[derive(Clone, Copy, Debug)]
struct Link {
    a: usize,
    b: usize,
    rest: f32,
}

/// A point, or a place between three, and what it leans on.
struct Lean {
    /// The points and how much of the place is each one's.
    of: [(usize, f32); 3],
    /// Which of the bodies near it.
    body: usize,
    /// The way out of the body and a place on its surface as the step began.
    normal: Vec3,
    at: Vec3,
    /// How far inside it was then, which it comes out of little by little.
    inside: f32,
    /// How much a push gives the body.
    give: f32,
}

/// A body near the soft one, as the small steps change it.
struct Near {
    id: BodyId,
    body: Body,
    before: (Vec3, Vec3),
    /// How far it has come since the step began, and turned.
    gone: (Vec3, Vec3),
    /// Where its middle was then.
    from: Vec3,
    /// Whether it goes along with its speed, rather than only carrying what is on it.
    moves: bool,
    /// Whether it stops the soft one, and the soft one it.
    stops: (bool, bool),
}

/// The different places among `corners`, and which of them each corner is at. Those that are a
/// hair apart are one, as the seams of a ball are.
pub fn weld(corners: impl IntoIterator<Item = Vec3>) -> (Vec<Vec3>, Vec<u32>) {
    let corners: Vec<Vec3> = corners.into_iter().collect();
    let (low, high) = around(corners.iter().copied().filter(|p| p.is_finite()));
    let hair = ((high - low).length() * 1e-5).max(1e-6);
    let hair = if hair.is_finite() { hair } else { 1e-6 };
    let cell = |p: Vec3| {
        let at = |v: f32| (f64::from(v) / f64::from(hair) / 2.0).floor() as i64;
        [at(p.x), at(p.y), at(p.z)]
    };
    let mut places: Vec<Vec3> = Vec::new();
    let mut kept: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
    let mut which = Vec::with_capacity(corners.len());
    for p in corners {
        // Whatever is a hair away is in this cell or in one of those half a cell further.
        let half = Vec3::new(hair, hair, hair);
        let (lo, hi) = (cell(p - half), cell(p + half));
        let mut found = None;
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    let near = kept.get(&[x, y, z]).into_iter().flatten();
                    found = found.or(near.copied().find(|&i| {
                        places
                            .get(i as usize)
                            .is_some_and(|q| (*q - p).length() <= hair)
                    }));
                }
            }
        }
        which.push(found.unwrap_or_else(|| {
            let i = places.len() as u32;
            places.push(p);
            kept.entry(cell(p)).or_default().push(i);
            i
        }));
    }
    (places, which)
}

/// A body whose surface gives way.
#[derive(Clone, Debug)]
pub struct Soft {
    points: Vec<Vec3>,
    speeds: Vec<Vec3>,
    /// Where the points that are held have to be, and where they were at the last step.
    pins: HashMap<usize, (Vec3, Vec3)>,
    held: Vec<bool>,
    faces: Vec<[usize; 3]>,
    links: Vec<Link>,
    bends: Vec<Link>,
    closed: bool,
    volume: f32,
    /// Where each point was from the middle, and how the whole has turned since.
    drawn: Vec<Vec3>,
    turn: Quat,
    clock: f32,
}

fn mean(points: &[Vec3]) -> Vec3 {
    let sum = points.iter().fold(Vec3::ZERO, |s, p| s + *p);
    sum / points.len().max(1) as f32
}

/// The volume inside closed `faces`, each anticlockwise from outside, seen from `from`.
fn volume_of(points: &[Vec3], faces: &[[usize; 3]], from: Vec3) -> f32 {
    faces
        .iter()
        .filter_map(|f| corners(points, f))
        .map(|[a, b, c]| (a - from).dot((b - from).cross(c - from)))
        .sum::<f32>()
        / 6.0
}

fn corners(points: &[Vec3], &[a, b, c]: &[usize; 3]) -> Option<[Vec3; 3]> {
    Some([*points.get(a)?, *points.get(b)?, *points.get(c)?])
}

/// Moves two points towards being `rest` apart, by the share `firm` of what is missing.
fn draw_together(points: &mut [Vec3], held: &[bool], link: &Link, rest: f32, firm: f32) {
    let free = |i: usize| held.get(i) == Some(&false);
    let (fa, fb) = (free(link.a), free(link.b));
    let (Some(&a), Some(&b)) = (points.get(link.a), points.get(link.b)) else {
        return;
    };
    let way = b - a;
    let long = way.length();
    if long <= 1e-9 || !(fa || fb) {
        return;
    }
    let by = way * ((long - rest) / long * firm);
    let share = if fa && fb { 0.5 } else { 1.0 };
    if let Some(p) = points.get_mut(link.a).filter(|_| fa) {
        *p = a + by * share;
    }
    if let Some(p) = points.get_mut(link.b).filter(|_| fb) {
        *p = b - by * share;
    }
}

impl Soft {
    /// The surface `faces` make of `points`, at rest where they stand.
    pub fn new(points: Vec<Vec3>, faces: &[[u32; 3]]) -> Result<Soft, PhysicsError> {
        let ok = !points.is_empty()
            && points.len() <= MAX_SOFT_POINTS
            && points.iter().all(|p| finite_vec(*p));
        if !ok {
            return Err(PhysicsError::InvalidBody);
        }
        let faces: Vec<[usize; 3]> = faces
            .iter()
            .map(|f| f.map(|i| i as usize))
            .filter(|&[a, b, c]| a != b && b != c && c != a && a.max(b).max(c) < points.len())
            .collect();
        if faces.is_empty() {
            return Err(PhysicsError::InvalidBody);
        }
        let apart = |a: usize, b: usize| {
            let (a, b) = (points.get(a), points.get(b));
            a.zip(b).map_or(0.0, |(a, b)| (*a - *b).length())
        };
        // Each edge, in the order it is met, with the corners across it.
        let mut edges: Vec<((usize, usize), Vec<usize>)> = Vec::new();
        let mut known: HashMap<(usize, usize), usize> = HashMap::new();
        for &[a, b, c] in &faces {
            for (a, b, c) in [(a, b, c), (b, c, a), (c, a, b)] {
                let key = (a.min(b), a.max(b));
                let i = *known.entry(key).or_insert_with(|| {
                    edges.push((key, Vec::new()));
                    edges.len() - 1
                });
                if let Some((_, across)) = edges.get_mut(i) {
                    across.push(c);
                }
            }
        }
        let link = |a, b| Link {
            a,
            b,
            rest: apart(a, b),
        };
        let links = edges.iter().map(|((a, b), _)| link(*a, *b)).collect();
        let bends = edges
            .iter()
            .filter_map(|(_, across)| match across.as_slice() {
                &[a, b] if a != b => Some(link(a, b)),
                _ => None,
            })
            .collect();
        let middle = mean(&points);
        let volume = volume_of(&points, &faces, middle);
        let closed = edges.iter().all(|(_, across)| across.len() == 2) && volume > 1e-9;
        Ok(Soft {
            speeds: vec![Vec3::ZERO; points.len()],
            held: vec![false; points.len()],
            pins: HashMap::new(),
            drawn: points.iter().map(|p| *p - middle).collect(),
            points,
            faces,
            links,
            bends,
            closed,
            volume,
            turn: Quat::IDENTITY,
            clock: 0.0,
        })
    }

    /// Where its points are.
    pub fn points(&self) -> &[Vec3] {
        &self.points
    }

    /// Whether its surface closes around a volume.
    pub fn closed(&self) -> bool {
        self.closed
    }

    /// Holds a point at `at`; it goes there during the next step. Returns whether there is one.
    pub fn hold(&mut self, point: usize, at: Vec3) -> bool {
        let Some(&now) = self.points.get(point).filter(|_| finite_vec(at)) else {
            return false;
        };
        let pin = self.pins.entry(point).or_insert((now, now));
        pin.1 = at;
        if let Some(held) = self.held.get_mut(point) {
            *held = true;
        }
        true
    }

    /// Lets go of every point that is held.
    pub fn let_go(&mut self) {
        self.pins.clear();
        self.held.fill(false);
    }

    /// Moves every point at once to where `to` says, keeping its speed.
    pub fn carry(&mut self, to: impl Fn(Vec3) -> Vec3) {
        let held = self.pins.values_mut().flat_map(|(a, b)| [a, b]);
        for p in self.points.iter_mut().chain(held) {
            let there = to(*p);
            if finite_vec(there) {
                *p = there;
            }
        }
    }

    /// Makes it faster by `speed`: all of it, or only what is around a place, the less the
    /// further it is.
    pub fn push(&mut self, speed: Vec3, at: Option<Vec3>) {
        if !speed.is_finite() || at.is_some_and(|a| !a.is_finite()) {
            return;
        }
        let (lo, hi) = around(self.points.iter().copied());
        let reach = ((hi - lo).length() * 0.25).max(1e-6);
        let share = |p: Vec3| match at {
            Some(at) => (1.0 - (p - at).length() / reach).max(0.0),
            None => 1.0,
        };
        // As much of a push as if all of it had taken it.
        let all: f32 = self.points.iter().map(|p| share(*p)).sum();
        let by = speed * (self.points.len() as f32 / all.max(1.0));
        for (p, v) in self.points.iter().zip(&mut self.speeds) {
            *v = *v + by * share(*p);
        }
    }

    /// How fast the air is at `at`: the wind with its gusts.
    fn air(&self, wind: Vec3, at: Vec3) -> Vec3 {
        let Some(dir) = wind.normalized() else {
            return Vec3::ZERO;
        };
        let aside = dir.cross(Vec3::Y).normalized().unwrap_or(Vec3::X);
        let (t, along, across) = (self.clock, at.dot(dir), at.dot(aside));
        let gust = 1.0 + 0.3 * (1.7 * t - 0.9 * along).sin() + 0.12 * (4.3 * t + across).sin();
        let sway = 0.22 * (2.6 * t - 1.3 * along + 0.5 * across).sin();
        wind * gust + aside * (wind.length() * sway)
    }

    /// What the air does to the points in `h` seconds.
    fn blow(&mut self, feel: &Feel, h: f32) {
        let windy = feel.wind != Vec3::ZERO;
        let hold = match feel.drag {
            d if d > 0.0 => d,
            _ if windy => 1.0,
            _ => return,
        };
        let weight = feel.mass / self.points.len() as f32;
        for i in 0..self.faces.len() {
            let Some(&f) = self.faces.get(i) else {
                continue;
            };
            let (Some([a, b, c]), Some([u, v, w])) =
                (corners(&self.points, &f), corners(&self.speeds, &f))
            else {
                continue;
            };
            let flat = (b - a).cross(c - a) * 0.5;
            let area = flat.length();
            let Some(n) = flat.normalized() else { continue };
            let air = if windy {
                self.air(feel.wind, (a + b + c) / 3.0)
            } else {
                Vec3::ZERO
            };
            let past = (air - (u + v + w) / 3.0).dot(n);
            let share = 0.5 * AIR * hold * area * past.abs() * h / (3.0 * weight);
            // It never makes a point faster than the air is.
            let by = n * (past * share.min(0.15));
            for i in f {
                if let Some(v) = self.speeds.get_mut(i) {
                    *v = *v + by;
                }
            }
        }
    }

    /// Fills it up to `feel.pressure` of its volume when there is less in it.
    fn fill(&mut self, feel: &Feel) {
        let from = mean(&self.points);
        let missing = self.volume * feel.pressure - volume_of(&self.points, &self.faces, from);
        if missing <= 0.0 {
            return;
        }
        let mut ways = vec![Vec3::ZERO; self.points.len()];
        for f in &self.faces {
            let Some([a, b, c]) = corners(&self.points, f) else {
                continue;
            };
            let (a, b, c) = (a - from, b - from, c - from);
            for (i, way) in f.iter().zip([b.cross(c), c.cross(a), a.cross(b)]) {
                if let Some(w) = ways.get_mut(*i) {
                    *w = *w + way / 6.0;
                }
            }
        }
        for (way, held) in ways.iter_mut().zip(&self.held) {
            if *held {
                *way = Vec3::ZERO;
            }
        }
        let all: f32 = ways.iter().map(|w| w.length_squared()).sum();
        if all > 1e-12 {
            for (p, way) in self.points.iter_mut().zip(ways) {
                *p = *p + way * (missing / all);
            }
        }
    }

    /// Moves the points towards the shape it was drawn with, turned as it is now.
    fn shape_back(&mut self, firm: f32) {
        let middle = mean(&self.points);
        // How the points are spread, against how they were: the turn that fits both best.
        let mut spread = [Vec3::ZERO; 3];
        for (p, d) in self.points.iter().zip(&self.drawn) {
            let p = *p - middle;
            for (row, by) in spread.iter_mut().zip([d.x, d.y, d.z]) {
                *row = *row + p * by;
            }
        }
        let [x, y, z] = spread;
        for _ in 0..4 {
            let [i, j, k] = [Vec3::X, Vec3::Y, Vec3::Z].map(|v| self.turn.rotate(v));
            let off = i.cross(x) + j.cross(y) + k.cross(z);
            let fit = i.dot(x) + j.dot(y) + k.dot(z);
            let by = off / (fit.abs() + 1e-9);
            let angle = by.length();
            let more = Quat::from_axis_angle(by, angle).filter(|_| angle > 1e-6);
            let Some(next) = more.and_then(|m| (m * self.turn).normalized()) else {
                break;
            };
            self.turn = next;
        }
        for ((p, d), held) in self.points.iter_mut().zip(&self.drawn).zip(&self.held) {
            if !held {
                *p = *p + (middle + self.turn.rotate(*d) - *p) * firm;
            }
        }
    }

    /// The room its points may take up in the next `dt` seconds.
    fn reach(&self, feel: &Feel, fall: Vec3, dt: f32) -> Bounds {
        let now = around(self.points.iter().copied());
        let on = |(p, v): (&Vec3, &Vec3)| *p + *v * dt;
        let then = around(self.points.iter().zip(&self.speeds).map(on));
        let held = around(self.pins.values().map(|p| p.1));
        let (lo, hi) = joined(joined(now, then), held);
        let more = feel.thickness * 2.0 + fall.length() * dt * dt;
        let pad = Vec3::new(more, more, more);
        (lo - pad, hi + pad)
    }

    /// What is near it, and where it leans on that.
    fn feel_around(
        &self,
        world: &World,
        feel: &Feel,
        fall: Vec3,
        dt: f32,
    ) -> (Vec<Near>, Vec<Lean>) {
        let (mut near, mut leans) = (Vec::new(), Vec::new());
        let own = self.reach(feel, fall, dt);
        let extra = fall.length() * dt * dt + feel.thickness * 0.5;
        let dot = Arc::new(Hull::point());
        for (id, body) in world.bodies.iter() {
            let t = body.traits();
            let stops = (feel.mask & t.layer != 0, t.mask & feel.layer != 0);
            if !(stops.0 || stops.1) || feel.skip == Some(id) {
                continue;
            }
            // The world has moved on already: go back to where the body was, and along with it.
            let moves = body.kind() != BodyKind::Static && !body.asleep();
            let way = if moves {
                body.linear_velocity() * dt
            } else {
                Vec3::ZERO
            };
            let room = joined(own, (own.0 + way, own.1 + way));
            if !meet(room, body.bounds()) {
                continue;
            }
            let which = near.len();
            let give = |normal: Vec3, at: Vec3| {
                let mass = body.mass_met(at, normal);
                if mass > 0.0 && stops.1 {
                    1.0 / mass
                } else {
                    0.0
                }
            };
            // Of a surface made of triangles, only the nearest counts for each point.
            let mut nearest: HashMap<usize, (f32, Lean)> = HashMap::new();
            for mut part in body.placed(&room.into()) {
                part.shift(-way);
                let bounds = part.bounds();
                let sheet = part.sheet.is_some();
                let mut lean = |of: [(usize, f32); 3], shape: &Placed, far: f32| {
                    let Some(g) = gap(shape, &part).filter(|g| g.distance <= far) else {
                        return;
                    };
                    let lean = Lean {
                        of,
                        body: which,
                        normal: -g.normal,
                        at: g.point + g.normal * g.distance,
                        give: 0.0,
                        inside: (-g.distance).max(0.0),
                    };
                    let lean = Lean {
                        give: give(lean.normal, lean.at + way),
                        ..lean
                    };
                    if sheet {
                        let key = of.first().map_or(0, |o| o.0);
                        if nearest.get(&key).is_none_or(|(d, _)| g.distance < *d) {
                            nearest.insert(key, (g.distance, lean));
                        }
                    } else if leans.len() < MAX_LEANS {
                        leans.push(lean);
                    }
                };
                for (i, (p, v)) in self.points.iter().zip(&self.speeds).enumerate() {
                    let far = (*v * dt - way).length() + extra;
                    let pad = far + feel.thickness;
                    let pad = Vec3::new(pad, pad, pad);
                    if meet((*p - pad, *p + pad), bounds) {
                        let shape = Placed {
                            hull: Arc::clone(&dot),
                            radius: feel.thickness,
                            ..Placed::point(*p)
                        };
                        lean([(i, 1.0), (i, 0.0), (i, 0.0)], &shape, far);
                    }
                }
                // Corners, edges and small things also meet it between its points.
                if part.floor.is_some() || sheet {
                    continue;
                }
                for f in &self.faces {
                    let Some(at) = corners(&self.points, f) else {
                        continue;
                    };
                    let (lo, hi) = around(at);
                    let pad = Vec3::new(1.0, 1.0, 1.0) * (feel.thickness + extra);
                    if !meet((lo - pad, hi + pad), bounds) {
                        continue;
                    }
                    let Some(of) = meeting(&part, at, f) else {
                        continue;
                    };
                    let place = of
                        .iter()
                        .zip(at)
                        .fold(Vec3::ZERO, |s, ((_, w), p)| s + p * *w);
                    let shape = Placed {
                        hull: Arc::clone(&dot),
                        radius: feel.thickness,
                        ..Placed::point(place)
                    };
                    lean(of, &shape, extra);
                }
            }
            leans.extend(nearest.into_values().map(|(_, lean)| lean));
            near.push(Near {
                id,
                before: (body.linear_velocity(), body.angular_velocity()),
                gone: (Vec3::ZERO, Vec3::ZERO),
                from: body.centre() - way,
                body: body.clone(),
                moves,
                stops,
            });
        }
        leans.sort_by_key(|l| (l.body, l.of.map(|o| o.0)));
        (near, leans)
    }

    /// Goes on for `dt` seconds among the bodies of `world`, after they have taken their own step.
    pub fn step(&mut self, world: &mut World, feel: &Feel, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let feel = feel.sane();
        let dt = dt.min(crate::MAX_STEP);
        let fall = world.gravity() * feel.gravity_scale;
        let (mut near, mut leans) = self.feel_around(world, &feel, fall, dt);

        let h = dt / feel.precision as f32;
        let weight = feel.mass / self.points.len() as f32;
        let keep = (1.0 - feel.damping).powf(h * 60.0);
        let grown = 1.0 - feel.shrink;
        for n in 1..=feel.precision {
            self.clock = (self.clock + h) % 10_000.0;
            self.blow(&feel, h);
            let old = self.points.clone();
            for (p, v) in self.points.iter_mut().zip(&mut self.speeds) {
                *v = (*v + fall * h) * keep;
                *p = *p + *v * h;
            }
            for (&i, (from, to)) in &self.pins {
                if let Some(p) = self.points.get_mut(i) {
                    *p = from.lerp(*to, n as f32 / feel.precision as f32);
                }
            }
            for link in &self.links {
                let rest = link.rest * grown;
                draw_together(&mut self.points, &self.held, link, rest, feel.stiffness);
            }
            if feel.bending > 0.0 {
                for link in &self.bends {
                    let rest = link.rest * grown;
                    draw_together(&mut self.points, &self.held, link, rest, feel.bending);
                }
            }
            if self.closed && feel.shape > 0.0 {
                self.shape_back(feel.shape.powi(3));
            }
            if self.closed && feel.pressure > 0.0 {
                self.fill(&feel);
            }
            for lean in &mut leans {
                if let Some(near) = near.get_mut(lean.body) {
                    self.lean(lean, near, &old, &feel, (h, weight));
                }
            }
            for n in &mut near {
                let (v, w) = (n.body.linear_velocity(), n.body.angular_velocity());
                n.gone = (n.gone.0 + v * h, n.gone.1 + w * h);
            }
            for ((v, p), old) in self.speeds.iter_mut().zip(&mut self.points).zip(&old) {
                let next = (*p - *old) / h;
                if finite_vec(*p) && next.is_finite() {
                    let long = next.length();
                    *v = next * (crate::MAX_SPEED / long.max(crate::MAX_SPEED));
                } else {
                    // Out of range: stop rather than carry garbage on.
                    (*p, *v) = (*old, Vec3::ZERO);
                }
            }
        }
        for (from, to) in self.pins.values_mut() {
            *from = *to;
        }
        for n in near {
            let now = (n.body.linear_velocity(), n.body.angular_velocity());
            // What is asleep is not woken by a touch.
            let more = (now.0 - n.before.0).length() + (now.1 - n.before.1).length();
            let felt = more > if n.moves { 0.0 } else { WAKES };
            if n.body.kind() == BodyKind::Dynamic && felt {
                world.set_linear_velocity(n.id, now.0);
                world.set_angular_velocity(n.id, now.1);
                if let Some(b) = world.bodies.get_mut(n.id) {
                    // The world has taken it as far as its speed was.
                    b.go_on(n.gone.0 - n.before.0 * dt);
                }
            }
        }
    }

    /// Moves the points of a lean out of what they lean on by `by`.
    fn set_apart(&mut self, lean: &Lean, by: f32) {
        let free = |i: usize| self.held.get(i) == Some(&false);
        let all: f32 = lean
            .of
            .iter()
            .filter(|o| free(o.0))
            .map(|o| o.1 * o.1)
            .sum();
        if by <= 0.0 || all <= 1e-9 {
            return;
        }
        for (i, w) in lean.of {
            if self.held.get(i) == Some(&false) {
                if let Some(p) = self.points.get_mut(i) {
                    *p = *p + lean.normal * (by * w / all);
                }
            }
        }
    }

    /// Keeps a place out of what it leans on, has it rub there, and pushes back.
    fn lean(
        &mut self,
        lean: &mut Lean,
        near: &mut Near,
        old: &[Vec3],
        feel: &Feel,
        (h, weight): (f32, f32),
    ) {
        lean.inside = (lean.inside - COMES_OUT * h).max(0.0);
        // Where the place on the body is by now, with what other places have done to it.
        let (v, w) = (near.body.linear_velocity(), near.body.angular_velocity());
        let arm = lean.at - near.from;
        let (carried, by) = if near.moves {
            let by = near.gone.0 + v * h + (near.gone.1 + w * h).cross(arm);
            (v + w.cross(arm), by)
        } else {
            (near.body.velocity_at(lean.at), Vec3::ZERO)
        };
        let room = (lean.place(&self.points) - lean.at - by).dot(lean.normal);
        let deep = feel.thickness - room - lean.inside;
        if deep <= 0.0 {
            return;
        }
        let share: f32 = lean
            .of
            .iter()
            .filter(|o| self.held.get(o.0) == Some(&false))
            .map(|o| o.1 * o.1)
            .sum();
        // How much each gives way to a push: a held point does not.
        let (own, other) = (if near.stops.0 { share / weight } else { 0.0 }, lean.give);
        if own + other <= 0.0 {
            return;
        }
        let push = deep / (own + other);
        self.set_apart(lean, push * own);
        let mut back = lean.normal * -push;
        if near.stops.0 && share > 1e-9 {
            let went = lean.place(&self.points) - lean.place(old) - carried * h;
            let slid = went - lean.normal * went.dot(lean.normal);
            let long = slid.length();
            if long > 1e-9 {
                let rub = slid * (feel.friction * push * own / long).min(1.0);
                for (i, w) in lean.of {
                    if self.held.get(i) == Some(&false) {
                        if let Some(p) = self.points.get_mut(i) {
                            *p = *p - rub * (w / share);
                        }
                    }
                }
                back = back + rub * (weight / share);
            }
        }
        if other > 0.0 {
            near.body.take(back / h, near.body.centre() + arm);
        }
    }
}

impl Lean {
    /// Where it is among `points`.
    fn place(&self, points: &[Vec3]) -> Vec3 {
        self.of.iter().fold(Vec3::ZERO, |s, (i, w)| {
            s + points.get(*i).copied().unwrap_or(Vec3::ZERO) * *w
        })
    }
}

/// The place inside a triangle that is the nearest to a convex shape, as shares of its corners;
/// `None` when that is one of the corners.
fn meeting(part: &Placed, at: [Vec3; 3], f: &[usize; 3]) -> Option<[(usize, f32); 3]> {
    let [a, b, c] = at;
    let flat = (b - a).cross(c - a);
    let size = flat.length_squared();
    if size <= 1e-18 {
        return None;
    }
    let n = flat / size.sqrt();
    // The side the shape comes from.
    let side = if (part.middle() - a).dot(n) >= 0.0 {
        n
    } else {
        -n
    };
    let place = match crate::simplex::closest(&at, &part.points) {
        Some((own, _)) => own,
        // They cross: the point of the shape that has come the furthest through.
        None => {
            let tip = crate::simplex::furthest(&part.points, -side)?;
            tip - n * (tip - a).dot(n)
        }
    };
    let share = |p: Vec3, q: Vec3| (p - place).cross(q - place).dot(flat) / size;
    let shares = [share(b, c), share(c, a), share(a, b)];
    let inside = shares.iter().all(|s| *s >= -1e-4);
    let corner = shares.iter().any(|s| *s > 0.95);
    if !inside || corner {
        return None;
    }
    let [x, y, z] = shares.map(|s| s.max(0.0));
    let [i, j, k] = *f;
    Some([(i, x), (j, y), (k, z)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BodyDef, Piece, Shape};

    const DT: f32 = 1.0 / 60.0;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn world() -> World {
        World::new(v(0.0, -9.8, 0.0))
    }

    /// A level sheet two metres wide of `n` by `n` squares, `high` above the ground.
    fn sheet(n: usize, high: f32) -> Soft {
        let at = |i: usize| i as f32 / n as f32 * 2.0 - 1.0;
        let points = (0..=n)
            .flat_map(|z| (0..=n).map(move |x| (x, z)))
            .map(|(x, z)| v(at(x), high, at(z)))
            .collect();
        let row = n as u32 + 1;
        let faces: Vec<[u32; 3]> = (0..n as u32)
            .flat_map(|z| (0..n as u32).map(move |x| z * row + x))
            .flat_map(|a| [[a, a + row, a + row + 1], [a, a + row + 1, a + 1]])
            .collect();
        Soft::new(points, &faces).unwrap()
    }

    /// A cube a metre wide of `n` by `n` squares on each side.
    fn cube(n: usize, high: f32) -> Soft {
        let mut corners = Vec::new();
        for (out, u) in [
            (Vec3::X, Vec3::Y),
            (Vec3::Y, Vec3::Z),
            (Vec3::Z, Vec3::X),
            (-Vec3::X, Vec3::Y),
            (-Vec3::Y, Vec3::Z),
            (-Vec3::Z, Vec3::X),
        ] {
            let w = out.cross(u);
            let at = |i: usize, j: usize| {
                let part = |k: usize| k as f32 / n as f32 - 0.5;
                out * 0.5 + u * part(i) + w * part(j) + v(0.0, high, 0.0)
            };
            for (i, j) in (0..n).flat_map(|i| (0..n).map(move |j| (i, j))) {
                let [a, b, c, d] = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                corners.extend([a, b, c, a, c, d]);
            }
        }
        let (points, which) = weld(corners);
        let faces: Vec<[u32; 3]> = which.as_chunks::<3>().0.to_vec();
        Soft::new(points, &faces).unwrap()
    }

    fn body(world: &mut World, kind: BodyKind, shape: Shape, at: Vec3, mass: f32) -> BodyId {
        let mut def = BodyDef::new(kind, vec![Piece::new(shape).unwrap()], at);
        def.mass = Some(mass);
        world.add_body(def).unwrap()
    }

    fn floor(world: &mut World) -> BodyId {
        let shape = Shape::Floor {
            normal: Vec3::Y,
            offset: 0.0,
        };
        body(world, BodyKind::Static, shape, Vec3::ZERO, 1.0)
    }

    fn run(world: &mut World, soft: &mut Soft, feel: &Feel, seconds: f32) {
        for _ in 0..(seconds / DT).round() as usize {
            world.step(DT);
            soft.step(world, feel, DT);
        }
    }

    fn lowest(soft: &Soft) -> f32 {
        soft.points().iter().map(|p| p.y).fold(f32::MAX, f32::min)
    }

    fn highest(soft: &Soft) -> f32 {
        soft.points().iter().map(|p| p.y).fold(f32::MIN, f32::max)
    }

    fn fastest(soft: &Soft) -> f32 {
        soft.speeds.iter().map(|v| v.length()).fold(0.0, f32::max)
    }

    #[test]
    fn corners_a_hair_apart_are_one() {
        let (points, which) = weld([
            v(0.0, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(1.0, 0.0, 1e-7),
            v(-0.0, -1e-7, 0.0),
            v(1.0, 0.0, 0.01),
        ]);
        assert_eq!(which, [0, 1, 1, 0, 2]);
        assert_eq!(points.len(), 3);
        assert_eq!(cube(4, 0.0).points().len(), 6 * 16 + 2);
    }

    #[test]
    fn a_loose_sheet_falls_as_anything_does_and_lies_down() {
        let (mut w, mut s) = (world(), sheet(8, 5.0));
        let feel = Feel {
            damping: 0.0,
            ..Feel::default()
        };
        run(&mut w, &mut s, &feel, 0.5);
        assert!(
            (lowest(&s) - (5.0 - 4.9 * 0.25)).abs() < 0.03,
            "{}",
            lowest(&s)
        );
        floor(&mut w);
        run(&mut w, &mut s, &Feel::default(), 4.0);
        assert!(
            lowest(&s) > 0.029 && highest(&s) < 0.05,
            "{} {}",
            lowest(&s),
            highest(&s)
        );
        assert!(fastest(&s) < 0.05, "{}", fastest(&s));
    }

    #[test]
    fn a_sheet_held_by_an_edge_hangs_from_it() {
        let (mut w, mut s) = (world(), sheet(12, 5.0));
        for i in 0..13 {
            let at = s.points()[i];
            assert!(s.hold(i, at));
        }
        assert!(!s.hold(10_000, Vec3::ZERO));
        run(&mut w, &mut s, &Feel::default(), 6.0);
        // Two metres of cloth, a little longer for its own weight.
        let long = 5.0 - lowest(&s);
        assert!((1.95..2.2).contains(&long), "{long}");
        assert_eq!(s.points()[0], v(-1.0, 5.0, -1.0));
        // What is held can be led, and the rest follows; let go, it all falls.
        for i in 0..13 {
            let at = s.points()[i];
            s.hold(i, at + v(0.0, 1.0, 0.0));
        }
        run(&mut w, &mut s, &Feel::default(), 3.0);
        assert!((highest(&s) - 6.0).abs() < 1e-3);
        assert!((6.0 - lowest(&s) - long).abs() < 0.05);
        s.let_go();
        run(&mut w, &mut s, &Feel::default(), 0.5);
        assert!(highest(&s) < 5.0);
    }

    #[test]
    fn a_sheet_drapes_over_a_ball_and_a_box_without_going_through() {
        for shape in [
            Shape::Sphere { radius: 0.5 },
            Shape::Box {
                half: v(0.45, 0.45, 0.45),
            },
        ] {
            let (mut w, mut s) = (world(), sheet(16, 2.0));
            floor(&mut w);
            body(
                &mut w,
                BodyKind::Static,
                shape.clone(),
                v(0.05, 0.6, 0.0),
                1.0,
            );
            run(&mut w, &mut s, &Feel::default(), 4.0);
            assert!(highest(&s) > 1.0, "{shape:?} {}", highest(&s));
            assert!(lowest(&s) < 0.4, "{shape:?} {}", lowest(&s));
            assert!(lowest(&s) > 0.02);
            for p in s.points() {
                let d = *p - v(0.05, 0.6, 0.0);
                let out = match shape {
                    Shape::Sphere { .. } => d.length() - 0.5,
                    _ => d.x.abs().max(d.y.abs()).max(d.z.abs()) - 0.45,
                };
                assert!(out > 0.0, "{shape:?} {p:?} {out}");
            }
        }
    }

    #[test]
    fn a_held_sheet_catches_a_ball() {
        for (radius, mass) in [(0.3, 1.0), (0.05, 0.2), (0.3, 5.0)] {
            let (mut w, mut s) = (world(), sheet(16, 2.0));
            for i in 0..s.points().len() {
                let at = s.points()[i];
                if at.x.abs() > 0.99 || at.z.abs() > 0.99 {
                    s.hold(i, at);
                }
            }
            let ball = body(
                &mut w,
                BodyKind::Dynamic,
                Shape::Sphere { radius },
                v(0.06, 2.8, 0.04),
                mass,
            );
            let feel = Feel {
                damping: 0.05,
                ..Feel::default()
            };
            run(&mut w, &mut s, &feel, 14.0);
            let b = w.body(ball).unwrap();
            let high = b.position().y;
            assert!((1.2..2.4).contains(&high), "{radius} {mass}: {high}");
            assert!(
                b.linear_velocity().length() < 0.5,
                "{:?}",
                b.linear_velocity()
            );
            assert!(lowest(&s) < 2.0 - 0.001);
        }
    }

    #[test]
    fn jelly_wobbles_and_keeps_its_shape_while_an_empty_bag_does_not() {
        let jelly = Feel {
            shape: 0.3,
            pressure: 1.0,
            stiffness: 0.02,
            bending: 0.0,
            ..Feel::default()
        };
        let bag = Feel {
            shape: 0.0,
            pressure: 0.0,
            ..jelly
        };
        let mut tall = Vec::new();
        for feel in [jelly, bag] {
            let (mut w, mut s) = (world(), cube(6, 2.0));
            assert!(s.closed());
            floor(&mut w);
            let mut squeezed = f32::MAX;
            for _ in 0..240 {
                run(&mut w, &mut s, &feel, DT);
                squeezed = squeezed.min(highest(&s) - lowest(&s));
            }
            assert!(lowest(&s) > 0.02);
            tall.push((squeezed, highest(&s) - lowest(&s)));
        }
        let [(squeezed, jelly), (_, bag)] = tall[..] else {
            panic!()
        };
        assert!(squeezed < 0.97, "it gives way when it lands: {squeezed}");
        assert!((0.85..1.15).contains(&jelly), "{jelly}");
        assert!(bag < 0.8, "{bag}");
    }

    #[test]
    fn a_balloon_swells() {
        let (mut w, mut s) = (World::new(Vec3::ZERO), cube(6, 0.0));
        let feel = Feel {
            pressure: 1.5,
            stiffness: 0.1,
            ..Feel::default()
        };
        run(&mut w, &mut s, &feel, 2.0);
        let held = volume_of(s.points(), &s.faces, mean(s.points()));
        assert!(held > 1.25, "{held}");
    }

    #[test]
    fn the_wind_lifts_a_flag_and_the_air_slows_a_sheet() {
        let hang = |wind: Vec3| {
            let (mut w, mut s) = (world(), sheet(10, 5.0));
            for i in 0..11 {
                let at = s.points()[i * 11];
                s.hold(i * 11, at);
            }
            let feel = Feel {
                wind,
                mass: 0.3,
                ..Feel::default()
            };
            run(&mut w, &mut s, &feel, 5.0);
            mean(s.points())
        };
        let (calm, windy) = (hang(Vec3::ZERO), hang(v(12.0, 0.0, 0.0)));
        assert!(windy.y > calm.y + 0.3, "{calm:?} {windy:?}");
        assert!(windy.x > calm.x + 0.3);
        let fall = |drag: f32| {
            let (mut w, mut s) = (world(), sheet(6, 10.0));
            let feel = Feel {
                drag,
                mass: 0.5,
                ..Feel::default()
            };
            run(&mut w, &mut s, &feel, 1.0);
            mean(s.points()).y
        };
        assert!(fall(1.0) > fall(0.0) + 1.0);
    }

    #[test]
    fn layers_and_what_is_skipped_are_gone_through() {
        let under = |feel: Feel, skip: bool| {
            let (mut w, mut s) = (world(), sheet(4, 1.0));
            let f = floor(&mut w);
            let feel = Feel {
                skip: skip.then_some(f),
                ..feel
            };
            run(&mut w, &mut s, &feel, 1.0);
            highest(&s) < 0.0
        };
        assert!(!under(Feel::default(), false));
        assert!(under(Feel::default(), true));
        let other = Feel {
            mask: 2,
            ..Feel::default()
        };
        assert!(under(other, false));
    }

    #[test]
    fn a_fast_sheet_stops_at_a_thin_floor() {
        let (mut w, mut s) = (world(), sheet(8, 3.0));
        let thin = Shape::Box {
            half: v(5.0, 0.01, 5.0),
        };
        body(&mut w, BodyKind::Static, thin, Vec3::ZERO, 1.0);
        s.push(v(0.0, -80.0, 0.0), None);
        run(&mut w, &mut s, &Feel::default(), 1.0);
        assert!(lowest(&s) > 0.0, "{}", lowest(&s));
    }

    #[test]
    fn hostile_input_is_refused_or_survived() {
        assert!(Soft::new(vec![], &[]).is_err());
        assert!(Soft::new(vec![v(f32::NAN, 0.0, 0.0); 3], &[[0, 1, 2]]).is_err());
        assert!(Soft::new(vec![Vec3::ZERO; 3], &[[0, 1, 9], [1, 1, 2]]).is_err());
        assert!(weld([v(f32::NAN, f32::INFINITY, 0.0); 3]).0.len() <= 3);
        // All in one place, with numbers that make no sense.
        let mut s = Soft::new(vec![Vec3::ONE; 3], &[[0, 1, 2]]).unwrap();
        let mut w = world();
        floor(&mut w);
        let feel = Feel {
            mass: f32::NAN,
            stiffness: f32::INFINITY,
            wind: v(f32::NAN, 0.0, 0.0),
            precision: u32::MAX,
            thickness: -1.0,
            shrink: 1e30,
            pressure: -4.0,
            ..Feel::default()
        };
        s.push(v(1e30, 1e30, 0.0), Some(Vec3::ONE));
        for _ in 0..20 {
            s.step(&mut w, &feel, DT);
            s.step(&mut w, &feel, f32::NAN);
        }
        assert!(s.points().iter().all(|p| p.is_finite()));
        assert!(!s.hold(0, v(f32::NAN, 0.0, 0.0)));
    }

    #[test]
    fn the_same_goes_the_same_way() {
        let end = || {
            let (mut w, mut s) = (world(), sheet(10, 2.0));
            floor(&mut w);
            let half = v(0.3, 0.3, 0.3);
            body(
                &mut w,
                BodyKind::Dynamic,
                Shape::Box { half },
                v(0.0, 0.5, 0.0),
                1.0,
            );
            run(&mut w, &mut s, &Feel::default(), 2.0);
            s.points().to_vec()
        };
        assert_eq!(end(), end());
    }
}
