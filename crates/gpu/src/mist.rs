// SPDX-License-Identifier: MIT
//! Fog with a body on the graphics card: what `orbe_render3d`'s `mist` does on the processor.
//!
//! It is only in the shaders of a picture that has such fog, which are made when the first of
//! them is drawn. The lines of the scene's shader that begin with `//~` are only there in them.

use crate::three::{pipeline, Layouts, Part, OBJECT_SHADER, SHADER};
use crate::COLOR_FORMAT;
use orbe_render3d::{Rig, MAX_CLOUDS};

/// Floats the fog takes in the frame's uniform.
pub(crate) const MIST_FLOATS: usize = 12 + MAX_CLOUDS * CLOUD_FLOATS;
const CLOUD_FLOATS: usize = 28;

const MIST_SHADER: &str = r#"
// Where the dot being drawn is.
var<private> mist_at: vec2<f32> = vec2<f32>(0.0, 0.0);

// What the air is at a place: its density, and what it throws and gives off for each of it.
struct Air {
    density: f32,
    tint: vec3<f32>,
    glow: vec3<f32>,
};

fn cloud_shape(i: i32) -> u32 { return u32(frame.clouds[i].glow.w) & 7u; }

// How much of a cloud's density there is at `p`.
fn cloud_part(i: i32, p: vec3<f32>) -> f32 {
    let at = vec4<f32>(p, 1.0);
    let q = vec3<f32>(dot(frame.clouds[i].x, at), dot(frame.clouds[i].y, at), dot(frame.clouds[i].z, at));
    let ratio = frame.clouds[i].more.xyz;
    let shape = cloud_shape(i);
    let wide = min(ratio.x, ratio.z);
    let flat_way = length(q.xz);
    let high = ratio.y * (1.0 - abs(q.y));
    var deep = 1.0;
    if (shape == 0u) {
        deep = 1.0 - length(q);
    } else if (shape == 1u) {
        deep = min(high, wide * ((1.0 - q.y) * 0.5 - flat_way));
    } else if (shape == 2u) {
        deep = min(high, wide * (1.0 - flat_way));
    } else if (shape == 3u) {
        deep = min(high, min(ratio.x * (1.0 - abs(q.x)), ratio.z * (1.0 - abs(q.z))));
    }
    if (!(deep > 0.0)) { return 0.0; }
    let fade = f32(u32(frame.clouds[i].glow.w) >> 3u) * 0.001;
    let edge = select(1.0, pow(min(deep, 1.0), fade), fade > 0.0);
    return edge * clamp(exp2(-frame.clouds[i].more.w * (p.y - frame.clouds[i].base.x)), 0.0, 1.0);
}

fn air_at(p: vec3<f32>) -> Air {
    var density = frame.mist.w;
    var there = density;
    var tint = frame.mist.rgb * density;
    var glow = frame.mist_glow.rgb * density;
    for (var i = 0; i < i32(frame.mist_more.y); i = i + 1) {
        let own = frame.clouds[i].tint.w * cloud_part(i, p);
        density = density + own;
        if (own > 0.0) {
            there = there + own;
            tint = tint + frame.clouds[i].tint.rgb * own;
            glow = glow + frame.clouds[i].glow.rgb * own;
        }
    }
    let all = max(there, 1e-9);
    return Air(density, tint / all, glow / all);
}

// What the lights throw towards the eye from `p`, seen along the unit vector `way`.
fn mist_lit(p: vec3<f32>, way: vec3<f32>) -> vec3<f32> {
    let lean = frame.mist_glow.w;
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < u32(frame.count.x); i = i + 1u) {
        let much = mist_of(i);
        if (!(much > 0.0)) { continue; }
        let kind = kind_of(i);
        var l = frame.lights[i].vector.xyz;
        var part = 1.0;
        var distance = 0.0;
        if (kind > 0u) {
            let offset = l - p;
            distance = length(offset);
            if (!(distance > 1e-6)) { continue; }
            l = offset / distance;
        }
        if (kind == 3u) {
            part = area_part(i, p);
            if (!(part > 0.0)) { continue; }
            part = part * area_irradiance(i, p, l);
        } else if (kind > 0u) {
            let near = distance * frame.lights[i].radiance.w;
            let window = max(1.0 - near * near * near * near, 0.0);
            part = window * window * pow(max(distance, 1e-4), -frame.lights[i].fade.x);
            if (kind == 2u) {
                let edge = frame.lights[i].axis.w;
                let cosine = max(dot(-l, frame.lights[i].axis.xyz), edge);
                let rim = max((1.0 - cosine) / (1.0 - edge), 1e-4);
                part = part * max(1.0 - pow(rim, frame.lights[i].fade.y), 0.0);
            }
        }
        if (!(part > 0.0)) { continue; }
        var open = 1.0;
        if (kind < 3u) {
            open = visible_by(i, p, vec3<f32>(0.0), l, distance, 0.0);
        } else if (frame.lights[i].fade.z >= 0.0) {
            open = select(0.0, 1.0, in_the_way(depths_of(i), p - frame.lights[i].vector.xyz) > 1.5);
        }
        let bent = max(1.0 + lean * lean - 2.0 * lean * dot(l, way), 1e-4);
        let spread = (1.0 - lean * lean) / (4.0 * PI * bent * sqrt(bent));
        var sent = frame.lights[i].radiance.rgb * (part * left_of(i, open) * spread * much);
        let slide = slide_of(i);
        if (slide >= 0) { sent = sent * thrown(slide, -l); }
        sum = sum + sent;
    }
    return sum;
}

// A way through the air, and what the eye has gathered on it.
var<private> ray_from: vec3<f32>;
var<private> ray_way: vec3<f32>;
var<private> ray_off: f32;
var<private> ray_soft: vec3<f32>;
var<private> ray_light: vec3<f32>;
var<private> ray_left: f32;

fn mist_go(a: f32, b: f32, steps: i32, near: bool) {
    if (!(b > a)) { return; }
    let long = length(ray_way);
    let way = ray_way / max(long, 1e-9);
    var last = a;
    for (var k = 1; k <= steps; k = k + 1) {
        if (ray_left < 0.002) { break; }
        let u = f32(k) / f32(steps);
        let next = a + (b - a) * select(u, u * u, near);
        let p = ray_from + ray_way * (last + (next - last) * ray_off);
        let air = air_at(p);
        if (air.density > 0.0) {
            let gone = 1.0 - exp(-air.density * (next - last) * long);
            let sent = air.tint * (mist_lit(p, way) + ray_soft) + air.glow;
            ray_light = ray_light + sent * (ray_left * gone);
            ray_left = ray_left * (1.0 - gone);
        }
        last = next;
    }
}

// The light of the fog between two places of a way, and how much it hides.
fn mist_along(start: f32, end: f32, steps: i32) -> vec4<f32> {
    ray_light = vec3<f32>(0.0);
    ray_left = 1.0;
    ray_soft = vec3<f32>(0.0);
    if (!(end > start)) { return vec4<f32>(0.0); }
    if (frame.mist_more.z > 0.0) {
        for (var side = 0; side < 2; side = side + 1) {
            var soft = frame.ambient.rgb;
            let n = vec3<f32>(0.0, 1.0 - 2.0 * f32(side), 0.0);
            if (frame.ambient.w > 0.5 && frame.eye.w > 0.0) {
                soft = mix(soft, sky_table(SKY_LEVELS, n), frame.eye.w);
            }
            ray_soft = ray_soft + soft * (0.5 * frame.mist_more.z);
        }
    }
    // Where the clouds are, which takes finer steps than the air.
    var first = end;
    var last = start;
    for (var i = 0; i < i32(frame.mist_more.y); i = i + 1) {
        var near = start;
        var far = end;
        if (cloud_shape(i) < 4u) {
            let c = frame.clouds[i];
            let begin = vec4<f32>(ray_from, 1.0);
            let p = vec3<f32>(dot(c.x, begin), dot(c.y, begin), dot(c.z, begin));
            var d = vec3<f32>(dot(c.x.xyz, ray_way), dot(c.y.xyz, ray_way), dot(c.z.xyz, ray_way));
            d = select(d, vec3<f32>(1e-9), abs(d) < vec3<f32>(1e-9));
            let t = (vec3<f32>(-1.0) - p) / d;
            let u = (vec3<f32>(1.0) - p) / d;
            let low = min(t, u);
            let high = max(t, u);
            near = max(near, max(low.x, max(low.y, low.z)));
            far = min(far, min(high.x, min(high.y, high.z)));
        }
        if (near < far) {
            first = min(first, near);
            last = max(last, far);
        }
    }
    let air = frame.mist.w > 0.0;
    if (first < last) {
        if (air) {
            mist_go(start, first, steps / 4, true);
            mist_go(first, last, steps / 2, false);
            mist_go(last, end, steps / 4, false);
        } else {
            mist_go(first, last, steps, false);
        }
    } else if (air) {
        mist_go(start, end, steps, true);
    }
    return vec4<f32>(max(ray_light, vec3<f32>(0.0)), 1.0 - ray_left);
}

// A number from 0 to 1 for each place of a square of four, all of them different.
fn mist_offset(at: vec2<f32>) -> f32 {
    let p = vec2<i32>(at) & vec2<i32>(3, 3);
    return f32(scattered(p.x, p.y)) / 64.0 + 1.0 / 32.0;
}

fn mist_shown(light: vec3<f32>) -> vec3<f32> {
    return clamp(tonemap(clamp(light * frame.count.y, vec3<f32>(0.0), vec3<f32>(1e4))), vec3<f32>(0.0), vec3<f32>(1.0));
}

// The fog between the eye and a see-through surface.
fn mist_before(position: vec3<f32>) -> vec4<f32> {
    ray_from = eye_of(position);
    ray_way = position - ray_from;
    ray_off = mist_offset(mist_at);
    let long = max(length(ray_way), 1e-6);
    let start = drawn_back();
    let found = mist_along(start / long, min((start + frame.mist_more.x) / long, 1.0), 16);
    return vec4<f32>(mist_shown(found.rgb), found.a);
}

// How far what the picture shows at a dot is, no farther than there is fog.
fn mist_away(at: vec2<f32>) -> f32 {
    let most = drawn_back() + frame.mist_more.x;
    let size = vec2<f32>(textureDimensions(seen));
    let depth = depth_seen(clamp(at, vec2<f32>(0.0), size - 1.0));
    if (depth >= 1.0) { return most; }
    return min(away_of(depth), most);
}

@fragment
fn fs_mist(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let at = clip.xy * frame.mist_more.w;
    let size = vec2<f32>(textureDimensions(seen));
    let on = vec2<f32>(at.x / size.x * 2.0 - 1.0, 1.0 - at.y / size.y * 2.0);
    if (is_flat()) {
        ray_from = frame.eye.xyz + normalize(frame.right.xyz) * (on.x / frame.projection.x)
            + normalize(frame.up.xyz) * (on.y / frame.projection.y);
        ray_way = normalize(frame.forward.xyz);
    } else {
        ray_from = frame.eye.xyz;
        ray_way = frame.right.xyz * on.x + frame.up.xyz * on.y + frame.forward.xyz;
    }
    ray_off = mist_offset(clip.xy);
    return mist_along(drawn_back(), mist_away(at), 32);
}

var<private> mist_sum: vec4<f32>;
var<private> mist_all: f32;
fn mist_add(p: vec2<i32>, away: f32, weight: f32) {
    let q = clamp(p, vec2<i32>(0, 0), vec2<i32>(textureDimensions(behind_map)) - vec2<i32>(1, 1));
    let there = mist_away((vec2<f32>(q) + 0.5) * frame.mist_more.w);
    let w = weight / (0.02 + abs(there - away) / max(min(there, away), 1e-3));
    mist_sum = mist_sum + textureLoad(behind_map, q, 0) * w;
    mist_all = mist_all + w;
}

// Evens out the steps over a square of four.
@fragment
fn fs_even(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(clip.xy);
    let away = mist_away(clip.xy * frame.mist_more.w);
    mist_sum = vec4<f32>(0.0);
    mist_all = 0.0;
    for (var y = -2; y <= 2; y = y + 1) {
        for (var x = -2; x <= 2; x = x + 1) {
            let w = select(1.0, 0.5, abs(x) == 2) * select(1.0, 0.5, abs(y) == 2);
            mist_add(p + vec2<i32>(x, y), away, w);
        }
    }
    return mist_sum / max(mist_all, 1e-9);
}

// Lays the small picture of the fog on the large one.
@fragment
fn fs_misted(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let away = mist_away(clip.xy);
    let g = clip.xy / frame.mist_more.w - 0.5;
    let base = floor(g);
    let f = g - base;
    let p = vec2<i32>(base);
    mist_sum = vec4<f32>(0.0);
    mist_all = 0.0;
    mist_add(p, away, (1.0 - f.x) * (1.0 - f.y) + 1e-4);
    mist_add(p + vec2<i32>(1, 0), away, f.x * (1.0 - f.y) + 1e-4);
    mist_add(p + vec2<i32>(0, 1), away, (1.0 - f.x) * f.y + 1e-4);
    mist_add(p + vec2<i32>(1, 1), away, f.x * f.y + 1e-4);
    let found = mist_sum / max(mist_all, 1e-9);
    return vec4<f32>(mist_shown(found.rgb), found.a);
}
"#;

/// The scene's shader `source` for a picture with fog in it.
pub(crate) fn misty(source: &str) -> String {
    [&source.replace("//~", ""), MIST_SHADER].concat()
}

/// What draws the fog.
pub(crate) struct MistPipelines {
    /// The fog, small.
    pub(crate) small: wgpu::RenderPipeline,
    /// The same without its steps.
    pub(crate) even: wgpu::RenderPipeline,
    /// The fog laid on the picture.
    pub(crate) laid: wgpu::RenderPipeline,
    /// What is see-through, behind the fog before it.
    pub(crate) mix: wgpu::RenderPipeline,
    /// What adds its light, behind the fog before it.
    pub(crate) add: wgpu::RenderPipeline,
}

impl MistPipelines {
    pub(crate) fn new(device: &wgpu::Device, layouts: &Layouts) -> MistPipelines {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("orbe 3d mist"),
            source: wgpu::ShaderSource::Wgsl(misty(&[OBJECT_SHADER, SHADER].concat()).into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("orbe 3d mist"),
            bind_group_layouts: &[Some(&layouts.frame)],
            immediate_size: 0,
        });
        let drawing = |entry_point, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("orbe 3d mist"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_sky"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry_point),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: COLOR_FORMAT,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let over = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        let small = drawing("fs_mist", None);
        let even = drawing("fs_even", None);
        let laid = drawing("fs_misted", Some(over));
        let [mix, add] = [Part::MixInFog, Part::AddInFog]
            .map(|part| pipeline(device, layouts, &module, part, false));
        MistPipelines {
            small,
            even,
            laid,
            mix,
            add,
        }
    }
}

/// What the frame's uniform says of the fog, whose small picture has a dot for each `coarse` of
/// the large one.
pub(crate) fn mist_floats(rig: &Rig, coarse: u32) -> Vec<f32> {
    let mut out = Vec::with_capacity(MIST_FLOATS);
    if let Some(mist) = &rig.mist {
        let ([r, g, b], [x, y, z]) = (mist.color, mist.glow);
        let count = rig.clouds.len().min(MAX_CLOUDS) as f32;
        out.extend([r, g, b, mist.density, x, y, z, mist.lean]);
        out.extend([mist.reach, count, mist.soft, coarse as f32]);
        for cloud in rig.clouds.iter().take(MAX_CLOUDS) {
            let [x, y, z, w] = cloud.to_box.cols;
            for i in 0..3 {
                out.extend([&x, &y, &z, &w].map(|col| col.get(i).copied().unwrap_or(0.0)));
            }
            let ([r, g, b], [x, y, z]) = (cloud.color, cloud.glow);
            // Both fit a number of 24 bits.
            let kind = cloud.shape as f32 + 8.0 * (cloud.fade * 1000.0).round();
            out.extend([r, g, b, cloud.density, x, y, z, kind]);
            let ratio = cloud.ratio;
            out.extend([ratio.x, ratio.y, ratio.z, cloud.falloff]);
            out.extend([cloud.base, 0.0, 0.0, 0.0]);
        }
    }
    out.resize(MIST_FLOATS, 0.0);
    out
}

/// Every shader here, for the tests.
#[cfg(test)]
pub(crate) fn shaders() -> Vec<String> {
    let mut all = vec![[OBJECT_SHADER, SHADER].concat()];
    all.extend(crate::coat::scenes());
    all.iter().map(|source| misty(source)).collect()
}
