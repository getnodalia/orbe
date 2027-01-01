// SPDX-License-Identifier: MIT
//! Shadows on the processor: depth maps seen from the lights, and how much of a light they let
//! through to a point.

use crate::area::{spread, FIRST_TAPS, SEARCH_TAPS, SHADOW_TAPS, WIDEST_SHADOW};
use crate::coat::{is_out_of, Moves, Point, Sight, Under};
use crate::light::{flat_texel, Rig, RigLight, SHADOW_SIZE};
use crate::model::Blend;
use crate::raster::normal_matrix;
use crate::scene::{Object, Scene3d};
use orbe_math::{Mat4, Vec3};
use orbe_render::Filter;

/// A corner in a light's clip space.
#[derive(Clone, Copy)]
struct Clip {
    p: [f32; 4],
    uv: [f32; 2],
    /// Where it is in the mesh, in the world before its paint moves it, and which way it faces.
    own: [Vec3; 3],
}

impl Clip {
    fn lerp(self, o: Clip, t: f32) -> Clip {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        let mut p = self.p;
        for (a, b) in p.iter_mut().zip(o.p) {
            *a = mix(*a, b);
        }
        let ([a, b, c], [d, e, f]) = (self.own, o.own);
        Clip {
            p,
            own: [a.lerp(d, t), b.lerp(e, t), c.lerp(f, t)],
            uv: [mix(self.uv[0], o.uv[0]), mix(self.uv[1], o.uv[1])],
        }
    }
}

pub(crate) fn clip_space(m: &Mat4, v: Vec3) -> [f32; 4] {
    let [a, b, c, d] = m.cols;
    let mut out = [0.0; 4];
    for (((o, a), b), (c, d)) in out.iter_mut().zip(a).zip(b).zip(c.into_iter().zip(d)) {
        *o = a * v.x + b * v.y + c * v.z + d;
    }
    out
}

/// The nearest depth of a scene in each texel of one view.
pub(crate) struct DepthMap {
    pub(crate) width: usize,
    pub(crate) height: usize,
    depth: Vec<f32>,
}

impl DepthMap {
    /// Draws what of the scene `view` sees and `wanted` picks, the back of one-sided surfaces only
    /// with `backs`.
    pub(crate) fn new(
        (scene, moves): (&Scene3d, &Moves),
        view: &Mat4,
        (width, height): (usize, usize),
        backs: bool,
        wanted: impl Fn(&Object) -> bool,
    ) -> DepthMap {
        let mut map = DepthMap {
            width,
            height,
            depth: vec![1.0; width * height],
        };
        for (i, object) in scene.objects.iter().enumerate() {
            if wanted(object) && !is_out_of(view, object) {
                draw((object, moves.at(i)), (view, scene.time), backs, &mut map);
            }
        }
        map
    }

    /// The depth of the texel that holds a place, counted in texels from the top left.
    pub(crate) fn at(&self, x: f32, y: f32) -> Option<f32> {
        if !(x >= 0.0 && x < self.width as f32 && y >= 0.0 && y < self.height as f32) {
            return None;
        }
        self.depth
            .get(y as usize * self.width + x as usize)
            .copied()
    }
}

/// The depth maps of a rig's views.
pub(crate) struct Maps {
    maps: Vec<DepthMap>,
}

/// Cuts a polygon to what lies beyond the view's near plane (`z >= 0`).
fn clip_near(poly: &[Clip]) -> Vec<Clip> {
    let mut out = Vec::with_capacity(poly.len() + 1);
    let Some(mut prev) = poly.last().copied() else {
        return out;
    };
    for &cur in poly {
        let (dp, dc) = (prev.p[2], cur.p[2]);
        if (dp >= 0.0) != (dc >= 0.0) {
            out.push(prev.lerp(cur, dp / (dp - dc)));
        }
        if dc >= 0.0 {
            out.push(cur);
        }
        prev = cur;
    }
    out
}

fn edge(a: (f32, f32), b: (f32, f32), p: (f32, f32)) -> f32 {
    (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
}

/// Writes the nearest depth of one triangle, seen from behind too with `backs`.
fn fill(tri: [Clip; 3], map: &mut DepthMap, object: &Object, time: f32, backs: bool) {
    let (width, height) = (map.width as f32, map.height as f32);
    let at = |c: &Clip| {
        let w = c.p[3];
        (
            (c.p[0] / w * 0.5 + 0.5) * width,
            (0.5 - c.p[1] / w * 0.5) * height,
        )
    };
    if tri.iter().any(|c| c.p[3].is_nan() || c.p[3] <= 0.0) {
        return;
    }
    let [a, b, c] = tri;
    let (pa, pb, pc) = (at(&a), at(&b), at(&c));
    let area = edge(pa, pb, pc);
    let hidden = area > 0.0 && !backs && !object.skin.double_sided;
    if !area.is_finite() || area.abs() <= 1e-9 || hidden {
        return;
    }
    let min_x = pa.0.min(pb.0).min(pc.0).floor().max(0.0) as usize;
    let max_x = (pa.0.max(pb.0).max(pc.0).ceil().max(0.0) as usize).min(map.width);
    let min_y = pa.1.min(pb.1).min(pc.1).floor().max(0.0) as usize;
    let max_y = (pa.1.max(pb.1).max(pc.1).ceil().max(0.0) as usize).min(map.height);
    let skin = &object.skin;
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
            let depth = l0 * a.p[2] / a.p[3] + l1 * b.p[2] / b.p[3] + l2 * c.p[2] / c.p[3];
            let Some(stored) = map.depth.get_mut(y * map.width + x) else {
                continue;
            };
            if !(depth >= 0.0 && depth < *stored) {
                continue;
            }
            // Holes cut out of a picture let the light through.
            if let Some(cutoff) = skin.shadow_cutoff() {
                let mut alpha = object.material.albedo.a;
                let (w0, w1, w2) = (l0 / a.p[3], l1 / b.p[3], l2 / c.p[3]);
                let sum = w0 + w1 + w2;
                let uv = |i: usize| {
                    let pick = |c: &Clip| c.uv.get(i).copied().unwrap_or(0.0);
                    (pick(&a) * w0 + pick(&b) * w1 + pick(&c) * w2) / sum
                };
                if let Some(texture) = &skin.texture {
                    let wrap = |v: f32| v - v.floor();
                    alpha *= texture.sample(wrap(uv(0)), wrap(uv(1)), Filter::Linear)[3];
                }
                if let Some(coat) = &skin.coat {
                    let own = |pick: fn(&Clip) -> Vec3| {
                        (pick(&a) * w0 + pick(&b) * w1 + pick(&c) * w2) * (1.0 / sum)
                    };
                    let normal = own(|c| c.own[2]);
                    let point = Point {
                        uv: [uv(0), uv(1)],
                        place: own(|c| c.own[0]),
                        still: own(|c| c.own[1]),
                        normal,
                        view: normal.normalized().unwrap_or(Vec3::Y),
                        away: 0.0,
                    };
                    let origin = object.world.transform_point(Vec3::ZERO);
                    let under = Under {
                        texture: skin.texture.as_deref(),
                        color: object.material.albedo,
                        sight: Sight::default(),
                    };
                    alpha = under.alpha(coat, &point, origin, time, alpha);
                }
                if alpha < cutoff {
                    continue;
                }
            }
            *stored = depth;
        }
    }
}

fn draw(
    (object, moved): (&Object, Option<&[(Vec3, Vec3)]>),
    (view, time): (&Mat4, f32),
    backs: bool,
    map: &mut DepthMap,
) {
    // An object too flat to be drawn casts nothing either.
    let Some(normals) = normal_matrix(&object.world) else {
        return;
    };
    let mesh = &object.mesh;
    let corner = |i: u32| -> Option<Clip> {
        let p = *mesh.positions().get(i as usize)?;
        let still = object.world.transform_point(p);
        let own = moved.and_then(|all| all.get(i as usize));
        let n = *mesh.normals().get(i as usize)?;
        let (world, normal) = own
            .copied()
            .unwrap_or_else(|| (still, normals.transform_vector(n)));
        Some(Clip {
            p: clip_space(view, world),
            own: [p, still, normal],
            uv: mesh.uvs().get(i as usize).copied().unwrap_or([0.0, 0.0]),
        })
    };
    for t in mesh.indices().as_chunks::<3>().0 {
        let (Some(&i0), Some(&i1), Some(&i2)) = (t.first(), t.get(1), t.get(2)) else {
            continue;
        };
        let (Some(c0), Some(c1), Some(c2)) = (corner(i0), corner(i1), corner(i2)) else {
            continue;
        };
        let poly = clip_near(&[c0, c1, c2]);
        let Some(&first) = poly.first() else { continue };
        for pair in poly.get(1..).unwrap_or(&[]).windows(2) {
            if let (Some(&p), Some(&q)) = (pair.first(), pair.get(1)) {
                fill([first, p, q], map, object, time, backs);
            }
        }
    }
}

/// Which of the six views of a box around a light looks along `d`.
fn side_of(d: Vec3) -> usize {
    let (x, y, z) = (d.x.abs(), d.y.abs(), d.z.abs());
    if x >= y && x >= z {
        usize::from(d.x < 0.0)
    } else if y >= z {
        2 + usize::from(d.y < 0.0)
    } else {
        4 + usize::from(d.z < 0.0)
    }
}

impl Maps {
    pub(crate) fn new(scene: &Scene3d, moves: &Moves, rig: &Rig) -> Maps {
        let size = (SHADOW_SIZE as usize, SHADOW_SIZE as usize);
        let mut maps: Vec<Option<DepthMap>> = rig.views.iter().map(|_| None).collect();
        let views = rig.views.iter().zip(&rig.casters);
        let jobs = maps.iter_mut().zip(views).collect();
        orbe_render::share(jobs, |(map, (view, &casters))| {
            *map = Some(DepthMap::new((scene, moves), view, size, true, |o| {
                o.skin.blend != Blend::Add && o.showing.shades(casters)
            }));
        });
        let maps = maps.into_iter().flatten().collect();
        Maps { maps }
    }

    /// How much of `light` arrives at `position` on a surface facing `normal`, from 0 in full
    /// shadow to 1. `towards` and `distance` are what [`RigLight::reach`] gave.
    pub(crate) fn visible(
        &self,
        rig: &Rig,
        light: &RigLight,
        position: Vec3,
        normal: Vec3,
        towards: Vec3,
        distance: f32,
    ) -> f32 {
        let Some(first) = light.view else { return 1.0 };
        if light.kind == 3 {
            return self.visible_area(rig, light, position, normal, towards, distance);
        }
        // Step off the surface by about a texel, so it does not shade itself.
        let blur = light.blur as f32;
        let off = |texel: f32| position + normal * (texel * (blur + 0.5)) + towards * texel;
        let mut p = off(light.texel * distance);
        let side = if light.cube {
            side_of(p - light.vector)
        } else {
            // The first of a sun's views that holds the point with room for the smoothing.
            let room = 1.0 - 2.0 * (blur + 2.0) / SHADOW_SIZE as f32;
            let mut pick = 0;
            for i in 0..light.cascades {
                let Some(view) = rig.views.get(first + i) else {
                    break;
                };
                pick = i;
                p = off(flat_texel(view));
                let c = clip_space(view, p);
                if c[0].abs() <= room && c[1].abs() <= room {
                    break;
                }
            }
            pick
        };
        let (Some(view), Some(map)) = (rig.views.get(first + side), self.maps.get(first + side))
        else {
            return 1.0;
        };
        let c = clip_space(view, p);
        if c[3].is_nan() || c[3] <= 0.0 {
            return 1.0;
        }
        let (x, y, depth) = (c[0] / c[3], c[1] / c[3], c[2] / c[3]);
        if !(0.0..=1.0).contains(&depth) {
            return 1.0;
        }
        let size = SHADOW_SIZE as f32;
        let s = (x * 0.5 + 0.5) * size - 0.5;
        let t = (0.5 - y * 0.5) * size - 0.5;
        if !(s >= -blur && s <= size - 1.0 + blur && t >= -blur && t <= size - 1.0 + blur) {
            return 1.0;
        }
        let (bs, bt) = (s.floor(), t.floor());
        let (fs, ft) = (s - bs, t - bt);
        // A square of smoothed comparisons, `blur` to each side, which is one texel more across
        // with these weights.
        let across = 2 * i64::from(light.blur) + 2;
        let weight = |i: i64, f: f32| match i {
            0 => 1.0 - f,
            i if i == across - 1 => f,
            _ => 1.0,
        };
        let start = |b: f32| b as i64 - i64::from(light.blur);
        let last = SHADOW_SIZE as i64 - 1;
        let mut lit = 0.0;
        for j in 0..across {
            let row = (start(bt) + j).clamp(0, last) as usize;
            for i in 0..across {
                let col = (start(bs) + i).clamp(0, last) as usize;
                if map
                    .depth
                    .get(row * SHADOW_SIZE as usize + col)
                    .is_none_or(|&stored| depth <= stored)
                {
                    lit += weight(i, fs) * weight(j, ft);
                }
            }
        }
        lit / ((across - 1) * (across - 1)) as f32
    }

    /// How far what a rectangle's middle sees towards `p` is, in distances to `p`; `None` where
    /// nothing is nearer than `p`.
    pub(crate) fn in_the_way(&self, rig: &Rig, light: &RigLight, p: Vec3) -> Option<f32> {
        let layer = light.view? + side_of(p - light.vector);
        let (view, map) = (rig.views.get(layer)?, self.maps.get(layer)?);
        let c = clip_space(view, p);
        if c[3].is_nan() || c[3] <= 0.0 {
            return None;
        }
        let (x, y, depth) = (c[0] / c[3], c[1] / c[3], c[2] / c[3]);
        if !(0.0..=1.0).contains(&depth) {
            return None;
        }
        let size = SHADOW_SIZE as f32;
        let texel = |v: f32| ((v * 0.5 + 0.5) * size).floor().clamp(0.0, size - 1.0) as usize;
        let stored = *map.depth.get(texel(-y) * SHADOW_SIZE as usize + texel(x))?;
        // Depths back to distances: depth = scale - scale * near / distance.
        let (near, scale) = light.near_and_scale();
        (depth > stored).then(|| near * scale / (scale - stored) / c[3])
    }

    /// [`Maps::visible`] for a rectangle: the farther a surface is from what shades it, the wider
    /// the edge of the shadow, as each part of the light sees a little more or less behind it.
    fn visible_area(
        &self,
        rig: &Rig,
        light: &RigLight,
        position: Vec3,
        normal: Vec3,
        towards: Vec3,
        distance: f32,
    ) -> f32 {
        let texel = light.texel * distance;
        let p = position + normal * (texel * 1.5) + towards * texel;
        let (right, up) = light.sides();
        let height = normal.dot(p - light.vector);
        // Where the middle of the light sees the surface when the point is moved aside by a part
        // of the light, `wide` times its width.
        let moved = |i: usize, wide: f32| {
            let (x, y) = spread(i);
            let least = texel * light.blur as f32;
            let aside =
                |side: Vec3, by: f32| side * (by * wide.max(least / side.length().max(1e-6)));
            let to = p + aside(right, x) + aside(up, y) - light.vector;
            let along = height / normal.dot(to);
            let keeps = along > 0.0 && along < 4.0 && height < 0.0;
            light.vector + to * if keeps { along } else { 1.0 }
        };
        let (mut found, mut sum) = (0.0, 0.0);
        for i in 0..SEARCH_TAPS {
            if let Some(near) = self.in_the_way(rig, light, moved(i, WIDEST_SHADOW)) {
                found += 1.0;
                sum += near;
            }
        }
        if found < 1.0 {
            return 1.0;
        }
        let near = (sum / found).clamp(1e-3, 1.0);
        let wide = ((1.0 - near) / near).min(WIDEST_SHADOW);
        let seen = |i: &usize| self.in_the_way(rig, light, moved(*i, wide)).is_none();
        // Where the first few agree the rest would too: only the edge of a shadow needs them all.
        let first = (0..FIRST_TAPS).filter(seen).count();
        if first == 0 || first == FIRST_TAPS {
            return first as f32 / FIRST_TAPS as f32;
        }
        let lit = first + (FIRST_TAPS..SHADOW_TAPS).filter(seen).count();
        lit as f32 / SHADOW_TAPS as f32
    }
}
