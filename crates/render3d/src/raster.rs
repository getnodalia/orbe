// SPDX-License-Identifier: MIT
//! The CPU reference rasteriser.

use crate::bloom::add_glow;
use crate::coat::{is_out_of, Beyond, Moves, Point, Sight, Under};
use crate::contact::{view_projection, Contact};
use crate::decal::Ground;
use crate::environment::{Environment, Glow, Sky, Tonemap};
use crate::lens::Lens;
use crate::light::{rig, Rig};
use crate::mirror::Mirror;
use crate::mist::Haze;
use crate::model::Blend;
use crate::probe::placed;
use crate::scene::{drawing_order, Camera3d, Casts, Material, Object, Scene3d};
use crate::shadow::{clip_space, Maps};
use crate::skylight::{seen, thrown_back, Surroundings};
use orbe_math::{Color, Mat4, Vec3};
use orbe_render::Texture;
use orbe_render::{check_size, share, workers, Backdrop, Filter, Image, RenderError, MAX_PIXELS};

/// A corner of a triangle during clipping: everything shading needs, linear in view space.
#[derive(Clone, Copy)]
struct Corner {
    view: Vec3,
    world: Vec3,
    normal: Vec3,
    /// Picture coordinates in x and y.
    uv: Vec3,
    /// Where it is in the mesh, and in the world before its paint moves it.
    place: Vec3,
    still: Vec3,
}

impl Corner {
    fn lerp(self, o: Corner, t: f32) -> Corner {
        Corner {
            view: self.view.lerp(o.view, t),
            world: self.world.lerp(o.world, t),
            normal: self.normal.lerp(o.normal, t),
            uv: self.uv.lerp(o.uv, t),
            place: self.place.lerp(o.place, t),
            still: self.still.lerp(o.still, t),
        }
    }
}

/// A corner after projection.
#[derive(Clone, Copy)]
struct Screen {
    x: f32,
    y: f32,
    depth: f32,
    inv_w: f32,
    world: Vec3,
    normal: Vec3,
    uv: Vec3,
    place: Vec3,
    still: Vec3,
}

fn row_dot(m: &Mat4, row: usize, v: Vec3) -> f32 {
    let at = |c: usize| {
        m.cols
            .get(c)
            .and_then(|col| col.get(row))
            .copied()
            .unwrap_or(0.0)
    };
    at(0) * v.x + at(1) * v.y + at(2) * v.z
}

/// Applies the matrix's 3x3 part to a direction.
fn direction(m: &Mat4, v: Vec3) -> Vec3 {
    Vec3::new(row_dot(m, 0, v), row_dot(m, 1, v), row_dot(m, 2, v))
}

/// The transpose of the inverse of the matrix's 3x3 part, which keeps normals perpendicular under
/// non-uniform scale. `None` when the matrix cannot be inverted.
pub(crate) fn normal_matrix(model: &Mat4) -> Option<Mat4> {
    let mut linear = *model;
    linear.cols[3] = [0.0, 0.0, 0.0, 1.0];
    let inv = linear.inverse()?;
    let mut t = Mat4::IDENTITY;
    for (c, col) in t.cols.iter_mut().enumerate() {
        for (r, v) in col.iter_mut().enumerate() {
            *v = inv
                .cols
                .get(r)
                .and_then(|x| x.get(c))
                .copied()
                .unwrap_or(0.0);
        }
    }
    Some(t)
}

fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

fn mul(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x * b.x, a.y * b.y, a.z * b.z)
}

fn vec3([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3::new(x, y, z)
}

/// The brightest light a reflection shows.
const BRIGHTEST: f32 = 100.0;

/// Metallic/roughness shading with a GGX specular lobe and a Lambert diffuse lobe. `open` is how
/// much of the light from all around gets there, `at` the sample drawn. Only lights that light one of
/// `layers` count.
fn shade(
    position: Vec3,
    normal: Vec3,
    eye: Vec3,
    (material, layers): (&Material, u32),
    lighting: &Lighting,
    open: f32,
    at: (usize, usize),
) -> [f32; 3] {
    if material.unlit {
        let c = material.albedo;
        return [c.r, c.g, c.b].map(|x| finite_or_zero(x).clamp(0.0, 1.0));
    }
    let Some(n) = normal.normalized() else {
        return [0.0; 3];
    };
    let v = (eye - position).normalized().unwrap_or(n);
    let albedo = Vec3::new(material.albedo.r, material.albedo.g, material.albedo.b);
    let albedo = Vec3::new(
        finite_or_zero(albedo.x).clamp(0.0, 1.0),
        finite_or_zero(albedo.y).clamp(0.0, 1.0),
        finite_or_zero(albedo.z).clamp(0.0, 1.0),
    );
    let metallic = material.metallic.clamp(0.0, 1.0);
    let roughness = material.roughness.clamp(0.04, 1.0);
    let a = roughness * roughness;
    let a2 = a * a;
    let k = (roughness + 1.0) * (roughness + 1.0) / 8.0;
    let f0 = Vec3::new(0.04, 0.04, 0.04).lerp(albedo, metallic);
    let diffuse_color = albedo * (1.0 - metallic);
    let n_dot_v = n.dot(v).max(1e-4);
    let g1 = |x: f32| x / (x * (1.0 - k) + k);

    let soft = vec3(lighting.around.soft(position, n));
    let mirrored = n * (2.0 * n.dot(v)) - v;
    let mut shown = vec3(lighting.around.reflected(position, mirrored, roughness));
    if let Some(mirror) = &lighting.mirror {
        let (light, part) = mirror.look(position, n, -v, mirrored, roughness, at);
        shown = shown.lerp(light, part);
    }
    let (tinted, white) = thrown_back(roughness, n_dot_v);
    let back = f0 * tinted + Vec3::ONE * white;
    let mut out = (mul(diffuse_color, soft) + mul(back, shown)) * open;
    for light in &lighting.rig.lights {
        if light.layers & layers == 0 {
            continue;
        }
        if light.kind == 3 {
            let Some(part) = light.area_part(position) else {
                continue;
            };
            let to = light.vector - position;
            let distance = to.length();
            let Some(way) = to.normalized() else { continue };
            // How bright the shine is at its brightest.
            let peak = a2 / (std::f32::consts::PI * a2 * a2).max(1e-6) / (4.0 * n_dot_v);
            let mut f = f0;
            let mut shine = Vec3::ZERO;
            if let Some((l, solid)) = light.area_shine(position, mirrored, peak) {
                let h = (l + v).normalized().unwrap_or(n);
                f = f0 + (Vec3::ONE - f0) * (1.0 - v.dot(h).max(0.0)).powi(5);
                let n_dot_l = n.dot(l);
                if n_dot_l > 0.0 {
                    let d_denom = n.dot(h).max(0.0).powi(2) * (a2 - 1.0) + 1.0;
                    let d = a2 / (std::f32::consts::PI * d_denom * d_denom).max(1e-6);
                    shine = f * (d * g1(n_dot_l) * g1(n_dot_v) / (4.0 * n_dot_v) * solid);
                }
            }
            let kd = (Vec3::ONE - f) * (1.0 / std::f32::consts::PI);
            let dull = mul(kd, diffuse_color) * light.area_irradiance(position, n);
            let seen = lighting
                .maps
                .visible(&lighting.rig, light, position, n, way, distance);
            let seen = 1.0 - light.darkness * (1.0 - seen);
            out = out + mul(dull + shine * light.shine, light.radiance * (part * seen));
            continue;
        }
        let Some((l, part, distance)) = light.reach(position) else {
            continue;
        };
        let n_dot_l = n.dot(l);
        if n_dot_l <= 0.0 {
            continue;
        }
        let h = (l + v).normalized().unwrap_or(n);
        let n_dot_h = n.dot(h).max(0.0);
        let v_dot_h = v.dot(h).max(0.0);
        let d_denom = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
        let d = a2 / (std::f32::consts::PI * d_denom * d_denom).max(1e-6);
        let g = g1(n_dot_l) * g1(n_dot_v);
        let fresnel = (1.0 - v_dot_h).powi(5);
        let f = f0 + (Vec3::ONE - f0) * fresnel;
        let specular = f * (d * g / (4.0 * n_dot_l * n_dot_v).max(1e-4));
        let kd = (Vec3::ONE - f) * (1.0 / std::f32::consts::PI);
        let diffuse = mul(kd, diffuse_color);
        let seen = lighting
            .maps
            .visible(&lighting.rig, light, position, n, l, distance);
        let seen = 1.0 - light.darkness * (1.0 - seen);
        let mut radiance = light.radiance * (part * seen * n_dot_l);
        if let Some(thrown) = lighting.rig.thrown(light, -l) {
            radiance = mul(radiance, thrown);
        }
        out = out + mul(diffuse + specular * light.shine, radiance);
    }
    let e = material.emission;
    out = out + Vec3::new(e.r, e.g, e.b);
    if lighting.bare {
        return [out.x, out.y, out.z].map(|x| finite_or_zero(x).clamp(0.0, BRIGHTEST));
    }
    out = out * lighting.exposure;
    [out.x, out.y, out.z].map(|x| lighting.tonemap.apply(finite_or_zero(x)).clamp(0.0, 1.0))
}

/// Cuts a polygon to the half-space in front of the near plane (`view.z <= -near`).
fn clip_near(poly: &[Corner], near: f32) -> Vec<Corner> {
    let mut out = Vec::with_capacity(poly.len() + 1);
    let Some(mut prev) = poly.last().copied() else {
        return out;
    };
    for &cur in poly {
        let (dp, dc) = (-prev.view.z - near, -cur.view.z - near);
        if (dp >= 0.0) != (dc >= 0.0) {
            let t = dp / (dp - dc);
            out.push(prev.lerp(cur, t));
        }
        if dc >= 0.0 {
            out.push(cur);
        }
        prev = cur;
    }
    out
}

/// The scene's lights and their shadow maps.
pub(crate) struct Lighting {
    pub(crate) rig: Rig,
    pub(crate) maps: Maps,
    /// The light from all around.
    around: Surroundings,
    /// The dark where things meet.
    contact: Option<Contact>,
    /// What smooth surfaces show of the scene.
    mirror: Option<Mirror>,
    /// Only the light itself is wanted, before the fog and the exposure.
    bare: bool,
    /// What the light on surfaces is multiplied by.
    exposure: f32,
    /// How what is brighter than white is brought into the picture.
    tonemap: Tonemap,
    /// What is drawn before the see-through things, for the paints that see it.
    behind: Option<Backdrop>,
    /// How far what they see is, for those that ask.
    beyond: Option<Beyond>,
    /// The fog with a body.
    haze: Option<Haze>,
}

impl Lighting {
    /// Only the light itself, with nothing found from a picture.
    pub(crate) fn for_probe(rig: Rig, maps: Maps, around: Surroundings) -> Lighting {
        Lighting {
            rig,
            maps,
            around,
            contact: None,
            mirror: None,
            bare: true,
            exposure: 1.0,
            tonemap: Tonemap::Linear,
            behind: None,
            beyond: None,
            haze: None,
        }
    }
}

/// Some rows of the picture being drawn, and how large the whole of it is.
struct Target {
    width: usize,
    height: usize,
    /// The first of its rows.
    top: usize,
    rows: usize,
    color: Vec<[f32; 4]>,
    depth: Vec<f32>,
}

struct View<'a> {
    camera: &'a Camera3d,
    lens: Lens,
    lighting: Lighting,
    /// How many pixels the picture has.
    size: [f32; 2],
}

fn project(c: Corner, view: &View, target: &Target) -> Option<Screen> {
    let lens = &view.lens;
    if c.view.z >= 0.0 {
        return None;
    }
    let w = lens.over(-c.view.z);
    let x_ndc = lens.across * c.view.x / w;
    let y_ndc = lens.up * c.view.y / w;
    let z_ndc = (lens.slope * c.view.z + lens.bend) / w;
    let s = Screen {
        x: (x_ndc + 1.0) * 0.5 * target.width as f32,
        y: (1.0 - y_ndc) * 0.5 * target.height as f32,
        depth: z_ndc,
        inv_w: 1.0 / w,
        world: c.world,
        normal: c.normal,
        uv: c.uv,
        place: c.place,
        still: c.still,
    };
    [s.x, s.y, s.depth, s.inv_w]
        .iter()
        .all(|v| v.is_finite())
        .then_some(s)
}

/// Which way a triangle's picture runs in the world: along its `u` and against its `v`.
fn tangents(tri: &[Screen; 3]) -> Option<(Vec3, Vec3)> {
    let [a, b, c] = tri;
    let (e1, e2) = (b.world - a.world, c.world - a.world);
    let (d1, d2) = (b.uv - a.uv, c.uv - a.uv);
    let det = d1.x * d2.y - d2.x * d1.y;
    if !det.is_finite() || det.abs() <= 1e-12 {
        return None;
    }
    let sign = det.signum();
    let along_u = (e1 * d2.y - e2 * d1.y) * sign;
    let against_v = (e1 * d2.x - e2 * d1.x) * sign;
    Some((along_u, against_v))
}

/// The normal a normal map's texel gives a surface facing `normal`.
pub(crate) fn bend(normal: Vec3, frame: (Vec3, Vec3), texel: [f32; 4], strength: f32) -> Vec3 {
    let (along_u, against_v) = frame;
    let Some(n) = normal.normalized() else {
        return normal;
    };
    let Some(t) = (along_u - n * n.dot(along_u)).normalized() else {
        return normal;
    };
    let mut up = n.cross(t);
    if up.dot(against_v) < 0.0 {
        up = -up;
    }
    let [r, g, b, _] = texel;
    let out =
        t * ((r * 2.0 - 1.0) * strength) + up * ((g * 2.0 - 1.0) * strength) + n * (b * 2.0 - 1.0);
    out.normalized().unwrap_or(normal)
}

fn edge(a: (f32, f32), b: (f32, f32), p: (f32, f32)) -> f32 {
    (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
}

#[allow(clippy::too_many_arguments)]
fn fill(tri: [Screen; 3], target: &mut Target, object: &Object, scene: &Scene3d, view: &View) {
    let (material, skin) = (&object.material, &object.skin);
    let [a, b, c] = tri;
    let (pa, pb, pc) = ((a.x, a.y), (b.x, b.y), (c.x, c.y));
    let area = edge(pa, pb, pc);
    // Counter-clockwise triangles are clockwise once Y points down.
    let back = area > 0.0;
    if !area.is_finite() || area.abs() <= 1e-9 || (back && !skin.double_sided) {
        return;
    }
    let min_x = a.x.min(b.x).min(c.x).floor().max(0.0) as usize;
    let max_x = (a.x.max(b.x).max(c.x).ceil().max(0.0) as usize).min(target.width);
    let min_y = (a.y.min(b.y).min(c.y).floor().max(0.0) as usize).max(target.top);
    let max_y = (a.y.max(b.y).max(c.y).ceil().max(0.0) as usize).min(target.top + target.rows);
    if min_y >= max_y || min_x >= max_x {
        return;
    }
    let frame = skin.normal.as_ref().and_then(|_| tangents(&tri));
    let origin = object.world.transform_point(Vec3::ZERO);
    for y in min_y..max_y {
        for x in min_x..max_x {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let (l0, l1, l2) = (
                edge(pb, pc, p) / area,
                edge(pc, pa, p) / area,
                edge(pa, pb, p) / area,
            );
            if l0 < 0.0 || l1 < 0.0 || l2 < 0.0 {
                continue;
            }
            let depth = l0 * a.depth + l1 * b.depth + l2 * c.depth;
            if !(0.0..=1.0).contains(&depth) {
                continue;
            }
            let idx = (y - target.top) * target.width + x;
            let solid = match target.depth.get(idx) {
                Some(&d) if depth < d || skin.over => d,
                _ => continue,
            };
            let (w0, w1, w2) = (l0 * a.inv_w, l1 * b.inv_w, l2 * c.inv_w);
            let sum = w0 + w1 + w2;
            if sum <= 0.0 || !sum.is_finite() {
                continue;
            }
            let (w0, w1, w2) = (w0 / sum, w1 / sum, w2 / sum);
            let world = a.world * w0 + b.world * w1 + c.world * w2;
            let normal = a.normal * w0 + b.normal * w1 + c.normal * w2;
            let eye = view.lens.eye_of(world);
            // The back of a two-sided surface is lit from its own side.
            let mut normal = if back { -normal } else { normal };
            let face = normal.normalized();
            let mut surface = *material;
            // Pictures repeat outside 0..1, as glTF's default sampler does.
            let uv = a.uv * w0 + b.uv * w1 + c.uv * w2;
            let wrap = |v: f32| v - v.floor();
            let texel = |t: &orbe_render::Texture| t.sample(wrap(uv.x), wrap(uv.y), Filter::Linear);
            let mut alpha = material.albedo.a;
            if let Some(texture) = &skin.texture {
                let texel = texel(texture);
                alpha *= texel[3];
                surface.albedo.r *= texel[0];
                surface.albedo.g *= texel[1];
                surface.albedo.b *= texel[2];
            }
            let gone = |alpha: f32| {
                skin.cutoff.is_some_and(|c| alpha < c) || (skin.see_through() && alpha <= 0.0)
            };
            if skin.coat.is_none() && gone(alpha) {
                continue;
            }
            if let Some(map) = &skin.metal_rough {
                let [_, rough, metal, _] = texel(map);
                surface.roughness *= rough;
                surface.metallic *= metal;
            }
            if let Some(glow) = &skin.glow {
                let light = texel(glow);
                surface.emission.r *= light[0];
                surface.emission.g *= light[1];
                surface.emission.b *= light[2];
            }
            let mut open = match &view.lighting.contact {
                Some(contact) if !surface.unlit => contact.open(world, normal, (x, y)),
                _ => 1.0,
            };
            if let (Some((map, strength)), Some(frame)) = (&skin.normal, frame) {
                normal = bend(normal, frame, texel(map), *strength);
            }
            if let Some(coat) = &skin.coat {
                let normal_before = normal.normalized().unwrap_or(Vec3::Y);
                let point = Point {
                    uv: [uv.x, uv.y],
                    place: a.place * w0 + b.place * w1 + c.place * w2,
                    still: a.still * w0 + b.still * w1 + c.still * w2,
                    normal,
                    view: (eye - world).normalized().unwrap_or(normal_before),
                    away: finite_or_zero((eye - world).length()),
                };
                let part = |v: f32| finite_or_zero(v).clamp(0.0, 1.0);
                let (own, glow) = (&surface.albedo, &surface.emission);
                let look = orbe_paint::Look {
                    color: [part(own.r), part(own.g), part(own.b)],
                    alpha,
                    metallic: part(surface.metallic),
                    roughness: surface.roughness.clamp(0.04, 1.0),
                    glow: [glow.r, glow.g, glow.b],
                    normal: [normal_before.x, normal_before.y, normal_before.z],
                };
                let under = Under {
                    texture: skin.texture.as_deref(),
                    color: material.albedo,
                    sight: Sight {
                        screen: [p.0 / target.width as f32, p.1 / target.height as f32],
                        size: view.size,
                        behind: view.lighting.behind.as_ref(),
                        beyond: (view.lighting.beyond.as_ref())
                            .map(|beyond| (beyond, view.lens.away(depth))),
                        shown: (!material.unlit)
                            .then_some((view.lighting.exposure, view.lighting.tonemap)),
                    },
                };
                let look = under.look(coat, &point, origin, scene.time, look);
                let light = |[r, g, b]: [f32; 3]| Color::new(r, g, b, 1.0);
                surface.albedo = light(look.color);
                surface.emission = light(look.glow);
                surface.metallic = look.metallic;
                surface.roughness = look.roughness;
                alpha = look.alpha;
                normal = vec3(look.normal);
                if gone(alpha) {
                    continue;
                }
            }
            let layers = object.showing.layers;
            let mut decals = (view.lighting.rig.decals.iter())
                .filter(|d| d.layers & layers != 0)
                .peekable();
            if let (false, Some(face), Some(_)) = (surface.unlit, face, decals.peek()) {
                let part = |v: f32| finite_or_zero(v).clamp(0.0, 1.0);
                let (own, glow) = (surface.albedo, surface.emission);
                let mut ground = Ground {
                    color: Vec3::new(part(own.r), part(own.g), part(own.b)),
                    roughness: surface.roughness.max(0.04),
                    metallic: surface.metallic,
                    glow: Vec3::new(glow.r, glow.g, glow.b),
                    normal: normal.normalized().unwrap_or(face),
                    open,
                };
                for decal in decals {
                    decal.lay(&view.lighting.rig.slides, world, face, &mut ground);
                }
                let light = |v: Vec3| Color::new(v.x, v.y, v.z, 1.0);
                surface.albedo = light(ground.color);
                surface.emission = light(ground.glow);
                surface.roughness = ground.roughness;
                surface.metallic = ground.metallic;
                normal = ground.normal;
                open = ground.open;
            }
            alpha *= skin.softened(depth, solid, &view.lens);
            let mut rgb = shade(
                world,
                normal,
                eye,
                (&surface, layers),
                &view.lighting,
                open,
                (x, y),
            );
            let fog = scene.environment.fog.filter(|_| !view.lighting.bare);
            if let Some(fog) = fog {
                let part = fog.amount(view.lens.far_of(world));
                // Light that is added sinks into the fog, which what is behind already wears.
                let into = match skin.blend {
                    Blend::Add => [0.0; 3],
                    _ => [fog.color.r, fog.color.g, fog.color.b],
                };
                for (c, f) in rgb.iter_mut().zip(into) {
                    *c += (finite_or_zero(f).clamp(0.0, 1.0) - *c) * part;
                }
            }
            let haze = (view.lighting.haze.as_ref())
                .filter(|_| skin.blend != Blend::Opaque && !view.lighting.bare);
            if let Some(haze) = haze {
                let lighting = &view.lighting;
                let (light, left) = haze.before(
                    world,
                    eye,
                    &view.lens,
                    (x, y),
                    (&lighting.rig, &lighting.maps),
                    (lighting.exposure, lighting.tonemap),
                );
                let over = if skin.blend == Blend::Add {
                    [0.0; 3]
                } else {
                    light
                };
                for (c, light) in rgb.iter_mut().zip(over) {
                    *c = *c * left + light;
                }
            }
            if let (Some(d), Some(px)) = (target.depth.get_mut(idx), target.color.get_mut(idx)) {
                let [r, g, b] = rgb;
                if skin.blend == Blend::Opaque {
                    *d = depth;
                    *px = [r, g, b, 1.0];
                } else {
                    // What is see-through leaves the depth as it was, for what comes over it.
                    let a = if alpha.is_finite() {
                        alpha.min(1.0)
                    } else {
                        1.0
                    };
                    let kept = if skin.blend == Blend::Add {
                        1.0
                    } else {
                        1.0 - a
                    };
                    let [r0, g0, b0, a0] = *px;
                    *px = [
                        r * a + r0 * kept,
                        g * a + g0 * kept,
                        b * a + b0 * kept,
                        a + a0 * (1.0 - a),
                    ];
                }
            }
        }
    }
}

fn draw_object(
    (object, moved): (&Object, Option<&[(Vec3, Vec3)]>),
    scene: &Scene3d,
    view: &View,
    view_matrix: &Mat4,
    target: &mut Target,
) {
    let Some(normals) = normal_matrix(&object.world) else {
        return;
    };
    let mesh = &object.mesh;
    let corner = |i: u32| -> Option<Corner> {
        let p = *mesh.positions().get(i as usize)?;
        let n = *mesh.normals().get(i as usize)?;
        let still = object.world.transform_point(p);
        let own = moved.and_then(|all| all.get(i as usize));
        let (world, normal) = own.copied().unwrap_or((still, direction(&normals, n)));
        Some(Corner {
            view: view_matrix.transform_point(world),
            world,
            normal,
            place: p,
            still,
            uv: mesh
                .uvs()
                .get(i as usize)
                .map_or(Vec3::ZERO, |uv| Vec3::new(uv[0], uv[1], 0.0)),
        })
    };
    for t in mesh.indices().as_chunks::<3>().0 {
        let (Some(&i0), Some(&i1), Some(&i2)) = (t.first(), t.get(1), t.get(2)) else {
            continue;
        };
        let (Some(c0), Some(c1), Some(c2)) = (corner(i0), corner(i1), corner(i2)) else {
            continue;
        };
        let poly = clip_near(&[c0, c1, c2], view.camera.near);
        let Some(first) = poly.first().and_then(|c| project(*c, view, target)) else {
            continue;
        };
        for pair in poly.get(1..).unwrap_or(&[]).windows(2) {
            let (Some(p), Some(q)) = (
                pair.first().and_then(|c| project(*c, view, target)),
                pair.get(1).and_then(|c| project(*c, view, target)),
            ) else {
                continue;
            };
            fill([first, p, q], target, object, scene, view);
        }
    }
}

/// A colour as an opaque pixel of the target.
fn opaque(c: Color) -> [f32; 4] {
    let part = |v: f32| finite_or_zero(v).clamp(0.0, 1.0);
    [part(c.r), part(c.g), part(c.b), 1.0]
}

/// Fills the target with the sky, seen along the way of each sample.
fn draw_sky(sky: &Sky, panorama: Option<&Texture>, view: &View, target: &mut Target) {
    let (width, height, top) = (target.width.max(1), target.height as f32, target.top);
    let [right, up, middle] = view.camera.sky_axes(view.lens.up / view.lens.across);
    for (i, px) in target.color.iter_mut().enumerate() {
        let x = ((i % width) as f32 + 0.5) / width as f32 * 2.0 - 1.0;
        let y = 1.0 - ((top + i / width) as f32 + 0.5) / height * 2.0;
        let towards = right * x + up * y + middle;
        let [r, g, b] = seen(sky, panorama, towards);
        *px = [r, g, b, 1.0];
    }
}

/// Lays the fog over what is drawn in the target.
fn lay(haze: &Haze, view: &View, target: &mut Target) {
    let (width, shown) = (
        target.width.max(1),
        (view.lighting.exposure, view.lighting.tonemap),
    );
    for (i, (px, depth)) in target.color.iter_mut().zip(&target.depth).enumerate() {
        let at = (i % width, target.top + i / width);
        haze.lay(px, at, *depth, &view.lens, shown);
    }
}

/// Rows of `w` samples as pixels, each the mean of `s` by `s` of them.
fn halved(color: &[[f32; 4]], w: usize, s: usize) -> Vec<[f32; 4]> {
    let (across, n) = (w / s, (s * s) as f32);
    let mut pixels = Vec::with_capacity(color.len() / (s * s));
    for y in 0..color.len() / (w * s).max(1) {
        for x in 0..across {
            let mut acc = [0.0f32; 4];
            for sy in 0..s {
                for sx in 0..s {
                    if let Some(px) = color.get((y * s + sy) * w + x * s + sx) {
                        for (a, v) in acc.iter_mut().zip(px) {
                            *a += v;
                        }
                    }
                }
            }
            pixels.push(acc.map(|v| v / n));
        }
    }
    pixels
}

/// Draws `scene` into a new `width` x `height` image on a background of `clear`. Without a camera
/// only the background is drawn. Edges are anti-aliased by drawing at twice the size and
/// averaging, unless the image is too large for that.
pub fn render3d(
    scene: &Scene3d,
    width: u32,
    height: u32,
    clear: Color,
) -> Result<Image, RenderError> {
    check_size(width, height)?;
    let samples: u32 = if u64::from(width) * u64::from(height) * 4 <= MAX_PIXELS / 4 {
        2
    } else {
        1
    };
    let (w, h) = ((width * samples) as usize, (height * samples) as usize);
    let alpha = if clear.a.is_finite() {
        clear.a.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let premul = |v: f32| {
        if v.is_finite() {
            v.clamp(0.0, 1.0) * alpha
        } else {
            0.0
        }
    };
    let mut background = [premul(clear.r), premul(clear.g), premul(clear.b), alpha];
    if let Some(c) = scene.environment.background {
        background = opaque(c);
    }
    let to_clip = scene.camera.as_ref().and_then(|c| {
        let aspect = width as f32 / height as f32;
        view_projection(c, aspect)
    });
    // What is out of the picture can still throw a shadow on it.
    let moves = Moves::of(scene, |o| {
        o.showing.casts != Casts::Off || to_clip.is_some_and(|view| !is_out_of(&view, o))
    });
    let mut eye = None;
    if let Some(camera) = &scene.camera {
        let aspect = width as f32 / height as f32;
        if let (Some(lens), Some(view_matrix)) = (camera.lens(aspect), camera.inside()) {
            let rig = rig(scene, aspect);
            let maps = Maps::new(scene, &moves, &rig);
            let around = Surroundings::of(scene).with(placed(scene));
            let haze = Haze::new(
                (scene, &moves),
                camera,
                &lens,
                (w, h),
                2 * samples as usize,
                (&rig, &maps, &around),
            );
            let exposure = finite_or_zero(scene.environment.exposure).max(0.0);
            let view = View {
                lighting: Lighting {
                    rig,
                    maps,
                    around,
                    contact: Contact::new((scene, &moves), camera, aspect, (w, h)),
                    mirror: None,
                    bare: scene.environment.reflections.is_some(),
                    exposure,
                    tonemap: scene.environment.tonemap,
                    behind: None,
                    beyond: None,
                    haze,
                },
                camera,
                lens,
                size: [width as f32, height as f32],
            };
            eye = Some((view, view_matrix));
        }
    }

    let order = drawing_order(scene);
    // `solid` leaves the see-through things out.
    let paint = |eye: &Option<(View, Mat4)>, target: &mut Target, solid: bool| {
        let Some((view, view_matrix)) = eye else {
            return;
        };
        let bare = view.lighting.bare;
        if let Some(sky) = scene.environment.sky.as_ref().filter(|_| !bare) {
            draw_sky(sky, scene.panorama.as_deref(), view, target);
        }
        let strip = to_clip.map(|all| strip(&all, target));
        let mut haze = view.lighting.haze.as_ref().filter(|_| !bare);
        for &i in &order {
            let Some(object) = scene.objects.get(i) else {
                continue;
            };
            let seen = object.showing.seen_by(view.camera.layers)
                && !strip.is_some_and(|strip| is_out_of(&strip, object));
            if object.skin.see_through() {
                // The fog goes over what is solid, and each of the others wears its own.
                if let Some(haze) = haze.take() {
                    lay(haze, view, target);
                }
            }
            if seen && !(solid && object.skin.see_through()) {
                draw_object((object, moves.at(i)), scene, view, view_matrix, target);
            }
        }
        if let Some(haze) = haze {
            lay(haze, view, target);
        }
    };

    // Bands of rows, each drawn on its own from end to end. Every band looks at every triangle, so
    // where those are many there is one a core; otherwise more, as some have more to draw.
    let s = samples as usize;
    let triangles: usize = order
        .iter()
        .filter_map(|&i| scene.objects.get(i))
        .map(|o| o.mesh.indices().len() / 3)
        .sum();
    let parts = workers() * if triangles > w * h / 8 { 1 } else { 4 };
    let tall = (height as usize).div_ceil(parts).max(1);
    let band = |i: usize, rows: usize, background: [f32; 4]| Target {
        width: w,
        height: h,
        top: i * tall * s,
        rows,
        color: vec![background; w * rows],
        depth: vec![f32::INFINITY; w * rows],
    };
    // What is reflected is drawn first, without reflections of its own.
    if let (Some((view, _)), Some(settings)) = (&eye, scene.environment.reflections) {
        if let Some(to_clip) = view_projection(view.camera, view.lens.up / view.lens.across) {
            let mut mirror = Mirror {
                settings,
                size: (w, h),
                light: vec![[0.0; 3]; w * h],
                depth: vec![f32::INFINITY; w * h],
                to_clip,
                lens: view.lens,
            };
            let deep = w * tall * s;
            let parts = mirror.light.chunks_mut(deep);
            let jobs = parts.zip(mirror.depth.chunks_mut(deep)).enumerate();
            share(jobs.collect(), |(i, (light, depth))| {
                let mut target = band(i, depth.len() / w, [0.0; 4]);
                paint(&eye, &mut target, true);
                depth.copy_from_slice(&target.depth);
                for (to, [r, g, b, _]) in light.iter_mut().zip(target.color) {
                    *to = [r, g, b];
                }
            });
            if let Some((view, _)) = &mut eye {
                view.lighting.mirror = Some(mirror);
            }
        }
    }
    if let Some((view, _)) = &mut eye {
        view.lighting.bare = false;
    }
    // What the paints see behind them: the finished light of the solid things and the sky.
    let layers = scene.camera.as_ref().map_or(0, |c| c.layers);
    let looks = scene.objects.iter().any(|o| {
        o.showing.seen_by(layers) && o.skin.coat.as_ref().is_some_and(|c| c.sees_behind())
    });
    if looks {
        let across = width as usize;
        let mut pixels = vec![[0.0f32; 4]; across * height as usize];
        let asks = |o: &Object| {
            let coat = o.skin.coat.as_ref();
            o.showing.seen_by(layers) && coat.is_some_and(|c| c.measures_behind())
        };
        let measured = scene.objects.iter().any(asks);
        let mut away = vec![f32::INFINITY; if measured { w * h } else { 0 }];
        let lens = eye.as_ref().map(|(view, _)| view.lens);
        let parts = pixels.chunks_mut(across * tall);
        // None of them when nobody asks.
        let deep = away.chunks_mut(w * tall * s).map(Some);
        let jobs = parts.zip(deep.chain(std::iter::repeat_with(|| None)));
        share(jobs.enumerate().collect(), |(i, (out, away))| {
            let mut target = band(i, out.len() / across * s, background);
            paint(&eye, &mut target, true);
            if let (Some(away), Some(lens)) = (away, lens) {
                for (to, depth) in away.iter_mut().zip(&target.depth) {
                    if *depth < 1.0 {
                        *to = lens.away(*depth);
                    }
                }
            }
            for (to, from) in out.iter_mut().zip(halved(&target.color, w, s)) {
                *to = from;
            }
        });
        if let Some((view, _)) = &mut eye {
            view.lighting.behind = Some(Backdrop::new(across, height as usize, pixels));
            view.lighting.beyond = measured.then_some(Beyond { size: (w, h), away });
        }
    }
    let row = width as usize * 4;
    let mut bytes = vec![0u8; row * height as usize];
    let jobs = bytes.chunks_mut(row * tall).enumerate().collect();
    share(jobs, |(i, out)| {
        let rows = out.len() / row * s;
        let mut target = band(i, rows, background);
        paint(&eye, &mut target, false);
        let small = halved(&target.color, w, s);
        if let Ok(image) = Image::from_premultiplied_linear(width, (rows / s) as u32, &small) {
            for (to, from) in out.iter_mut().zip(image.pixels()) {
                *to = *from;
            }
        }
    });
    let image = Image::from_rgba(width, height, bytes)?;
    Ok(finish(image, &scene.environment, clear))
}

/// One of the pictures a probe draws.
pub(crate) struct Side {
    pub(crate) camera: Camera3d,
    /// The scene with what faces the camera turned to this one, when there is any.
    pub(crate) turned: Option<Scene3d>,
}

/// The light a scene shows on six square pictures of `size` samples a side, from one place, and
/// the lights it was drawn with.
pub(crate) fn sides(
    scene: &Scene3d,
    all: [Side; 6],
    lighting: Lighting,
    size: usize,
) -> (Vec<Vec<[f32; 3]>>, Lighting) {
    let [first, ..] = &all;
    let Some(lens) = first.camera.lens(1.0) else {
        return (vec![vec![[0.0; 3]; size * size]; all.len()], lighting);
    };
    let view = View {
        lighting,
        camera: &first.camera,
        lens,
        size: [size as f32; 2],
    };
    let moves = Moves::of(scene, |_| true);
    let mut out = vec![Vec::new(); all.len()];
    let jobs = out.iter_mut().zip(&all).collect();
    share(jobs, |(picture, side): (&mut Vec<[f32; 3]>, &Side)| {
        let mut target = Target {
            width: size,
            height: size,
            top: 0,
            rows: size,
            color: vec![[0.0; 4]; size * size],
            depth: vec![f32::INFINITY; size * size],
        };
        let scene = side.turned.as_ref().unwrap_or(scene);
        let to_view = side.camera.world.inverse();
        let to_clip = view_projection(&side.camera, 1.0);
        if let (Some(to_view), Some(to_clip)) = (to_view, to_clip) {
            let own = side.turned.as_ref().map(|s| Moves::of(s, |_| true));
            let moves = own.as_ref().unwrap_or(&moves);
            for (i, object) in scene.objects.iter().enumerate() {
                let seen = object.showing.seen_by(side.camera.layers);
                if seen && !is_out_of(&to_clip, object) {
                    draw_object((object, moves.at(i)), scene, &view, &to_view, &mut target);
                }
            }
        }
        let axis = |v| side.camera.world.transform_vector(v);
        let (right, up, ahead) = (axis(Vec3::X), axis(Vec3::Y), axis(-Vec3::Z));
        let span = 1.0 / view.lens.up;
        *picture = (target.color.iter().zip(&target.depth))
            .enumerate()
            .map(|(i, ([r, g, b, _], depth))| {
                if depth.is_finite() {
                    return [*r, *g, *b];
                }
                let x = ((i % size) as f32 + 0.5) / size as f32 * 2.0 - 1.0;
                let y = 1.0 - ((i / size) as f32 + 0.5) / size as f32 * 2.0;
                let way = right * (x * span) + up * (y * span) + ahead;
                view.lighting.around.behind(way)
            })
            .collect();
    });
    (out, view.lighting)
}

/// The view that sees of what `all` does only the rows of `target`.
fn strip(all: &Mat4, target: &Target) -> Mat4 {
    let tall = target.height.max(1) as f32;
    let top = 1.0 - 2.0 * target.top as f32 / tall;
    let bottom = 1.0 - 2.0 * (target.top + target.rows) as f32 / tall;
    let scale = 2.0 / (top - bottom).max(1e-6);
    let by = -(top + bottom) / 2.0 * scale;
    Mat4 {
        cols: all.cols.map(|[x, y, z, w]| [x, y * scale + w * by, z, w]),
    }
}

/// Whether a box lies wholly to one side of what `view` sees, so nothing in it can show.
pub fn out_of_sight(view: &Mat4, corners: &[Vec3; 8]) -> bool {
    let clip = corners.map(|v| clip_space(view, v));
    let all = |past: fn([f32; 4]) -> bool| clip.iter().all(|c| past(*c));
    all(|[x, _, _, w]| x < -w)
        || all(|[x, _, _, w]| x > w)
        || all(|[_, y, _, w]| y < -w)
        || all(|[_, y, _, w]| y > w)
        || all(|[_, _, z, _]| z < 0.0)
        || all(|[_, _, z, w]| z > w)
}

/// What is done to the finished picture, by this renderer and by the card's one.
pub fn finish(image: Image, environment: &Environment, clear: Color) -> Image {
    match glow_of(environment, clear) {
        Some((glow, backdrop)) => add_glow(image, &glow, backdrop),
        None => image,
    }
}

/// The glow of a picture over `clear`, if it has any, and the bytes of the backdrop that gives off
/// none: one the caller chose is not a light, and a pale one would fog everything over. A
/// background or sky of the scene's own glows like anything else.
pub fn glow_of(environment: &Environment, clear: Color) -> Option<(Glow, Option<[u8; 4]>)> {
    let glow = environment.glow.as_ref().filter(|g| g.intensity > 0.0)?;
    let backdrop = (environment.background.is_none() && environment.sky.is_none())
        .then(|| encoded(clear))
        .flatten();
    Some((*glow, backdrop))
}

/// The bytes a pixel of `clear` ends up as.
fn encoded(clear: Color) -> Option<[u8; 4]> {
    let a = if clear.a.is_finite() {
        clear.a.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let pixel = [clear.r * a, clear.g * a, clear.b * a, a];
    Image::from_premultiplied_linear(1, 1, &[pixel])
        .ok()?
        .pixel(0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::Fog;
    use crate::light::{rig, Light, LightKind, MAX_LIGHTS};
    use crate::mesh::Mesh;
    use crate::model::Skin;
    use std::sync::Arc;

    const CLEAR: Color = Color::new(0.0, 0.0, 0.0, 1.0);

    fn sun_from_front() -> Light {
        Light::directional(-Vec3::Z, Color::new(1.0, 1.0, 1.0, 1.0), 3.0)
    }

    fn cube_at(z: f32, size: f32, albedo: Color) -> Object {
        Object {
            mesh: Arc::new(Mesh::cuboid(Vec3::new(size, size, size)).unwrap()),
            world: Mat4::from_translation(Vec3::new(0.0, 0.0, z)),
            material: Material {
                albedo,
                ..Material::default()
            },
            skin: Skin::default(),
            source: None,
            facing: None,
            showing: crate::Showing::default(),
        }
    }

    fn scene(objects: Vec<Object>) -> Scene3d {
        Scene3d {
            panorama: None,
            probes: Vec::new(),
            time: 0.0,
            objects,
            decals: Vec::new(),
            clouds: Vec::new(),
            lights: vec![sun_from_front()],
            camera: Some(Camera3d::default()),
            ambient: Color::new(0.0, 0.0, 0.0, 1.0),
            environment: Environment::default(),
        }
    }

    #[test]
    fn see_through_things_are_laid_from_far_to_near_over_what_is_behind() {
        let layer = |z: f32, color: Color, blend| {
            let mut cube = cube_at(z, 2.0, color);
            cube.material.unlit = true;
            cube.skin.blend = blend;
            cube
        };
        let red = layer(-4.0, Color::new(1.0, 0.0, 0.0, 0.5), Blend::Mix);
        let green = layer(-8.0, Color::new(0.0, 1.0, 0.0, 0.5), Blend::Mix);
        let blue = layer(-12.0, Color::new(0.0, 0.0, 1.0, 1.0), Blend::Opaque);
        let spark = layer(-6.0, Color::new(0.0, 0.0, 1.0, 0.25), Blend::Add);
        let middle = |objects: Vec<Object>, clear| {
            let image = render3d(&scene(objects), 32, 32, clear).unwrap();
            image.pixel(16, 16).unwrap()
        };
        let encode = |rgb: [f32; 3], a: f32| {
            let [r, g, b] = rgb;
            let image = Image::from_premultiplied_linear(1, 1, &[[r, g, b, a]]).unwrap();
            image.pixel(0, 0).unwrap()
        };
        // Whatever the order they come in.
        for order in [
            vec![red.clone(), green.clone(), blue.clone()],
            vec![blue.clone(), red.clone(), green.clone()],
        ] {
            assert_eq!(middle(order, CLEAR), encode([0.5, 0.25, 0.25], 1.0));
        }
        assert_eq!(
            middle(vec![green.clone(), spark], CLEAR),
            encode([0.0, 0.5, 0.25], 1.0)
        );
        // Over nothing, the picture keeps their alpha.
        let nothing = Color::new(0.0, 0.0, 0.0, 0.0);
        assert_eq!(middle(vec![green], nothing), encode([0.0, 0.5, 0.0], 0.5));
        // What hides them is in front of them, wherever it comes in the list.
        let wall = layer(-1.6, Color::new(1.0, 1.0, 1.0, 1.0), Blend::Opaque);
        assert_eq!(middle(vec![red, wall], CLEAR), [255, 255, 255, 255]);
    }

    #[test]
    fn a_smooth_floor_mirrors_what_stands_on_it() {
        let floor = |roughness: f32, on: bool| {
            let mut ground = cube_at(0.0, 1.0, Color::new(0.02, 0.02, 0.02, 1.0));
            ground.world = Mat4::from_translation(Vec3::new(0.0, -1.5, -6.0))
                * Mat4::from_scale(Vec3::new(20.0, 1.0, 20.0));
            ground.material.roughness = roughness;
            ground.material.metallic = 0.0;
            let mut lamp = cube_at(0.0, 1.0, Color::new(0.0, 0.0, 0.0, 1.0));
            lamp.world = Mat4::from_translation(Vec3::new(0.0, -0.5, -7.0));
            lamp.material.emission = Color::new(8.0, 0.0, 0.0, 1.0);
            let mut s = scene(vec![ground, lamp]);
            s.lights.clear();
            s.environment.reflections = on.then_some(crate::Reflections {
                reach: 20.0,
                thickness: 0.5,
            });
            render3d(&s, 64, 64, CLEAR).unwrap()
        };
        // Below the lamp, and at the same height far to its side.
        let red = |image: &Image, x| image.pixel(x, 40).unwrap()[0];
        let (none, smooth, rough) = (floor(0.05, false), floor(0.05, true), floor(0.9, true));
        assert!(red(&smooth, 32) > red(&none, 32) + 60);
        assert!(red(&smooth, 4).abs_diff(red(&none, 4)) <= 1);
        assert_eq!(rough.pixels(), floor(0.9, false).pixels());
    }

    #[test]
    fn a_soft_surface_fades_where_it_nears_a_solid_one() {
        // A black wall 6 away, and a white sheet in front of it by `gap`.
        let sheet = |gap: f32, soft: f32| {
            let pane = |z: f32, white: f32, blend, soft| {
                let mut o = cube_at(0.0, 1.0, Color::new(white, white, white, 1.0));
                o.world = Mat4::from_translation(Vec3::new(0.0, 0.0, z - 0.05))
                    * Mat4::from_scale(Vec3::new(8.0, 8.0, 0.1));
                o.material.unlit = true;
                o.skin.blend = blend;
                o.skin.soft = soft;
                o
            };
            let mut s = scene(vec![
                pane(-6.0, 0.0, Blend::Opaque, 0.0),
                pane(-6.0 + gap, 1.0, Blend::Mix, soft),
            ]);
            s.lights.clear();
            let drawn = render3d(&s, 32, 32, CLEAR).unwrap();
            f32::from(drawn.pixel(16, 16).unwrap()[3].min(drawn.pixel(16, 16).unwrap()[0])) / 255.0
        };
        let light = |encoded: f32| orbe_math::Color::new(encoded, 0.0, 0.0, 1.0).to_linear().r;
        assert!(sheet(0.5, 0.0) > 0.99);
        assert!((light(sheet(0.5, 1.0)) - 0.5).abs() < 0.02);
        assert!((light(sheet(0.25, 1.0)) - 0.25).abs() < 0.02);
        assert!(sheet(1.5, 1.0) > 0.99);
        // What is solid itself never fades, nor does anything in front of nothing.
        let lens = crate::Camera3d::default().lens(1.0).unwrap();
        let skin = Skin {
            soft: 1.0,
            ..Skin::default()
        };
        assert_eq!(skin.softened(0.5, 0.5, &lens), 1.0);
        let skin = Skin {
            blend: Blend::Add,
            ..skin
        };
        assert_eq!(skin.softened(0.5, 0.5, &lens), 0.0);
        assert_eq!(skin.softened(0.5, 1.0, &lens), 1.0);
    }

    #[test]
    fn glass_throws_a_shadow_only_when_it_is_half_there() {
        let floor = |blend, alpha: f32| {
            let mut pane = cube_at(0.0, 1.0, Color::new(1.0, 1.0, 1.0, alpha));
            pane.world = Mat4::from_translation(Vec3::new(0.0, 5.0, -4.0));
            pane.skin.blend = blend;
            let mut ground = cube_at(0.0, 1.0, Color::new(1.0, 1.0, 1.0, 1.0));
            ground.world = Mat4::from_translation(Vec3::new(0.0, -2.0, -4.0))
                * Mat4::from_scale(Vec3::new(8.0, 1.0, 8.0));
            let mut s = scene(vec![ground, pane]);
            s.lights = vec![Light::directional(
                -Vec3::Y,
                Color::new(1.0, 1.0, 1.0, 1.0),
                3.0,
            )];
            s.lights[0].shadows = true;
            render3d(&s, 64, 64, CLEAR).unwrap().pixel(32, 48).unwrap()[0]
        };
        assert!(floor(Blend::Opaque, 1.0) < 10);
        assert!(floor(Blend::Mix, 0.8) < 10);
        assert!(floor(Blend::Mix, 0.3) > 100);
        assert!(floor(Blend::Add, 1.0) > 100);
    }

    #[test]
    fn a_lit_cube_fills_the_middle_and_leaves_the_corners() {
        let s = scene(vec![cube_at(-3.0, 1.0, Color::new(1.0, 0.0, 0.0, 1.0))]);
        let img = render3d(&s, 32, 32, CLEAR).unwrap();
        let mid = img.pixel(16, 16).unwrap();
        // A little white specular reaches the green and blue channels; red dominates.
        assert!(
            mid[0] > 100 && mid[0] > mid[1] && mid[1] == mid[2],
            "{mid:?}"
        );
        assert_eq!(img.pixel(0, 0), Some([0, 0, 0, 255]));
        assert_eq!(img.pixel(31, 31), Some([0, 0, 0, 255]));
    }

    #[test]
    fn nearer_objects_hide_farther_ones_whatever_the_order() {
        let red = cube_at(-3.0, 1.0, Color::new(1.0, 0.0, 0.0, 1.0));
        let green = cube_at(-6.0, 4.0, Color::new(0.0, 1.0, 0.0, 1.0));
        for objects in [vec![red.clone(), green.clone()], vec![green, red]] {
            let img = render3d(&scene(objects), 32, 32, CLEAR).unwrap();
            let mid = img.pixel(16, 16).unwrap();
            assert!(
                mid[0] > 100 && mid[0] > mid[1],
                "centre should be red: {mid:?}"
            );
            let side = img.pixel(4, 16).unwrap();
            assert!(side[1] > side[0], "edge should be green: {side:?}");
        }
    }

    #[test]
    fn a_sky_is_drawn_behind_and_fog_takes_far_things() {
        let mut s = scene(vec![cube_at(-30.0, 8.0, Color::new(1.0, 0.0, 0.0, 1.0))]);
        s.environment.sky = Some(Sky {
            top: Color::new(0.0, 0.0, 1.0, 1.0),
            horizon: Color::new(1.0, 1.0, 1.0, 1.0),
            ground: Color::new(0.0, 0.0, 0.0, 1.0),
        });
        let img = render3d(&s, 32, 32, CLEAR).unwrap();
        let (top, low) = (img.pixel(16, 0).unwrap(), img.pixel(16, 31).unwrap());
        assert!(top[2] > top[0], "{top:?}");
        assert!(low[0] == low[2] && low[0] < top[2], "{low:?}");
        let clear = img.pixel(16, 16).unwrap();
        s.environment.fog = Some(Fog {
            color: Color::new(0.0, 1.0, 0.0, 1.0),
            density: 1.0,
        });
        let hidden = render3d(&s, 32, 32, CLEAR).unwrap().pixel(16, 16).unwrap();
        assert!(clear[0] > clear[1], "{clear:?}");
        assert_eq!(hidden, [0, 255, 0, 255]);
    }

    #[test]
    fn the_fog_of_a_flat_camera_is_counted_from_where_it_stands() {
        let mut s = scene(vec![cube_at(-30.0, 8.0, Color::new(1.0, 0.0, 0.0, 1.0))]);
        s.environment.fog = Some(Fog {
            color: Color::new(0.0, 1.0, 0.0, 1.0),
            density: 0.02,
        });
        let flat = |z: f32, drawn_back: f32| Camera3d {
            world: Mat4::from_translation(Vec3::new(0.0, 0.0, z)),
            tall: Some(8.0),
            drawn_back,
            ..Camera3d::default()
        };
        let mut middle = |camera: Camera3d| {
            s.camera = Some(camera);
            render3d(&s, 32, 32, CLEAR).unwrap().pixel(16, 16).unwrap()
        };
        let near = middle(flat(0.0, 0.0));
        let back = middle(flat(500.0, 500.0));
        assert!(near[0] > 60, "{near:?}");
        for (a, b) in near.into_iter().zip(back) {
            assert!(a.abs_diff(b) <= 1, "{near:?} {back:?}");
        }
    }

    #[test]
    fn a_panorama_shows_its_top_row_above_and_its_bottom_row_below() {
        let mut s = scene(Vec::new());
        s.environment.sky = Some(Sky {
            top: CLEAR,
            horizon: CLEAR,
            ground: CLEAR,
        });
        // Two rows: red above, green below.
        let bytes = [255, 0, 0, 255, 0, 255, 0, 255];
        s.panorama = Some(Arc::new(Texture::from_rgba8(1, 2, &bytes).unwrap()));
        let img = render3d(&s, 32, 32, CLEAR).unwrap();
        let (top, low) = (img.pixel(16, 0).unwrap(), img.pixel(16, 31).unwrap());
        assert!(top[0] > top[1] && low[1] > low[0], "{top:?} {low:?}");
    }

    #[test]
    fn exposure_dims_surfaces_and_a_background_replaces_the_clear_one() {
        let mut s = scene(vec![cube_at(-3.0, 1.0, Color::new(0.5, 0.5, 0.5, 1.0))]);
        let lit = render3d(&s, 16, 16, CLEAR).unwrap().pixel(8, 8).unwrap();
        s.environment = Environment {
            background: Some(Color::new(0.0, 1.0, 0.0, 1.0)),
            exposure: 0.25,
            tonemap: Tonemap::Linear,
            ..Environment::default()
        };
        let img = render3d(&s, 16, 16, CLEAR).unwrap();
        assert!(img.pixel(8, 8).unwrap()[0] < lit[0]);
        assert_eq!(img.pixel(0, 0), Some([0, 255, 0, 255]));
    }

    #[test]
    fn the_light_direction_matters() {
        let mut s = scene(vec![cube_at(-3.0, 1.0, Color::new(1.0, 1.0, 1.0, 1.0))]);
        let lit = render3d(&s, 16, 16, CLEAR).unwrap().pixel(8, 8).unwrap();
        // Shining from behind the cube leaves the visible face dark.
        s.lights[0].kind = LightKind::Directional { direction: Vec3::Z };
        let dark = render3d(&s, 16, 16, CLEAR).unwrap().pixel(8, 8).unwrap();
        assert!(lit[0] > 100);
        assert_eq!(dark, [0, 0, 0, 255]);
        // Ambient light alone lights it a little.
        s.ambient = Color::new(0.5, 0.5, 0.5, 1.0);
        let ambient = render3d(&s, 16, 16, CLEAR).unwrap().pixel(8, 8).unwrap();
        assert!(ambient[0] > 0 && ambient[0] < lit[0]);
    }

    #[test]
    fn metal_and_plastic_look_different() {
        let mut ball = Object {
            mesh: Arc::new(Mesh::sphere(1.0, 32, 16).unwrap()),
            world: Mat4::from_translation(Vec3::new(0.0, 0.0, -3.0)),
            material: Material {
                albedo: Color::new(0.9, 0.2, 0.2, 1.0),
                metallic: 0.0,
                roughness: 0.3,
                unlit: false,
                emission: Color::new(0.0, 0.0, 0.0, 1.0),
            },
            skin: Default::default(),
            source: None,
            facing: None,
            showing: crate::Showing::default(),
        };
        let plastic = render3d(&scene(vec![ball.clone()]), 32, 32, CLEAR).unwrap();
        ball.material.metallic = 1.0;
        let metal = render3d(&scene(vec![ball]), 32, 32, CLEAR).unwrap();
        assert_ne!(plastic.pixel(16, 16), metal.pixel(16, 16));
        // The sphere shows a round silhouette, not a square.
        assert_eq!(plastic.pixel(5, 5), Some([0, 0, 0, 255]));
    }

    #[test]
    fn back_faces_are_culled() {
        // A cube whose triangles were wound the wrong way draws nothing from outside.
        let mut mesh = Mesh::cuboid(Vec3::ONE).unwrap();
        let mut idx = mesh.indices().to_vec();
        for t in idx.as_chunks_mut::<3>().0 {
            t.swap(1, 2);
        }
        mesh = Mesh::new(mesh.positions().to_vec(), mesh.normals().to_vec(), idx).unwrap();
        let mut o = cube_at(-3.0, 1.0, Color::new(1.0, 1.0, 1.0, 1.0));
        o.mesh = Arc::new(mesh);
        let img = render3d(&scene(vec![o]), 16, 16, CLEAR).unwrap();
        // Only the faces that now face away from the camera's side are kept, which are hidden
        // behind nothing: the image shows the far faces (normals point away from the light).
        assert_eq!(img.pixel(8, 8), Some([0, 0, 0, 255]));
    }

    #[test]
    fn geometry_crossing_the_near_plane_is_clipped_not_dropped() {
        // A big floor under the camera stretches from far away to behind the eye.
        let floor = Object {
            mesh: Arc::new(Mesh::plane(40.0, 40.0).unwrap()),
            world: Mat4::from_translation(Vec3::new(0.0, -1.0, 0.0)),
            material: Material::default(),
            skin: Default::default(),
            source: None,
            facing: None,
            showing: crate::Showing::default(),
        };
        let mut s = scene(vec![floor]);
        s.lights[0].kind = LightKind::Directional {
            direction: -Vec3::Y,
        };
        let img = render3d(&s, 32, 32, CLEAR).unwrap();
        // The lower half sees the floor, the upper half sees the sky.
        assert!(img.pixel(16, 30).unwrap()[0] > 0);
        assert_eq!(img.pixel(16, 2), Some([0, 0, 0, 255]));
    }

    #[test]
    fn no_camera_means_background_only() {
        let mut s = scene(vec![cube_at(-3.0, 1.0, Color::new(1.0, 1.0, 1.0, 1.0))]);
        s.camera = None;
        let img = render3d(&s, 8, 8, Color::new(0.0, 0.0, 1.0, 1.0)).unwrap();
        assert_eq!(img.pixel(4, 4), Some([0, 0, 255, 255]));
    }

    #[test]
    fn hostile_input_does_not_panic() {
        assert!(render3d(&Scene3d::default(), 0, 4, CLEAR).is_err());
        let mut s = scene(vec![cube_at(
            -3.0,
            1.0,
            Color::new(f32::NAN, 1.0, 1.0, 1.0),
        )]);
        s.objects[0].material.roughness = f32::NAN;
        s.objects[0].material.metallic = f32::INFINITY;
        s.lights[0].energy = f32::NAN;
        s.ambient = Color::new(f32::NAN, 0.0, 0.0, 1.0);
        let _ = render3d(&s, 8, 8, CLEAR).unwrap();
        // Singular, infinite and NaN transforms and cameras.
        for world in [
            Mat4::from_scale(Vec3::ZERO),
            Mat4::from_translation(Vec3::new(f32::INFINITY, 0.0, 0.0)),
            Mat4::from_scale(Vec3::new(f32::NAN, 1.0, 1.0)),
        ] {
            let mut s = scene(vec![cube_at(-3.0, 1.0, Color::default())]);
            s.objects[0].world = world;
            let _ = render3d(&s, 8, 8, CLEAR).unwrap();
        }
        for (fov, near, far) in [
            (0.0, 0.1, 10.0),
            (f32::NAN, 0.1, 10.0),
            (1.0, 0.0, 10.0),
            (1.0, 5.0, 1.0),
            (4.0, 0.1, 10.0),
        ] {
            let mut s = scene(vec![cube_at(-3.0, 1.0, Color::default())]);
            s.camera = Some(Camera3d {
                fov_y: fov,
                near,
                far,
                ..Camera3d::default()
            });
            let img = render3d(&s, 8, 8, CLEAR).unwrap();
            assert_eq!(img.pixel(4, 4), Some([0, 0, 0, 255]));
        }
    }

    #[test]
    fn enormous_triangles_stay_inside_the_image() {
        let big = Object {
            mesh: Arc::new(Mesh::plane(1.0e30, 1.0e30).unwrap()),
            world: Mat4::from_translation(Vec3::new(0.0, -1.0, 0.0)),
            material: Material::default(),
            skin: Default::default(),
            source: None,
            facing: None,
            showing: crate::Showing::default(),
        };
        let mut s = scene(vec![big]);
        s.lights[0].kind = LightKind::Directional {
            direction: -Vec3::Y,
        };
        let img = render3d(&s, 16, 16, CLEAR).unwrap();
        assert_eq!((img.width(), img.height()), (16, 16));
    }

    /// A floor lit straight from above, a plate hanging over its middle, seen from above.
    fn shaded_floor(kind: LightKind, shadows: bool) -> Scene3d {
        let floor = Object {
            mesh: Arc::new(Mesh::cuboid(Vec3::new(8.0, 0.2, 8.0)).unwrap()),
            world: Mat4::from_translation(Vec3::new(0.0, -0.1, 0.0)),
            material: Material::default(),
            skin: Skin::default(),
            source: None,
            facing: None,
            showing: crate::Showing::default(),
        };
        let plate = Object {
            mesh: Arc::new(Mesh::cuboid(Vec3::new(1.0, 0.1, 1.0)).unwrap()),
            world: Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0)),
            ..floor.clone()
        };
        // Looking down at a slant, so the floor under the plate's side is in view.
        let pitch = -std::f32::consts::FRAC_PI_4;
        let (sin, cos) = pitch.sin_cos();
        let mut world = Mat4::from_translation(Vec3::new(0.0, 6.0, 6.0));
        world.cols[1] = [0.0, cos, sin, 0.0];
        world.cols[2] = [0.0, -sin, cos, 0.0];
        Scene3d {
            panorama: None,
            probes: Vec::new(),
            time: 0.0,
            objects: vec![floor, plate],
            decals: Vec::new(),
            clouds: Vec::new(),
            lights: vec![Light {
                kind,
                color: Color::new(1.0, 1.0, 1.0, 1.0),
                energy: if matches!(kind, LightKind::Directional { .. }) {
                    2.0
                } else {
                    12.0
                },
                shine: 1.0,
                darkness: 1.0,
                mist: 1.0,
                shadows,
                blur: 1.0,
                layers: crate::ALL_LAYERS,
                casters: crate::ALL_LAYERS,
                projector: None,
                far: None,
            }],
            camera: Some(Camera3d {
                world,
                ..Camera3d::default()
            }),
            ambient: Color::new(0.0, 0.0, 0.0, 1.0),
            environment: Environment::default(),
        }
    }

    fn brightness(img: &Image, scene: &Scene3d, at: Vec3) -> u8 {
        let camera = scene.camera.unwrap();
        let v = camera.world.inverse().unwrap().transform_point(at);
        let focal = 1.0 / (camera.fov_y / 2.0).tan();
        let (x, y) = (focal * v.x / -v.z, focal * v.y / -v.z);
        let px = ((x + 1.0) * 0.5 * img.width() as f32) as u32;
        let py = ((1.0 - y) * 0.5 * img.height() as f32) as u32;
        img.pixel(px, py).unwrap()[0]
    }

    fn kinds() -> [LightKind; 4] {
        let above = Vec3::new(0.0, 3.0, 0.0);
        let spot = |angle: f32| LightKind::Spot {
            position: above,
            direction: -Vec3::Y,
            range: 20.0,
            attenuation: 1.0,
            angle: angle.to_radians(),
            angle_attenuation: 1.0,
        };
        [
            LightKind::Directional {
                direction: -Vec3::Y,
            },
            LightKind::Point {
                position: above,
                range: 20.0,
                attenuation: 1.0,
            },
            spot(60.0),
            // Too wide for one view.
            spot(85.0),
        ]
    }

    #[test]
    fn every_light_leaves_a_shadow_only_where_something_is_in_the_way() {
        for kind in kinds() {
            let lit = shaded_floor(kind, false);
            let shaded = shaded_floor(kind, true);
            let open = render3d(&lit, 128, 128, CLEAR).unwrap();
            let cast = render3d(&shaded, 128, 128, CLEAR).unwrap();
            // Under the plate, where the camera can see past it.
            let under = Vec3::new(0.0, 0.0, 0.3);
            let beside = Vec3::new(1.8, 0.0, 0.0);
            assert!(brightness(&open, &lit, under) > 30, "{kind:?}");
            assert!(
                brightness(&cast, &shaded, under) < 5,
                "{kind:?}: {}",
                brightness(&cast, &shaded, under)
            );
            let (a, b) = (
                brightness(&open, &lit, beside),
                brightness(&cast, &shaded, beside),
            );
            assert!(a > 30 && a.abs_diff(b) <= 1, "{kind:?}: {a} {b}");
            // The plate's own top is not shadowed by itself.
            let top = Vec3::new(0.0, 1.05, 0.0);
            let (a, b) = (
                brightness(&open, &lit, top),
                brightness(&cast, &shaded, top),
            );
            assert!(a.abs_diff(b) <= 1, "{kind:?}: {a} {b}");
        }
    }

    #[test]
    fn lights_and_cameras_only_take_their_layers_into_account() {
        use crate::{Casts, Showing};
        let under = Vec3::new(0.0, 0.0, 0.3);
        let top = Vec3::new(0.0, 1.05, 0.0);
        for kind in kinds() {
            // The plate is on the second layer.
            let mut s = shaded_floor(kind, true);
            s.objects[1].showing.layers = 2;
            let look = |s: &Scene3d| {
                let image = render3d(s, 128, 128, CLEAR).unwrap();
                (brightness(&image, s, top), brightness(&image, s, under))
            };
            let (plate, floor) = look(&s);
            assert!(plate > 30 && floor < 5, "{kind:?}: {plate} {floor}");
            // A light for the first layer leaves it dark, though it still shades the floor.
            s.lights[0].layers = 1;
            assert_eq!(look(&s), (0, floor), "{kind:?}");
            // Shadows of the first layer only.
            s.lights[0].casters = 1;
            assert!(look(&s).1 > 30, "{kind:?}");
            s.lights[0].casters = 3;
            s.objects[1].showing.casts = Casts::Off;
            assert!(look(&s).1 > 30, "{kind:?}");
            // Whether a camera does not look at its layer or it is only a shadow, the shadow stays.
            s.lights[0].layers = 3;
            s.objects[1].showing.casts = Casts::Only;
            let only = render3d(&s, 128, 128, CLEAR).unwrap();
            s.objects[1].showing = Showing {
                layers: 2,
                casts: Casts::On,
            };
            s.camera.as_mut().unwrap().layers = 1;
            assert_eq!(only, render3d(&s, 128, 128, CLEAR).unwrap());
            assert!(brightness(&only, &s, under) < 5, "{kind:?}");
            // The plate hid this part of the floor, which its shadow now darkens.
            assert!(
                brightness(&only, &s, Vec3::new(0.0, 0.0, -0.3)) < 5,
                "{kind:?}"
            );
        }
    }

    #[test]
    fn a_bulb_fades_with_distance_and_a_spotlight_stays_in_its_cone() {
        let [_, point, _, _] = kinds();
        let s = shaded_floor(point, false);
        let img = render3d(&s, 128, 128, CLEAR).unwrap();
        let near = brightness(&img, &s, Vec3::new(1.0, 0.0, 0.0));
        let far = brightness(&img, &s, Vec3::new(3.0, 0.0, 0.0));
        assert!(near > far && far > 0, "{near} {far}");
        let narrow = LightKind::Spot {
            position: Vec3::new(0.0, 3.0, 0.0),
            direction: -Vec3::Y,
            range: 20.0,
            attenuation: 1.0,
            angle: 20f32.to_radians(),
            angle_attenuation: 1.0,
        };
        let s = shaded_floor(narrow, false);
        let img = render3d(&s, 128, 128, CLEAR).unwrap();
        assert!(brightness(&img, &s, Vec3::new(0.0, 0.0, 0.3)) > 10);
        assert_eq!(brightness(&img, &s, Vec3::new(2.5, 0.0, 0.0)), 0);
    }

    /// A square light `size` across, 3 above the floor's middle, that shines down.
    fn ceiling(size: f32) -> LightKind {
        LightKind::Area {
            position: Vec3::new(0.0, 3.0, 0.0),
            right: Vec3::X * (size * 0.5),
            up: -Vec3::Z * (size * 0.5),
            range: 20.0,
            attenuation: 1.0,
        }
    }

    #[test]
    fn a_wide_light_leaves_a_wide_edge_on_its_shadow_and_a_small_one_a_sharp_one() {
        // Places along the floor in half shadow, from the plate's middle out.
        let half = |size: f32| {
            let mut s = shaded_floor(ceiling(size), true);
            s.lights[0].energy = 12.0 / (size * size);
            let shaded = render3d(&s, 256, 256, CLEAR).unwrap();
            s.lights[0].shadows = false;
            let open = render3d(&s, 256, 256, CLEAR).unwrap();
            let part = |x: f32| {
                let at = Vec3::new(x, 0.0, 0.6);
                f32::from(brightness(&shaded, &s, at)) / f32::from(brightness(&open, &s, at))
            };
            // Well outside it there is no shadow at all.
            assert!(part(2.6) > 0.98, "{size}: {}", part(2.6));
            (0..52)
                .filter(|&i| (0.15..0.85).contains(&part(i as f32 * 0.05)))
                .count()
        };
        let (sharp, soft) = (half(0.05), half(1.5));
        assert!(sharp <= 3 && soft >= 9, "{sharp} {soft}");
    }

    #[test]
    fn a_rectangle_shines_only_ahead_and_shows_in_what_is_polished() {
        let mut s = shaded_floor(ceiling(1.0), false);
        s.objects.truncate(1);
        s.lights[0].energy = 0.8;
        let at = Vec3::new(0.0, 0.0, -1.0);
        let dull = render3d(&s, 128, 128, CLEAR).unwrap();
        let far = brightness(&dull, &s, Vec3::new(3.5, 0.0, 0.0));
        assert!(brightness(&dull, &s, Vec3::ZERO) > far && far > 0);
        // A mirror shows it as bright as it is, where the eye's way bounces to it.
        s.objects[0].material = Material {
            metallic: 1.0,
            roughness: 0.1,
            albedo: Color::new(1.0, 1.0, 1.0, 1.0),
            ..Material::default()
        };
        let polished = render3d(&s, 128, 128, CLEAR).unwrap();
        let seen = (0..40)
            .map(|i| brightness(&polished, &s, at + Vec3::Z * (i as f32 * 0.08)))
            .max()
            .unwrap();
        assert!((175..=206).contains(&seen), "{seen}");
        // Turned to the ceiling it lights nothing below.
        if let LightKind::Area { up, .. } = &mut s.lights[0].kind {
            *up = -*up;
        }
        let away = render3d(&s, 128, 128, CLEAR).unwrap();
        assert_eq!(brightness(&away, &s, Vec3::ZERO), 0);
        // Sizes and places that make no sense draw nothing and break nothing.
        for (right, up) in [
            (Vec3::ZERO, Vec3::Z),
            (Vec3::X, Vec3::X),
            (Vec3::X * f32::NAN, Vec3::Z),
        ] {
            s.lights[0].shadows = true;
            if let LightKind::Area {
                right: r, up: u, ..
            } = &mut s.lights[0].kind
            {
                (*r, *u) = (right, up);
            }
            assert!(rig(&s, 1.0).lights.is_empty());
            render3d(&s, 16, 16, CLEAR).unwrap();
        }
    }

    #[test]
    fn hostile_lights_and_too_many_shadows_are_no_trouble() {
        let mut s = shaded_floor(
            LightKind::Point {
                position: Vec3::new(f32::NAN, 1.0, 0.0),
                range: f32::INFINITY,
                attenuation: f32::NAN,
            },
            true,
        );
        assert!(rig(&s, 1.0).lights.is_empty());
        render3d(&s, 16, 16, CLEAR).unwrap();
        let [_, point, _, _] = kinds();
        let bulb = shaded_floor(point, true).lights.remove(0);
        s.lights = vec![bulb.clone(); 6];
        let ready = rig(&s, 1.0);
        // Five bulbs take thirty views; the sixth shines without a shadow.
        assert_eq!(ready.views.len(), 30);
        assert_eq!(ready.lights.len(), 6);
        assert_eq!(ready.lights[5].view, None);
        s.lights = vec![bulb; 500];
        assert_eq!(rig(&s, 1.0).lights.len(), MAX_LIGHTS);
        // Shadows with nothing to cast them on.
        s.objects.clear();
        s.lights = vec![Light {
            shadows: true,
            ..sun_from_front()
        }];
        assert!(rig(&s, 1.0).views.is_empty());
        render3d(&s, 16, 16, CLEAR).unwrap();
    }

    /// The plate on its floor, with the end of the world 300 units away.
    /// The colour of the floor's middle and of a place to each side of it.
    fn left_and_right(scene: &Scene3d) -> [[u8; 4]; 2] {
        let image = render3d(scene, 60, 60, Color::new(0.0, 0.0, 0.0, 1.0)).unwrap();
        [(20, 30), (40, 30)].map(|(x, y)| image.pixel(x, y).unwrap())
    }

    #[test]
    fn a_light_can_take_light_away_and_leave_a_faint_shadow() {
        let sun = LightKind::Directional {
            direction: -Vec3::Y,
        };
        let lit = |f: &dyn Fn(&mut Scene3d)| {
            let mut s = shaded_floor(sun, true);
            f(&mut s);
            let image = render3d(&s, 60, 60, Color::new(0.0, 0.0, 0.0, 1.0)).unwrap();
            // Under the plate's near side, and well away from it.
            [Vec3::new(0.0, 0.0, 0.4), Vec3::new(2.0, 0.0, 1.0)]
                .map(|at| brightness(&image, &s, at))
        };
        let [dark, open] = lit(&|_| ());
        let [faint, same] = lit(&|s| s.lights[0].darkness = 0.5);
        assert_eq!(same, open);
        assert!(
            faint > dark + 20 && faint + 20 < open,
            "{dark} {faint} {open}"
        );
        let [_, less] = lit(&|s| {
            let taker = Light {
                energy: -1.0,
                shadows: false,
                ..s.lights[0].clone()
            };
            s.lights.push(taker);
        });
        assert!(less > 0 && less + 20 < open, "{less} {open}");
        // Alone it leaves black, never anything odd.
        assert_eq!(lit(&|s| s.lights[0].energy = -1.0), [0, 0]);
        // A light without highlights is never brighter than one with many.
        let [_, dull] = lit(&|s| s.lights[0].shine = 0.0);
        let [_, bright] = lit(&|s| s.lights[0].shine = 16.0);
        assert!(dull <= open && open < bright, "{dull} {open} {bright}");
    }

    #[test]
    fn a_light_throws_its_picture_and_turns_it_with_it() {
        let mut s = shaded_floor(
            LightKind::Spot {
                position: Vec3::new(0.0, 4.0, 0.0),
                direction: -Vec3::Y,
                range: 20.0,
                attenuation: 0.0,
                angle: 0.7,
                angle_attenuation: 1.0,
            },
            false,
        );
        s.objects.truncate(1);
        s.camera = Some(Camera3d {
            world: Mat4::from_translation(Vec3::new(0.0, 6.0, 0.0))
                * Mat4::from_quat(
                    orbe_math::Quat::from_axis_angle(Vec3::X, -std::f32::consts::FRAC_PI_2)
                        .unwrap(),
                ),
            ..Camera3d::default()
        });
        let picture = Texture::from_rgba8(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
        let slide = Arc::new(crate::Slide::new(&picture));
        let mut turned = |right: Vec3, up: Vec3| {
            s.lights[0].projector = Some(crate::Projector {
                slide: Arc::clone(&slide),
                right,
                up,
            });
            left_and_right(&s)
        };
        let [left, right] = turned(Vec3::X, -Vec3::Z);
        assert!(left[0] > left[2] + 60, "{left:?}");
        assert!(right[2] > right[0] + 60, "{right:?}");
        let [left, right] = turned(-Vec3::X, Vec3::Z);
        assert!(
            left[2] > left[0] + 60 && right[0] > right[2] + 60,
            "{left:?} {right:?}"
        );
    }

    fn wide_floor(blur: f32) -> Scene3d {
        let mut s = shaded_floor(kinds()[0], true);
        let far = Object {
            world: Mat4::from_translation(Vec3::new(0.0, 0.0, -300.0)),
            ..s.objects[1].clone()
        };
        s.objects.push(far);
        s.lights[0].blur = blur;
        s
    }

    #[test]
    fn a_sun_over_a_large_scene_keeps_the_near_shadows_sharp() {
        let s = wide_floor(1.0);
        let ready = rig(&s, 1.0);
        let sun = ready.lights[0];
        assert!(sun.cascades > 1 && sun.cascades == ready.views.len());
        let widths: Vec<f32> = ready.views.iter().map(crate::light::flat_texel).collect();
        assert!(widths.windows(2).all(|w| w[0] < w[1]), "{widths:?}");
        // The shadow ends where the plate does, to a tenth of a unit.
        let img = render3d(&s, 256, 256, CLEAR).unwrap();
        assert!(brightness(&img, &s, Vec3::new(0.35, 0.0, 0.3)) < 10);
        assert!(brightness(&img, &s, Vec3::new(0.62, 0.0, 0.3)) > 30);
        // A small scene has nothing to gain from more views.
        let near = shaded_floor(kinds()[0], true);
        assert!(rig(&near, 1.0).views.len() <= 2);
    }

    #[test]
    fn the_views_of_a_sun_move_by_whole_texels_with_the_camera() {
        let mut s = wide_floor(1.0);
        let first = rig(&s, 1.0).views[0];
        s.camera.as_mut().unwrap().world.cols[3][0] += 0.0137;
        let moved = rig(&s, 1.0).views[0];
        assert_eq!(first.cols[0], moved.cols[0]);
        for (a, b) in first.cols[3].iter().zip(moved.cols[3]).take(2) {
            let texels = (a - b) * crate::SHADOW_SIZE as f32 / 2.0;
            assert!((texels - texels.round()).abs() < 0.02, "{texels}");
        }
    }

    #[test]
    fn blur_widens_the_edge_of_a_shadow_and_hostile_values_do_no_harm() {
        let edge = |blur: f32| {
            let mut s = shaded_floor(kinds()[2], true);
            s.lights[0].blur = blur;
            s.camera.as_mut().unwrap().fov_y = 0.4;
            let img = render3d(&s, 256, 256, CLEAR).unwrap();
            let lit = |i: i32| brightness(&img, &s, Vec3::new(i as f32 * 0.005, 0.0, 0.0));
            let full = lit(200);
            assert!(full > 30);
            (100..200)
                .filter(|&i| (10..full - 20).contains(&lit(i)))
                .count()
        };
        assert!(edge(4.0) > edge(0.0), "{} {}", edge(4.0), edge(0.0));
        for blur in [f32::NAN, f32::INFINITY, -3.0] {
            edge(blur);
        }
    }

    #[test]
    fn contact_shadows_darken_where_things_meet_and_nowhere_else() {
        let mut s = shaded_floor(kinds()[0], false);
        s.lights.clear();
        s.ambient = Color::new(0.5, 0.5, 0.5, 1.0);
        // Standing on the floor.
        s.objects[1].world = Mat4::IDENTITY;
        s.objects[1].mesh = Arc::new(Mesh::cuboid(Vec3::new(1.0, 1.5, 1.0)).unwrap());
        let plain = render3d(&s, 128, 128, CLEAR).unwrap();
        s.environment.contact = Some(crate::ContactShadow {
            radius: 0.6,
            strength: 2.0,
        });
        let dark = render3d(&s, 128, 128, CLEAR).unwrap();
        let (corner, away) = (Vec3::new(0.0, 0.0, 0.6), Vec3::new(1.6, 0.0, 1.4));
        let drop =
            |at| i32::from(brightness(&plain, &s, at)) - i32::from(brightness(&dark, &s, at));
        assert!(drop(corner) > 20, "{}", drop(corner));
        assert!(drop(away).abs() <= 2, "{}", drop(away));
        s.environment.contact = Some(crate::ContactShadow {
            radius: f32::NAN,
            strength: f32::NAN,
        });
        render3d(&s, 16, 16, CLEAR).unwrap();
    }

    #[test]
    fn metal_shows_the_sky_and_a_dull_thing_is_lit_by_it() {
        let mut s = scene(vec![cube_at(-3.0, 1.5, Color::new(1.0, 1.0, 1.0, 1.0))]);
        s.lights.clear();
        s.ambient = Color::new(0.0, 0.0, 0.0, 1.0);
        let middle = |s: &Scene3d| render3d(s, 33, 33, CLEAR).unwrap().pixel(16, 16).unwrap();
        assert_eq!(middle(&s)[..3], [0, 0, 0]);
        let red = Color::new(0.8, 0.0, 0.0, 1.0);
        s.environment.sky = Some(Sky {
            top: red,
            horizon: red,
            ground: red,
        });
        let dull = middle(&s);
        assert!(dull[0] > 200 && dull[1] < 5, "{dull:?}");
        s.objects[0].material.metallic = 1.0;
        s.objects[0].material.roughness = 0.1;
        // The share is of the soft light only: metal still shows the sky.
        s.environment.sky_light = 0.0;
        let metal = middle(&s);
        assert!(metal[0] > 200 && metal[1] < 5, "{metal:?}");
        s.objects[0].material.metallic = 0.0;
        assert!(middle(&s)[0] < 80);
    }

    #[test]
    fn a_glowing_surface_shows_without_light() {
        let material = Material {
            albedo: Color::new(0.0, 0.0, 0.0, 1.0),
            emission: Color::new(0.5, 0.25, 0.0, 1.0),
            ..Material::default()
        };
        let rig = Rig::default();
        let black = Color::new(0.0, 0.0, 0.0, 1.0);
        let maps = Maps::new(
            &Scene3d::default(),
            &Moves::of(&Scene3d::default(), |_| true),
            &rig,
        );
        let lighting = Lighting {
            rig,
            maps,
            around: Surroundings::new(black, 1.0, 1.0, None, None),
            contact: None,
            mirror: None,
            bare: false,
            exposure: 1.0,
            tonemap: Tonemap::Linear,
            behind: None,
            beyond: None,
            haze: None,
        };
        let eye = Vec3::new(0.0, 0.0, 2.0);
        let [r, g, b] = shade(
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, 1.0),
            eye,
            (&material, 1),
            &lighting,
            1.0,
            (0, 0),
        );
        assert!((r - 0.5).abs() < 1e-6 && (g - 0.25).abs() < 1e-6 && b == 0.0);
    }
}

#[cfg(test)]
mod map_tests {
    use super::*;

    #[test]
    fn a_normal_map_tilts_towards_the_side_its_texel_says() {
        // The picture runs along +x, and its "up" is +y.
        let frame = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        let facing = Vec3::new(0.0, 0.0, 1.0);
        let right = bend(facing, frame, [1.0, 0.5, 0.75, 1.0], 1.0);
        assert!(right.x > 0.5 && right.y.abs() < 0.01 && right.z > 0.0);
        let up = bend(facing, frame, [0.5, 1.0, 0.75, 1.0], 1.0);
        assert!(up.y > 0.5 && up.x.abs() < 0.01);
        let flat = bend(facing, frame, [0.5, 0.5, 1.0, 1.0], 1.0);
        assert!((flat - facing).length() < 0.01);
        // No strength, or a frame of no size, leaves the surface as it was.
        assert!((bend(facing, frame, [1.0, 0.5, 1.0, 1.0], 0.0) - facing).length() < 0.01);
        assert_eq!(
            bend(facing, (Vec3::ZERO, Vec3::ZERO), [1.0; 4], 1.0),
            facing
        );
    }
}
