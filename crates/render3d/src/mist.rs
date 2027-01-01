// SPDX-License-Identifier: MIT
//! Fog with a body: it fills the air, or a cloud of its own, and is lit by the lights, so that
//! their shafts show in it and what stands in their way leaves its shadow.
//!
//! A ray goes from the eye to what each dot of a small picture shows and gathers, step by step,
//! what the lights throw towards the eye and how much of what is behind is left. Neighbours take
//! their steps at other places, and evening them out over a square of four hides the steps. The
//! small picture is laid on the large one by how far things are, so that fog does not run over
//! their edges. The graphics card's shader does the same sums.

use crate::coat::Moves;
use crate::contact::view_projection;
use crate::environment::Tonemap;
use crate::lens::Lens;
use crate::light::{Rig, RigLight};
use crate::scene::{color, float, Camera3d, Scene3d};
use crate::shadow::{DepthMap, Maps};
use crate::skylight::Surroundings;
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Mat4, Vec3};
use orbe_render::share;
use orbe_scene::{Node, SceneTree};

/// Most clouds that show at once: with more, those nearest the camera.
pub const MAX_CLOUDS: usize = 12;
/// Steps from the eye to what is seen.
const STEPS: usize = 32;
/// Steps to what is see-through, which is done dot by dot.
const FEW_STEPS: usize = 16;
/// How far to each side the small picture is evened out.
const EVENED: i64 = 2;
/// The densest the air may be.
const DENSEST: f32 = 1.0e3;

/// Fog that fills the air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mist {
    /// How much of what is behind is lost for each unit of distance.
    pub density: f32,
    /// The part of each colour of the light that it throws back.
    pub color: Color,
    /// The light it gives off by itself.
    pub glow: Color,
    /// Where it throws the light: above 0 onwards, so that it is brightest towards a light; below
    /// 0 back to where it came from.
    pub lean: f32,
    /// How far from the camera there is any.
    pub reach: f32,
    /// How much of the light from all around it throws.
    pub soft: f32,
}

impl Default for Mist {
    fn default() -> Self {
        Mist {
            density: 0.0,
            color: Color::new(1.0, 1.0, 1.0, 1.0),
            glow: Color::new(0.0, 0.0, 0.0, 1.0),
            lean: 0.2,
            reach: 64.0,
            soft: 0.0,
        }
    }
}

/// What a [`Cloud`] fills.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloudShape {
    /// A ball, as wide to each side as its box.
    Ellipsoid,
    /// A cone that stands on the bottom of its box.
    Cone,
    /// A cylinder that stands in its box.
    Cylinder,
    /// All its box.
    #[default]
    Box,
    /// Everything.
    World,
}

/// Fog inside a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cloud {
    /// Its place, turn and scale.
    pub world: Mat4,
    /// How large its box is before its scale.
    pub size: Vec3,
    /// What it fills.
    pub shape: CloudShape,
    /// What it adds to the density of the air; below zero it clears it.
    pub density: f32,
    /// As [`Mist::color`].
    pub color: Color,
    /// As [`Mist::glow`].
    pub glow: Color,
    /// How quickly it thins out upwards from its middle.
    pub falloff: f32,
    /// How softly it ends: 0 for a clean cut.
    pub fade: f32,
}

/// A [`Mist`] ready to look through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RigMist {
    /// As [`Mist::density`], for the air.
    pub density: f32,
    /// As [`Mist::color`].
    pub color: [f32; 3],
    /// As [`Mist::glow`].
    pub glow: [f32; 3],
    /// As [`Mist::lean`].
    pub lean: f32,
    /// As [`Mist::reach`].
    pub reach: f32,
    /// As [`Mist::soft`].
    pub soft: f32,
}

/// A [`Cloud`] ready to look through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RigCloud {
    /// World to its box, whose sides are at -1 and 1.
    pub to_box: Mat4,
    /// Half its sides, in parts of the shortest.
    pub ratio: Vec3,
    /// The number of its [`CloudShape`], in their order.
    pub shape: u32,
    /// As [`Cloud::density`].
    pub density: f32,
    /// As [`Cloud::color`].
    pub color: [f32; 3],
    /// As [`Cloud::glow`].
    pub glow: [f32; 3],
    /// As [`Cloud::falloff`].
    pub falloff: f32,
    /// How high it is measured from.
    pub base: f32,
    /// As [`Cloud::fade`].
    pub fade: f32,
}

fn clean(v: f32, low: f32, high: f32) -> f32 {
    if v.is_finite() {
        v.clamp(low, high)
    } else {
        low.max(0.0)
    }
}

fn parts(c: Color, most: f32) -> [f32; 3] {
    [c.r, c.g, c.b].map(|v| clean(v, 0.0, most))
}

fn vec3([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3::new(x, y, z)
}

fn mul(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x * b.x, a.y * b.y, a.z * b.z)
}

impl Mist {
    /// What the `WorldEnvironment` node `h` says.
    pub(crate) fn of(tree: &SceneTree, h: Handle<Node>) -> Option<Mist> {
        let on = matches!(
            tree.property(h, "volumetric_fog_enabled"),
            Some(Variant::Bool(true))
        );
        let own = Mist::default();
        let or = |key: &str, or: f32| float(tree, h, key).unwrap_or(or);
        let light = or("volumetric_fog_emission_energy", 1.0).max(0.0);
        let glow = color(tree, h, "volumetric_fog_emission").unwrap_or(own.glow);
        on.then(|| Mist {
            density: or("volumetric_fog_density", 0.05).max(0.0),
            color: color(tree, h, "volumetric_fog_albedo").unwrap_or(own.color),
            glow: Color::new(glow.r * light, glow.g * light, glow.b * light, 1.0),
            lean: or("volumetric_fog_anisotropy", own.lean),
            reach: or("volumetric_fog_length", own.reach),
            soft: or("volumetric_fog_ambient_inject", own.soft),
        })
    }
}

impl Cloud {
    /// The name of the node that is one.
    pub(crate) const KIND: &'static str = "FogVolume";

    /// What the `FogVolume` node `h` at `world` is.
    pub(crate) fn of(tree: &SceneTree, h: Handle<Node>, world: Mat4) -> Cloud {
        let or = |key: &str, or: f32| float(tree, h, key).unwrap_or(or);
        Cloud {
            world,
            size: match tree.property(h, "size") {
                Some(Variant::Vec3(v)) => *v,
                _ => Vec3::new(2.0, 2.0, 2.0),
            },
            shape: match tree.property(h, "shape") {
                Some(Variant::Int(0)) => CloudShape::Ellipsoid,
                Some(Variant::Int(1)) => CloudShape::Cone,
                Some(Variant::Int(2)) => CloudShape::Cylinder,
                Some(Variant::Int(4)) => CloudShape::World,
                _ => CloudShape::Box,
            },
            density: or("density", 1.0),
            color: color(tree, h, "albedo").unwrap_or(Color::new(1.0, 1.0, 1.0, 1.0)),
            glow: color(tree, h, "emission").unwrap_or(Color::new(0.0, 0.0, 0.0, 1.0)),
            falloff: or("height_falloff", 0.0),
            fade: or("edge_fade", 0.1),
        }
    }

    fn ready(&self) -> Option<RigCloud> {
        let half = self.size * 0.5;
        let fits = |v: f32| v > 0.0 && v.is_finite();
        if !(fits(half.x) && fits(half.y) && fits(half.z)) || !self.density.is_finite() {
            return None;
        }
        let to_box = (self.world * Mat4::from_scale(half)).inverse()?;
        let long = |v: Vec3, by: f32| self.world.transform_vector(v).length() * by;
        let sides = Vec3::new(
            long(Vec3::X, half.x),
            long(Vec3::Y, half.y),
            long(Vec3::Z, half.z),
        );
        let least = sides.x.min(sides.y).min(sides.z);
        let ready = RigCloud {
            to_box,
            ratio: sides * (1.0 / least),
            shape: self.shape as u32,
            density: self.density.clamp(-DENSEST, DENSEST),
            color: parts(self.color, 1.0),
            glow: parts(self.glow, 1.0e3),
            falloff: clean(self.falloff, -16.0, 16.0),
            base: self.world.transform_point(Vec3::ZERO).y,
            fade: clean(self.fade, 0.0, 16.0),
        };
        let whole = to_box.cols.iter().flatten().all(|v| v.is_finite());
        (whole && least > 0.0 && ready.ratio.length().is_finite() && ready.density != 0.0)
            .then_some(ready)
    }
}

/// Puts the fog of `scene` in its rig: nothing when there is none to see.
pub(crate) fn fill(scene: &Scene3d, rig: &mut Rig) {
    let eye = (scene.camera.as_ref()).map_or(Vec3::ZERO, |c| c.world.transform_point(Vec3::ZERO));
    let mut clouds: Vec<(f32, RigCloud)> = (scene.clouds.iter())
        .filter_map(|c| {
            let away = (c.world.transform_point(Vec3::ZERO) - eye).length();
            let away = if c.shape == CloudShape::World {
                0.0
            } else {
                away
            };
            Some((away, c.ready()?))
        })
        .collect();
    if clouds.len() > MAX_CLOUDS {
        clouds.sort_by(|a, b| a.0.total_cmp(&b.0));
        clouds.truncate(MAX_CLOUDS);
    }
    let air = scene.environment.mist.unwrap_or_default();
    let mist = RigMist {
        density: clean(air.density, 0.0, DENSEST),
        color: parts(air.color, 1.0),
        glow: parts(air.glow, 1.0e3),
        lean: clean(air.lean, -0.9, 0.9),
        reach: clean(air.reach, 0.01, 1.0e5),
        soft: clean(air.soft, 0.0, 16.0),
    };
    if mist.density > 0.0 || clouds.iter().any(|(_, c)| c.density > 0.0) {
        rig.mist = Some(mist);
        rig.clouds = clouds.into_iter().map(|(_, c)| c).collect();
    }
}

impl RigCloud {
    /// How much of its density there is at `p`, from 0 to 1.
    fn part(&self, p: Vec3) -> f32 {
        let q = self.to_box.transform_point(p);
        let round = self.ratio.x.min(self.ratio.z);
        let flat = q.x.hypot(q.z);
        let high = self.ratio.y * (1.0 - q.y.abs());
        // How deep inside it is, in halves of its shortest side.
        let deep = match self.shape {
            0 => 1.0 - q.length(),
            1 => high.min(round * ((1.0 - q.y) * 0.5 - flat)),
            2 => high.min(round * (1.0 - flat)),
            3 => high
                .min(self.ratio.x * (1.0 - q.x.abs()))
                .min(self.ratio.z * (1.0 - q.z.abs())),
            _ => 1.0,
        };
        if deep.is_nan() || deep <= 0.0 {
            return 0.0;
        }
        let edge = if self.fade > 0.0 {
            deep.min(1.0).powf(self.fade)
        } else {
            1.0
        };
        edge * (-self.falloff * (p.y - self.base)).exp2().clamp(0.0, 1.0)
    }

    /// Where a ray goes into its box and out of it.
    fn span(&self, ray: &Ray) -> Option<(f32, f32)> {
        if self.shape >= 4 {
            return Some((ray.start, ray.end));
        }
        let (from, way) = (
            self.to_box.transform_point(ray.from),
            self.to_box.transform_vector(ray.way),
        );
        let (mut near, mut far) = (ray.start, ray.end);
        for (p, d) in [(from.x, way.x), (from.y, way.y), (from.z, way.z)] {
            let d = if d.abs() < 1e-9 { 1e-9 } else { d };
            let (a, b) = ((-1.0 - p) / d, (1.0 - p) / d);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
        (near < far).then_some((near, far))
    }
}

/// A way through the air, in steps of `way` from `from`.
struct Ray {
    from: Vec3,
    way: Vec3,
    start: f32,
    end: f32,
}

/// What the eye gathers on its way.
struct Gathered {
    light: Vec3,
    /// How much of what is behind is left.
    left: f32,
}

/// Lights, what is in their way and the light from all around.
type Lit<'a> = (&'a Rig, &'a Maps, Vec3);

/// The light from all around in the middle of the air.
fn soft(mist: &RigMist, around: &Surroundings) -> Vec3 {
    if mist.soft <= 0.0 {
        return Vec3::ZERO;
    }
    let [up, down] = [Vec3::Y, -Vec3::Y].map(|n| vec3(around.wide_soft(n)));
    (up + down) * (0.5 * mist.soft)
}

/// What `light` throws towards the eye from `p`, seen along the unit vector `way`.
fn scattered(light: &RigLight, p: Vec3, way: Vec3, lean: f32, (rig, maps, _): Lit) -> Vec3 {
    let (l, part, seen) = if light.kind == 3 {
        let (Some(l), Some(part)) = ((light.vector - p).normalized(), light.area_part(p)) else {
            return Vec3::ZERO;
        };
        let open = maps.in_the_way(rig, light, p).is_none();
        (
            l,
            part * light.area_irradiance(p, l),
            f32::from(u8::from(open)),
        )
    } else {
        let Some((l, part, distance)) = light.reach(p) else {
            return Vec3::ZERO;
        };
        let sharp = RigLight { blur: 0, ..*light };
        let seen = maps.visible(rig, &sharp, p, Vec3::ZERO, l, distance);
        (l, part, seen)
    };
    let seen = 1.0 - light.darkness * (1.0 - seen);
    // Henyey and Greenstein's spread around the way the light goes.
    let bent = 1.0 + lean * lean - 2.0 * lean * l.dot(way);
    let spread = (1.0 - lean * lean) / (4.0 * std::f32::consts::PI * bent.max(1e-4).powf(1.5));
    let sent = light.radiance * (part * seen * spread * light.mist);
    match rig.thrown(light, -l) {
        Some(thrown) => mul(sent, thrown),
        None => sent,
    }
}

impl Gathered {
    /// Goes on from `a` to `b` in `steps` steps, each taken at `off` of its length; with `near`
    /// they are short at first.
    fn go(&mut self, ray: &Ray, (a, b): (f32, f32), steps: usize, near: bool, off: f32, lit: Lit) {
        let (rig, _, soft) = lit;
        let Some(air) = rig.mist else { return };
        let (Some(dir), long) = (ray.way.normalized(), ray.way.length()) else {
            return;
        };
        let n = steps as f32;
        let at = |k: f32| {
            let u = k / n;
            a + (b - a) * if near { u * u } else { u }
        };
        for k in 0..steps {
            if self.left < 0.002 {
                break;
            }
            let (from, to) = (at(k as f32), at(k as f32 + 1.0));
            let p = ray.from + ray.way * (from + (to - from) * off);
            let (mut density, mut there) = (air.density, air.density);
            let mut tint = vec3(air.color) * air.density;
            let mut glow = vec3(air.glow) * air.density;
            for cloud in &rig.clouds {
                let own = cloud.density * cloud.part(p);
                density += own;
                if own > 0.0 {
                    there += own;
                    tint = tint + vec3(cloud.color) * own;
                    glow = glow + vec3(cloud.glow) * own;
                }
            }
            if !(density > 0.0 && there > 0.0) {
                continue;
            }
            let light = (rig.lights.iter())
                .filter(|l| l.mist > 0.0)
                .fold(soft, |sum, l| sum + scattered(l, p, dir, air.lean, lit));
            let gone = 1.0 - (-density * (to - from) * long).exp();
            let sent = (mul(tint, light) + glow) * (1.0 / there);
            self.light = self.light + sent * (self.left * gone);
            self.left *= 1.0 - gone;
        }
    }
}

/// What the fog along `ray` shows and how much it leaves, in `steps` steps.
fn gather(ray: &Ray, steps: usize, off: f32, lit: Lit) -> Gathered {
    let mut out = Gathered {
        light: Vec3::ZERO,
        left: 1.0,
    };
    let (rig, _, _) = lit;
    if ray.end <= ray.start {
        return out;
    }
    let air = rig.mist.is_some_and(|m| m.density > 0.0);
    // Where the clouds are, which takes finer steps than the air.
    let spans = rig.clouds.iter().filter_map(|c| c.span(ray));
    let span = spans.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
    match span {
        Some((near, far)) if air => {
            out.go(ray, (ray.start, near), steps / 4, true, off, lit);
            out.go(ray, (near, far), steps / 2, false, off, lit);
            out.go(ray, (far, ray.end), steps / 4, false, off, lit);
        }
        Some(span) => out.go(ray, span, steps, false, off, lit),
        None if air => out.go(ray, (ray.start, ray.end), steps, true, off, lit),
        None => {}
    }
    out
}

/// A number from 0 to 1 for each place of a square of four, all of them different.
fn offset((x, y): (usize, usize)) -> f32 {
    let bit = |v: usize, b: usize| (v >> b) & 1;
    let level = |b: usize| (bit(x, b) ^ bit(y, b)) * 2 + bit(y, b);
    ((level(0) * 4 + level(1)) as f32 + 0.5) / 16.0
}

/// The fog of a picture.
pub(crate) struct Haze {
    /// Dots of the large picture for each dot of the small one, to each side.
    coarse: usize,
    size: (usize, usize),
    /// Its light and how much it hides, evened out.
    light: Vec<[f32; 4]>,
    away: Vec<f32>,
    soft: Vec3,
    reach: f32,
}

impl Haze {
    /// Looks through the fog of `scene`, if it has any, for a picture of `size` dots.
    pub(crate) fn new(
        (scene, moves): (&Scene3d, &Moves),
        camera: &Camera3d,
        lens: &Lens,
        (w, h): (usize, usize),
        coarse: usize,
        (rig, maps, around): (&Rig, &Maps, &Surroundings),
    ) -> Option<Haze> {
        let mist = rig.mist?;
        let aspect = w as f32 / h as f32;
        let to_clip = view_projection(camera, aspect)?;
        let size = (w.div_ceil(coarse), h.div_ceil(coarse));
        let seen = DepthMap::new((scene, moves), &to_clip, size, false, |o| {
            !o.skin.see_through() && o.showing.seen_by(camera.layers)
        });
        let reach = lens.drawn_back + mist.reach;
        let place = |i: usize| (i % size.0, i / size.0);
        let away: Vec<f32> = (0..size.0 * size.1)
            .map(|i| {
                let (x, y) = place(i);
                let depth = seen.at(x as f32 + 0.5, y as f32 + 0.5);
                (depth.filter(|d| *d < 1.0)).map_or(reach, |d| lens.away(d).min(reach))
            })
            .collect();
        let soft = soft(&mist, around);
        let axes = camera.sky_axes(aspect);
        let mut light = vec![[0.0f32; 4]; away.len()];
        let rows = light.chunks_mut(size.0).enumerate().collect();
        share(rows, |(y, row)| {
            for (x, out) in row.iter_mut().enumerate() {
                let across = (x as f32 + 0.5) * coarse as f32 / w as f32 * 2.0 - 1.0;
                let up = 1.0 - (y as f32 + 0.5) * coarse as f32 / h as f32 * 2.0;
                let (from, way) = lens.ray(axes, (across, up));
                let ray = Ray {
                    from,
                    way,
                    start: lens.drawn_back,
                    end: away.get(y * size.0 + x).copied().unwrap_or(0.0),
                };
                let found = gather(&ray, STEPS, offset((x % 4, y % 4)), (rig, maps, soft));
                *out = [
                    found.light.x,
                    found.light.y,
                    found.light.z,
                    1.0 - found.left,
                ];
            }
        });
        let mut haze = Haze {
            coarse,
            size,
            light,
            away,
            soft,
            reach,
        };
        haze.light = (0..haze.light.len())
            .map(|i| {
                let (x, y) = place(i);
                let own = haze.away.get(i).copied().unwrap_or(reach);
                let weight = |d: i64| if d.abs() == EVENED { 0.5 } else { 1.0 };
                let around = (-EVENED..=EVENED).flat_map(|dy| {
                    (-EVENED..=EVENED).map(move |dx| {
                        let to = |v: usize, d: i64| v as i64 + d;
                        ((to(x, dx), to(y, dy)), weight(dx) * weight(dy))
                    })
                });
                haze.mixed(own, around)
            })
            .collect();
        Some(haze)
    }

    /// The mean of some dots of the small picture, above all of those as far away as `away`.
    fn mixed(&self, away: f32, dots: impl Iterator<Item = ((i64, i64), f32)>) -> [f32; 4] {
        let (mut sum, mut all) = ([0.0f32; 4], 0.0);
        for ((x, y), weight) in dots {
            let inside = |v: i64, n: usize| v.clamp(0, n as i64 - 1) as usize;
            let i = inside(y, self.size.1) * self.size.0 + inside(x, self.size.0);
            let (Some(light), Some(there)) = (self.light.get(i), self.away.get(i)) else {
                continue;
            };
            let other = (there - away).abs() / there.min(away).max(1e-3);
            let weight = weight / (0.02 + other);
            all += weight;
            for (s, v) in sum.iter_mut().zip(light) {
                *s += v * weight;
            }
        }
        sum.map(|v| if all > 0.0 { v / all } else { 0.0 })
    }

    /// Lays the fog on the dot `at` of the large picture, which shows something at `depth`.
    pub(crate) fn lay(
        &self,
        px: &mut [f32; 4],
        (x, y): (usize, usize),
        depth: f32,
        lens: &Lens,
        shown: (f32, Tonemap),
    ) {
        let away = if depth < 1.0 {
            lens.away(depth).min(self.reach)
        } else {
            self.reach
        };
        let small = |v: usize| (v as f32 + 0.5) / self.coarse as f32 - 0.5;
        let (gx, gy) = (small(x), small(y));
        let (fx, fy) = (gx - gx.floor(), gy - gy.floor());
        let (bx, by) = (gx.floor() as i64, gy.floor() as i64);
        let dots = [
            ((bx, by), (1.0 - fx) * (1.0 - fy)),
            ((bx + 1, by), fx * (1.0 - fy)),
            ((bx, by + 1), (1.0 - fx) * fy),
            ((bx + 1, by + 1), fx * fy),
        ];
        let [r, g, b, hidden] = self.mixed(away, dots.map(|(at, w)| (at, w + 1e-4)).into_iter());
        let over = finished([r, g, b], shown);
        let [r0, g0, b0, a0] = *px;
        let left = 1.0 - hidden;
        *px = [
            r0 * left + over[0],
            g0 * left + over[1],
            b0 * left + over[2],
            a0 * left + hidden,
        ];
    }

    /// What the fog adds and how much it leaves between `eye` and the see-through thing at `p`.
    pub(crate) fn before(
        &self,
        p: Vec3,
        eye: Vec3,
        lens: &Lens,
        at: (usize, usize),
        (rig, maps): (&Rig, &Maps),
        shown: (f32, Tonemap),
    ) -> ([f32; 3], f32) {
        let way = p - eye;
        let long = way.length().max(1e-6);
        let ray = Ray {
            from: eye,
            way,
            start: lens.drawn_back / long,
            end: (self.reach / long).min(1.0),
        };
        let off = offset((at.0 % 4, at.1 % 4));
        let found = gather(&ray, FEW_STEPS, off, (rig, maps, self.soft));
        let light = [found.light.x, found.light.y, found.light.z];
        (finished(light, shown), found.left)
    }
}

/// Light as the picture shows it.
fn finished(light: [f32; 3], (exposure, tonemap): (f32, Tonemap)) -> [f32; 3] {
    light.map(|v| {
        tonemap
            .apply(clean(v * exposure, 0.0, 1.0e4))
            .clamp(0.0, 1.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::light::{Light, LightKind};
    use crate::model::{Blend, Skin};
    use crate::{render3d, Environment, Material, Mesh, Object, Showing};
    use orbe_render::Image;
    use std::sync::Arc;

    const DARK: Color = Color::new(0.0, 0.0, 0.0, 1.0);

    fn cloud(at: Vec3, size: Vec3, shape: CloudShape) -> Cloud {
        Cloud {
            world: Mat4::from_translation(at),
            size,
            shape,
            density: 4.0,
            color: Color::new(1.0, 1.0, 1.0, 1.0),
            glow: DARK,
            falloff: 0.0,
            fade: 0.0,
        }
    }

    /// A camera at the origin looking along -Z, with a light from above and nothing else.
    fn scene(mist: Option<Mist>, clouds: Vec<Cloud>) -> Scene3d {
        let sun = Light::directional(-Vec3::Y, Color::new(1.0, 1.0, 1.0, 1.0), 8.0);
        Scene3d {
            camera: Some(Camera3d::default()),
            ambient: DARK,
            lights: vec![Light {
                shadows: true,
                blur: 0.0,
                ..sun
            }],
            environment: Environment {
                mist,
                ..Environment::default()
            },
            clouds,
            ..Scene3d::default()
        }
    }

    fn plate(at: Vec3, half: Vec3, color: Color) -> Object {
        Object {
            mesh: Arc::new(Mesh::cuboid(half * 2.0).unwrap()),
            world: Mat4::from_translation(at),
            material: Material {
                albedo: color,
                unlit: true,
                ..Material::default()
            },
            skin: Skin::default(),
            source: None,
            facing: None,
            showing: Showing::default(),
        }
    }

    fn thin(density: f32) -> Mist {
        Mist {
            density,
            lean: 0.0,
            ..Mist::default()
        }
    }

    fn look(scene: &Scene3d) -> Image {
        render3d(scene, 48, 48, DARK).unwrap()
    }

    fn at(image: &Image, x: u32, y: u32) -> [u8; 3] {
        let [r, g, b, _] = image.pixel(x, y).unwrap();
        [r, g, b]
    }

    #[test]
    fn a_scene_without_fog_has_none_to_look_through() {
        for clouds in [
            vec![],
            vec![Cloud {
                density: -1.0,
                ..cloud(-Vec3::Z * 4.0, Vec3::ONE, CloudShape::Box)
            }],
        ] {
            let scene = scene(None, clouds);
            assert!(crate::rig(&scene, 1.0).mist.is_none());
            assert_eq!(at(&look(&scene), 24, 24), [0; 3]);
        }
    }

    #[test]
    fn fog_hides_what_is_far_and_shows_the_light() {
        let red = Color::new(1.0, 0.0, 0.0, 1.0);
        let wall = |z: f32| {
            let mut scene = scene(Some(thin(0.2)), vec![]);
            let half = Vec3::new(40.0, 40.0, 0.5);
            scene.objects = vec![plate(Vec3::new(0.0, 0.0, z), half, red)];
            scene.lights.iter_mut().for_each(|l| l.shadows = false);
            at(&look(&scene), 24, 24)
        };
        let (near, far) = (wall(-3.0), wall(-20.0));
        assert!(near[0] > far[0] + 20, "{near:?} {far:?}");
        // White light on the way, more of it with more fog in between.
        assert!(near[1] > 10 && far[1] > near[1] + 20, "{near:?} {far:?}");
        assert_eq!(far[1], far[2]);
    }

    #[test]
    fn fog_as_thick_everywhere_hides_by_the_law_of_beer() {
        let rig = crate::rig(&scene(Some(thin(0.1)), vec![]), 1.0);
        let around = Surroundings::dark();
        let maps = Maps::new(
            &Scene3d::default(),
            &Moves::of(&Scene3d::default(), |_| false),
            &rig,
        );
        let ray = Ray {
            from: Vec3::ZERO,
            way: -Vec3::Z * 2.0,
            start: 0.0,
            end: 5.0,
        };
        let lit = (&rig, &maps, soft(&rig.mist.unwrap(), &around));
        let found = gather(&ray, STEPS, 0.3, lit);
        assert!(
            (found.left - (-1.0f32).exp()).abs() < 1e-4,
            "{}",
            found.left
        );
        // All it hides of a light of 8 seen evenly from every side is 8 / 4π.
        let whole = 8.0 / (4.0 * std::f32::consts::PI) * (1.0 - found.left);
        assert!((found.light.x - whole).abs() < 1e-3, "{:?}", found.light);
    }

    #[test]
    fn a_cloud_shows_only_where_it_is() {
        for shape in [
            CloudShape::Box,
            CloudShape::Ellipsoid,
            CloudShape::Cylinder,
            CloudShape::Cone,
        ] {
            let size = Vec3::new(2.0, 2.0, 2.0);
            let image = look(&scene(None, vec![cloud(-Vec3::Z * 5.0, size, shape)]));
            assert!(at(&image, 24, 24)[0] > 60, "{shape:?}");
            assert_eq!(at(&image, 3, 24), [0; 3], "{shape:?}");
            // Its corners: only a box reaches them.
            let corner = at(&image, 32, 16)[0];
            assert_eq!(
                corner > 40,
                shape == CloudShape::Box || shape == CloudShape::Cylinder,
                "{shape:?} {corner}"
            );
        }
        let all = scene(
            None,
            vec![cloud(Vec3::ONE * 90.0, Vec3::ONE, CloudShape::World)],
        );
        assert!(at(&look(&all), 3, 3)[0] > 60);
    }

    #[test]
    fn a_cloud_below_zero_clears_the_air() {
        let gap = Cloud {
            density: -10.0,
            ..cloud(
                -Vec3::Z * 5.0,
                Vec3::new(30.0, 30.0, 110.0),
                CloudShape::Box,
            )
        };
        let image = look(&scene(Some(thin(0.1)), vec![gap]));
        assert!(at(&image, 24, 24)[0] + 30 < at(&image, 2, 24)[0]);
    }

    #[test]
    fn what_stands_in_the_light_leaves_its_shadow_in_the_fog() {
        let mut scene = scene(Some(thin(0.05)), vec![]);
        let open = look(&scene);
        // A roof over the left half, above what the camera sees.
        let half = Vec3::new(20.0, 0.1, 30.0);
        scene.objects = vec![plate(Vec3::new(-20.0, 30.0, -20.0), half, DARK)];
        let image = look(&scene);
        let (left, right) = (at(&image, 8, 24)[0], at(&image, 40, 24)[0]);
        assert!(left + 30 < right, "{left} {right}");
        assert!(right.abs_diff(at(&open, 40, 24)[0]) < 6);
        // A light that is told not to show in it does not.
        scene.lights.iter_mut().for_each(|l| l.mist = 0.0);
        assert_eq!(at(&look(&scene), 40, 24), [0; 3]);
    }

    #[test]
    fn fog_thrown_onwards_is_brightest_towards_the_light() {
        let bright = |lean: f32, way: Vec3| {
            let mut scene = scene(Some(Mist { lean, ..thin(0.05) }), vec![]);
            scene.lights = vec![Light::directional(way, Color::new(1.0, 1.0, 1.0, 1.0), 2.0)];
            at(&look(&scene), 24, 24)[0]
        };
        // The light comes at the camera, or goes away from it.
        let (to, from) = (bright(0.6, Vec3::Z), bright(0.6, -Vec3::Z));
        assert!(to > from + 40, "{to} {from}");
        assert!(bright(-0.6, Vec3::Z).abs_diff(from) < 4);
        assert!(bright(0.0, Vec3::Z).abs_diff(bright(0.0, -Vec3::Z)) < 4);
    }

    #[test]
    fn every_kind_of_light_shows_in_it() {
        let position = Vec3::new(0.0, 0.0, -6.0);
        let kinds = [
            LightKind::Point {
                position,
                range: 5.0,
                attenuation: 1.0,
            },
            LightKind::Spot {
                position: position + Vec3::Y * 3.0,
                direction: -Vec3::Y,
                range: 8.0,
                attenuation: 1.0,
                angle: 0.4,
                angle_attenuation: 1.0,
            },
            LightKind::Area {
                position: position + Vec3::Y * 2.0,
                right: Vec3::X,
                up: -Vec3::Z,
                range: 8.0,
                attenuation: 1.0,
            },
        ];
        for kind in kinds {
            let mut scene = scene(Some(thin(0.1)), vec![]);
            for light in &mut scene.lights {
                (light.kind, light.energy) = (kind, 30.0);
            }
            let image = look(&scene);
            let (middle, side) = (at(&image, 24, 24)[0], at(&image, 1, 24)[0]);
            assert!(middle > side + 20, "{kind:?} {middle} {side}");
        }
    }

    #[test]
    fn a_see_through_thing_wears_the_fog_before_it_and_not_that_behind() {
        let glass = |blend: Blend| {
            let mut scene = scene(Some(thin(0.1)), vec![]);
            let red = Color::new(1.0, 0.0, 0.0, 1.0);
            let half = Vec3::new(40.0, 40.0, 0.01);
            let mut pane = plate(-Vec3::Z * 6.0, half, red);
            pane.skin.blend = blend;
            scene.objects = vec![pane];
            scene.lights.iter_mut().for_each(|l| l.shadows = false);
            at(&look(&scene), 24, 24)
        };
        let solid = glass(Blend::Opaque);
        let mixed = glass(Blend::Mix);
        for (a, b) in solid.iter().zip(mixed) {
            assert!(a.abs_diff(b) < 8, "{solid:?} {mixed:?}");
        }
        let added = glass(Blend::Add);
        assert!(added[1] > mixed[1], "{added:?} {mixed:?}");
    }

    #[test]
    fn odd_numbers_make_no_odd_picture() {
        let odd = [f32::NAN, f32::INFINITY, -f32::INFINITY, -1.0, 0.0, 1e30];
        for v in odd {
            let mist = Mist {
                density: v,
                color: Color::new(v, v, v, v),
                glow: Color::new(v, v, v, v),
                lean: v,
                reach: v,
                soft: v,
            };
            let own = Cloud {
                density: v,
                color: mist.color,
                glow: mist.glow,
                falloff: v,
                fade: v,
                ..cloud(-Vec3::Z * 4.0, Vec3::new(2.0, v, 2.0), CloudShape::Box)
            };
            let clouds = vec![own, cloud(-Vec3::Z * 4.0, Vec3::ONE, CloudShape::Cone)];
            let image = look(&scene(Some(mist), clouds));
            assert_eq!(image.pixel(0, 0).unwrap()[3], 255, "{v}");
        }
    }

    #[test]
    fn of_too_many_clouds_the_nearest_show() {
        let all = (0..40).map(|i| cloud(-Vec3::Z * (40 - i) as f32, Vec3::ONE, CloudShape::Box));
        let rig = crate::rig(&scene(None, all.collect()), 1.0);
        assert_eq!(rig.clouds.len(), MAX_CLOUDS);
        assert!(rig
            .clouds
            .iter()
            .all(|c| c.to_box.transform_point(-Vec3::Z * 12.5).z.abs() < 30.0));
    }

    #[test]
    fn the_nodes_say_what_the_fog_is() {
        let text = "orbe_scene 1\nnode \"World\" \"WorldEnvironment\"\nvolumetric_fog_enabled = true\n\
                    volumetric_fog_density = 0.3\nvolumetric_fog_emission = color(0.5, 0, 0, 1)\n\
                    volumetric_fog_emission_energy = 2.0\n\
                    node \"Bank\" \"FogVolume\" parent \".\"\nshape = 2\nsize = vec3(4, 1, 4)\n\
                    density = 2.5\nheight_falloff = 1.0\nposition = vec3(0, 3, 0)\n\
                    node \"Lamp\" \"OmniLight3D\" parent \".\"\nlight_volumetric_fog_energy = 3.0\n";
        let scene = crate::build_scene3d(&SceneTree::from_text(text).unwrap());
        let mist = scene.environment.mist.unwrap();
        assert_eq!((mist.density, mist.glow.r, mist.reach), (0.3, 1.0, 64.0));
        let [cloud] = scene.clouds.as_slice() else {
            panic!("{:?}", scene.clouds)
        };
        assert_eq!(
            (cloud.shape, cloud.density, cloud.fade),
            (CloudShape::Cylinder, 2.5, 0.1)
        );
        assert_eq!(cloud.size, Vec3::new(4.0, 1.0, 4.0));
        assert_eq!(cloud.world.transform_point(Vec3::ZERO).y, 3.0);
        assert_eq!(scene.lights[0].mist, 3.0);
    }
}
