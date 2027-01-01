// SPDX-License-Identifier: MIT
//! An emitter's settings, and its particles at a moment, as a pure function of time. The flat and
//! the 3D emitters fly the same way: a flat one stays at `z = 0`.

use orbe_core::{share, Curve, Handle, Ramp};
use orbe_math::{Color, Mat4, Quat, Vec3};
use orbe_scene::{Node, SceneTree};

use crate::chain::{births, Birth};
use crate::flight::{Flight, Flown, Launch};
use crate::path::Path;
use crate::ramp::{shifted, tint};
use crate::source::{points, Source, Spot};
use crate::swirl::Swirl;
use crate::{color, flag, is_2d, is_3d, lerp, num, rand, vec2, vec3};
use crate::{Surroundings, MAX_PARTICLES, MIN_LIFETIME};

/// Most stretches a trail is drawn with.
const MAX_SECTIONS: f64 = 64.0;
/// How many particles are followed by one core at a time.
const SHARE: usize = 128;

/// One live particle, placed in the scene.
#[derive(Clone, Debug, PartialEq)]
pub struct Particle {
    /// Where it is.
    pub position: Vec3,
    /// How its emitter turned and sized it, without a place.
    pub basis: Mat4,
    /// How far it is turned in its own plane, in radians.
    pub rotation: f32,
    /// Scale factor (1 is the default size).
    pub scale: f32,
    /// How much of its life has gone by, from 0 to 1.
    pub lived: f32,
    /// Colour.
    pub color: Color,
    /// Where it has just been, newest first, when its emitter leaves trails.
    pub trail: Vec<Vec3>,
}

/// A number picked between two for each particle, times a curve over its life.
#[derive(Clone, Debug)]
pub(crate) struct Varied {
    low: f32,
    high: f32,
    curve: Curve,
}

impl Varied {
    fn read(tree: &SceneTree, h: Handle<Node>, name: &str, default: f64) -> Varied {
        Varied {
            low: num(tree, h, &format!("{name}_min"), default) as f32,
            high: num(tree, h, &format!("{name}_max"), default) as f32,
            curve: Curve::read(tree.property(h, &format!("{name}_curve"))),
        }
    }

    /// The number the pick `u` gives, `lived` into the life.
    pub(crate) fn at(&self, u: f32, lived: f32) -> f32 {
        lerp(self.low, self.high, u) * self.curve.at(lived)
    }

    /// Its mean since birth.
    fn mean(&self, u: f32, lived: f32) -> f32 {
        lerp(self.low, self.high, u) * self.curve.mean(lived)
    }

    /// Whether it is always zero.
    pub(crate) fn is_zero(&self) -> bool {
        self.low == 0.0 && self.high == 0.0
    }

    /// Whether it stays the same for a whole life.
    pub(crate) fn is_steady(&self) -> bool {
        self.curve.is_empty()
    }
}

/// An emitter's settings.
#[derive(Clone, Debug)]
pub struct Emitter {
    node: Handle<Node>,
    flat: bool,
    amount: usize,
    lifetime: f64,
    one_shot: bool,
    explosiveness: f64,
    lifetime_randomness: f64,
    seed: u64,
    shape: i64,
    sphere_radius: f32,
    extents: Vec3,
    ring: (f32, f32),
    ring_axis: Vec3,
    ring_height: f32,
    /// The points it is born on.
    points: Option<Source>,
    /// Whether they set off away from what they are born on.
    outwards: bool,
    /// Whether they take its colours.
    tinted: bool,
    direction: Vec3,
    spread: f32,
    velocity: Varied,
    flight: Flight,
    angle: Varied,
    spin: Varied,
    align: bool,
    scale: Varied,
    /// How many times its size a particle has become when it dies.
    scale_end: f32,
    color: Color,
    /// The colour a particle has turned into when it dies.
    color_end: Color,
    ramp: Ramp,
    born: Ramp,
    hue: Varied,
    /// How long ago a trail ends, and in how many stretches; none when there are no trails.
    trail: Option<(f32, usize)>,
    path: Path,
}

/// A unit direction within `spread` radians of `axis`, picked evenly over the cap from `a` and `b`.
fn cone(axis: Vec3, spread: f32, a: f32, b: f32) -> Vec3 {
    let helper = if axis.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    let side = axis.cross(helper).normalized().unwrap_or(helper);
    let up = axis.cross(side);
    let cos = 1.0 - a * (1.0 - spread.cos());
    let sin = (1.0 - cos * cos).max(0.0).sqrt();
    let turn = b * std::f32::consts::TAU;
    axis * cos + side * (sin * turn.cos()) + up * (sin * turn.sin())
}

/// `world` without its translation.
fn turned_and_sized(world: &Mat4) -> Mat4 {
    let mut m = *world;
    m.cols[3] = Mat4::IDENTITY.cols[3];
    m
}

/// The axes that point a particle's own Y along `way`, as large as those of `basis`.
fn along(way: Vec3, basis: &Mat4, flat: bool) -> Option<Mat4> {
    let y = way.normalized()?;
    let x = if flat {
        Vec3::new(y.y, -y.x, 0.0)
    } else {
        let helper = if y.x.abs() < 0.9 { Vec3::X } else { Vec3::Z };
        (helper - y * helper.dot(y)).normalized()?
    };
    let [a, b, c, _] = basis.axes();
    let size = Vec3::new(a.length(), b.length(), c.length());
    Some(Mat4::from_quat(Quat::from_axes(x, y)?) * Mat4::from_scale(size))
}

impl Emitter {
    /// Reads the settings of the emitter `h`, when it is one.
    pub fn read(tree: &SceneTree, h: Handle<Node>) -> Option<Emitter> {
        let kind = tree.node(h)?.kind();
        let flat = is_2d(kind);
        if !flat && !is_3d(kind) {
            return None;
        }
        let vector = |key: &str, default: Vec3| {
            if flat {
                vec2(tree, h, key, default)
            } else {
                vec3(tree, h, key, default)
            }
        };
        let positive = |key: &str, default: f64| num(tree, h, key, default).max(0.0) as f32;
        let varied = |name: &str| Varied::read(tree, h, name, 0.0);
        let (ahead, fall, box_key) = if flat {
            (Vec3::X, Vec3::new(0.0, 980.0, 0.0), "emission_rect_extents")
        } else {
            (Vec3::Y, Vec3::new(0.0, -9.8, 0.0), "emission_box_extents")
        };
        let shape = num(tree, h, "emission_shape", 0.0) as i64;
        let start_color = color(tree, h, "color").unwrap_or(Color::new(1.0, 1.0, 1.0, 1.0));
        Some(Emitter {
            node: h,
            flat,
            amount: num(tree, h, "amount", 8.0).clamp(0.0, MAX_PARTICLES as f64) as usize,
            lifetime: num(tree, h, "lifetime", 1.0).clamp(MIN_LIFETIME, 1.0e6),
            one_shot: flag(tree, h, "one_shot", false),
            explosiveness: num(tree, h, "explosiveness", 0.0).clamp(0.0, 1.0),
            lifetime_randomness: num(tree, h, "lifetime_randomness", 0.0).clamp(0.0, 1.0),
            seed: num(tree, h, "seed", 1_190_364_549.0) as i64 as u64,
            shape,
            points: matches!(shape, 4 | 5)
                .then(|| points(tree, h, flat))
                .flatten(),
            outwards: shape == 5 || (shape == 7 && flag(tree, h, "emission_outwards", false)),
            tinted: flag(tree, h, "emission_tinted", true),
            sphere_radius: positive("emission_sphere_radius", 1.0),
            extents: vector(box_key, Vec3::ONE),
            ring: {
                let (a, b) = (
                    positive("emission_ring_inner_radius", 0.8),
                    positive("emission_ring_radius", 1.0),
                );
                (a.min(b), a.max(b))
            },
            ring_axis: vec3(tree, h, "emission_ring_axis", Vec3::Z)
                .normalized()
                .unwrap_or(Vec3::Z),
            ring_height: positive("emission_ring_height", 1.0),
            direction: vector("direction", ahead).normalized().unwrap_or(ahead),
            spread: (num(tree, h, "spread", 45.0).clamp(0.0, 180.0) as f32).to_radians(),
            velocity: varied("initial_velocity"),
            flight: Flight {
                flat,
                gravity: vector("gravity", fall),
                damping: varied("damping"),
                linear: varied("linear_accel"),
                radial: varied("radial_accel"),
                tangential: varied("tangential_accel"),
                orbit: varied("orbit_velocity"),
                collision: num(tree, h, "collision_mode", 0.0) as i64,
                friction: num(tree, h, "collision_friction", 0.0).clamp(0.0, 1.0) as f32,
                bounce: num(tree, h, "collision_bounce", 0.0).clamp(0.0, 1.0) as f32,
                size: positive("collision_base_size", if flat { 1.0 } else { 0.01 }),
                attracted: flag(tree, h, "attractor_interaction_enabled", true),
                swirl: Swirl::read(tree, h, flat),
            },
            angle: varied("angle"),
            spin: varied("angular_velocity"),
            align: flag(tree, h, "particle_flag_align_y", false),
            scale: Varied::read(tree, h, "scale_amount", 1.0),
            scale_end: num(tree, h, "scale_end", 1.0).clamp(0.0, 1000.0) as f32,
            color: start_color,
            color_end: color(tree, h, "color_end").unwrap_or(start_color),
            ramp: Ramp::read(tree.property(h, "color_ramp")),
            born: Ramp::read(tree.property(h, "color_initial_ramp")),
            hue: varied("hue_variation"),
            trail: flag(tree, h, "trail_enabled", false).then(|| {
                let long = num(tree, h, "trail_lifetime", 0.3).clamp(0.001, 600.0) as f32;
                let sections = num(tree, h, "trail_sections", 8.0);
                (long, sections.clamp(1.0, MAX_SECTIONS) as usize)
            }),
            path: Path::read(tree, h),
        })
    }

    /// How long one cycle lasts, in seconds.
    pub fn lifetime(&self) -> f64 {
        self.lifetime
    }

    /// Where the particle with the numbers `u` is born, in the emitter's own space.
    fn spot(&self, u: &impl Fn(u64) -> f32, around: &Surroundings) -> Spot {
        let picks = [u(17), u(11), u(12)];
        let shaped = around.source(self.node).filter(|_| self.shape == 7);
        let spot = if let Some((source, to)) = shaped {
            source.spot(picks).map(|s| Spot {
                at: to.transform_point(s.at),
                out: s.out.and_then(|o| to.transform_vector(o).normalized()),
                ..s
            })
        } else {
            self.points.as_ref().and_then(|p| p.spot(picks))
        };
        spot.unwrap_or_else(|| Spot::plain(self.spawn_point(u)))
    }

    fn spawn_point(&self, u: &impl Fn(u64) -> f32) -> Vec3 {
        let (a, b, c) = (u(10), u(11), u(12));
        let round = a * std::f32::consts::TAU;
        match (self.shape, self.flat) {
            (1 | 2, true) => {
                let r = if self.shape == 1 { b.sqrt() } else { 1.0 };
                Vec3::new(round.cos(), round.sin(), 0.0) * (r * self.sphere_radius)
            }
            (1 | 2, false) => {
                let r = if self.shape == 1 { a.cbrt() } else { 1.0 };
                cone(Vec3::Y, std::f32::consts::PI, b, c) * (r * self.sphere_radius)
            }
            (3, _) => Vec3::new(
                (a * 2.0 - 1.0) * self.extents.x.abs(),
                (b * 2.0 - 1.0) * self.extents.y.abs(),
                if self.flat {
                    0.0
                } else {
                    (c * 2.0 - 1.0) * self.extents.z.abs()
                },
            ),
            (6, true) => {
                Vec3::new(round.cos(), round.sin(), 0.0) * lerp(self.ring.0, self.ring.1, b)
            }
            (6, false) => {
                let side = cone(self.ring_axis, std::f32::consts::FRAC_PI_2, 1.0, a);
                side * lerp(self.ring.0, self.ring.1, b)
                    + self.ring_axis * ((c - 0.5) * self.ring_height)
            }
            _ => Vec3::ZERO,
        }
    }

    /// How many it lets go in a cycle, or for each particle it is born from.
    pub(crate) fn amount(&self) -> usize {
        self.amount
    }

    /// How long the particle `who` lives.
    pub(crate) fn life_of(&self, who: (u64, u64)) -> f64 {
        self.lifetime * (1.0 - self.lifetime_randomness * f64::from(self.pick(who)(3)))
    }

    /// The random numbers of the particle `who`.
    fn pick(&self, who: (u64, u64)) -> impl Fn(u64) -> f32 {
        let seed = self.seed;
        move |k| rand(seed, who.0, who.1, k)
    }

    /// The births until `time` of an emitter placed at `world`, among which are all of those no
    /// longer than `span` seconds ago. `stop` is the time emission stopped, when it did: nothing is
    /// born after it.
    pub(crate) fn births(
        &self,
        time: f64,
        stop: Option<f64>,
        world: &Mat4,
        span: f64,
    ) -> Vec<Birth> {
        let mut out = Vec::new();
        if self.amount == 0 || !time.is_finite() || time < 0.0 {
            return out;
        }
        // The newest birth of each at or before `time`, and those before it that still matter.
        let most = (2 * MAX_PARTICLES / self.amount).max(1) as f64;
        let earlier = (span / self.lifetime).ceil().clamp(1.0, most) as u64;
        for i in 0..self.amount {
            let turn = i as f64 / self.amount as f64;
            let offset = turn * self.lifetime * (1.0 - self.explosiveness);
            let newest = ((time - offset) / self.lifetime).floor();
            if newest < 0.0 {
                continue;
            }
            let newest = newest as u64;
            for cycle in newest.saturating_sub(earlier)..=newest {
                let born = cycle as f64 * self.lifetime + offset;
                let late = stop.is_some_and(|s| born > s) || (self.one_shot && cycle > 0);
                if born > time || late {
                    continue;
                }
                let who = (i as u64, cycle);
                out.push(Birth {
                    born,
                    life: self.life_of(who),
                    place: self.path.at(born).unwrap_or(*world),
                    carried: Vec3::ZERO,
                    who,
                    tint: Color::new(1.0, 1.0, 1.0, 1.0),
                });
            }
        }
        out
    }

    /// The live particles at `time` of an emitter placed at `world`. `stop` is the time emission
    /// stopped, when it did (nothing is born after it; what was already born lives out its life).
    pub fn particles(
        &self,
        time: f64,
        stop: Option<f64>,
        world: &Mat4,
        around: &Surroundings,
    ) -> Vec<Particle> {
        let births = self.births(time, stop, world, self.lifetime);
        self.alive(&births, time, around)
    }

    /// The particles of `births` that are alive at `time`.
    fn alive(&self, births: &[Birth], time: f64, around: &Surroundings) -> Vec<Particle> {
        let shown = |b: &Birth| {
            let age = time - b.born;
            (age < b.life).then(|| self.particle(b, age as f32, around))?
        };
        if births.len() < 2 * SHARE || !self.flight.collides(around) {
            return births.iter().filter_map(shown).collect();
        }
        // Those that look at what is around them take long enough to do them on all cores.
        let shares = births.chunks(SHARE);
        let mut done: Vec<Vec<Particle>> = shares.clone().map(|_| Vec::new()).collect();
        let jobs = shares.zip(done.iter_mut()).collect();
        share(jobs, |(births, out): (&[Birth], &mut Vec<Particle>)| {
            *out = births.iter().filter_map(shown).collect();
        });
        done.into_iter().flatten().collect()
    }

    /// Where the particle `b` is at `age`, and was at the earlier `ages`.
    fn flown(&self, b: &Birth, age: f32, ages: &[f32], around: &Surroundings) -> Option<Flown> {
        let (u, place) = (self.pick(b.who), &b.place);
        let spot = self.spot(&u, around);
        let ahead = spot.out.filter(|_| self.outwards);
        let ahead = ahead.unwrap_or(self.direction);
        let way = if self.flat {
            let turn = (u(0) * 2.0 - 1.0) * self.spread;
            let (sin, cos) = turn.sin_cos();
            let d = ahead;
            Vec3::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos, 0.0)
        } else {
            cone(ahead, self.spread, u(0), u(2))
        };
        // One that stays with its emitter falls as the emitter does; a free one falls down.
        let falling = if self.path.follows() {
            place.transform_vector(self.flight.gravity)
        } else {
            self.flight.gravity
        };
        let launch = Launch {
            start: place.transform_point(spot.at),
            centre: place.transform_point(Vec3::ZERO),
            way: place.transform_vector(way),
            speed: self.velocity.at(u(1), 0.0),
            carried: b.carried,
            born: b.born,
            gravity: falling,
            picks: [u(7), u(13), u(14), u(15), u(16)],
            life: b.life as f32,
        };
        self.flight.fly(&launch, age, ages, around)
    }

    /// When and where the particle `b` had ended by `age`, and how fast it went: at the end of its
    /// life or on what it vanishes on. `None` while it goes on.
    pub(crate) fn end(
        &self,
        b: &Birth,
        age: f64,
        around: &Surroundings,
    ) -> Option<(f64, Vec3, Vec3)> {
        let flown = self.flown(b, age as f32, &[], around)?;
        let at = match flown.gone {
            Some(at) => f64::from(at).min(b.life),
            None => (age >= b.life).then_some(b.life)?,
        };
        Some((at, flown.position, flown.velocity))
    }

    /// Where the particle `b` was at each of `ages`, in order, and how fast it went. Those it did
    /// not live to see are left out.
    pub(crate) fn passes(
        &self,
        b: &Birth,
        ages: &[f64],
        around: &Surroundings,
    ) -> Vec<(f64, Vec3, Vec3)> {
        // Each is seen twice, a moment apart, to know how fast it went.
        let moment = |a: f64| (a * 0.5).min(0.01);
        let twice = |a: &f64| [*a as f32, (*a - moment(*a)) as f32];
        let asked: Vec<f32> = ages.iter().rev().flat_map(twice).collect();
        let Some(flown) = asked
            .first()
            .and_then(|last| self.flown(b, *last, &asked, around))
        else {
            return Vec::new();
        };
        let seen = ages.iter().rev().zip(flown.before.chunks(2));
        let mut out: Vec<_> = seen
            .filter(|(a, _)| flown.gone.is_none_or(|gone| **a < f64::from(gone)))
            .filter_map(|(a, places)| match places {
                [now, just] if moment(*a) > 0.0 => {
                    Some((*a, *now, (*now - *just) * (1.0 / moment(*a) as f32)))
                }
                _ => None,
            })
            .collect();
        out.reverse();
        out
    }

    /// The colour the particle `b` is born with.
    pub(crate) fn colour_at_birth(&self, b: &Birth, around: &Surroundings) -> Color {
        self.colour(b, &self.pick(b.who), 0.0, around)
    }

    /// The colour of the particle `b`, `lived` into its life.
    fn colour(
        &self,
        b: &Birth,
        u: &impl Fn(u64) -> f32,
        lived: f32,
        around: &Surroundings,
    ) -> Color {
        let (from, to) = (self.color, self.color_end);
        let plain = Color::new(
            lerp(from.r, to.r, lived),
            lerp(from.g, to.g, lived),
            lerp(from.b, to.b, lived),
            lerp(from.a, to.a, lived),
        );
        let color = tint(tint(plain, self.ramp.at(lived)), self.born.at(u(8)));
        let color = tint(color, b.tint);
        let color = if self.tinted && matches!(self.shape, 4 | 5 | 7) {
            tint(color, self.spot(u, around).color)
        } else {
            color
        };
        if self.hue.is_zero() {
            color
        } else {
            shifted(color, self.hue.at(u(9), lived))
        }
    }

    /// The particle `b`, `age` seconds after its birth.
    fn particle(&self, b: &Birth, age: f32, around: &Surroundings) -> Option<Particle> {
        let u = self.pick(b.who);
        let lived = (age / b.life as f32).clamp(0.0, 1.0);
        let sections = self
            .trail
            .map(|(long, n)| (1..=n).map(move |k| age - long * k as f32 / n as f32));
        let ages: Vec<f32> = sections.into_iter().flatten().collect();
        let flown = self.flown(b, age, &ages, around)?;
        if flown.gone.is_some() {
            return None;
        }
        let mut basis = turned_and_sized(&b.place);
        let mut rotation =
            (self.angle.at(u(4), lived) + self.spin.mean(u(5), lived) * age).to_radians();
        if self.align {
            if let Some(b) = along(flown.velocity, &basis, self.flat) {
                (basis, rotation) = (b, 0.0);
            }
        }
        let particle = Particle {
            position: flown.position,
            basis,
            rotation,
            scale: self.scale.at(u(6), lived).max(0.0) * lerp(1.0, self.scale_end, lived),
            lived,
            color: self.colour(b, &u, lived, around),
            trail: flown.before,
        };
        (particle.position.is_finite() && rotation.is_finite()).then_some(particle)
    }
}

/// The particles of emitter `h`, placed at `world`, right now: from its properties and clock.
/// Empty when `h` is not an emitter. For one that may be born from another's particles see
/// [`live_in`].
pub fn live(
    tree: &SceneTree,
    h: Handle<Node>,
    world: &Mat4,
    around: &Surroundings,
) -> Vec<Particle> {
    live_in(tree, h, &|_| *world, around)
}

/// The particles of emitter `h` right now, where `world` says each node is.
pub fn live_in(
    tree: &SceneTree,
    h: Handle<Node>,
    world: &dyn Fn(Handle<Node>) -> Mat4,
    around: &Surroundings,
) -> Vec<Particle> {
    let Some(e) = Emitter::read(tree, h) else {
        return Vec::new();
    };
    match births(tree, h, &e, world, around, (e.lifetime, 0)) {
        Some((time, births)) => e.alive(&births, time, around),
        None => Vec::new(),
    }
}
