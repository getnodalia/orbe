// SPDX-License-Identifier: MIT
//! Water (`Water3D`) in the editor: what the inspector shows of it, and how a lake, a pool or a
//! storm usually are.

use crate::inspector::{between, layer_set, spec, Field, Section, Spec};
use crate::plants::shade;
use orbe_core::{Handle, Variant};
use orbe_land::{Water, WATER, WIDEST};
use orbe_math::Vec3;
use orbe_scene::{Node, SceneTree};

/// What names the kind of water a node was last made.
const KIND: &str = "water";

/// A kind of water: how high, long, fast and sharp its waves are; its colours; how far it is seen
/// through, its ripples and its foam; and how fast it runs.
type Usual = ([f64; 4], [u32; 2], [f64; 3], f32);

/// The kinds of water, in the order of their names.
const USUAL: [Usual; 6] = [
    // A lake is what a new node is: see `usual`.
    ([0.35, 12.0, 1.0, 0.6], [0, 0], [4.0, 0.5, 0.5], 0.0),
    (
        [0.03, 4.0, 1.0, 0.2],
        [0x7f_e0_e4, 0x1f_9f_be],
        [12.0, 0.35, 0.0],
        0.0,
    ),
    (
        [0.12, 5.0, 1.0, 0.4],
        [0x5f_9a_86, 0x17_45_3f],
        [2.5, 0.8, 0.6],
        1.5,
    ),
    (
        [2.5, 45.0, 1.0, 0.7],
        [0x3a_a3_9c, 0x06_30_4a],
        [6.0, 0.7, 0.7],
        0.0,
    ),
    (
        [9.0, 80.0, 1.0, 1.0],
        [0x55_79_7a, 0x10_26_2d],
        [2.0, 1.0, 1.0],
        0.0,
    ),
    (
        [0.02, 3.0, 0.5, 0.0],
        [0x6f_7a_3a, 0x23_28_0f],
        [0.6, 0.1, 0.0],
        0.0,
    ),
];

/// What else changes when `h` is made the kind of water `n`. Its size and its depth stay.
pub(crate) fn turned(tree: &SceneTree, h: Handle<Node>, n: i64) -> Vec<(&'static str, Variant)> {
    let kind = usize::try_from(n).ok().and_then(|n| USUAL.get(n));
    let (Some((waves, colors, look, runs)), Some(WATER)) = (kind, tree.node(h).map(Node::kind))
    else {
        return Vec::new();
    };
    let [shallow, deep] = match n {
        0 => Water::default().colors,
        _ => colors.map(shade),
    };
    let [height, length, speed, sharp] = waves.map(Variant::Float);
    let [clarity, ripples, foam] = look.map(Variant::Float);
    vec![
        ("wave_height", height),
        ("wave_length", length),
        ("wave_speed", speed),
        ("wave_sharpness", sharp),
        ("shallow_color", Variant::Color(shallow)),
        ("deep_color", Variant::Color(deep)),
        ("clarity", clarity),
        ("ripples", ripples),
        ("foam", foam),
        ("flow", Variant::Vec3(Vec3::new(*runs, 0.0, 0.0))),
    ]
}

/// Whether a field of the water `h` does something as it is.
pub(crate) fn relevant(key: &str, tree: &SceneTree, h: Handle<Node>) -> bool {
    let water = Water::of(tree, h);
    match key {
        "wave_length" | "wave_direction" | "wave_speed" | "wave_sharpness" => water.height > 0.0,
        "buoyancy" | "drag" => water.floats,
        _ => true,
    }
}

/// What the inspector shows of a water.
pub(crate) fn sections() -> Vec<Section> {
    let like = Water::default();
    let number = |key, label, field, usual: f32| -> Spec {
        let usual = (f64::from(usual) * 100.0).round() / 100.0;
        spec(key, label, field, Variant::Float(usual))
    };
    let part = || between(0.0, 1.0, 0.005);
    let wide = f64::from(WIDEST);
    let [shallow, deep] = like.colors;
    vec![
        Section {
            title: "Water",
            specs: vec![
                spec(
                    KIND,
                    "Kind",
                    Field::Enum("Lake,Pool,River,Sea,Storm,Swamp"),
                    Variant::Int(0),
                ),
                spec("size", "Size", Field::Vec2, Variant::Vec2(like.size)),
                number("depth", "Depth", between(0.0, wide, 0.05), like.depth),
                spec(
                    "shallow_color",
                    "Shallow",
                    Field::Color,
                    Variant::Color(shallow),
                ),
                spec("deep_color", "Deep", Field::Color, Variant::Color(deep)),
                number(
                    "clarity",
                    "Clear up to",
                    between(0.01, 1000.0, 0.02),
                    like.clarity,
                ),
                number("refraction", "Bends light", part(), like.bends),
                number("ripples", "Ripples", part(), like.ripples),
                number("foam", "Foam", part(), like.foam),
            ],
        },
        Section {
            title: "Waves",
            specs: vec![
                number(
                    "wave_height",
                    "Height",
                    between(0.0, 100.0, 0.01),
                    like.height,
                ),
                number(
                    "wave_length",
                    "Length",
                    between(0.1, 1000.0, 0.05),
                    like.length,
                ),
                number(
                    "wave_direction",
                    "Direction",
                    between(-360.0, 360.0, 0.5),
                    like.toward,
                ),
                number("wave_speed", "Speed", between(0.0, 10.0, 0.01), like.speed),
                number("wave_sharpness", "Crests", part(), like.sharp),
            ],
        },
        Section {
            title: "What floats",
            specs: vec![
                spec("floats", "Floats", Field::Bool, Variant::Bool(true)),
                number("buoyancy", "Lifts", between(0.0, 100.0, 0.01), like.push),
                number("drag", "Slows", between(0.0, 100.0, 0.01), like.drag),
                spec("flow", "Current", Field::Vec3, Variant::Vec3(like.flow)),
                spec("splashes", "Splashes", Field::Bool, Variant::Bool(true)),
                layer_set("collision_mask", "Looks at", 1),
            ],
        },
    ]
}
