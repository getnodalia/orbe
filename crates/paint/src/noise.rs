// SPDX-License-Identifier: MIT
//! Noise that comes out the same on the processor and on the graphics card: its chance comes from
//! whole numbers. Each function has its double in [`WGSL`].

/// Past this a place has no fraction left.
const FAR: f32 = 8_388_608.0;

/// Three numbers by chance, always the same for the same place.
fn hash(cell: [i32; 3]) -> [u32; 3] {
    let [mut x, mut y, mut z] = cell.map(|c| {
        (c as u32)
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223)
    });
    for turn in 0..2 {
        x = x.wrapping_add(y.wrapping_mul(z));
        y = y.wrapping_add(z.wrapping_mul(x));
        z = z.wrapping_add(x.wrapping_mul(y));
        if turn == 0 {
            [x, y, z] = [x, y, z].map(|v| v ^ (v >> 16));
        }
    }
    [x, y, z]
}

/// The same, from 0 up to 1.
fn chance(cell: [i32; 3]) -> [f32; 3] {
    hash(cell).map(|v| (v >> 8) as f32 / 16_777_216.0)
}

/// A place cut in its cell and where in it.
fn cut(p: [f32; 3]) -> ([i32; 3], [f32; 3]) {
    let p = p.map(|v| v.clamp(-FAR, FAR));
    (p.map(|v| v.floor() as i32), p.map(|v| v - v.floor()))
}

pub(crate) fn random(p: [f32; 3]) -> f32 {
    chance(cut(p).0)[0]
}

pub(crate) fn noise(p: [f32; 3]) -> f32 {
    let (cell, [x, y, z]) = cut(p);
    let [cx, cy, cz] = cell;
    let corner = |i: i32, j: i32, k: i32| {
        let [a, b, c] = chance([cx + i, cy + j, cz + k]).map(|v| v * 2.0 - 1.0);
        a * (x - i as f32) + b * (y - j as f32) + c * (z - k as f32)
    };
    let ease = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let (u, v, w) = (ease(x), ease(y), ease(z));
    let row = |j, k| mix(corner(0, j, k), corner(1, j, k), u);
    let near = mix(row(0, 0), row(1, 0), v);
    let far = mix(row(0, 1), row(1, 1), v);
    (mix(near, far, w) * 0.8 + 0.5).clamp(0.0, 1.0)
}

pub(crate) fn clouds(p: [f32; 3]) -> f32 {
    let mut p = p;
    let (mut sum, mut part) = (0.5, 0.75);
    for _ in 0..4 {
        sum += (noise(p) - 0.5) * part;
        let [x, y, z] = p;
        p = [x * 2.02 + 17.3, y * 2.02 + 5.1, z * 2.02 + 9.7];
        part *= 0.5;
    }
    sum.clamp(0.0, 1.0)
}

pub(crate) fn cells(p: [f32; 3], flat: bool) -> f32 {
    let ([cx, cy, cz], [x, y, z]) = cut(p);
    let mut best = 9.0f32;
    let deep = if flat { 0..=0 } else { -1..=1 };
    for k in deep {
        for j in -1..=1 {
            for i in -1..=1 {
                let [a, b, c] = chance([cx + i, cy + j, cz + k]);
                let (dx, dy) = (i as f32 + a - x, j as f32 + b - y);
                let dz = if flat { 0.0 } else { k as f32 + c - z };
                best = best.min(dx * dx + dy * dy + dz * dz);
            }
        }
    }
    best.sqrt().min(1.0)
}

pub(crate) const WGSL: &str = "
fn coat_chance(cell: vec3<i32>) -> vec3<f32> {
    var v = vec3<u32>(cell) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v = v ^ (v >> vec3<u32>(16u));
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return vec3<f32>(v >> vec3<u32>(8u)) / 16777216.0;
}
fn coat_far(p: vec3<f32>) -> vec3<f32> {
    return clamp(p, vec3<f32>(-8388608.0), vec3<f32>(8388608.0));
}
fn coat_random(p: vec3<f32>) -> f32 {
    return coat_chance(vec3<i32>(floor(coat_far(p)))).x;
}
fn coat_corner(cell: vec3<i32>, f: vec3<f32>, at: vec3<i32>) -> f32 {
    return dot(coat_chance(cell + at) * 2.0 - 1.0, f - vec3<f32>(at));
}
fn coat_noise(place: vec3<f32>) -> f32 {
    let p = coat_far(place);
    let c = vec3<i32>(floor(p));
    let f = p - floor(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let near = mix(
        mix(coat_corner(c, f, vec3<i32>(0, 0, 0)), coat_corner(c, f, vec3<i32>(1, 0, 0)), u.x),
        mix(coat_corner(c, f, vec3<i32>(0, 1, 0)), coat_corner(c, f, vec3<i32>(1, 1, 0)), u.x),
        u.y);
    let far = mix(
        mix(coat_corner(c, f, vec3<i32>(0, 0, 1)), coat_corner(c, f, vec3<i32>(1, 0, 1)), u.x),
        mix(coat_corner(c, f, vec3<i32>(0, 1, 1)), coat_corner(c, f, vec3<i32>(1, 1, 1)), u.x),
        u.y);
    return clamp(mix(near, far, u.z) * 0.8 + 0.5, 0.0, 1.0);
}
fn coat_clouds(place: vec3<f32>) -> f32 {
    var p = place;
    var sum = 0.5;
    var part = 0.75;
    for (var i = 0; i < 4; i++) {
        sum += (coat_noise(p) - 0.5) * part;
        p = p * 2.02 + vec3<f32>(17.3, 5.1, 9.7);
        part *= 0.5;
    }
    return clamp(sum, 0.0, 1.0);
}
fn coat_cells(place: vec3<f32>, flat_: bool) -> f32 {
    let p = coat_far(place);
    let c = vec3<i32>(floor(p));
    let f = p - floor(p);
    let deep = select(1, 0, flat_);
    var best = 9.0;
    for (var k = -deep; k <= deep; k++) {
        for (var j = -1; j <= 1; j++) {
            for (var i = -1; i <= 1; i++) {
                let at = vec3<i32>(i, j, k);
                var d = vec3<f32>(at) + coat_chance(c + at) - f;
                d.z = select(d.z, 0.0, flat_);
                best = min(best, dot(d, d));
            }
        }
    }
    return min(sqrt(best), 1.0);
}
";
