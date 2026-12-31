// SPDX-License-Identifier: MIT
//! An emitter's settings, and its particles at a moment, as a pure function of time. The flat and
//! the 3D emitters fly the same way: a flat one stays at `z = 0`.

use orbe_core::{Handle, Variant};
use orbe_math::{Color, Mat4, Quat, Vec3};
use orbe_scene::{Node, SceneTree};

use crate::flight::{Flight, Launch};
use crate::path::Path;
use crate::ramp::{shifted, tint, Curve, Ramp};
use crate::{clock, color, flag, is_2d, is_3d, lerp, num, rand, vec2, vec3};
use crate::{Surroundings, MAX_PARTICLES, MIN_LIFETIME};

/// Most stretches a trail is drawn with.
const MAX_SECTIONS: f64 = 64.0;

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
            curve: Curve::read(tree, h, &format!("{name}_curve")),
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
        let start_color = color(tree, h, "color").unwrap_or(Color::new(1.0, 1.0, 1.0, 1.0));
        Some(Emitter {
            flat,
            amount: num(tree, h, "amount", 8.0).clamp(0.0, MAX_PARTICLES as f64) as usize,
            lifetime: num(tree, h, "lifetime", 1.0).clamp(MIN_LIFETIME, 1.0e6),
            one_shot: flag(tree, h, "one_shot", false),
            explosiveness: num(tree, h, "explosiveness", 0.0).clamp(0.0, 1.0),
            lifetime_randomness: num(tree, h, "lifetime_randomness", 0.0).clamp(0.0, 1.0),
            seed: num(tree, h, "seed", 1_190_364_549.0) as i64 as u64,
            shape: num(tree, h, "emission_shape", 0.0) as i64,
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
                size: positive("collision_base_size", 0.01),
                attracted: flag(tree, h, "attractor_interaction_enabled", true),
            },
            angle: varied("angle"),
            spin: varied("angular_velocity"),
            align: flag(tree, h, "particle_flag_align_y", false),
            scale: Varied::read(tree, h, "scale_amount", 1.0),
            scale_end: num(tree, h, "scale_end", 1.0).clamp(0.0, 1000.0) as f32,
            color: start_color,
            color_end: color(tree, h, "color_end").unwrap_or(start_color),
            ramp: Ramp::read(tree, h, "color_ramp"),
            born: Ramp::read(tree, h, "color_initial_ramp"),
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

    /// The live particles at `time` of an emitter placed at `world`. `stop` is the time emission
    /// stopped, when it did (nothing is born after it; what was already born lives out its life).
    pub fn particles(
        &self,
        time: f64,
        stop: Option<f64>,
        world: &Mat4,
        around: &Surroundings,
    ) -> Vec<Particle> {
        let mut out = Vec::new();
        if self.amount == 0 || !time.is_finite() || time < 0.0 {
            return out;
        }
        for i in 0..self.amount {
            let turn = i as f64 / self.amount as f64;
            let offset = turn * self.lifetime * (1.0 - self.explosiveness);
            // The newest birth at or before `time`, and the one before, that may still be alive.
            let newest = ((time - offset) / self.lifetime).floor();
            if newest < 0.0 {
                continue;
            }
            let newest = newest as u64;
            for cycle in newest.saturating_sub(1)..=newest {
                let born = cycle as f64 * self.lifetime + offset;
                let late = stop.is_some_and(|s| born > s) || (self.one_shot && cycle > 0);
                if born > time || late {
                    continue;
                }
                let u = |k| rand(self.seed, i as u64, cycle, k);
                let life = self.lifetime * (1.0 - self.lifetime_randomness * f64::from(u(3)));
                let age = time - born;
                if age < life {
                    let place = self.path.at(born).unwrap_or(*world);
                    out.extend(self.particle(&u, age as f32, life as f32, &place, around));
                }
            }
        }
        out
    }

    /// The particle with the picks `u`, `age` seconds after its birth at `place`.
    fn particle(
        &self,
        u: &impl Fn(u64) -> f32,
        age: f32,
        life: f32,
        place: &Mat4,
        around: &Surroundings,
    ) -> Option<Particle> {
        let lived = (age / life).clamp(0.0, 1.0);
        let way = if self.flat {
            let turn = (u(0) * 2.0 - 1.0) * self.spread;
            let (sin, cos) = turn.sin_cos();
            let d = self.direction;
            Vec3::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos, 0.0)
        } else {
            cone(self.direction, self.spread, u(0), u(2))
        };
        // One that stays with its emitter falls as the emitter does; a free one falls down.
        let falling = if self.path.follows() {
            place.transform_vector(self.flight.gravity)
        } else {
            self.flight.gravity
        };
        let launch = Launch {
            start: place.transform_point(self.spawn_point(u)),
            centre: place.transform_point(Vec3::ZERO),
            way: place.transform_vector(way),
            speed: self.velocity.at(u(1), 0.0),
            gravity: falling,
            picks: [u(7), u(13), u(14), u(15), u(16)],
            life,
        };
        let sections = self
            .trail
            .map(|(long, n)| (1..=n).map(move |k| age - long * k as f32 / n as f32));
        let ages: Vec<f32> = sections.into_iter().flatten().collect();
        let flown = self.flight.fly(&launch, age, &ages, around)?;
        let mut basis = turned_and_sized(place);
        let mut rotation =
            (self.angle.at(u(4), lived) + self.spin.mean(u(5), lived) * age).to_radians();
        if self.align {
            if let Some(b) = along(flown.velocity, &basis, self.flat) {
                (basis, rotation) = (b, 0.0);
            }
        }
        let (a, b) = (self.color, self.color_end);
        let plain = Color::new(
            lerp(a.r, b.r, lived),
            lerp(a.g, b.g, lived),
            lerp(a.b, b.b, lived),
            lerp(a.a, b.a, lived),
        );
        let color = tint(tint(plain, self.ramp.at(lived)), self.born.at(u(8)));
        let particle = Particle {
            position: flown.position,
            basis,
            rotation,
            scale: self.scale.at(u(6), lived).max(0.0) * lerp(1.0, self.scale_end, lived),
            lived,
            color: if self.hue.is_zero() {
                color
            } else {
                shifted(color, self.hue.at(u(9), lived))
            },
            trail: flown.before,
        };
        (particle.position.is_finite() && rotation.is_finite()).then_some(particle)
    }
}

/// The particles of emitter `h`, placed at `world`, right now: from its properties and clock.
/// Empty when `h` is not an emitter.
pub fn live(
    tree: &SceneTree,
    h: Handle<Node>,
    world: &Mat4,
    around: &Surroundings,
) -> Vec<Particle> {
    let Some(e) = Emitter::read(tree, h) else {
        return Vec::new();
    };
    let (mut time, stop) = clock(tree, h);
    // An emitter that never ran (as in the editor) shows one full cycle, so its shape can be seen.
    if !matches!(tree.property(h, "emitter_time"), Some(Variant::Float(_))) {
        time = e.lifetime * 0.999;
    }
    e.particles(time, stop, world, around)
}
