// SPDX-License-Identifier: MIT
//! Paints on the card: the shaders of the 3D pass with what a paint does written into them, and
//! what each painted surface is told.
//!
//! The lines of the shaders that begin with `//+` are only there in the painted ones.

use crate::mist::misty;
use crate::three::{pipeline, Layouts, Part, OBJECT_SHADER, SHADER, SHADOW_SHADER};
use orbe_paint::{Output, Paint, GROUP, MAX_PARAMS};
use orbe_render3d::{Coat, Mesh, COAT_STEP};
use std::sync::Arc;

/// How a paint moves the corners of a mesh, as `orbe_render3d`'s `moved`.
const PUT: &str = r#"
struct Put {
    still: vec3<f32>,
    world: vec3<f32>,
    normal: vec3<f32>,
};

// What the surface is without the paint, wherever it is asked: its colour, and whether a picture
// is dyed with it.
var<private> coat_under: vec4<f32> = vec4<f32>(1.0, 1.0, 1.0, 1.0);
var<private> coat_pictured: bool = false;
// Whether it is shown as it is, without light on it.
var<private> coat_unlit: bool = false;

fn coat_lay(color: vec4<f32>, flags: u32) {
    coat_under = color;
    coat_pictured = (flags & 1u) != 0u;
    coat_unlit = (flags & 4u) != 0u;
    if (coat_pictured) { coat_pixel = 1.0 / vec2<f32>(textureDimensions(picture)); }
}

fn coat_own(uv: vec2<f32>) -> vec4<f32> {
    if (coat_pictured) { return coat_under * sample(picture, uv); }
    return coat_under;
}

fn coat_step(v: VertexIn, still: vec3<f32>, facing: vec3<f32>, way: vec3<f32>) -> vec3<f32> {
    let off = vec3<f32>(dot(v.normal_x.xyz, way), dot(v.normal_y.xyz, way), dot(v.normal_z.xyz, way));
    let uv = v.uv + vec2<f32>(dot(v.along_u, off), dot(v.along_v, off));
    return coat_move(CoatIn(uv, v.position + off, still + way, v.model_w.xyz, facing, facing,
        vec3<f32>(1.0), 1.0, 0.0, 1.0, vec3<f32>(0.0), 0.0));
}

fn put(v: VertexIn) -> Put {
    let still = placed(v).xyz;
    let n = v.normal;
    let normal = (v.normal_x * n.x + v.normal_y * n.y + v.normal_z * n.z).xyz;
    if (!COAT_MOVES) { return Put(still, still, normal); }
    var facing = vec3<f32>(0.0, 1.0, 0.0);
    if (dot(normal, normal) > 0.0) { facing = normalize(normal); }
    let right = normalize(cross(facing, select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(facing.y) < 0.9)));
    let up = cross(right, facing);
    let here = coat_step(v, still, facing, vec3<f32>(0.0));
    let a = right * COAT_STEP + coat_step(v, still, facing, right * COAT_STEP) - here;
    let b = up * COAT_STEP + coat_step(v, still, facing, up * COAT_STEP) - here;
    let turned = cross(b, a);
    let size = length(turned);
    return Put(still, still + here, select(facing, turned / max(size, 1e-20), size > 1e-20));
}

fn coat_unit(n: vec3<f32>) -> vec3<f32> {
    return select(vec3<f32>(0.0, 1.0, 0.0), n / max(length(n), 1e-20), length(n) > 1e-20);
}
"#;

/// The shaders of the scene and of the shadows for a paint.
pub(crate) fn sources(paint: &Paint) -> [String; 2] {
    let settings = format!(
        "\nconst COAT_MOVES: bool = {};\nconst COAT_STEP: f32 = {COAT_STEP:?};\n",
        paint.sets(Output::Move)
    );
    let own = &paint.wgsl();
    [SHADER, SHADOW_SHADER].map(|shader| {
        [OBJECT_SHADER, GROUP, &settings, own, PUT, shader]
            .concat()
            .replace(
                "const PAINTED: bool = false;",
                "const PAINTED: bool = true;",
            )
            .replace("//+", "")
    })
}

/// The pipelines of one paint, each made the first time it is needed.
struct Painted {
    paint: Arc<Paint>,
    modules: [wgpu::ShaderModule; 2],
    /// That of the scene in fog that has a body.
    foggy: Option<wgpu::ShaderModule>,
    parts: Vec<(Part, wgpu::RenderPipeline)>,
    frame: u64,
}

/// The paints whose pipelines are ready.
#[derive(Default)]
pub(crate) struct Paints {
    all: Vec<Painted>,
}

/// Pictures for which a paint that is not seen keeps its pipelines, which are slow to make.
const KEEP: u64 = 900;

impl Paints {
    /// The pipeline that draws one part of the scene with a paint.
    pub(crate) fn pipeline(
        &mut self,
        device: &wgpu::Device,
        layouts: &Layouts,
        (paint, part): (&Arc<Paint>, Part),
        frame: u64,
    ) -> Option<wgpu::RenderPipeline> {
        let same = |p: &Painted| Arc::ptr_eq(&p.paint, paint);
        let equal = |p: &Painted| p.paint == *paint;
        let found = self.all.iter().position(same);
        let at = match found.or_else(|| self.all.iter().position(equal)) {
            Some(at) => at,
            None => {
                let modules = sources(paint).map(|source| {
                    device.create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("orbe 3d paint"),
                        source: wgpu::ShaderSource::Wgsl(source.into()),
                    })
                });
                self.all.push(Painted {
                    paint: Arc::clone(paint),
                    modules,
                    foggy: None,
                    parts: Vec::new(),
                    frame,
                });
                self.all.len() - 1
            }
        };
        let painted = self.all.get_mut(at)?;
        painted.frame = frame;
        if let Some((_, ready)) = painted.parts.iter().find(|(p, _)| *p == part) {
            return Some(ready.clone());
        }
        let [scene, shadow] = &painted.modules;
        let module = if part.is_depth() {
            shadow
        } else if part.in_fog() {
            let paint = &painted.paint;
            painted.foggy.get_or_insert_with(|| {
                let [scene, _] = sources(paint);
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("orbe 3d paint in fog"),
                    source: wgpu::ShaderSource::Wgsl(misty(&scene).into()),
                })
            })
        } else {
            scene
        };
        let made = pipeline(device, layouts, module, part, true);
        painted.parts.push((part, made.clone()));
        Some(made)
    }

    /// Lets go of those that have not been used for a while.
    pub(crate) fn tidy(&mut self, frame: u64) {
        self.all.retain(|p| frame.wrapping_sub(p.frame) < KEEP);
    }
}

/// What a painted surface is told, as the shader's `Coat`: `clock` is the time, how many pixels
/// wide the picture is and how many dots are drawn across each.
pub(crate) fn coat_floats(coat: &Coat, [time, wide, dots]: [f32; 3]) -> Vec<f32> {
    let time = if time.is_finite() { time } else { 0.0 };
    let mut out = vec![time, coat.left, wide, dots];
    out.extend(coat.values.all().iter().take(MAX_PARAMS).flatten());
    out.resize(4 + MAX_PARAMS * 4, 0.0);
    out
}

/// How the picture coordinates change across each vertex, as six floats.
pub(crate) fn slope_floats(mesh: &Mesh) -> Vec<f32> {
    let slopes = mesh.uv_slopes();
    let mut out: Vec<f32> = slopes
        .iter()
        .flat_map(|(u, v)| [u.x, u.y, u.z, v.x, v.y, v.z])
        .collect();
    out.resize(mesh.positions().len() * 6, 0.0);
    out
}

/// Paints that between them use everything, for the tests.
#[cfg(test)]
fn paints() -> Vec<Paint> {
    let all = "orbe_paint 1
param a = 0.5 from 0 to 1
param b = vec2(1, 2)
param c = color(\"#3aa5b8\")
picture one = \"a.png\"
picture two = \"b.png\" as numbers
let p = vec3(uv, time) + place * origin - normal
let own = drawn(uv + pixel) * drawn(uv * a).w
let far = own.x + distance(p, world) / length(p) + dot(uv, b) % 3
let odd = pick(not (a > 0.2) or far < 2 and a != 1, 1, 0)
let wave = sin(far) + cos(far) * tan(a) - asin(a) + acos(a) - atan(a, far)
let steps = floor(far) + ceil(far) + round(far) + fract(far) + sign(wave) + abs(wave)
let more = sqrt(far) + exp(a) + log(far) + pow(a, 2) + min(a, far) + max(a, far)
let kinds = noise(p) + noise(uv) + clouds(p) + random(p) + cells(p) + cells(uv)
let bent = normalize(cross(p, normal) + reflect(p, normal))
move = normal * (noise(world * 3 + time) + one(uv).r) * a
color = mix(color * c, hue(a, 1, 1), smooth(0, 1, wave)) + one(turn(uv, time)).rgb
alpha = clamp(alpha * step(0.5, a) + odd)
metallic = two(uv).b * metallic + steps
roughness = clamp(more + kinds, 0, 1) * roughness
glow = glow + c * fresnel(3) + vec4(p, 1).xyz * dot(view, bent) + behind(screen + uv / screen_size) / (1 + gap(screen) + away)
normal = normalize(normal + bent * 0.2)
";
    let examples = orbe_paint::EXAMPLES.map(|(_, source)| source);
    std::iter::once(all)
        .chain(examples)
        .map(|source| Paint::parse(source).expect("a paint that parses"))
        .collect()
}

/// Every shader here, for the tests.
#[cfg(test)]
pub(crate) fn shaders() -> Vec<String> {
    (paints().iter())
        .flat_map(|paint| {
            let [scene, shadow] = sources(paint);
            let [sharp, smooth] = crate::flat_coat::sources(paint);
            [scene, shadow, sharp, smooth]
        })
        .collect()
}

/// The shaders that draw the scene, for the tests.
#[cfg(test)]
pub(crate) fn scenes() -> Vec<String> {
    let scene = |paint| {
        let [scene, _] = sources(paint);
        scene
    };
    paints().iter().map(scene).collect()
}
