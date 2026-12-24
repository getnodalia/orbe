// SPDX-License-Identifier: MIT
//! Shadows on the processor: depth maps seen from the lights, and how much of a light they let
//! through to a point.

use crate::light::{Rig, RigLight, SHADOW_SIZE};
use crate::scene::{Object, Scene3d};
use orbe_math::{Mat4, Vec3};
use orbe_render::Filter;

/// A corner in a light's clip space.
#[derive(Clone, Copy)]
struct Clip {
    p: [f32; 4],
    uv: [f32; 2],
}

impl Clip {
    fn lerp(self, o: Clip, t: f32) -> Clip {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        let mut p = self.p;
        for (a, b) in p.iter_mut().zip(o.p) {
            *a = mix(*a, b);
        }
        Clip {
            p,
            uv: [mix(self.uv[0], o.uv[0]), mix(self.uv[1], o.uv[1])],
        }
    }
}

fn clip_space(m: &Mat4, v: Vec3) -> [f32; 4] {
    let [a, b, c, d] = m.cols;
    let mut out = [0.0; 4];
    for (((o, a), b), (c, d)) in out.iter_mut().zip(a).zip(b).zip(c.into_iter().zip(d)) {
        *o = a * v.x + b * v.y + c * v.z + d;
    }
    out
}

/// The depth maps of a rig's views.
pub(crate) struct Maps {
    maps: Vec<Vec<f32>>,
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

/// Writes the nearest depth of one triangle. Both faces cast.
fn fill(tri: [Clip; 3], map: &mut [f32], object: &Object) {
    let size = SHADOW_SIZE as f32;
    let at = |c: &Clip| {
        let w = c.p[3];
        (
            (c.p[0] / w * 0.5 + 0.5) * size,
            (0.5 - c.p[1] / w * 0.5) * size,
        )
    };
    if tri.iter().any(|c| c.p[3].is_nan() || c.p[3] <= 0.0) {
        return;
    }
    let [a, b, c] = tri;
    let (pa, pb, pc) = (at(&a), at(&b), at(&c));
    let area = edge(pa, pb, pc);
    if !area.is_finite() || area.abs() <= 1e-9 {
        return;
    }
    let min_x = pa.0.min(pb.0).min(pc.0).floor().max(0.0) as usize;
    let max_x = (pa.0.max(pb.0).max(pc.0).ceil().max(0.0) as usize).min(SHADOW_SIZE as usize);
    let min_y = pa.1.min(pb.1).min(pc.1).floor().max(0.0) as usize;
    let max_y = (pa.1.max(pb.1).max(pc.1).ceil().max(0.0) as usize).min(SHADOW_SIZE as usize);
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
            let Some(stored) = map.get_mut(y * SHADOW_SIZE as usize + x) else {
                continue;
            };
            if !(depth >= 0.0 && depth < *stored) {
                continue;
            }
            // Holes cut out of a picture let the light through.
            if let Some(cutoff) = skin.cutoff {
                let mut alpha = object.material.albedo.a;
                if let Some(texture) = &skin.texture {
                    let (w0, w1, w2) = (l0 / a.p[3], l1 / b.p[3], l2 / c.p[3]);
                    let sum = w0 + w1 + w2;
                    let uv = |i: usize| {
                        let pick = |c: &Clip| c.uv.get(i).copied().unwrap_or(0.0);
                        (pick(&a) * w0 + pick(&b) * w1 + pick(&c) * w2) / sum
                    };
                    let wrap = |v: f32| v - v.floor();
                    alpha *= texture.sample(wrap(uv(0)), wrap(uv(1)), Filter::Linear)[3];
                }
                if alpha < cutoff {
                    continue;
                }
            }
            *stored = depth;
        }
    }
}

fn draw(object: &Object, view: &Mat4, map: &mut [f32]) {
    // An object too flat to be drawn casts nothing either.
    let mut linear = object.world;
    linear.cols[3] = [0.0, 0.0, 0.0, 1.0];
    if linear.inverse().is_none() {
        return;
    }
    let mesh = &object.mesh;
    let corner = |i: u32| -> Option<Clip> {
        let p = *mesh.positions().get(i as usize)?;
        Some(Clip {
            p: clip_space(view, object.world.transform_point(p)),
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
                fill([first, p, q], map, object);
            }
        }
    }
}

impl Maps {
    pub(crate) fn new(scene: &Scene3d, rig: &Rig) -> Maps {
        let maps = rig
            .views
            .iter()
            .map(|view| {
                let mut map = vec![1.0; (SHADOW_SIZE * SHADOW_SIZE) as usize];
                for object in &scene.objects {
                    draw(object, view, &mut map);
                }
                map
            })
            .collect();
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
        // Step off the surface by about a texel, so it does not shade itself.
        let texel = light.texel[0] + light.texel[1] * distance;
        let p = position + normal * (texel * 1.5) + towards * texel;
        let side = if light.cube {
            let d = p - light.vector;
            let (x, y, z) = (d.x.abs(), d.y.abs(), d.z.abs());
            if x >= y && x >= z {
                usize::from(d.x < 0.0)
            } else if y >= z {
                2 + usize::from(d.y < 0.0)
            } else {
                4 + usize::from(d.z < 0.0)
            }
        } else {
            0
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
        if !(s >= -1.0 && s <= size && t >= -1.0 && t <= size) {
            return 1.0;
        }
        let (bs, bt) = (s.floor(), t.floor());
        let (fs, ft) = (s - bs, t - bt);
        // Nine smoothed comparisons, which is sixteen texels with these weights.
        let weights = |f: f32| [1.0 - f, 1.0, 1.0, f];
        let last = SHADOW_SIZE as i64 - 1;
        let mut lit = 0.0;
        for (j, wy) in weights(ft).into_iter().enumerate() {
            let row = (bt as i64 + j as i64 - 1).clamp(0, last) as usize;
            for (i, wx) in weights(fs).into_iter().enumerate() {
                let col = (bs as i64 + i as i64 - 1).clamp(0, last) as usize;
                if map
                    .get(row * SHADOW_SIZE as usize + col)
                    .is_none_or(|&stored| depth <= stored)
                {
                    lit += wx * wy;
                }
            }
        }
        lit / 9.0
    }
}
