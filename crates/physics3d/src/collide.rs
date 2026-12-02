// SPDX-License-Identifier: MIT
//! Narrow-phase collision tests.

use orbe_math::Vec3;

/// The contact between two shapes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Manifold {
    /// Unit normal from the first shape to the second.
    pub normal: Vec3,
    /// World position of the contact.
    pub point: Vec3,
    /// How deep the shapes overlap; positive.
    pub depth: f32,
}

impl Manifold {
    /// The same contact seen from the other shape.
    pub(crate) fn flipped(self) -> Manifold {
        Manifold {
            normal: -self.normal,
            ..self
        }
    }
}

fn component(v: Vec3, axis: usize) -> f32 {
    match axis {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

fn axis_vector(axis: usize, sign: f32) -> Vec3 {
    match axis {
        0 => Vec3::new(sign, 0.0, 0.0),
        1 => Vec3::new(0.0, sign, 0.0),
        _ => Vec3::new(0.0, 0.0, sign),
    }
}

/// Sphere against sphere.
pub(crate) fn sphere_sphere(pa: Vec3, ra: f32, pb: Vec3, rb: f32) -> Option<Manifold> {
    let d = pb - pa;
    let r = ra + rb;
    let dist2 = d.length_squared();
    if dist2.is_nan() || dist2 >= r * r {
        return None;
    }
    let dist = dist2.sqrt();
    let normal = if dist > 1e-6 { d / dist } else { Vec3::Y };
    Some(Manifold {
        normal,
        point: pa + normal * (ra - (r - dist) * 0.5),
        depth: r - dist,
    })
}

/// Sphere against an axis-aligned box; the normal points from the sphere to the box.
pub(crate) fn sphere_box(pc: Vec3, radius: f32, pb: Vec3, half: Vec3) -> Option<Manifold> {
    let lo = pb - half;
    let hi = pb + half;
    let q = Vec3::new(
        pc.x.clamp(lo.x, hi.x),
        pc.y.clamp(lo.y, hi.y),
        pc.z.clamp(lo.z, hi.z),
    );
    let d = q - pc;
    let dist2 = d.length_squared();
    if dist2.is_nan() {
        return None;
    }
    if dist2 > 1e-12 {
        if dist2 >= radius * radius {
            return None;
        }
        let dist = dist2.sqrt();
        return Some(Manifold {
            normal: d / dist,
            point: q,
            depth: radius - dist,
        });
    }
    // The centre is inside the box: leave through the nearest face.
    let rel = pc - pb;
    let mut best = (0usize, 1.0f32, f32::INFINITY);
    for axis in 0..3 {
        let (c, h) = (component(rel, axis), component(half, axis));
        for sign in [1.0f32, -1.0] {
            let gap = h - c * sign;
            if gap < best.2 {
                best = (axis, sign, gap);
            }
        }
    }
    let (axis, sign, gap) = best;
    Some(Manifold {
        // The sphere leaves along +sign, so the box lies the other way.
        normal: axis_vector(axis, -sign),
        point: pc,
        depth: radius + gap,
    })
}

/// Axis-aligned box against axis-aligned box.
pub(crate) fn box_box(pa: Vec3, ha: Vec3, pb: Vec3, hb: Vec3) -> Option<Manifold> {
    let d = pb - pa;
    let mut best = (0usize, f32::INFINITY);
    for axis in 0..3 {
        let overlap = component(ha, axis) + component(hb, axis) - component(d, axis).abs();
        if overlap.is_nan() || overlap <= 0.0 {
            return None;
        }
        if overlap < best.1 {
            best = (axis, overlap);
        }
    }
    let (axis, depth) = best;
    let sign = if component(d, axis) < 0.0 { -1.0 } else { 1.0 };
    let lo = Vec3::new(
        (pa.x - ha.x).max(pb.x - hb.x),
        (pa.y - ha.y).max(pb.y - hb.y),
        (pa.z - ha.z).max(pb.z - hb.z),
    );
    let hi = Vec3::new(
        (pa.x + ha.x).min(pb.x + hb.x),
        (pa.y + ha.y).min(pb.y + hb.y),
        (pa.z + ha.z).min(pb.z + hb.z),
    );
    Some(Manifold {
        normal: axis_vector(axis, sign),
        point: (lo + hi) * 0.5,
        depth,
    })
}

/// Distance along the ray to the sphere's surface, or `None` on a miss.
pub(crate) fn ray_sphere(origin: Vec3, dir: Vec3, centre: Vec3, radius: f32) -> Option<f32> {
    let m = origin - centre;
    let b = m.dot(dir);
    let c = m.dot(m) - radius * radius;
    if c > 0.0 && b > 0.0 {
        return None;
    }
    let disc = b * b - c;
    if disc < 0.0 || disc.is_nan() {
        return None;
    }
    let t = -b - disc.sqrt();
    Some(t.max(0.0))
}

/// Distance along the ray to the box (slab test) and the face normal there.
pub(crate) fn ray_box(origin: Vec3, dir: Vec3, centre: Vec3, half: Vec3) -> Option<(f32, Vec3)> {
    let mut t_min = 0.0f32;
    let mut t_max = f32::INFINITY;
    let mut normal = Vec3::ZERO;
    for axis in 0..3 {
        let (o, d) = (component(origin - centre, axis), component(dir, axis));
        let h = component(half, axis);
        if d.abs() < 1e-9 {
            if o.abs() > h {
                return None;
            }
            continue;
        }
        let (mut t1, mut t2) = ((-h - o) / d, (h - o) / d);
        let mut sign = -1.0;
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
            sign = 1.0;
        }
        if t1 > t_min {
            t_min = t1;
            normal = axis_vector(axis, sign);
        }
        t_max = t_max.min(t2);
        if t_min > t_max {
            return None;
        }
    }
    t_min.is_finite().then_some((t_min, normal))
}
