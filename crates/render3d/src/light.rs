// SPDX-License-Identifier: MIT
//! Lights: the sun, bulbs and spotlights, and the depth views that give them shadows.
//!
//! [`rig`] turns a scene's lights into the numbers both renderers shade with, so the processor and
//! the graphics card cannot disagree about where a light reaches or where its shadow falls.

use crate::coat::sway;
use crate::decal::RigDecal;
use crate::mist::{RigCloud, RigMist};
use crate::projector::{Projector, RigProjector, Slide, MAX_PROJECTORS, MAX_SLIDES};
use crate::scene::{Camera3d, Scene3d, ALL_LAYERS};
use orbe_math::{Color, Mat4, Vec3};
use std::sync::Arc;

/// Most lights one scene may shine; later ones are ignored.
pub const MAX_LIGHTS: usize = 128;
/// Most depth views shadows may use. A narrow spotlight takes one, a bulb or a wide spotlight six
/// and a sun up to four; a light that no longer fits shines without a shadow.
pub const MAX_SHADOW_VIEWS: usize = 32;
/// Width and height of one shadow view's depth map.
pub const SHADOW_SIZE: u32 = 1024;
/// Widest smoothing of a shadow's edge, in texels to each side.
pub const MAX_SHADOW_BLUR: u32 = 4;

/// Spotlights up to this half angle, in radians, fit their shadow in one view.
const ONE_VIEW_ANGLE: f32 = 75.0 * std::f32::consts::PI / 180.0;

/// Where a light is and which way it shines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightKind {
    /// As far away as the sun: it has a direction and no position.
    Directional {
        /// The way the light travels.
        direction: Vec3,
    },
    /// A bulb that shines every way and fades out at `range`.
    Point {
        /// Where it is.
        position: Vec3,
        /// Distance at which nothing is left of it.
        range: f32,
        /// How fast it fades: the exponent of the distance.
        attenuation: f32,
    },
    /// A cone of light.
    Spot {
        /// Where it is.
        position: Vec3,
        /// The axis of the cone, the way the light travels.
        direction: Vec3,
        /// Distance at which nothing is left of it.
        range: f32,
        /// How fast it fades: the exponent of the distance.
        attenuation: f32,
        /// Half the opening of the cone, in radians.
        angle: f32,
        /// How fast it fades towards the rim of the cone.
        angle_attenuation: f32,
    },
    /// A rectangle whose front gives off light, along `up` x `right`. Its energy is how bright
    /// its surface is.
    Area {
        /// Its middle.
        position: Vec3,
        /// From its middle to its right side.
        right: Vec3,
        /// From its middle to its top.
        up: Vec3,
        /// Distance from its surface at which nothing is left of it.
        range: f32,
        /// How early it fades towards the range: the exponent of that fade.
        attenuation: f32,
    },
}

/// One light of a scene.
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    /// Where it is and how it spreads.
    pub kind: LightKind,
    /// Linear colour.
    pub color: Color,
    /// Brightness multiplier; one below zero takes light away.
    pub energy: f32,
    /// How much of its shine smooth surfaces show: none at 0, 1 the usual.
    pub shine: f32,
    /// How much of its light its shadow keeps away, from 0 to 1.
    pub darkness: f32,
    /// How much of it shows in fog with a body: 1 the usual.
    pub mist: f32,
    /// Whether things in its way leave a shadow.
    pub shadows: bool,
    /// How soft the edge of the shadow is: 0 is sharp, 1 the usual, up to [`MAX_SHADOW_BLUR`].
    pub blur: f32,
    /// The layers it lights, one bit each.
    pub layers: u32,
    /// The layers that leave a shadow, one bit each.
    pub casters: u32,
    /// The picture it throws; a sun throws none.
    pub projector: Option<Projector>,
    /// How it is left out with the distance, by [`crate::by_distance`].
    pub far: Option<FarLight>,
}

impl Light {
    /// A sun shining along `direction`, without a shadow.
    pub fn directional(direction: Vec3, color: Color, energy: f32) -> Light {
        Light {
            kind: LightKind::Directional { direction },
            color,
            energy,
            shine: 1.0,
            darkness: 1.0,
            mist: 1.0,
            shadows: false,
            blur: 1.0,
            layers: ALL_LAYERS,
            casters: ALL_LAYERS,
            projector: None,
            far: None,
        }
    }
}

/// How a light is left out when it is far from the camera, to have many of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FarLight {
    /// The distance it begins to fade at.
    pub begin: f32,
    /// Over how much more it is gone.
    pub over: f32,
    /// The distance from which it casts no shadow.
    pub shadow: f32,
}

/// The most a light's shine is raised.
pub const MOST_SHINE: f32 = 16.0;

/// A light ready to shade with: every number finite and in range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RigLight {
    /// 0 for a sun, 1 for a bulb, 2 for a spotlight, 3 for a rectangle.
    pub kind: u32,
    /// Towards the light for a sun, the light's place otherwise.
    pub vector: Vec3,
    /// The way a spotlight points; from a rectangle's middle to its right side.
    pub axis: Vec3,
    /// From a rectangle's middle to its top.
    pub upward: Vec3,
    /// Colour times energy; below zero for a light that takes light away.
    pub radiance: Vec3,
    /// How much of its shine is seen, up to [`MOST_SHINE`].
    pub shine: f32,
    /// How much of its light its shadow keeps away, from 0 to 1.
    pub darkness: f32,
    /// How much of it shows in fog with a body, up to [`MOST_SHINE`].
    pub mist: f32,
    /// One over the range; zero for a sun.
    pub inv_range: f32,
    /// Cosine of a spotlight's half angle.
    pub cos_angle: f32,
    /// Exponent of the fade with distance.
    pub attenuation: f32,
    /// Exponent of the fade towards a spotlight's rim.
    pub angle_attenuation: f32,
    /// The first of its views in [`Rig::views`], when it casts a shadow.
    pub view: Option<usize>,
    /// Whether it has six views, one for each side of a box around it.
    pub cube: bool,
    /// How many views a sun has, the finest first; the first that holds a point shades it.
    pub cascades: usize,
    /// Texels its shadow's edge is smoothed over, to each side.
    pub blur: u32,
    /// For a bulb or a spotlight, the width of a shadow texel in the world is this much of the
    /// distance to it. A sun's is in its views ([`flat_texel`]).
    pub texel: f32,
    /// The picture it throws, by its place in [`Rig::projectors`].
    pub projector: Option<usize>,
    /// The layers it lights, one bit each.
    pub layers: u32,
}

/// The lights of a scene and the depth views their shadows need.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rig {
    /// Lights that can light something.
    pub lights: Vec<RigLight>,
    /// World to clip space, depth from 0 to 1, one for each shadow view.
    pub views: Vec<Mat4>,
    /// The layers that leave a shadow in each of them, one bit each.
    pub casters: Vec<u32>,
    /// How the lights that throw a picture hold it.
    pub projectors: Vec<RigProjector>,
    /// Those pictures and those of the decals, each once.
    pub slides: Vec<Arc<Slide>>,
    /// What is laid on the surfaces, one over the other.
    pub decals: Vec<RigDecal>,
    /// The fog with a body, if there is any to see: that of the air, which may have none, and that
    /// of the clouds.
    pub mist: Option<RigMist>,
    /// The clouds in it.
    pub clouds: Vec<RigCloud>,
}

impl Rig {
    /// The picture `light` throws, when it still fits.
    fn throw(&mut self, light: &Light, ready: &RigLight) -> Option<usize> {
        let own = &light.projector.as_ref()?.slide;
        let known = self.slides.iter().position(|s| Arc::ptr_eq(s, own));
        let slide = known.unwrap_or(self.slides.len());
        if slide >= MAX_SLIDES || self.projectors.len() >= MAX_PROJECTORS {
            return None;
        }
        let made = RigProjector::new(light, ready, slide)?;
        if known.is_none() {
            self.slides.push(Arc::clone(own));
        }
        self.projectors.push(made);
        Some(self.projectors.len() - 1)
    }

    /// The part of each colour that `light` sends along `way`, a unit vector.
    pub(crate) fn thrown(&self, light: &RigLight, way: Vec3) -> Option<Vec3> {
        let projector = self.projectors.get(light.projector?)?;
        let slide = self.slides.get(projector.slide)?;
        let [r, g, b] = projector.through(slide, way);
        Some(Vec3::new(r, g, b))
    }
}

fn finite(v: Vec3) -> bool {
    [v.x, v.y, v.z].iter().all(|x| x.is_finite())
}

/// The colour of something that glows at `kelvin` degrees, white at 6,500: of a candle at 2,000
/// and of a clear sky at 10,000. From the formula for the black body of Krystek (1985).
pub(crate) fn warmth(kelvin: f32) -> [f32; 3] {
    let linear = |t: f32| {
        let u = (0.860_117_76 + t * (1.541_182_6e-4 + t * 1.286_412e-7))
            / (1.0 + t * (8.424_202e-4 + t * 7.081_451_6e-7));
        let v = (0.317_398_73 + t * (4.228_063e-5 + t * 4.204_816_9e-8))
            / (1.0 + t * (-2.897_418_2e-5 + t * 1.614_560_5e-7));
        let d = 2.0 * u - 8.0 * v + 4.0;
        let (x, y) = (3.0 * u / d, 2.0 * v / d);
        let (x, z) = (x / y, (1.0 - x - y) / y);
        [
            3.240_454 * x - 1.537_138_5 - 0.498_531_4 * z,
            -0.969_266 * x + 1.876_010_8 + 0.041_556 * z,
            0.055_643_4 * x - 0.204_025_9 + 1.057_225_2 * z,
        ]
    };
    let [r, g, b] = linear(within(kelvin, 1000.0, 15000.0));
    let [wr, wg, wb] = linear(6500.0);
    let tint = [r / wr, g / wg, b / wb].map(|c| c.max(0.0));
    let most = tint.into_iter().fold(1e-3, f32::max);
    tint.map(|c| c / most)
}

fn channel(v: f32) -> f32 {
    if v.is_finite() {
        v.max(0.0)
    } else {
        0.0
    }
}

fn within(v: f32, low: f32, high: f32) -> f32 {
    if v.is_finite() {
        v.clamp(low, high)
    } else {
        low
    }
}

/// A matrix from its rows.
fn rows(r: [[f32; 4]; 4]) -> Mat4 {
    let mut m = Mat4::IDENTITY;
    for (c, col) in m.cols.iter_mut().enumerate() {
        for (i, v) in col.iter_mut().enumerate() {
            *v = r.get(i).and_then(|row| row.get(c)).copied().unwrap_or(0.0);
        }
    }
    m
}

/// The three axes of a view that looks along `forward`, which must be a unit vector.
pub(crate) fn axes(forward: Vec3) -> (Vec3, Vec3, Vec3) {
    let helper = if forward.y.abs() < 0.99 {
        Vec3::Y
    } else {
        Vec3::X
    };
    let right = forward.cross(helper).normalized().unwrap_or(Vec3::X);
    let up = right.cross(forward);
    (right, up, forward)
}

/// The row that measures a point along `axis` from `origin`, scaled by `scale`.
fn along(axis: Vec3, origin: Vec3, scale: f32) -> [f32; 4] {
    [
        axis.x * scale,
        axis.y * scale,
        axis.z * scale,
        -axis.dot(origin) * scale,
    ]
}

/// A view from `origin` along `forward` that sees `tan` to each side and between `near` and `far`.
fn perspective(origin: Vec3, forward: Vec3, tan: f32, near: f32, far: f32) -> Mat4 {
    let (r, u, f) = axes(forward);
    let depth = far / (far - near);
    let mut z = along(f, origin, depth);
    z[3] -= near * depth;
    rows([
        along(r, origin, 1.0 / tan),
        along(u, origin, 1.0 / tan),
        z,
        along(f, origin, 1.0),
    ])
}

/// The box around everything in the scene, as its centre and the radius of the ball around it.
fn bounds(scene: &Scene3d) -> Option<(Vec3, f32)> {
    let mut low = Vec3::new(f32::MAX, f32::MAX, f32::MAX);
    let mut high = Vec3::new(f32::MIN, f32::MIN, f32::MIN);
    for object in &scene.objects {
        let more = Vec3::ONE * sway(object, scene.time);
        for p in object.box_corners() {
            if finite(p) {
                let (a, b) = (p - more, p + more);
                low = Vec3::new(low.x.min(a.x), low.y.min(a.y), low.z.min(a.z));
                high = Vec3::new(high.x.max(b.x), high.y.max(b.y), high.z.max(b.z));
            }
        }
    }
    let centre = (low + high) * 0.5;
    let radius = (high - low).length() * 0.5;
    (finite(centre) && radius.is_finite() && radius > 0.0).then_some((centre, radius))
}

/// The six sides of a box, in the order both renderers pick them: +X, -X, +Y, -Y, +Z, -Z.
fn sides() -> [Vec3; 6] {
    [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z]
}

impl RigLight {
    fn new(light: &Light) -> Option<RigLight> {
        let c = light.color;
        let energy = channel(light.energy.abs());
        let sign = if light.energy < 0.0 { -1.0 } else { 1.0 };
        let radiance = Vec3::new(c.r * energy, c.g * energy, c.b * energy);
        let mut out = RigLight {
            kind: 0,
            vector: Vec3::ZERO,
            axis: Vec3::ZERO,
            upward: Vec3::ZERO,
            radiance: Vec3::new(
                channel(radiance.x),
                channel(radiance.y),
                channel(radiance.z),
            ) * sign,
            shine: within(light.shine, 0.0, MOST_SHINE),
            darkness: within(light.darkness, 0.0, 1.0),
            mist: within(light.mist, 0.0, MOST_SHINE),
            inv_range: 0.0,
            cos_angle: -1.0,
            attenuation: 0.0,
            angle_attenuation: 1.0,
            view: None,
            cube: false,
            cascades: 0,
            blur: within(light.blur, 0.0, MAX_SHADOW_BLUR as f32).round() as u32,
            texel: 0.0,
            projector: None,
            layers: light.layers,
        };
        match light.kind {
            LightKind::Directional { direction } => {
                out.vector = (-direction).normalized()?;
            }
            LightKind::Point {
                position,
                range,
                attenuation,
            } => {
                out.kind = 1;
                out.vector = position;
                out.inv_range = 1.0 / range;
                out.attenuation = within(attenuation, 0.0, 8.0);
                out.cube = true;
            }
            LightKind::Spot {
                position,
                direction,
                range,
                attenuation,
                angle,
                angle_attenuation,
            } => {
                out.kind = 2;
                out.vector = position;
                out.axis = direction.normalized()?;
                out.inv_range = 1.0 / range;
                out.attenuation = within(attenuation, 0.0, 8.0);
                let angle = within(angle, 0.02, std::f32::consts::PI - 0.02);
                out.cos_angle = angle.cos();
                out.angle_attenuation = within(angle_attenuation, 0.001, 8.0);
                out.cube = angle > ONE_VIEW_ANGLE;
            }
            LightKind::Area {
                position,
                right,
                up,
                range,
                attenuation,
            } => {
                out.kind = 3;
                out.vector = position;
                // A line or a point is a very thin rectangle.
                let half = |side: Vec3| within(side.length(), 5e-4, 1e4);
                let across = right.normalized()?;
                let upward = (up - across * across.dot(up)).normalized()?;
                out.axis = across * half(right);
                out.upward = upward * half(up);
                out.inv_range = 1.0 / range;
                out.attenuation = within(attenuation, 0.0, 8.0);
                out.cube = true;
            }
        }
        let placed = finite(out.vector) && finite(out.axis) && finite(out.upward);
        let reaches = out.kind == 0 || (out.inv_range.is_finite() && out.inv_range > 0.0);
        (placed && reaches).then_some(out)
    }

    /// Appends the views this light's shadow needs, when they still fit.
    fn cast(
        &mut self,
        light: &Light,
        bounds: Option<(Vec3, f32)>,
        slices: &[(Vec3, f32)],
        views: &mut Vec<Mat4>,
    ) -> Option<()> {
        let count = if self.cube { 6 } else { 1 };
        if views.len() + count > MAX_SHADOW_VIEWS {
            return None;
        }
        let first = views.len();
        let size = SHADOW_SIZE as f32;
        match light.kind {
            LightKind::Directional { .. } => {
                // Flat views: one across everything in the scene, and finer ones before it of
                // what is near the camera when they show more.
                let (centre, radius) = bounds?;
                let forward = -self.vector;
                let (r, u, f) = axes(forward);
                let half = radius * 1.02;
                let back = radius * 1.1;
                let origin = centre - forward * back;
                let mut flat = |middle: Vec3, half: f32| {
                    views.push(rows([
                        along(r, middle, 1.0 / half),
                        along(u, middle, 1.0 / half),
                        along(f, origin, 1.0 / (back * 2.0)),
                        [0.0, 0.0, 0.0, 1.0],
                    ]));
                };
                if first + 1 + slices.len() <= MAX_SHADOW_VIEWS {
                    for &(middle, reach) in slices {
                        // A texel's width more to each side for the smoothing.
                        let half = reach * (1.0 + 2.0 * (MAX_SHADOW_BLUR + 2) as f32 / size);
                        if half < radius * 0.75 {
                            // Moves by whole texels, so the edges of shadows do not swim as the
                            // camera moves.
                            let texel = 2.0 * half / size;
                            let whole = |axis: Vec3| {
                                let at = middle.dot(axis);
                                (at / texel).round() * texel - at
                            };
                            flat(middle + r * whole(r) + u * whole(u), half);
                            self.cascades += 1;
                        }
                    }
                }
                flat(origin, half);
                self.cascades += 1;
            }
            LightKind::Point { range, .. }
            | LightKind::Spot { range, .. }
            | LightKind::Area { range, .. } => {
                let (near, far) = depths(range);
                // A little wider than needed, so smoothing at an edge stays on the map.
                let margin = 1.0 + 2.0 * (MAX_SHADOW_BLUR + 1) as f32 / size;
                let tan = if self.cube {
                    for side in sides() {
                        views.push(perspective(self.vector, side, margin, near, far));
                    }
                    margin
                } else {
                    let tan = self.cos_angle.acos().tan() * margin;
                    views.push(perspective(self.vector, self.axis, tan, near, far));
                    tan
                };
                self.texel = 2.0 * tan / size;
            }
        }
        self.view = Some(first);
        Some(())
    }
}

/// Where the shadow views of a light that reaches `range` begin and end.
fn depths(range: f32) -> (f32, f32) {
    let near = (range * 0.002).clamp(0.001, 0.1);
    (near, range.max(near * 2.0))
}

impl RigLight {
    /// Where its shadow views begin, and the depth they would give what is endlessly far away.
    pub(crate) fn near_and_scale(&self) -> (f32, f32) {
        let (near, far) = depths(1.0 / self.inv_range);
        (near, far / (far - near))
    }
}

/// The width in the world of a texel of a sun's `view`.
pub fn flat_texel(view: &Mat4) -> f32 {
    let [x, y, z, _] = view.cols;
    let across = Vec3::new(x[0], y[0], z[0]).length();
    2.0 / (across * SHADOW_SIZE as f32)
}

/// [`near_slices`] for a camera whose picture is flat: the box it sees cut in three from the front,
/// when balls around them are smaller than the scene. `corner` is the square of half the picture's
/// diagonal.
fn flat_slices(
    eye: Vec3,
    forward: Vec3,
    corner: f32,
    camera: &Camera3d,
    around: (Vec3, f32),
) -> Vec<(Vec3, f32)> {
    let middle = (around.0 - eye).dot(forward);
    let start = (middle - around.1).max(camera.near);
    let long = ((middle + around.1).min(camera.far) - start) / 3.0;
    let radius = (corner + long * long / 4.0).sqrt();
    if !(long > 0.0 && radius < around.1 * 0.7) {
        return Vec::new();
    }
    // Sizes come in steps, so they hold still while the camera moves about.
    let radius = 2f32.powf((radius.log2() * 4.0).ceil() / 4.0);
    let centre = |i: f32| eye + forward * (start + long * (i + 0.5));
    let all = [0.0, 1.0, 2.0].map(|i| (centre(i), radius));
    all.into_iter().filter(|(at, _)| finite(*at)).collect()
}

/// Balls around the parts of what the camera sees that are near it, from the nearest: each part
/// is several times deeper than the one before it. Empty when there is nothing to gain.
fn near_slices(scene: &Scene3d, aspect: f32, around: (Vec3, f32)) -> Vec<(Vec3, f32)> {
    let Some(camera) = &scene.camera else {
        return Vec::new();
    };
    let eye = camera.world.transform_point(Vec3::ZERO);
    let ahead = camera.world.transform_point(-Vec3::Z) - eye;
    let (Some(forward), true) = (ahead.normalized(), finite(eye)) else {
        return Vec::new();
    };
    let wide = 1.0 + aspect * aspect;
    if let Some(tall) = camera.tall_on(aspect) {
        return flat_slices(eye, forward, (tall * 0.5).powi(2) * wide, camera, around);
    }
    let [x, y] = camera.shift;
    let slant = (camera.high(aspect) * wide.sqrt() + x.hypot(y)).powi(2);
    let far = ((around.0 - eye).length() + around.1).min(camera.far);
    let start = ((around.0 - eye).length() - around.1)
        .max(camera.near)
        .max(far * 0.02);
    if !(slant.is_finite() && slant > 0.0 && start < far) {
        return Vec::new();
    }
    let step = (far / start).powf(0.25);
    let mut out = Vec::with_capacity(3);
    let mut from = start;
    for _ in 0..3 {
        let to = from * step;
        // The smallest ball around the slice: round its far end when it is wide, else between.
        let middle = ((from + to) * (1.0 + slant) / 2.0).min(to);
        let radius = ((to - middle).powi(2) + to * to * slant).sqrt();
        // Sizes come in steps, so they hold still while the camera moves about.
        let radius = 2f32.powf((radius.log2() * 4.0).ceil() / 4.0);
        let centre = eye + forward * middle;
        if finite(centre) && radius.is_finite() && radius > 0.0 {
            out.push((centre, radius));
        }
        from = to;
    }
    out
}

/// The scene's lights and decals made ready to shade a picture `aspect` times as wide as it is high.
pub fn rig(scene: &Scene3d, aspect: f32) -> Rig {
    let mut out = Rig::default();
    let mut around = None;
    let mut slices = None;
    for light in scene.lights.iter().take(MAX_LIGHTS) {
        let Some(mut ready) = RigLight::new(light) else {
            continue;
        };
        if light.shadows {
            let around = *around.get_or_insert_with(|| bounds(scene));
            let slices: &Vec<(Vec3, f32)> = slices.get_or_insert_with(|| {
                around.map_or(Vec::new(), |around| near_slices(scene, aspect, around))
            });
            // A light that cannot have its shadow still shines.
            let _ = ready.cast(light, around, slices, &mut out.views);
            out.casters.resize(out.views.len(), light.casters);
        }
        ready.projector = out.throw(light, &ready);
        out.lights.push(ready);
    }
    crate::decal::lay(&scene.decals, scene.camera.as_ref(), &mut out);
    crate::mist::fill(scene, &mut out);
    out
}

impl RigLight {
    /// The unit vector from `at` towards the light, the part of the light that gets that far and
    /// the distance to it. `None` where nothing arrives.
    pub(crate) fn reach(&self, at: Vec3) -> Option<(Vec3, f32, f32)> {
        if self.kind == 0 {
            return Some((self.vector, 1.0, 0.0));
        }
        let offset = self.vector - at;
        let distance = offset.length();
        if !distance.is_finite() || distance <= 1e-6 {
            return None;
        }
        let towards = offset * (1.0 / distance);
        // Fades with a power of the distance and reaches zero smoothly at the range.
        let edge = (distance * self.inv_range).powi(4);
        let window = (1.0 - edge).max(0.0);
        let mut part = window * window * distance.max(1e-4).powf(-self.attenuation);
        if self.kind == 2 {
            let cosine = (-towards).dot(self.axis).max(self.cos_angle);
            let rim = ((1.0 - cosine) / (1.0 - self.cos_angle)).max(1e-4);
            part *= (1.0 - rim.powf(self.angle_attenuation)).max(0.0);
        }
        (part > 0.0 && part.is_finite()).then_some((towards, part, distance))
    }
}

#[cfg(test)]
mod warmth_tests {
    use super::warmth;

    #[test]
    fn a_candle_is_orange_daylight_white_and_a_clear_sky_blue() {
        let [r, g, b] = warmth(6500.0);
        assert!(r > 0.999 && g > 0.999 && b > 0.999, "{r} {g} {b}");
        let [r, g, b] = warmth(2000.0);
        assert!(r == 1.0 && g < 0.6 && b < 0.1, "{r} {g} {b}");
        let [r, g, b] = warmth(12000.0);
        assert!(r < 0.7 && g < 0.9 && b == 1.0, "{r} {g} {b}");
        for odd in [f32::NAN, f32::INFINITY, -1.0, 0.0, 1e30] {
            assert!(warmth(odd).iter().all(|c| (0.0..=1.0).contains(c)), "{odd}");
        }
    }
}
