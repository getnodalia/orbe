// SPDX-License-Identifier: MIT
//! Writes a paint out for the graphics card, and what is said of each function of the language.

use crate::noise;
use crate::steps::{Input, Kind, One, Op, Output, Reg, Step, Two};
use crate::Paint;
use std::fmt::Write;

/// Every function of the language and what it gives.
pub const FUNCTIONS: [(&str, &str); 43] = [
    ("abs(x)", "How far from zero"),
    ("acos(x)", "The angle that has this cosine"),
    ("asin(x)", "The angle that has this sine"),
    ("atan(y, x)", "The angle of a direction"),
    (
        "behind(screen)",
        "The light of what is drawn behind, at a place of the screen",
    ),
    ("ceil(x)", "The whole number above"),
    (
        "cells(place)",
        "How far the nearest of some strewn points is, from 0 to 1",
    ),
    (
        "clamp(x, low, high)",
        "Kept between two; between 0 and 1 when they are not given",
    ),
    ("clouds(place)", "Noise with finer noise in it, from 0 to 1"),
    ("color(\"#3aa5b8\")", "A colour"),
    ("cos(angle)", "The cosine"),
    ("cross(a, b)", "What is square to both"),
    ("distance(a, b)", "How far one is from the other"),
    ("dot(a, b)", "How much both go the same way"),
    (
        "drawn(uv)",
        "What is drawn there without the paint, with how much of it there is",
    ),
    ("exp(x)", "The exponential"),
    ("floor(x)", "The whole number below"),
    ("fract(x)", "What is over the whole number"),
    ("fresnel(power)", "0 seen from the front, 1 at the edges"),
    (
        "gap(screen)",
        "How far behind this point what is drawn there is",
    ),
    (
        "hue(hue, strength, brightness)",
        "A colour from its place in the rainbow",
    ),
    ("length(v)", "How long it is"),
    ("log(x)", "The natural logarithm"),
    ("max(a, b)", "The greater"),
    ("min(a, b)", "The lesser"),
    ("mix(a, b, part)", "From one to the other"),
    ("noise(place)", "Soft chance, from 0 to 1"),
    ("normalize(v)", "The same way, of length one"),
    (
        "pick(yes_or_no, a, b)",
        "The first when it holds, else the second",
    ),
    ("pow(x, power)", "One raised to the other"),
    (
        "random(place)",
        "By chance from 0 to 1, the same between whole numbers",
    ),
    ("reflect(way, normal)", "Bounced off a surface"),
    ("round(x)", "The nearest whole number"),
    ("sign(x)", "-1, 0 or 1"),
    ("sin(angle)", "The sine"),
    (
        "smooth(low, high, x)",
        "From 0 to 1 as x goes from one to the other, gently",
    ),
    ("sqrt(x)", "The square root"),
    ("step(edge, x)", "0 before the edge and 1 past it"),
    ("tan(angle)", "The tangent"),
    ("turn(uv, angle)", "Turned about the origin"),
    ("vec2(x, y)", "Two numbers"),
    ("vec3(x, y, z)", "Three numbers"),
    ("vec4(x, y, z, w)", "Four numbers"),
];

/// The lines a paint is made of, besides those that set how it looks.
pub const LINES: [(&str, &str); 4] = [
    (
        "param size = 1 from 0 to 10",
        "A setting that each node has in the inspector",
    ),
    (
        "param tint = color(\"#3aa5b8\")",
        "A colour that each node has in the inspector",
    ),
    (
        "picture grain = \"grain.png\"",
        "A picture, read with grain(uv)",
    ),
    ("let wave = sin(time)", "A value with a name"),
];

/// Every value a paint can read, and what it is.
pub const NAMES: [(&str, &str); 12] = [
    ("uv", "The place in the pictures"),
    ("time", "Seconds"),
    ("world", "The place in the world"),
    ("place", "The place in the mesh"),
    ("origin", "Where the node is"),
    ("normal", "Which way the surface faces"),
    ("view", "Towards the eye"),
    ("pixel", "One pixel of what is drawn, as a part of uv"),
    (
        "screen",
        "The place on the screen, from 0 to 1 from the top left",
    ),
    ("screen_size", "How many pixels the screen has"),
    ("away", "How far from the eye it is"),
    ("pi", "Half a turn"),
];

/// What a painted shader has in its third group. Its pictures are bound by it too.
pub const GROUP: &str = "
struct Coat {
    // Seconds, how much of it is left once it has been faded; the rest is spare.
    clock: vec4<f32>,
    params: array<vec4<f32>, 16>,
};
@group(2) @binding(0) var<uniform> coat: Coat;
@group(2) @binding(1) var coat_picture0: texture_2d<f32>;
@group(2) @binding(2) var coat_picture1: texture_2d<f32>;
@group(2) @binding(3) var coat_picture2: texture_2d<f32>;
@group(2) @binding(4) var coat_picture3: texture_2d<f32>;
struct CoatIn {
    uv: vec2<f32>,
    place: vec3<f32>,
    world: vec3<f32>,
    origin: vec3<f32>,
    normal: vec3<f32>,
    view: vec3<f32>,
    color: vec3<f32>,
    alpha: f32,
    metallic: f32,
    roughness: f32,
    glow: vec3<f32>,
    away: f32,
};
// Set before a paint is asked: how much of uv one pixel of the surface's own picture takes.
var<private> coat_pixel: vec2<f32> = vec2<f32>(0.0, 0.0);
// Set too: where the pixel is on the screen, from 0 to 1, and how many pixels that has.
var<private> coat_screen: vec2<f32> = vec2<f32>(0.0, 0.0);
var<private> coat_screen_size: vec2<f32> = vec2<f32>(1.0, 1.0);
";

const HELP: &str = "
fn coat_light(v: f32) -> f32 {
    return select(pow((max(v, 0.0) + 0.055) / 1.055, 2.4), v / 12.92, v <= 0.04045);
}
fn coat_hue_part(h: f32, s: f32, v: f32) -> f32 {
    let pure = clamp(abs(fract(h) * 6.0 - 3.0) - 1.0, 0.0, 1.0);
    return coat_light(v * (1.0 + (pure - 1.0) * s));
}
fn coat_hue(a: vec3<f32>) -> vec3<f32> {
    let s = clamp(a.y, 0.0, 1.0);
    let v = clamp(a.z, 0.0, 1.0);
    return vec3<f32>(
        coat_hue_part(a.x, s, v),
        coat_hue_part(a.x + 2.0 / 3.0, s, v),
        coat_hue_part(a.x + 1.0 / 3.0, s, v));
}
";

fn kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Flag => "bool",
        Kind::Numbers(2) => "vec2<f32>",
        Kind::Numbers(3) => "vec3<f32>",
        Kind::Numbers(4) => "vec4<f32>",
        Kind::Numbers(_) => "f32",
    }
}

/// The letters of the numbers a value has.
fn letters(count: u8) -> &'static str {
    match count {
        1 => ".x",
        2 => ".xy",
        3 => ".xyz",
        _ => "",
    }
}

fn step(steps: &[Step], step: &Step) -> String {
    let t = kind(step.kind);
    let of = |r: Reg| steps.get(r as usize).map_or(Kind::Numbers(1), |s| s.kind);
    let huge = |e: String| format!("clamp({e}, {t}(-1e15), {t}(1e15))");
    match step.op {
        Op::Const(v) => {
            let count = match step.kind {
                Kind::Numbers(n) => usize::from(n),
                Kind::Flag => 1,
            };
            let all = v.iter().take(count);
            let all: Vec<_> = all.map(|v| format!("{:?}", v.clamp(-1e15, 1e15))).collect();
            format!("{t}({})", all.join(", "))
        }
        Op::Input(input) => match input {
            Input::Time => "coat.clock.x".to_string(),
            Input::Uv => "v.uv".to_string(),
            Input::Place => "v.place".to_string(),
            Input::World => "v.world".to_string(),
            Input::Origin => "v.origin".to_string(),
            Input::Pixel => "coat_pixel".to_string(),
            Input::Screen => "coat_screen".to_string(),
            Input::ScreenSize => "coat_screen_size".to_string(),
            Input::Normal => "v.normal".to_string(),
            Input::View => "v.view".to_string(),
            Input::Away => "v.away".to_string(),
            Input::Color => "v.color".to_string(),
            Input::Alpha => "v.alpha".to_string(),
            Input::Metallic => "v.metallic".to_string(),
            Input::Roughness => "v.roughness".to_string(),
            Input::Glow => "v.glow".to_string(),
        },
        Op::Param(i) => match step.kind {
            Kind::Numbers(n) => format!("coat.params[{i}]{}", letters(n)),
            Kind::Flag => "false".to_string(),
        },
        Op::One(how, a) => match how {
            One::Neg => format!("-r{a}"),
            One::Not => format!("!r{a}"),
            One::Sin => format!("sin(r{a})"),
            One::Cos => format!("cos(r{a})"),
            One::Tan => huge(format!("tan(r{a})")),
            One::Asin => format!("asin(clamp(r{a}, {t}(-1.0), {t}(1.0)))"),
            One::Acos => format!("acos(clamp(r{a}, {t}(-1.0), {t}(1.0)))"),
            One::Atan => format!("atan(r{a})"),
            One::Abs => format!("abs(r{a})"),
            One::Sign => format!("sign(r{a})"),
            One::Floor => format!("floor(r{a})"),
            One::Ceil => format!("ceil(r{a})"),
            One::Fract => format!("r{a} - floor(r{a})"),
            One::Sqrt => format!("sqrt(max(r{a}, {t}(0.0)))"),
            One::Exp => format!("exp(min(r{a}, {t}(34.0)))"),
            One::Log => format!("log(max(r{a}, {t}(1e-30)))"),
        },
        Op::Two(how, a, b) => {
            let none = format!("{t}(0.0)");
            match how {
                Two::Add => huge(format!("r{a} + r{b}")),
                Two::Sub => huge(format!("r{a} - r{b}")),
                Two::Mul => huge(format!("r{a} * r{b}")),
                Two::Div => {
                    format!(
                        "select({}, {none}, r{b} == {none})",
                        huge(format!("r{a} / r{b}"))
                    )
                }
                Two::Rem => {
                    let rest = huge(format!("r{a} - r{b} * floor(r{a} / r{b})"));
                    format!("select({rest}, {none}, r{b} == {none})")
                }
                Two::Min => format!("min(r{a}, r{b})"),
                Two::Max => format!("max(r{a}, r{b})"),
                Two::Pow => format!(
                    "select(select(min(pow(max(r{a}, {t}(1e-30)), r{b}), {t}(1e15)), {none}, \
                     r{a} <= {none}), {t}(1.0), r{b} == {none})"
                ),
                Two::Atan2 => format!(
                    "select(atan2(r{a}, r{b}), {none}, (r{a} == {none}) & (r{b} == {none}))"
                ),
                Two::Less => format!("r{a} < r{b}"),
                Two::LessEq => format!("r{a} <= r{b}"),
                Two::Equal => format!("r{a} == r{b}"),
                Two::And => format!("r{a} && r{b}"),
                Two::Or => format!("r{a} || r{b}"),
            }
        }
        Op::Pick(held, a, b) => format!("select(r{b}, r{a}, r{held})"),
        Op::Gather(parts) => {
            let count = match step.kind {
                Kind::Numbers(n) => usize::from(n),
                Kind::Flag => 1,
            };
            let mut all = Vec::new();
            for (r, i) in parts.iter().take(count) {
                all.push(match (of(*r), i) {
                    (Kind::Numbers(1) | Kind::Flag, _) => format!("r{r}"),
                    (_, 0) => format!("r{r}.x"),
                    (_, 1) => format!("r{r}.y"),
                    (_, 2) => format!("r{r}.z"),
                    _ => format!("r{r}.w"),
                });
            }
            format!("{t}({})", all.join(", "))
        }
        Op::Dot(a, b) if of(a) == Kind::Numbers(1) => huge(format!("r{a} * r{b}")),
        Op::Dot(a, b) => huge(format!("dot(r{a}, r{b})")),
        Op::Length(a) => format!("min(length(r{a}), 1e15)"),
        Op::Normalize(a) => format!("r{a} / max(length(r{a}), 1e-20)"),
        Op::Cross(a, b) => huge(format!("cross(r{a}, r{b})")),
        Op::Noise(a) => format!("coat_noise(r{a})"),
        Op::Clouds(a) => format!("coat_clouds(r{a})"),
        Op::Random(a) => format!("coat_random(r{a})"),
        Op::Cells(a, flat) => format!("coat_cells(r{a}, {flat})"),
        Op::Hue(a) => format!("coat_hue(r{a})"),
        Op::Picture(i, a) => format!("sample(coat_picture{i}, r{a})"),
        Op::Own(a) => format!("coat_own(r{a})"),
        Op::Behind(a) => format!("coat_behind(r{a})"),
        Op::Gap(a) => format!("coat_gap(r{a})"),
    }
}

/// `seen` is whether it is worked out for each pixel, which can tell how fine a picture is seen.
fn body(out: &mut String, paint: &Paint, order: &[Reg], seen: bool) {
    for r in order {
        let Some(s) = paint.steps.get(*r as usize) else {
            continue;
        };
        let _ = match s.op {
            Op::Picture(i, a) if seen => {
                writeln!(out, "    let r{r} = sample_seen(coat_picture{i}, r{a});")
            }
            _ => writeln!(out, "    let r{r} = {};", step(&paint.steps, s)),
        };
    }
}

pub(crate) fn write(paint: &Paint) -> String {
    let mut out = String::new();
    out.push_str(noise::WGSL);
    out.push_str(HELP);

    out.push_str("fn coat_move(v: CoatIn) -> vec3<f32> {\n");
    body(&mut out, paint, &paint.moving, false);
    let _ = match paint.reg(Output::Move) {
        Some(r) => writeln!(out, "    return r{r};\n}}"),
        None => writeln!(out, "    return vec3<f32>(0.0);\n}}"),
    };

    out.push_str("fn coat_alpha(v: CoatIn) -> f32 {\n");
    body(&mut out, paint, &paint.fading, true);
    let _ = match paint.reg(Output::Alpha) {
        Some(r) => writeln!(out, "    return clamp(r{r}, 0.0, 1.0);\n}}"),
        None => writeln!(out, "    return v.alpha;\n}}"),
    };

    out.push_str("fn coat_look(v: CoatIn) -> CoatIn {\n    var out = v;\n");
    body(&mut out, paint, &paint.looking, true);
    for output in Output::LOOK {
        let Some(r) = paint.reg(*output) else {
            continue;
        };
        let name = output.name();
        let _ = match output {
            Output::Roughness => writeln!(out, "    out.{name} = clamp(r{r}, 0.04, 1.0);"),
            Output::Alpha | Output::Metallic => {
                writeln!(out, "    out.{name} = clamp(r{r}, 0.0, 1.0);")
            }
            Output::Glow => {
                writeln!(
                    out,
                    "    out.glow = clamp(r{r}, vec3<f32>(0.0), vec3<f32>(1000.0));"
                )
            }
            Output::Normal => writeln!(
                out,
                "    out.normal = select(v.normal, r{r} / max(length(r{r}), 1e-20), \
                 length(r{r}) > 1e-20);"
            ),
            Output::Color | Output::Move => {
                writeln!(
                    out,
                    "    out.{name} = clamp(r{r}, vec3<f32>(0.0), vec3<f32>(1.0));"
                )
            }
        };
    }
    out.push_str("    return out;\n}\n");
    out
}
