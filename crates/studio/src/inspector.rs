// SPDX-License-Identifier: MIT
//! The inspector: what the editor knows about the selected node, as sections of typed fields.
//!
//! A node kind has a list of properties the engine reads (`position`, `mesh`, `energy`…), each
//! with its type and the value the engine assumes when the scene says nothing. The inspector
//! shows all of them, so a node can be moved or recoloured without knowing a property's name;
//! those the scene sets are marked and can be taken back to the default with one click.
//! Anything else a scene stores on a node is listed apart as plain text.

use crate::app::Action;
use crate::colors;
use crate::curves;
use crate::emitters;
use crate::glyph;
use crate::i18n::{tr, tr_with};
use crate::physical;
use crate::pickers::{self, Project, Sort};
use egui::{
    pos2, vec2, Color32, CornerRadius, DragValue, FontId, Id, Layout, Rect, Sense, Ui, UiBuilder,
};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::{color, field_fill};
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Vec2, Vec3};
use orbe_render3d::{is_model_path, LENDERS, PAINT, PAINT_VALUES};
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;

/// How a property is edited.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Field {
    Bool,
    Int,
    /// A number: dragged by `speed` per pixel, kept inside `min..=max`.
    Float {
        min: f64,
        max: f64,
        speed: f64,
    },
    /// Two numbers, the least and the most of what is picked at random; the most is kept in `high`.
    Span {
        high: &'static str,
        min: f64,
        max: f64,
        speed: f64,
    },
    /// A rotation stored in radians and shown in degrees.
    Angle,
    Vec2,
    Vec3,
    /// Three rotations stored in radians and shown in degrees.
    Euler,
    Color,
    Text,
    /// A file of the project.
    File(Sort),
    /// One of a few shapes, as in `Pick`, or a model file of the project.
    Model(&'static [(&'static str, &'static str)]),
    /// One of a few values: the stored text and the English name shown.
    Choice(&'static [(&'static str, &'static str)]),
    /// One of a few values stored as a number: its digits and the English name shown.
    IntChoice(&'static [(&'static str, &'static str)]),
    /// One of more values than fit side by side: the stored text and the English name shown.
    Pick(&'static [(&'static str, &'static str)]),
    /// One of the numbered values of a class property: its names as the class table writes them.
    Enum(&'static str),
    /// The path to a body of the scene.
    Body,
    /// The path to another emitter of the scene, or none.
    Emitter,
    /// The path to a node of the scene with a shape for particles to be born over, or none.
    Shape,
    /// The path to any other 3D node of the scene, or none.
    Place,
    /// The model files whose animations the node's own does too.
    Motions,
    /// One of the animations of the node's model file, or none.
    Clip,
    /// One of the bones or other nodes of the model file, or none.
    Bone,
    /// One of the project's sound buses, empty for the master one.
    Bus,
    /// A rectangle: its corner on one line and its size on the next.
    Rect,
    /// The named runs of frames of an animated sprite.
    Runs,
    /// A set of 32 layers, one bit each: the first eight, and the rest when opened.
    Layers,
    /// A list of values of one kind: its length, and a row for each when opened.
    List(Item),
    /// The colours of a life: a strip of them, and a row for each when opened.
    Ramp,
    /// A factor over a life, drawn as a graph.
    Curve,
}

/// What a list holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Int,
    Float,
    Text,
    Vec2,
    Vec3,
    Color,
}

/// The most rows of a list that are shown.
const MAX_ROWS: usize = 64;

impl Item {
    /// What the list a class table declares by `default` holds, if it is edited here.
    fn of(default: &str) -> Option<Item> {
        let name = match default.strip_prefix("Array[") {
            Some(rest) => rest.split_once(']')?.0,
            None => default.split_once('(')?.0,
        };
        Some(match name {
            "int" | "PackedByteArray" | "PackedInt32Array" | "PackedInt64Array" => Item::Int,
            "float" | "PackedFloat32Array" | "PackedFloat64Array" => Item::Float,
            "String" | "StringName" | "NodePath" | "PackedStringArray" => Item::Text,
            "Vector2" | "PackedVector2Array" => Item::Vec2,
            "Vector3" | "PackedVector3Array" => Item::Vec3,
            "Color" | "PackedColorArray" => Item::Color,
            _ => return None,
        })
    }

    fn field(self) -> Field {
        match self {
            Item::Int => Field::Int,
            Item::Float => Field::Float {
                min: -1.0e9,
                max: 1.0e9,
                speed: 0.05,
            },
            Item::Text => Field::Text,
            Item::Vec2 => Field::Vec2,
            Item::Vec3 => Field::Vec3,
            Item::Color => Field::Color,
        }
    }

    fn blank(self) -> Variant {
        match self {
            Item::Int => Variant::Int(0),
            Item::Float => Variant::Float(0.0),
            Item::Text => Variant::Str(String::new()),
            Item::Vec2 => Variant::Vec2(Vec2::ZERO),
            Item::Vec3 => Variant::Vec3(Vec3::new(0.0, 0.0, 0.0)),
            Item::Color => Variant::Color(WHITE),
        }
    }
}

/// One property of a node kind.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub key: &'static str,
    /// English; the interface translates it.
    pub label: &'static str,
    pub field: Field,
    /// What the engine uses when the scene does not set the property.
    pub default: Variant,
}

impl Spec {
    /// The properties it edits.
    fn keys(&self) -> impl Iterator<Item = &'static str> {
        let other = match self.field {
            Field::Span { high, .. } => Some(high),
            _ => None,
        };
        std::iter::once(self.key).chain(other)
    }
}

/// A titled group of properties.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub title: &'static str,
    pub specs: Vec<Spec>,
}

const FIRST: f64 = 0.0;

/// No name.
fn none() -> Variant {
    Variant::Str(String::new())
}

pub(crate) fn spec(key: &'static str, label: &'static str, field: Field, default: Variant) -> Spec {
    Spec {
        key,
        label,
        field,
        default,
    }
}

pub(crate) fn between(min: f64, max: f64, speed: f64) -> Field {
    Field::Float { min, max, speed }
}

const WHITE: Color = Color {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};

/// A set of layers, one bit each.
pub(crate) fn layer_set(key: &'static str, label: &'static str, usual: u32) -> Spec {
    spec(key, label, Field::Layers, Variant::Int(i64::from(usual)))
}

/// What a light node shines like.
fn light_section(kind: &str) -> Section {
    let mut specs = vec![
        spec("color", "Colour", Field::Color, Variant::Color(WHITE)),
        spec(
            "energy",
            "Energy",
            between(0.0, 1.0e3, 0.02),
            Variant::Float(1.0),
        ),
        spec(
            "light_temperature",
            "Warmth (K)",
            between(1000.0, 15000.0, 20.0),
            Variant::Float(6500.0),
        ),
    ];
    let number = |key, label, low, high, speed, value| {
        spec(key, label, between(low, high, speed), Variant::Float(value))
    };
    match kind {
        "OmniLight3D" => specs.extend([
            number("omni_range", "Range", 0.01, 1.0e5, 0.05, 5.0),
            number("omni_attenuation", "Attenuation", 0.0, 8.0, 0.01, 1.0),
        ]),
        "SpotLight3D" => specs.extend([
            number("spot_range", "Range", 0.01, 1.0e5, 0.05, 5.0),
            number("spot_angle", "Angle", 1.0, 179.0, 0.25, 45.0),
            number("spot_attenuation", "Attenuation", 0.0, 8.0, 0.01, 1.0),
            number("spot_angle_attenuation", "Edge fade", 0.01, 8.0, 0.01, 1.0),
        ]),
        "AreaLight3D" => specs.extend([
            spec(
                "area_size",
                "Size",
                Field::Vec2,
                Variant::Vec2(Vec2::new(1.0, 1.0)),
            ),
            number("area_range", "Range", 0.01, 1.0e5, 0.05, 5.0),
            number("area_attenuation", "Attenuation", 0.0, 8.0, 0.01, 1.0),
            spec(
                "area_normalize_energy",
                "Spreads light",
                Field::Bool,
                Variant::Bool(true),
            ),
        ]),
        _ => {}
    }
    if matches!(kind, "OmniLight3D" | "SpotLight3D") {
        specs.push(spec(
            "light_projector",
            "Projects",
            Field::File(Sort::Image),
            Variant::Str(String::new()),
        ));
    }
    specs.push(number("light_specular", "Highlights", 0.0, 16.0, 0.01, 1.0));
    specs.push(number(
        "light_volumetric_fog_energy",
        "In the fog",
        0.0,
        16.0,
        0.01,
        1.0,
    ));
    specs.push(spec(
        "light_negative",
        "Takes light away",
        Field::Bool,
        Variant::Bool(false),
    ));
    specs.push(spec(
        "shadow_enabled",
        "Shadows",
        Field::Bool,
        Variant::Bool(false),
    ));
    specs.push(number(
        "shadow_opacity",
        "Shadow strength",
        0.0,
        1.0,
        0.01,
        1.0,
    ));
    specs.push(number("shadow_blur", "Shadow softness", 0.0, 4.0, 1.0, 1.0));
    specs.push(layer_set("light_cull_mask", "Lights layers", u32::MAX));
    specs.push(layer_set("shadow_caster_mask", "Shades layers", u32::MAX));
    Section {
        title: "Lighting",
        specs,
    }
}

/// How a light or a decal is left out far from the camera.
fn faraway_section(light: bool) -> Section {
    let meters =
        |key, label, value| spec(key, label, between(0.0, 1.0e6, 0.1), Variant::Float(value));
    let mut specs = vec![
        spec(
            "distance_fade_enabled",
            "Fades",
            Field::Bool,
            Variant::Bool(false),
        ),
        meters("distance_fade_begin", "Fades from", 40.0),
        meters("distance_fade_length", "Gone in", 10.0),
    ];
    if light {
        specs.push(meters("distance_fade_shadow", "Shadow up to", 50.0));
    }
    Section {
        title: "Distance",
        specs,
    }
}

/// What a polygon shows: its colours, and the picture on it.
fn polygon_section() -> Section {
    Section {
        title: "Polygon",
        specs: vec![
            spec("color", "Colour", Field::Color, Variant::Color(WHITE)),
            spec(
                "vertex_colors",
                "Corner colours",
                Field::List(Item::Color),
                Variant::Array(Vec::new()),
            ),
            spec(
                "texture",
                "Texture",
                Field::File(Sort::Image),
                Variant::Str(String::new()),
            ),
            spec(
                "texture_offset",
                "Offset",
                Field::Vec2,
                Variant::Vec2(Vec2::ZERO),
            ),
            spec(
                "texture_rotation",
                "Turned (°)",
                Field::Angle,
                Variant::Float(0.0),
            ),
            spec(
                "texture_scale",
                "Scale",
                Field::Vec2,
                Variant::Vec2(Vec2::ONE),
            ),
            spec(
                "texture_repeat",
                "Repeat",
                Field::IntChoice(&[("0", "Off"), ("2", "On")]),
                Variant::Int(0),
            ),
            picture_filter(),
        ],
    }
}

/// How the texels of a flat picture are sampled.
fn picture_filter() -> Spec {
    spec(
        "texture_filter",
        "Filter",
        Field::Choice(&[("nearest", "Pixels"), ("linear", "Smooth")]),
        Variant::Str("nearest".into()),
    )
}

/// What a line looks like along its way, at its corners and at its ends.
fn line_section() -> Section {
    const ENDS: &[(&str, &str)] = &[("0", "Flat"), ("1", "Square"), ("2", "Round")];
    Section {
        title: "Line",
        specs: vec![
            spec(
                "width",
                "Width",
                between(0.0, 1000.0, 0.5),
                Variant::Float(10.0),
            ),
            spec(
                "width_curve",
                "Width curve",
                Field::Curve,
                Variant::Array(Vec::new()),
            ),
            spec("color", "Colour", Field::Color, Variant::Color(WHITE)),
            spec(
                "gradient",
                "Gradient",
                Field::Ramp,
                Variant::Array(Vec::new()),
            ),
            spec("closed", "Closed", Field::Bool, Variant::Bool(false)),
            spec("smooth", "Smooth curve", Field::Bool, Variant::Bool(false)),
            spec(
                "joint_mode",
                "Corners",
                Field::IntChoice(&[("0", "Sharp"), ("1", "Bevel"), ("2", "Round")]),
                Variant::Int(2),
            ),
            spec(
                "sharp_limit",
                "Sharp up to",
                between(1.0, 100.0, 0.1),
                Variant::Float(2.0),
            ),
            spec(
                "begin_cap_mode",
                "Start",
                Field::IntChoice(ENDS),
                Variant::Int(0),
            ),
            spec(
                "end_cap_mode",
                "End",
                Field::IntChoice(ENDS),
                Variant::Int(0),
            ),
            spec("round_precision", "Roundness", Field::Int, Variant::Int(8)),
            spec(
                "texture",
                "Texture",
                Field::File(Sort::Image),
                Variant::Str(String::new()),
            ),
            spec(
                "texture_mode",
                "Fit",
                Field::IntChoice(&[("0", "Left edge"), ("1", "Repeat"), ("2", "Stretch")]),
                Variant::Int(0),
            ),
            picture_filter(),
        ],
    }
}

/// What a decal lays on the surfaces inside its box.
fn decal_section() -> Section {
    let image = |key, label| {
        spec(
            key,
            label,
            Field::File(Sort::Image),
            Variant::Str(String::new()),
        )
    };
    let number =
        |key, label, high, value| spec(key, label, between(0.0, high, 0.01), Variant::Float(value));
    Section {
        title: "Decal",
        specs: vec![
            spec(
                "size",
                "Size",
                Field::Vec3,
                Variant::Vec3(Vec3::new(2.0, 2.0, 2.0)),
            ),
            image("texture_albedo", "Image"),
            image("texture_normal", "Relief map"),
            image("texture_orm", "Surface map"),
            image("texture_emission", "Glow map"),
            spec("modulate", "Tint", Field::Color, Variant::Color(WHITE)),
            number("albedo_mix", "Covers colour", 1.0, 1.0),
            number("emission_energy", "Glow", 16.0, 1.0),
            number("upper_fade", "Fades upwards", 16.0, 0.3),
            number("lower_fade", "Fades downwards", 16.0, 0.3),
            number("normal_fade", "Only facing", 0.999, 0.0),
            layer_set("cull_mask", "Lies on layers", orbe_render3d::ALL_LAYERS),
        ],
    }
}

/// The cloud of a `FogVolume`.
fn cloud_section() -> Section {
    let number = |key, label, range: [f64; 3], value| {
        let [low, high, step] = range;
        spec(key, label, between(low, high, step), Variant::Float(value))
    };
    let black = Color::new(0.0, 0.0, 0.0, 1.0);
    Section {
        title: "Cloud",
        specs: vec![
            spec(
                "shape",
                "Shape",
                Field::IntChoice(&[
                    ("3", "Box"),
                    ("0", "Ellipsoid"),
                    ("1", "Cone"),
                    ("2", "Cylinder"),
                    ("4", "Everywhere"),
                ]),
                Variant::Int(3),
            ),
            spec(
                "size",
                "Size",
                Field::Vec3,
                Variant::Vec3(Vec3::new(2.0, 2.0, 2.0)),
            ),
            number("density", "Density", [-8.0, 8.0, 0.01], 1.0),
            spec("albedo", "Color", Field::Color, Variant::Color(WHITE)),
            spec("emission", "Glow", Field::Color, Variant::Color(black)),
            number("height_falloff", "Thins upwards", [0.0, 32.0, 0.01], 0.0),
            number("edge_fade", "Soft edges", [0.0, 1.0, 0.005], 0.1),
        ],
    }
}

/// What a probe shows of what is around it, and the light it gives back.
fn probe_sections() -> Vec<Section> {
    let number =
        |key, label, high, value| spec(key, label, between(0.0, high, 0.02), Variant::Float(value));
    let tick = |key, label, on| spec(key, label, Field::Bool, Variant::Bool(on));
    vec![
        Section {
            title: "Reflections",
            specs: vec![
                spec(
                    "size",
                    "Size",
                    Field::Vec3,
                    Variant::Vec3(Vec3::new(20.0, 20.0, 20.0)),
                ),
                spec(
                    "origin_offset",
                    "Looks from",
                    Field::Vec3,
                    Variant::Vec3(Vec3::ZERO),
                ),
                spec(
                    "update_mode",
                    "Looks",
                    Field::IntChoice(&[("0", "Once"), ("1", "Always")]),
                    Variant::Int(0),
                ),
                number("intensity", "Intensity", 16.0, 1.0),
                number("blend_distance", "Soft edges", 1.0e4, 1.0),
                number("max_distance", "Sees up to", 1.0e5, 0.0),
                tick("box_projection", "Fits the walls", false),
                layer_set("cull_mask", "Sees layers", orbe_render3d::ALL_LAYERS),
                tick("interior", "Without sky", false),
                tick("enable_shadows", "Shadows", true),
            ],
        },
        Section {
            title: "Bounced light",
            specs: vec![
                spec(
                    "ambient_mode",
                    "Light kind",
                    Field::IntChoice(&[("0", "None"), ("1", "Around"), ("2", "Colour")]),
                    Variant::Int(1),
                ),
                spec(
                    "ambient_color",
                    "Colour",
                    Field::Color,
                    Variant::Color(Color::new(0.0, 0.0, 0.0, 1.0)),
                ),
                number("ambient_color_energy", "Energy", 16.0, 1.0),
            ],
        },
    ]
}

/// The paint over what a node draws.
fn paint_section() -> Section {
    Section {
        title: "Custom material",
        specs: vec![spec(PAINT, "File", Field::File(Sort::Paint), none())],
    }
}

/// Whether nodes of `kind` draw something, flat or in space, that a paint can go over.
pub(crate) fn takes_paint(kind: &str) -> bool {
    matches!(
        kind,
        "CSGBox3D"
            | "CSGSphere3D"
            | "CSGCylinder3D"
            | "CSGTorus3D"
            | "CSGPolygon3D"
            | "CSGMesh3D"
            | "GridMap"
            | "Terrain3D"
            | "Scatter3D"
            | "Water3D"
            | "MeshInstance3D"
            | "SoftBody3D"
            | "Sprite3D"
            | "AnimatedSprite3D"
            | "GPUParticles3D"
            | "CPUParticles3D"
            | "Sprite2D"
            | "AnimatedSprite2D"
            | "Polygon2D"
            | "Line2D"
            | "MultiMeshInstance2D"
            | "CPUParticles2D"
            | "GPUParticles2D"
            | "TileMapLayer"
            | "ColorRect"
            | "TextureRect"
            | "NinePatchRect"
            | "Panel"
            | "PanelContainer"
            | "Label"
            | "RichTextLabel"
            | "Button"
            | "TextureButton"
            | "ProgressBar"
            | "TextureProgressBar"
    )
}

/// The settings of a picture standing in space.
fn sprite_3d() -> Section {
    Section {
        title: "Sprite",
        specs: vec![
            spec(
                "texture",
                "Image",
                Field::File(Sort::Image),
                Variant::Str(String::new()),
            ),
            spec(
                "pixel_size",
                "Pixel size",
                between(0.0001, 10.0, 0.001),
                Variant::Float(0.01),
            ),
            spec("modulate", "Colour", Field::Color, Variant::Color(WHITE)),
            spec("hframes", "Columns", Field::Int, Variant::Int(1)),
            spec("vframes", "Rows", Field::Int, Variant::Int(1)),
            spec("frame", "Frame", Field::Int, Variant::Int(0)),
            spec(
                "offset",
                "Offset",
                Field::Vec2,
                Variant::Vec2(Vec2::new(0.0, 0.0)),
            ),
            spec("centered", "Centered", Field::Bool, Variant::Bool(true)),
            spec(
                "flip_h",
                "Flip horizontally",
                Field::Bool,
                Variant::Bool(false),
            ),
            spec(
                "flip_v",
                "Flip vertically",
                Field::Bool,
                Variant::Bool(false),
            ),
            spec("axis", "Front axis", Field::Enum("X,Y,Z"), Variant::Int(2)),
        ],
    }
}

/// How a picture or some words standing in space are drawn.
fn standing() -> Section {
    Section {
        title: "Drawing",
        specs: vec![
            spec(
                "billboard",
                "Faces the camera",
                Field::IntChoice(&[("0", "No"), ("1", "Yes"), ("2", "Upright only")]),
                Variant::Int(0),
            ),
            spec(
                "fixed_size",
                "Same size far",
                Field::Bool,
                Variant::Bool(false),
            ),
            spec(
                "no_depth_test",
                "Through walls",
                Field::Bool,
                Variant::Bool(false),
            ),
            spec("shaded", "Takes light", Field::Bool, Variant::Bool(false)),
            spec(
                "double_sided",
                "Both sides",
                Field::Bool,
                Variant::Bool(true),
            ),
            spec("render_priority", "Draw order", Field::Int, Variant::Int(0)),
        ],
    }
}

/// The words of a `Label3D`.
fn label_3d() -> Section {
    let shifted = Variant::Vec2(Vec2::new(0.0, 0.0));
    Section {
        title: "Text",
        specs: vec![
            spec("text", "Text", Field::Text, Variant::Str(String::new())),
            spec(
                "font",
                "Font",
                Field::File(Sort::Font),
                Variant::Str(String::new()),
            ),
            spec(
                "font_size",
                "Letter size",
                between(1.0, 512.0, 0.5),
                Variant::Float(8.0),
            ),
            spec(
                "pixel_size",
                "Pixel size",
                between(0.001, 10.0, 0.001),
                Variant::Float(0.05),
            ),
            spec("modulate", "Colour", Field::Color, Variant::Color(WHITE)),
            spec(
                "outline_size",
                "Outline width",
                between(0.0, 256.0, 0.25),
                Variant::Float(0.0),
            ),
            spec(
                "outline_modulate",
                "Outline colour",
                Field::Color,
                Variant::Color(Color::new(0.0, 0.0, 0.0, 1.0)),
            ),
            spec(
                "horizontal_alignment",
                "Align",
                Field::IntChoice(&[("0", "Left"), ("1", "Center"), ("2", "Right")]),
                Variant::Int(1),
            ),
            spec(
                "vertical_alignment",
                "Vertical",
                Field::IntChoice(&[("0", "Top"), ("1", "Middle"), ("2", "Bottom")]),
                Variant::Int(1),
            ),
            spec(
                "autowrap_mode",
                "Wrap",
                Field::IntChoice(&[("0", "Off"), ("2", "Words"), ("3", "Smart")]),
                Variant::Int(0),
            ),
            spec(
                "width",
                "Width limit",
                between(1.0, 100_000.0, 1.0),
                Variant::Float(500.0),
            ),
            spec(
                "line_spacing",
                "Line spacing",
                between(-512.0, 512.0, 0.25),
                Variant::Float(0.0),
            ),
            spec("uppercase", "Uppercase", Field::Bool, Variant::Bool(false)),
            spec("offset", "Offset", Field::Vec2, shifted),
        ],
    }
}

/// The sections a node of `kind` shows; `root` is whether it is the scene's root.
pub fn sections(kind: &str, root: bool) -> Vec<Section> {
    // A ColorRect or a Label is drawn in the flat world like the 2D kinds, though its name does not say so.
    let flat = kind.ends_with("2D") || kind == "ColorRect" || kind == "Label";
    let space = kind.ends_with("3D")
        || matches!(kind, "GridMap" | "ReflectionProbe" | "Decal" | "FogVolume");
    let mut out = Vec::new();
    if flat {
        out.push(Section {
            title: "Transform",
            specs: vec![
                spec(
                    "position",
                    "Position",
                    Field::Vec2,
                    Variant::Vec2(Vec2::new(0.0, 0.0)),
                ),
                spec("rotation", "Rotation", Field::Angle, Variant::Float(FIRST)),
                spec(
                    "scale",
                    "Scale",
                    Field::Vec2,
                    Variant::Vec2(Vec2::new(1.0, 1.0)),
                ),
                spec("skew", "Skew", Field::Angle, Variant::Float(0.0)),
            ],
        });
        out.push(Section {
            title: "Appearance",
            specs: vec![
                spec("visible", "Visible", Field::Bool, Variant::Bool(true)),
                spec("z_index", "Layer", Field::Int, Variant::Int(0)),
                spec("modulate", "Tint", Field::Color, Variant::Color(WHITE)),
            ],
        });
    }
    if ["Control", "Window"]
        .iter()
        .any(|base| orbe_classes::is_a(kind, base))
    {
        out.push(Section {
            title: "Theme",
            specs: vec![
                spec(
                    "theme",
                    "Theme",
                    Field::File(Sort::Theme),
                    Variant::Str(String::new()),
                ),
                spec(
                    "theme_type_variation",
                    "Variation",
                    Field::Text,
                    Variant::Str(String::new()),
                ),
            ],
        });
    }
    if space {
        out.push(Section {
            title: "Transform",
            specs: vec![
                spec(
                    "position",
                    "Position",
                    Field::Vec3,
                    Variant::Vec3(Vec3::new(0.0, 0.0, 0.0)),
                ),
                spec(
                    "rotation",
                    "Rotation",
                    Field::Euler,
                    Variant::Vec3(Vec3::new(0.0, 0.0, 0.0)),
                ),
                spec(
                    "scale",
                    "Scale",
                    Field::Vec3,
                    Variant::Vec3(Vec3::new(1.0, 1.0, 1.0)),
                ),
            ],
        });
        out.push(Section {
            title: "Appearance",
            specs: vec![spec("visible", "Visible", Field::Bool, Variant::Bool(true))],
        });
    }
    out.extend(physical::sections(kind));
    out.extend(physical::pointing(kind));
    out.extend(emitters::sections(kind));
    match kind {
        "TouchScreenButton" => out.push(Section {
            title: "Touch button",
            specs: vec![
                spec("action", "Action", Field::Text, Variant::Str(String::new())),
                spec(
                    "texture_normal",
                    "Texture",
                    Field::Text,
                    Variant::Str(String::new()),
                ),
                spec(
                    "texture_pressed",
                    "Pressed texture",
                    Field::Text,
                    Variant::Str(String::new()),
                ),
                spec(
                    "size",
                    "Size",
                    Field::Vec2,
                    Variant::Vec2(Vec2::new(64.0, 64.0)),
                ),
                spec(
                    "passby_press",
                    "Pressed by sliding in",
                    Field::Bool,
                    Variant::Bool(false),
                ),
            ],
        }),
        "Sprite2D" | "AnimatedSprite2D" => out.push(Section {
            title: "Sprite",
            specs: vec![
                spec(
                    "texture",
                    "Texture",
                    Field::File(Sort::Image),
                    Variant::Str(String::new()),
                ),
                spec("centered", "Centered", Field::Bool, Variant::Bool(true)),
                spec("hframes", "Columns", Field::Int, Variant::Int(1)),
                spec("vframes", "Rows", Field::Int, Variant::Int(1)),
                spec("frame", "Frame", Field::Int, Variant::Int(0)),
                spec(
                    "flip_h",
                    "Flip horizontally",
                    Field::Bool,
                    Variant::Bool(false),
                ),
                spec(
                    "flip_v",
                    "Flip vertically",
                    Field::Bool,
                    Variant::Bool(false),
                ),
                spec(
                    "size",
                    "Size",
                    Field::Vec2,
                    Variant::Vec2(Vec2::new(32.0, 32.0)),
                ),
                spec("color", "Colour", Field::Color, Variant::Color(WHITE)),
                spec(
                    "texture_filter",
                    "Filter",
                    Field::Choice(&[("nearest", "Pixels"), ("linear", "Smooth")]),
                    Variant::Str("nearest".into()),
                ),
            ],
        }),
        "AnimatedSprite3D" => out.extend([sprite_3d(), standing()]),
        _ => {}
    }
    match kind {
        "AnimatedSprite2D" | "AnimatedSprite3D" => out.push(Section {
            title: "Frames",
            specs: vec![
                spec("playing", "Animating", Field::Bool, Variant::Bool(true)),
                spec(
                    "fps",
                    "Frames per second",
                    between(0.0, 1000.0, 0.5),
                    Variant::Float(10.0),
                ),
                spec("loop", "Loop", Field::Bool, Variant::Bool(true)),
                spec("first_frame", "First frame", Field::Int, Variant::Int(0)),
                spec("last_frame", "Last frame", Field::Int, Variant::Int(-1)),
                spec(
                    "animation",
                    "Animation",
                    Field::Text,
                    Variant::Str(String::new()),
                ),
                spec(
                    "animations",
                    "Animations",
                    Field::Runs,
                    Variant::Dict(BTreeMap::new()),
                ),
            ],
        }),
        "Sprite3D" => out.extend([sprite_3d(), standing()]),
        "Label3D" => out.extend([label_3d(), standing()]),
        "Parallax2D" => out.push(Section {
            title: "Parallax",
            specs: vec![
                spec(
                    "scroll_scale",
                    "Follows the view",
                    Field::Vec2,
                    Variant::Vec2(Vec2::new(1.0, 1.0)),
                ),
                spec(
                    "scroll_offset",
                    "Offset",
                    Field::Vec2,
                    Variant::Vec2(Vec2::ZERO),
                ),
                spec(
                    "autoscroll",
                    "Moves by itself",
                    Field::Vec2,
                    Variant::Vec2(Vec2::ZERO),
                ),
                spec(
                    "repeat_size",
                    "Repeats every",
                    Field::Vec2,
                    Variant::Vec2(Vec2::ZERO),
                ),
            ],
        }),
        "PathFollow2D" => out.push(Section {
            title: "Following a path",
            specs: vec![
                spec(
                    "progress",
                    "Distance",
                    between(0.0, 100_000.0, 1.0),
                    Variant::Float(0.0),
                ),
                spec(
                    "progress_ratio",
                    "Part of the way",
                    between(0.0, 1.0, 0.005),
                    Variant::Float(0.0),
                ),
                spec(
                    "speed",
                    "Speed",
                    between(-10_000.0, 10_000.0, 1.0),
                    Variant::Float(0.0),
                ),
                spec("loop", "Loop", Field::Bool, Variant::Bool(true)),
                spec(
                    "rotates",
                    "Turns with the path",
                    Field::Bool,
                    Variant::Bool(true),
                ),
                spec(
                    "h_offset",
                    "Ahead",
                    between(-10_000.0, 10_000.0, 1.0),
                    Variant::Float(0.0),
                ),
                spec(
                    "v_offset",
                    "Beside",
                    between(-10_000.0, 10_000.0, 1.0),
                    Variant::Float(0.0),
                ),
            ],
        }),
        "Path3D" => out.push(Section {
            title: "Path",
            specs: vec![
                spec("closed", "Closed", Field::Bool, Variant::Bool(false)),
                spec("smooth", "Smooth curve", Field::Bool, Variant::Bool(false)),
                spec(
                    "points",
                    "Points",
                    Field::List(Item::Vec3),
                    Variant::Array(Vec::new()),
                ),
            ],
        }),
        "PathFollow3D" => out.push(Section {
            title: "Following a path",
            specs: vec![
                spec(
                    "progress",
                    "Distance",
                    between(0.0, 100_000.0, 0.1),
                    Variant::Float(0.0),
                ),
                spec(
                    "progress_ratio",
                    "Part of the way",
                    between(0.0, 1.0, 0.005),
                    Variant::Float(0.0),
                ),
                spec(
                    "speed",
                    "Speed",
                    between(-10_000.0, 10_000.0, 0.1),
                    Variant::Float(0.0),
                ),
                spec("loop", "Loop", Field::Bool, Variant::Bool(true)),
                spec(
                    "rotates",
                    "Turns with the path",
                    Field::Bool,
                    Variant::Bool(true),
                ),
                spec(
                    "h_offset",
                    "To the right",
                    between(-10_000.0, 10_000.0, 0.05),
                    Variant::Float(0.0),
                ),
                spec(
                    "v_offset",
                    "Up",
                    between(-10_000.0, 10_000.0, 0.05),
                    Variant::Float(0.0),
                ),
            ],
        }),
        "Path2D" => out.push(Section {
            title: "Path",
            specs: vec![
                spec("closed", "Closed", Field::Bool, Variant::Bool(false)),
                spec("smooth", "Smooth curve", Field::Bool, Variant::Bool(false)),
            ],
        }),
        "TileMapLayer" | "TileMap" => out.push(Section {
            title: "Tiles",
            specs: vec![
                spec(
                    "texture",
                    "Texture",
                    Field::File(Sort::Image),
                    Variant::Str(String::new()),
                ),
                spec(
                    "tile_size",
                    "Tile size",
                    Field::Vec2,
                    Variant::Vec2(Vec2::new(16.0, 16.0)),
                ),
                spec("solid", "Solid", Field::Bool, Variant::Bool(false)),
                spec("color", "Colour", Field::Color, Variant::Color(WHITE)),
            ],
        }),
        "ColorRect" => out.push(Section {
            title: "Rectangle",
            specs: vec![
                spec(
                    "size",
                    "Size",
                    Field::Vec2,
                    Variant::Vec2(Vec2::new(100.0, 100.0)),
                ),
                spec("color", "Colour", Field::Color, Variant::Color(WHITE)),
            ],
        }),
        "Polygon2D" => out.push(polygon_section()),
        "Label" => out.push(Section {
            title: "Text",
            specs: vec![
                spec("text", "Text", Field::Text, Variant::Str(String::new())),
                spec(
                    "font",
                    "Font",
                    Field::File(Sort::Font),
                    Variant::Str(String::new()),
                ),
                spec(
                    "font_size",
                    "Size",
                    between(1.0, 512.0, 0.5),
                    Variant::Float(16.0),
                ),
                spec("color", "Colour", Field::Color, Variant::Color(WHITE)),
                spec(
                    "horizontal_alignment",
                    "Align",
                    Field::IntChoice(&[("0", "Left"), ("1", "Center"), ("2", "Right")]),
                    Variant::Int(0),
                ),
                spec(
                    "vertical_alignment",
                    "Vertical",
                    Field::IntChoice(&[("0", "Top"), ("1", "Middle"), ("2", "Bottom")]),
                    Variant::Int(0),
                ),
                spec(
                    "autowrap_mode",
                    "Wrap",
                    Field::IntChoice(&[("0", "Off"), ("2", "Words"), ("3", "Smart")]),
                    Variant::Int(0),
                ),
            ],
        }),
        "Line2D" => out.push(line_section()),
        "CanvasLayer" => out.push(Section {
            title: "Layer",
            specs: vec![
                spec("layer", "Layer", Field::Int, Variant::Int(1)),
                spec(
                    "offset",
                    "Offset",
                    Field::Vec2,
                    Variant::Vec2(orbe_math::Vec2::ZERO),
                ),
            ],
        }),
        "Camera2D" => out.push(Section {
            title: "Camera",
            specs: vec![
                spec(
                    "zoom",
                    "Zoom",
                    between(0.01, 100.0, 0.01),
                    Variant::Float(1.0),
                ),
                spec(
                    "anchor_mode",
                    "Its place is",
                    Field::IntChoice(&[("1", "Middle"), ("0", "Corner")]),
                    Variant::Int(1),
                ),
                spec("enabled", "Active", Field::Bool, Variant::Bool(true)),
                spec(
                    "offset",
                    "Offset",
                    Field::Vec2,
                    Variant::Vec2(orbe_math::Vec2::ZERO),
                ),
                spec(
                    "position_smoothing_enabled",
                    "Follows smoothly",
                    Field::Bool,
                    Variant::Bool(false),
                ),
                spec(
                    "position_smoothing_speed",
                    "Speed",
                    between(0.1, 100.0, 0.1),
                    Variant::Float(5.0),
                ),
                spec(
                    "ignore_rotation",
                    "Stays upright",
                    Field::Bool,
                    Variant::Bool(true),
                ),
                spec(
                    "rotation_smoothing_enabled",
                    "Turns smoothly",
                    Field::Bool,
                    Variant::Bool(false),
                ),
                spec(
                    "rotation_smoothing_speed",
                    "Turning speed",
                    between(0.1, 100.0, 0.1),
                    Variant::Float(5.0),
                ),
                spec(
                    "drag_horizontal_enabled",
                    "Drags sideways",
                    Field::Bool,
                    Variant::Bool(false),
                ),
                spec(
                    "drag_vertical_enabled",
                    "Drags up and down",
                    Field::Bool,
                    Variant::Bool(false),
                ),
                spec(
                    "drag_left_margin",
                    "Left margin",
                    between(0.0, 1.0, 0.01),
                    Variant::Float(0.2),
                ),
                spec(
                    "drag_top_margin",
                    "Top margin",
                    between(0.0, 1.0, 0.01),
                    Variant::Float(0.2),
                ),
                spec(
                    "drag_right_margin",
                    "Right margin",
                    between(0.0, 1.0, 0.01),
                    Variant::Float(0.2),
                ),
                spec(
                    "drag_bottom_margin",
                    "Bottom margin",
                    between(0.0, 1.0, 0.01),
                    Variant::Float(0.2),
                ),
                spec(
                    "limit_enabled",
                    "Keeps in edges",
                    Field::Bool,
                    Variant::Bool(true),
                ),
                spec(
                    "limit_smoothed",
                    "Eases at edges",
                    Field::Bool,
                    Variant::Bool(false),
                ),
                spec(
                    "limit_left",
                    "Left edge",
                    Field::Int,
                    Variant::Int(-10_000_000),
                ),
                spec(
                    "limit_top",
                    "Top edge",
                    Field::Int,
                    Variant::Int(-10_000_000),
                ),
                spec(
                    "limit_right",
                    "Right edge",
                    Field::Int,
                    Variant::Int(10_000_000),
                ),
                spec(
                    "limit_bottom",
                    "Bottom edge",
                    Field::Int,
                    Variant::Int(10_000_000),
                ),
            ],
        }),
        "WorldEnvironment" => out.extend(environment_sections()),
        "ReflectionProbe" => out.extend(probe_sections()),
        "FogVolume" => out.push(cloud_section()),
        "Decal" => out.extend([decal_section(), faraway_section(false)]),
        "CSGBox3D" | "CSGSphere3D" | "CSGCylinder3D" | "CSGTorus3D" | "CSGPolygon3D"
        | "CSGMesh3D" => {
            out.push(material_3d());
        }
        "GridMap" => {
            out.push(Section {
                title: "Grid",
                specs: vec![
                    spec(
                        "cell_size",
                        "Cell size",
                        Field::Vec3,
                        Variant::Vec3(Vec3::new(2.0, 2.0, 2.0)),
                    ),
                    spec("use_collision", "Solid", Field::Bool, Variant::Bool(true)),
                ],
            });
            out.push(material_3d());
        }
        "Terrain3D" => out.extend(terrain_sections()),
        orbe_land::SCATTER => out.extend(crate::plants::sections()),
        orbe_land::WATER => out.extend(crate::water::sections()),
        "MeshInstance3D" => {
            let mut mesh = mesh_3d();
            mesh.specs.push(spec(
                "shape_weights",
                "Shape keys",
                Field::List(Item::Float),
                Variant::Array(Vec::new()),
            ));
            out.push(mesh);
            out.push(Section {
                title: "Animation",
                specs: vec![
                    spec(
                        "model_animation",
                        "Animation",
                        Field::Clip,
                        Variant::Str(String::new()),
                    ),
                    spec("model_playing", "Plays", Field::Bool, Variant::Bool(true)),
                    spec("model_loop", "Repeats", Field::Bool, Variant::Bool(true)),
                    spec(
                        "model_blend",
                        "Cross-fade (s)",
                        between(0.0, 10.0, 0.05),
                        Variant::Float(0.0),
                    ),
                    spec(
                        "model_speed",
                        "Speed",
                        between(-100.0, 100.0, 0.01),
                        Variant::Float(1.0),
                    ),
                    spec(
                        "model_time",
                        "Moment (s)",
                        between(0.0, 1.0e6, 0.01),
                        Variant::Float(0.0),
                    ),
                    spec("model_mix", "Mixed with", Field::Clip, none()),
                    spec(
                        "model_mix_amount",
                        "How much of it",
                        between(0.0, 1.0, 0.005),
                        Variant::Float(0.0),
                    ),
                    spec("model_root", "Carried by", Field::Bone, none()),
                    spec(
                        "model_root_turns",
                        "Turns it too",
                        Field::Bool,
                        Variant::Bool(false),
                    ),
                    spec("model_over", "On top", Field::Clip, none()),
                    spec("model_over_from", "From the bone", Field::Bone, none()),
                    spec(
                        "model_over_adds",
                        "On those below",
                        Field::Choice(&[
                            ("", "Takes their place"),
                            ("start", "Adds how it moves"),
                            ("rest", "Adds its pose"),
                        ]),
                        none(),
                    ),
                    spec(
                        "model_over_amount",
                        "Strength",
                        between(0.0, 1.0, 0.005),
                        Variant::Float(1.0),
                    ),
                    spec(
                        "model_over_fade",
                        "Fade in and out",
                        between(0.0, 10.0, 0.01),
                        Variant::Float(0.15),
                    ),
                    spec(
                        "model_over_loop",
                        "Repeats",
                        Field::Bool,
                        Variant::Bool(false),
                    ),
                    spec(
                        "model_over_time",
                        "Moment (s)",
                        between(0.0, 1.0e6, 0.01),
                        Variant::Float(0.0),
                    ),
                    spec(
                        LENDERS,
                        "Also from",
                        Field::Motions,
                        Variant::Array(Vec::new()),
                    ),
                ],
            });
            out.push(material_3d());
        }
        "SoftBody3D" => {
            out.push(mesh_3d());
            out.extend(crate::solid::soft());
            out.push(material_3d());
        }
        "BoneAttachment3D" => out.push(Section {
            title: "Bone",
            specs: vec![spec("bone_name", "Follows", Field::Bone, none())],
        }),
        "Camera3D" => out.push(Section {
            title: "Camera",
            specs: vec![
                spec(
                    "projection",
                    "Picture",
                    Field::IntChoice(&[("0", "Perspective"), ("1", "Flat"), ("2", "Off centre")]),
                    Variant::Int(0),
                ),
                spec(
                    "size",
                    "Height seen",
                    between(0.001, 1.0e6, 0.05),
                    Variant::Float(f64::from(orbe_render3d::TALL)),
                ),
                spec(
                    "fov",
                    "Field of view",
                    between(2.0, 178.0, 0.25),
                    Variant::Float(70.0),
                ),
                spec(
                    "frustum_offset",
                    "Picture shift",
                    Field::Vec2,
                    Variant::Vec2(orbe_math::Vec2::ZERO),
                ),
                spec(
                    "keep_aspect",
                    "Measured by",
                    Field::IntChoice(&[("1", "Vertical"), ("0", "Horizontal")]),
                    Variant::Int(1),
                ),
                spec(
                    "h_offset",
                    "To the right",
                    between(-10_000.0, 10_000.0, 0.05),
                    Variant::Float(0.0),
                ),
                spec(
                    "v_offset",
                    "Up",
                    between(-10_000.0, 10_000.0, 0.05),
                    Variant::Float(0.0),
                ),
                spec(
                    "near",
                    "Near",
                    between(0.001, 1.0e6, 0.01),
                    Variant::Float(0.05),
                ),
                spec(
                    "far",
                    "Far",
                    between(0.01, 1.0e7, 1.0),
                    Variant::Float(4000.0),
                ),
                layer_set("cull_mask", "Sees layers", orbe_render3d::ALL_LAYERS),
                spec("enabled", "Active", Field::Bool, Variant::Bool(true)),
            ],
        }),
        "AcceptDialog" | "ConfirmationDialog" => {
            let text = |key, title| spec(key, title, Field::Text, Variant::Str(String::new()));
            let mut specs = vec![
                spec(
                    "size",
                    "Size",
                    Field::Vec2,
                    Variant::Vec2(orbe_math::Vec2::new(300.0, 120.0)),
                ),
                text("title", "Title"),
                text("dialog_text", "Message"),
                text("ok_button_text", "OK button"),
            ];
            if kind == "ConfirmationDialog" {
                specs.push(text("cancel_button_text", "Cancel button"));
            }
            out.push(Section {
                title: "Dialog",
                specs,
            });
        }
        "AudioListener2D" | "AudioListener3D" => out.push(Section {
            title: "Sound",
            specs: vec![spec(
                "current",
                "Hears here",
                Field::Bool,
                Variant::Bool(false),
            )],
        }),
        "DirectionalLight3D" | "OmniLight3D" | "SpotLight3D" | "AreaLight3D" => {
            out.push(light_section(kind));
            if kind != "DirectionalLight3D" {
                out.push(faraway_section(true));
            }
        }
        "PointLight2D" | "DirectionalLight2D" => out.push(light_2d_section(kind)),
        "AudioStreamPlayer" | "AudioStreamPlayer2D" | "AudioStreamPlayer3D" => out.push(Section {
            title: "Sound",
            specs: [
                vec![
                    spec(
                        "stream",
                        "Stream",
                        Field::File(Sort::Sound),
                        Variant::Str(String::new()),
                    ),
                    spec(
                        "volume",
                        "Volume",
                        between(0.0, 8.0, 0.01),
                        Variant::Float(1.0),
                    ),
                    spec(
                        "pitch",
                        "Pitch",
                        between(0.01, 16.0, 0.01),
                        Variant::Float(1.0),
                    ),
                    spec("bus", "Bus", Field::Bus, Variant::Str(String::new())),
                    spec("loop", "Loop", Field::Bool, Variant::Bool(false)),
                    spec("autoplay", "Autoplay", Field::Bool, Variant::Bool(false)),
                    spec("stream_paused", "Paused", Field::Bool, Variant::Bool(false)),
                    spec("max_polyphony", "Most at once", Field::Int, Variant::Int(0)),
                ],
                if kind == "AudioStreamPlayer2D" {
                    vec![
                        spec(
                            "max_distance",
                            "Reach",
                            between(1.0, 1.0e6, 5.0),
                            Variant::Float(2000.0),
                        ),
                        spec(
                            "attenuation",
                            "Fade curve",
                            between(0.0, 16.0, 0.05),
                            Variant::Float(1.0),
                        ),
                    ]
                } else if kind == "AudioStreamPlayer3D" {
                    vec![
                        spec(
                            "unit_size",
                            "Full within",
                            between(0.0, 1.0e6, 0.1),
                            Variant::Float(10.0),
                        ),
                        spec(
                            "max_distance",
                            "Reach",
                            between(0.0, 1.0e6, 1.0),
                            Variant::Float(0.0),
                        ),
                        spec(
                            "attenuation_model",
                            "Fades",
                            Field::IntChoice(&[
                                ("0", "As in life"),
                                ("1", "Quickly"),
                                ("2", "Slowly"),
                                ("3", "Not at all"),
                            ]),
                            Variant::Int(0),
                        ),
                        spec(
                            "doppler",
                            "Doppler",
                            between(0.0, 8.0, 0.05),
                            Variant::Float(0.0),
                        ),
                    ]
                } else {
                    Vec::new()
                },
                if kind == "AudioStreamPlayer" {
                    Vec::new()
                } else {
                    vec![
                        spec(
                            "panning_strength",
                            "To the sides",
                            between(0.0, 1.0, 0.01),
                            Variant::Float(1.0),
                        ),
                        spec(
                            "occlusion",
                            "Behind walls",
                            between(0.0, 1.0, 0.01),
                            Variant::Float(0.0),
                        ),
                    ]
                },
            ]
            .concat(),
        }),
        "Timer" => out.push(Section {
            title: "Timer",
            specs: vec![
                spec(
                    "wait_time",
                    "Wait time",
                    between(0.001, 3600.0, 0.05),
                    Variant::Float(1.0),
                ),
                spec("one_shot", "One shot", Field::Bool, Variant::Bool(false)),
                spec("autostart", "Autostart", Field::Bool, Variant::Bool(false)),
            ],
        }),
        _ => out.extend(crate::reach::section(kind)),
    }
    if orbe_classes::chain(kind)
        .iter()
        .any(|class| class.name == "GeometryInstance3D")
    {
        out.push(Section {
            title: "Layers",
            specs: vec![
                layer_set("layers", "In layers", 1),
                spec(
                    "cast_shadow",
                    "Shadows",
                    Field::Enum("Off,On,Double-Sided,Shadows Only"),
                    // Words throw none until they are told to.
                    Variant::Int(i64::from(kind != "Label3D")),
                ),
            ],
        });
        let meters = |key, label| spec(key, label, between(0.0, 1.0e6, 0.1), Variant::Float(0.0));
        out.push(Section {
            title: "Distance",
            specs: vec![
                meters("visibility_range_begin", "Seen from"),
                meters("visibility_range_end", "Seen up to"),
                spec(
                    "visibility_range_fade_mode",
                    "Changes",
                    Field::IntChoice(&[("0", "At once"), ("1", "Little by little")]),
                    Variant::Int(0),
                ),
                meters("visibility_range_begin_margin", "Margin near"),
                meters("visibility_range_end_margin", "Margin far"),
            ],
        });
    }
    if root && space {
        out.push(Section {
            title: "Scene settings",
            specs: vec![spec(
                "ambient",
                "Ambient light",
                Field::Color,
                Variant::Color(Color::new(0.1, 0.1, 0.1, 1.0)),
            )],
        });
    }
    // An emitter's `gravity` is what pulls its particles.
    if root && flat && !orbe_particles::is_2d(kind) {
        out.push(Section {
            title: "Scene settings",
            specs: vec![spec(
                "gravity",
                "Gravity",
                Field::Vec2,
                Variant::Vec2(Vec2::new(0.0, 980.0)),
            )],
        });
    }
    if takes_paint(kind) {
        // Before what it takes the place of.
        let material = out.iter().position(|s| s.title == "Material");
        let sprite = out.iter().position(|s| s.title == "Sprite");
        let at = material.or(sprite.map(|i| i + 1)).unwrap_or(out.len());
        out.insert(at, paint_section());
    }
    out
}

/// What a `WorldEnvironment` says of its sky, light and fog.
fn environment_sections() -> [Section; 7] {
    let tint = |key, title, r, g, b| {
        spec(
            key,
            title,
            Field::Color,
            Variant::Color(Color::new(r, g, b, 1.0)),
        )
    };
    let flag = |key, title| spec(key, title, Field::Bool, Variant::Bool(false));
    [
        Section {
            title: "Contact shadows",
            specs: vec![
                flag("ssao_enabled", "Darken corners"),
                spec(
                    "ssao_radius",
                    "Reach",
                    between(0.01, 16.0, 0.01),
                    Variant::Float(1.0),
                ),
                spec(
                    "ssao_intensity",
                    "Strength",
                    between(0.0, 16.0, 0.05),
                    Variant::Float(2.0),
                ),
            ],
        },
        Section {
            title: "Reflections",
            specs: vec![
                flag("ssr_enabled", "Mirror the scene"),
                spec(
                    "ssr_max_distance",
                    "Reach",
                    between(0.01, 10_000.0, 0.1),
                    Variant::Float(40.0),
                ),
                spec(
                    "ssr_depth_tolerance",
                    "Thickness",
                    between(0.001, 1000.0, 0.01),
                    Variant::Float(0.2),
                ),
            ],
        },
        Section {
            title: "Sky",
            specs: vec![
                flag("sky_enabled", "Show sky"),
                tint("sky_top_color", "Above", 0.12, 0.17, 0.26),
                tint("sky_horizon_color", "Horizon", 0.37, 0.39, 0.41),
                tint("ground_color", "Ground", 0.033, 0.023, 0.015),
                tint("background_color", "Background", 0.0, 0.0, 0.0),
                spec(
                    "sky_panorama",
                    "Panorama",
                    Field::File(Sort::Image),
                    Variant::Str(String::new()),
                ),
            ],
        },
        Section {
            title: "Lighting",
            specs: vec![
                spec(
                    "ambient_light_sky_contribution",
                    "Light from the sky",
                    between(0.0, 1.0, 0.01),
                    Variant::Float(1.0),
                ),
                tint("ambient_light_color", "Ambient light", 0.1, 0.1, 0.1),
                spec(
                    "ambient_light_energy",
                    "Energy",
                    between(0.0, 16.0, 0.05),
                    Variant::Float(1.0),
                ),
                spec(
                    "tonemap_mode",
                    "Tone curve",
                    Field::IntChoice(&[
                        ("0", "Linear"),
                        ("1", "Reinhard"),
                        ("2", "Filmic"),
                        ("3", "ACES"),
                    ]),
                    Variant::Int(0),
                ),
                spec(
                    "tonemap_exposure",
                    "Exposure",
                    between(0.0, 16.0, 0.05),
                    Variant::Float(1.0),
                ),
            ],
        },
        Section {
            title: "Bloom",
            specs: vec![
                flag("glow_enabled", "Bloom"),
                spec(
                    "glow_intensity",
                    "Intensity",
                    between(0.0, 8.0, 0.05),
                    Variant::Float(0.8),
                ),
                spec(
                    "glow_hdr_threshold",
                    "Threshold",
                    between(0.0, 1.0, 0.01),
                    Variant::Float(0.8),
                ),
            ],
        },
        Section {
            title: "Fog",
            specs: vec![
                flag("fog_enabled", "Fog"),
                tint("fog_light_color", "Color", 0.23, 0.27, 0.33),
                spec(
                    "fog_density",
                    "Density",
                    between(0.0, 4.0, 0.001),
                    Variant::Float(0.01),
                ),
            ],
        },
        Section {
            title: "Volumetric fog",
            specs: vec![
                flag("volumetric_fog_enabled", "Fills the air"),
                spec(
                    "volumetric_fog_density",
                    "Density",
                    between(0.0, 1.0, 0.001),
                    Variant::Float(0.05),
                ),
                tint("volumetric_fog_albedo", "Color", 1.0, 1.0, 1.0),
                spec(
                    "volumetric_fog_anisotropy",
                    "Towards lights",
                    between(-0.9, 0.9, 0.01),
                    Variant::Float(0.2),
                ),
                spec(
                    "volumetric_fog_length",
                    "Reach",
                    between(0.1, 1024.0, 0.5),
                    Variant::Float(64.0),
                ),
                spec(
                    "volumetric_fog_ambient_inject",
                    "Ambient light",
                    between(0.0, 16.0, 0.01),
                    Variant::Float(0.0),
                ),
                tint("volumetric_fog_emission", "Glow", 0.0, 0.0, 0.0),
                spec(
                    "volumetric_fog_emission_energy",
                    "Glow strength",
                    between(0.0, 64.0, 0.05),
                    Variant::Float(1.0),
                ),
            ],
        },
    ]
}

/// The properties the class table declares for `kind` that no hand-made section covers, one
/// section per declaring class, the nearest class first. Their keys and titles are the names a
/// scene stores (`custom_minimum_size`, `Control`), shown as written rather than as prose.
/// Whether a whole number is a set of layers: collision, render, light, navigation and the like.
/// (`layer` alone is where a `CanvasLayer` stacks, and `button_mask` is mouse buttons.)
fn is_layer_set(name: &str) -> bool {
    name == "layers"
        || name.ends_with("_layers")
        || matches!(name, "collision_layer" | "visibility_layer")
        || (name.ends_with("_mask") && name != "button_mask")
}

/// How a surface goes over what is behind it.
pub(crate) fn alpha_mode() -> Spec {
    spec(
        "alpha_mode",
        "Transparency",
        Field::Pick(&[
            ("auto", "Automatic"),
            ("opaque", "Opaque"),
            ("cut", "Cut out"),
            ("mix", "See-through"),
            ("add", "Adds light"),
        ]),
        Variant::Str("auto".into()),
    )
}

pub(crate) fn alpha_cutoff() -> Spec {
    spec(
        "alpha_cutoff",
        "Cut below",
        between(0.0, 1.0, 0.01),
        Variant::Float(0.5),
    )
}

/// Where a see-through surface fades instead of being cut by what it touches.
pub(crate) fn soft_distance() -> Spec {
    spec(
        "soft_distance",
        "Soft contact",
        between(0.0, 1000.0, 0.01),
        Variant::Float(0.0),
    )
}

/// The surface of a shape in space.
/// The mesh a node draws: one of the usual shapes with its measures, or a model file.
fn mesh_3d() -> Section {
    Section {
        title: "Mesh",
        specs: vec![
            spec(
                "mesh",
                "Shape",
                Field::Model(&[
                    ("cube", "Cube"),
                    ("sphere", "Sphere"),
                    ("plane", "Plane"),
                    ("quad", "Rectangle"),
                    ("capsule", "Capsule"),
                    ("cylinder", "Cylinder"),
                    ("cone", "Cone"),
                    ("ring", "Ring"),
                    ("prism", "Prism"),
                ]),
                Variant::Str(String::new()),
            ),
            spec(
                "size",
                "Size",
                Field::Vec3,
                Variant::Vec3(Vec3::new(1.0, 1.0, 1.0)),
            ),
            spec(
                "radius",
                "Radius",
                between(0.001, 1.0e6, 0.01),
                Variant::Float(0.5),
            ),
            spec(
                "top_radius",
                "Top radius",
                between(0.0, 1.0e6, 0.01),
                Variant::Float(0.5),
            ),
            spec(
                "height",
                "Height",
                between(0.001, 1.0e6, 0.01),
                Variant::Float(2.0),
            ),
            spec(
                "inner_radius",
                "Inner radius",
                between(0.0, 1.0e6, 0.01),
                Variant::Float(0.5),
            ),
            spec(
                "outer_radius",
                "Outer radius",
                between(0.001, 1.0e6, 0.01),
                Variant::Float(1.0),
            ),
            spec(
                "ridge",
                "Ridge",
                between(0.0, 1.0, 0.01),
                Variant::Float(0.5),
            ),
        ],
    }
}

/// What a terrain is made of; its ground is shaped in the view.
fn terrain_sections() -> Vec<Section> {
    let layer = |title, [tint, picture, size]: [&'static str; 3], n: usize| {
        let (usual, across) = orbe_render3d::GROUNDS
            .get(n)
            .copied()
            .unwrap_or((WHITE, 4.0));
        Section {
            title,
            specs: vec![
                spec(tint, "Colour", Field::Color, Variant::Color(usual)),
                spec(picture, "Image", Field::File(Sort::Image), none()),
                spec(
                    size,
                    "Image size",
                    between(0.01, 10_000.0, 0.05),
                    Variant::Float(f64::from(across)),
                ),
            ],
        }
    };
    let float = |key, label, field, usual| spec(key, label, field, Variant::Float(usual));
    vec![
        Section {
            title: "Terrain",
            specs: vec![
                float(
                    "side",
                    "Side",
                    between(1.0, 100_000.0, 1.0),
                    f64::from(orbe_land::SIDE),
                ),
                spec(
                    "detail",
                    "Detail",
                    Field::IntChoice(&[
                        ("64", "64 × 64"),
                        ("128", "128 × 128"),
                        ("256", "256 × 256"),
                        ("512", "512 × 512"),
                    ]),
                    Variant::Int(orbe_land::DETAIL as i64),
                ),
                float(
                    "rock_angle",
                    "Rock from",
                    between(0.0, 90.0, 0.5),
                    f64::from(orbe_render3d::ROCKY),
                ),
                float("ground_variety", "Variety", between(0.0, 2.0, 0.01), 1.0),
                float("roughness", "Roughness", between(0.0, 1.0, 0.01), 0.95),
            ],
        },
        layer(
            "Layer 1",
            ["ground1_color", "ground1_texture", "ground1_size"],
            0,
        ),
        layer(
            "Layer 2",
            ["ground2_color", "ground2_texture", "ground2_size"],
            1,
        ),
        layer(
            "Layer 3",
            ["ground3_color", "ground3_texture", "ground3_size"],
            2,
        ),
        layer(
            "Rock",
            ["ground4_color", "ground4_texture", "ground4_size"],
            3,
        ),
        Section {
            title: "Collision",
            specs: vec![
                spec("use_collision", "Solid", Field::Bool, Variant::Bool(true)),
                layer_set("collision_layer", "Is on", 1),
                layer_set("collision_mask", "Looks at", 1),
            ],
        },
    ]
}

fn material_3d() -> Section {
    Section {
        title: "Material",
        specs: vec![
            spec(
                "albedo",
                "Base colour",
                Field::Color,
                Variant::Color(Color::new(0.8, 0.8, 0.8, 1.0)),
            ),
            spec(
                "texture",
                "Image",
                Field::File(Sort::Image),
                Variant::Str(String::new()),
            ),
            alpha_mode(),
            alpha_cutoff(),
            soft_distance(),
            spec(
                "normal_map",
                "Relief map",
                Field::File(Sort::Image),
                Variant::Str(String::new()),
            ),
            spec(
                "uv_scale",
                "Image tiling",
                Field::Vec2,
                Variant::Vec2(Vec2::new(1.0, 1.0)),
            ),
            spec(
                "uv_offset",
                "Image offset",
                Field::Vec2,
                Variant::Vec2(Vec2::ZERO),
            ),
            spec(
                "metallic",
                "Metallic",
                between(0.0, 1.0, 0.01),
                Variant::Float(0.0),
            ),
            spec(
                "emission",
                "Glow",
                Field::Color,
                Variant::Color(Color::new(0.0, 0.0, 0.0, 1.0)),
            ),
            spec(
                "emission_energy",
                "Glow strength",
                between(0.0, 16.0, 0.05),
                Variant::Float(1.0),
            ),
            spec(
                "roughness",
                "Roughness",
                between(0.0, 1.0, 0.01),
                Variant::Float(0.5),
            ),
            spec(
                "unlit",
                "Ignores the light",
                Field::Bool,
                Variant::Bool(false),
            ),
            spec(
                "double_sided",
                "Both sides",
                Field::Bool,
                Variant::Bool(false),
            ),
        ],
    }
}

fn light_2d_section(kind: &str) -> Section {
    let mut specs = vec![
        spec("color", "Colour", Field::Color, Variant::Color(WHITE)),
        spec(
            "energy",
            "Energy",
            between(0.0, 16.0, 0.02),
            Variant::Float(1.0),
        ),
        spec(
            "blend_mode",
            "Blending",
            Field::IntChoice(&[("0", "Adds"), ("1", "Takes away")]),
            Variant::Int(0),
        ),
        spec("enabled", "Active", Field::Bool, Variant::Bool(true)),
    ];
    if kind == "PointLight2D" {
        specs.extend([
            spec(
                "texture",
                "Texture",
                Field::File(Sort::Image),
                Variant::Str(String::new()),
            ),
            spec(
                "texture_scale",
                "Size",
                between(0.01, 64.0, 0.02),
                Variant::Float(1.0),
            ),
            spec("offset", "Offset", Field::Vec2, Variant::Vec2(Vec2::ZERO)),
            spec(
                "shadow_enabled",
                "Shadows",
                Field::Bool,
                Variant::Bool(false),
            ),
        ]);
    }
    Section {
        title: "Light source",
        specs,
    }
}

/// Every section of a node of `kind` in the order it shows them, and whether it starts open. What
/// the kind is for comes first in a control: its words before its theme.
fn arranged(kind: &str, root: bool) -> Vec<(Section, bool)> {
    let control = orbe_classes::is_a(kind, "Control");
    let classes: Vec<&str> = orbe_classes::chain(kind).iter().map(|c| c.name).collect();
    let mut all: Vec<(Section, bool)> = Vec::new();
    for section in sections(kind, root) {
        let open = !(control && wears(&section));
        all.push((section, open));
    }
    // The rest of its class is for later when it has sections made for it.
    let mut own = !all.iter().any(|(section, _)| {
        let shared = ["Transform", "Appearance"].contains(&section.title);
        !shared && !wears(section)
    });
    for section in generic_sections(kind, root) {
        // One heading for what is said in two places.
        if let Some((same, _)) = all.iter_mut().find(|(s, _)| s.title == section.title) {
            same.specs.extend(section.specs);
            continue;
        }
        // The nearest class is what the node is.
        let nearest = classes.contains(&section.title) && std::mem::take(&mut own);
        let open = nearest || (control && ["Layout", "Range"].contains(&section.title));
        all.push((section, open));
    }
    if control {
        all.sort_by_key(|(section, open)| match section.title {
            "Transform" | "Layout" => 1,
            "Appearance" => 2,
            title if *open || classes.contains(&title) => 0,
            _ if section.title == crate::named::IDLE => 4,
            _ if wears(section) => 3,
            _ => 2,
        });
    }
    all
}

/// Whether a section says what something wears: its theme or its paint.
fn wears(section: &Section) -> bool {
    let what = |s: &Spec| s.key == PAINT || s.key == "theme";
    section.specs.iter().any(what)
}

/// The sections of the properties the class table has and [`sections`] does not: a named one for
/// what every node of the screen has, one for each class, and last what nothing reads yet.
fn generic_sections(kind: &str, root: bool) -> Vec<Section> {
    use orbe_classes::PropKind;
    let taken: Vec<&str> = sections(kind, root)
        .iter()
        .flat_map(|s| s.specs.iter().flat_map(Spec::keys))
        .collect();
    let mut seen: Vec<&str> = taken.clone();
    if taken.contains(&"shadow_enabled") {
        // Imported lights have these turned into `color` and `energy`, which are what shine.
        seen.extend(["light_color", "light_energy"]);
    }
    let mut out = Vec::new();
    let mut common: Vec<(usize, &'static str, Spec)> = Vec::new();
    let mut idle = Vec::new();
    for class in orbe_classes::chain(kind) {
        let mut specs = Vec::new();
        for p in class.props.iter().chain(orbe_classes::extras(class.name)) {
            if seen.contains(&p.name) {
                continue;
            }
            let choices = crate::named::choices(p.name);
            let (field, default) = match p.kind {
                PropKind::Int if choices.is_some() => (
                    Field::Enum(choices.map_or("", |c| c.0)),
                    choices.map(|c| Variant::Int(c.1)),
                ),
                PropKind::Float if p.name == "rotation" => (Field::Angle, p.default_value()),
                PropKind::Bool => (Field::Bool, p.default_value()),
                PropKind::Int if !p.options.is_empty() => {
                    (Field::Enum(p.options), p.default_value())
                }
                // Flags, offered as the ways a control can share the room.
                PropKind::Int
                    if matches!(p.name, "size_flags_horizontal" | "size_flags_vertical") =>
                {
                    (Field::Enum(SIZE_FLAGS), p.default_value())
                }
                PropKind::Int if is_layer_set(p.name) => (Field::Layers, p.default_value()),
                PropKind::Int => (Field::Int, p.default_value()),
                PropKind::Float => (between(-1.0e9, 1.0e9, 0.05), p.default_value()),
                PropKind::Vector2 => (Field::Vec2, p.default_value()),
                PropKind::Vector3 => (Field::Vec3, p.default_value()),
                PropKind::Color => (Field::Color, p.default_value()),
                PropKind::Str | PropKind::NodePath => (
                    Field::Text,
                    p.default_value().or(Some(Variant::Str(String::new()))),
                ),
                PropKind::Resource => (
                    Sort::of(p.name).map_or(Field::Text, Field::File),
                    Some(Variant::Str(String::new())),
                ),
                PropKind::Other if p.default.starts_with("Rect2(") => {
                    (Field::Rect, Some(Variant::rect([0.0; 4])))
                }
                PropKind::Other => match Item::of(p.default) {
                    Some(item) => (Field::List(item), Some(Variant::Array(Vec::new()))),
                    None => continue,
                },
            };
            let Some(default) = default else { continue };
            seen.push(p.name);
            let made = spec(p.name, crate::named::label(p.name), field, default);
            if orbe_classes::is_idle(class.name, p.name)
                || crate::named::ELSEWHERE.contains(&p.name)
            {
                idle.push(made);
            } else if let Some((title, place)) = crate::named::section(class.name, p.name) {
                common.push((place, title, made));
            } else {
                specs.push(made);
            }
        }
        if !specs.is_empty() {
            out.push(Section {
                title: class.name,
                specs,
            });
        }
    }
    common.sort_by_key(|(place, _, _)| *place);
    for (_, title, spec) in common {
        match out.last_mut() {
            Some(Section { title: last, specs }) if *last == title => specs.push(spec),
            _ => out.push(Section {
                title,
                specs: vec![spec],
            }),
        }
    }
    if !idle.is_empty() {
        out.push(Section {
            title: crate::named::IDLE,
            specs: idle,
        });
    }
    out
}

/// The keys the sections of `kind` cover.
pub fn known(kind: &str, root: bool) -> Vec<&'static str> {
    sections(kind, root)
        .iter()
        .chain(generic_sections(kind, root).iter())
        .flat_map(|s| s.specs.iter().flat_map(Spec::keys))
        // What is set of a paint is edited under it.
        .flat_map(|key| {
            [key]
                .into_iter()
                .chain((key == PAINT).then_some(PAINT_VALUES))
        })
        .collect()
}

pub(crate) fn number(v: &Variant) -> Option<f64> {
    match v {
        Variant::Float(f) if f.is_finite() => Some(*f),
        Variant::Int(i) => Some(*i as f64),
        _ => None,
    }
}

fn pair(v: &Variant) -> Option<[f64; 2]> {
    match v {
        Variant::Vec2(v) => Some([f64::from(v.x), f64::from(v.y)]),
        other => number(other).map(|n| [n, n]),
    }
}

fn triple(v: &Variant) -> Option<[f64; 3]> {
    match v {
        Variant::Vec3(v) => Some([f64::from(v.x), f64::from(v.y), f64::from(v.z)]),
        other => number(other).map(|n| [n, n, n]),
    }
}

/// How `value` is shown for `field`, with the stored value when it is not of the field's type.
/// How many rows the graph of a curve takes.
const CURVE_ROWS: f32 = 4.0;

pub(crate) fn shown(field: Field, value: &Variant, default: &Variant) -> Variant {
    let fits = match field {
        Field::Bool => matches!(value, Variant::Bool(_)),
        Field::Int | Field::Enum(_) => matches!(value, Variant::Int(_)),
        Field::Float { .. } | Field::Span { .. } | Field::Angle => number(value).is_some(),
        Field::Vec2 => pair(value).is_some(),
        Field::Vec3 | Field::Euler => triple(value).is_some(),
        Field::Color => matches!(value, Variant::Color(_)),
        Field::Text
        | Field::File(_)
        | Field::Model(_)
        | Field::Choice(_)
        | Field::Pick(_)
        | Field::Body
        | Field::Emitter
        | Field::Shape
        | Field::Place
        | Field::Clip
        | Field::Bone
        | Field::Bus => {
            matches!(value, Variant::Str(_))
        }
        Field::IntChoice(_) | Field::Layers => matches!(value, Variant::Int(_)),
        Field::Rect => value.as_rect().is_some(),
        Field::List(_) | Field::Curve | Field::Motions => {
            matches!(value, Variant::Array(_))
        }
        Field::Ramp => matches!(value, Variant::Array(_) | Variant::Dict(_)),
        Field::Runs => matches!(value, Variant::Dict(_)),
    };
    if fits {
        value.clone()
    } else {
        default.clone()
    }
}

impl Field {
    /// Whether it edits plain numbers, which show a dash where the picked nodes differ.
    fn is_numbers(self) -> bool {
        matches!(
            self,
            Field::Int
                | Field::Float { .. }
                | Field::Span { .. }
                | Field::Angle
                | Field::Vec2
                | Field::Vec3
                | Field::Euler
                | Field::Rect
        )
    }

    /// Whether a value of one can be given to the other: numbers with other limits can, and
    /// choices only when they are the same ones.
    pub(crate) fn alike(self, other: Field) -> bool {
        use Field::{Float, Span};
        let loose = |f| matches!(f, Float { .. } | Span { .. });
        self == other || loose(self) && loose(other)
    }
}

/// What a drag changed: the new stored value, or nothing.
pub(crate) type Edit = Option<Variant>;

pub(crate) const LABEL_WIDTH: f32 = 106.0;
pub(crate) const ROW_HEIGHT: f32 = 28.0;
pub(crate) const FIELD_HEIGHT: f32 = 26.0;
pub(crate) const RESET_WIDTH: f32 = 22.0;

/// The field and default of the property `key` of a node of class `kind`.
pub(crate) fn field_of(kind: &str, root: bool, key: &str) -> Option<(Field, Variant)> {
    let all = sections(kind, root)
        .into_iter()
        .chain(generic_sections(kind, root));
    let mut specs = all.flat_map(|s| s.specs);
    let spec = specs.find(|s| s.keys().any(|k| k == key))?;
    Some((spec.field, spec.default))
}

/// Most of the other picked nodes that are looked at to tell whether a value is the same in all.
const MOST_COMPARED: usize = 256;

/// The fields of a class by key, with their defaults.
type Fields = std::rc::Rc<BTreeMap<&'static str, (Field, Variant)>>;

/// The other picked nodes and what each can hold.
struct Others(Vec<(Handle<Node>, Fields)>);

impl Others {
    fn of(tree: &SceneTree, nodes: &[Handle<Node>]) -> Others {
        let mut kinds: BTreeMap<(String, bool), Fields> = BTreeMap::new();
        let mut out = Vec::new();
        for &h in nodes.iter().take(MOST_COMPARED) {
            let Some(node) = tree.node(h) else { continue };
            let (kind, root) = (node.kind().to_string(), h == tree.root());
            let fields = kinds
                .entry((kind, root))
                .or_insert_with_key(|(kind, root)| {
                    let all = sections(kind, *root).into_iter();
                    let mut fields = BTreeMap::new();
                    for spec in all
                        .chain(generic_sections(kind, *root))
                        .flat_map(|s| s.specs)
                    {
                        for key in spec.keys() {
                            let held = (spec.field, spec.default.clone());
                            fields.entry(key).or_insert(held);
                        }
                    }
                    std::rc::Rc::new(fields)
                });
            out.push((h, std::rc::Rc::clone(fields)));
        }
        Others(out)
    }

    /// Which parts of `value` some of them hold otherwise.
    fn unlike(&self, tree: &SceneTree, spec: &Spec, value: &Variant) -> u8 {
        self.0.iter().fold(0, |all, (h, fields)| {
            let Some((field, default)) = fields.get(spec.key).filter(|f| f.0.alike(spec.field))
            else {
                return all;
            };
            let theirs = shown(
                *field,
                tree.property(*h, spec.key).unwrap_or(default),
                default,
            );
            all | crate::together::unlike(spec.field, value, &theirs)
        })
    }
}

/// How a value is written: in full ink when the scene sets it, and as a dash when the picked nodes
/// hold different ones.
#[derive(Clone, Copy)]
pub(crate) struct Says {
    set: bool,
    /// A bit for each part of the value.
    mixed: u8,
}

impl From<bool> for Says {
    fn from(set: bool) -> Says {
        Says { set, mixed: 0 }
    }
}

impl Says {
    /// Of the part `i` alone.
    fn part(self, i: usize) -> Says {
        let mixed = self.mixed.checked_shr(i as u32).unwrap_or(0) & 1;
        Says { mixed, ..self }
    }
}

/// What the model file of a node, or of the node it hangs from, calls its parts, and the nodes
/// picked with it.
#[derive(Default)]
pub struct Names<'a> {
    /// Its animations.
    pub clips: Vec<&'a str>,
    /// Its bones and other nodes.
    pub bones: Vec<&'a str>,
    /// The files it takes animations from in which none is for a body like its own.
    pub strange: Vec<&'a str>,
    /// The other picked nodes, which get the changes too.
    pub others: Vec<Handle<Node>>,
    /// The paint it wears.
    pub paint: Option<&'a orbe_paint::Paint>,
    /// The project's files, once the scene is in one.
    pub project: Option<Project<'a>>,
}

/// Draws the typed sections of the node `h` and pushes what the person changes.
pub fn show(
    ui: &mut Ui,
    look: &Look,
    (own, tree): (&SceneTree, &SceneTree),
    h: Handle<Node>,
    kind: &str,
    names: &Names<'_>,
    actions: &mut Vec<Action>,
) {
    let salt = ui.make_persistent_id(format!("{h:?}"));
    let root = h == tree.root();
    let others = Others::of(tree, &names.others);
    for (section, start_open) in arranged(kind, root) {
        let specs: Vec<&Spec> = section
            .specs
            .iter()
            .filter(|s| relevant(kind, s.key, tree, h))
            // Only what the scene brings of what does nothing.
            .filter(|s| {
                section.title != crate::named::IDLE
                    || s.keys().any(|key| tree.property(h, key).is_some())
            })
            .collect();
        if !specs.is_empty() && section_header(ui, look, section.title, start_open) {
            for spec in specs {
                property(
                    ui,
                    look,
                    (own, tree),
                    h,
                    spec,
                    (salt, names, &others),
                    actions,
                );
                if spec.key == "theme" {
                    let file = match own.property(h, "theme") {
                        Some(Variant::Str(file)) if !file.is_empty() => Some(file.as_str()),
                        _ => None,
                    };
                    crate::app::themes::buttons(ui, look, file, actions);
                }
            }
            if section.specs.iter().any(|s| s.key == PAINT) {
                crate::coats::show(ui, look, (own, tree), h, names, salt, actions);
            }
            ui.add_space(4.0);
        }
    }
}

/// Whether the property matters for the node as it is now: a sphere has a radius and no size, a
/// box body has a size and no radius.
fn relevant(kind: &str, key: &str, tree: &SceneTree, h: Handle<Node>) -> bool {
    let text = |k: &str| match tree.property(h, k) {
        Some(Variant::Str(s)) => s.clone(),
        _ => String::new(),
    };
    // A soft body draws a mesh too.
    let kind = if kind == "SoftBody3D" {
        "MeshInstance3D"
    } else {
        kind
    };
    match (kind, key) {
        ("Label3D", "outline_modulate") => {
            matches!(tree.property(h, "outline_size"), Some(Variant::Float(f)) if *f > 0.0)
                || matches!(tree.property(h, "outline_size"), Some(Variant::Int(1..)))
        }
        ("Label3D", "width") => {
            matches!(tree.property(h, "autowrap_mode"), Some(Variant::Int(1..)))
        }
        // A flat camera shows a size, the others an angle; one whose picture is off its centre
        // may be given either.
        ("Camera3D", "size" | "fov" | "frustum_offset") => {
            let way = match tree.property(h, "projection") {
                Some(Variant::Int(n)) => *n,
                _ => 0,
            };
            let sized = way == 1 || way == 2 && tree.property(h, "size").is_some();
            match key {
                "size" => sized,
                "fov" => !sized,
                _ => way == 2,
            }
        }
        // How far a camera lets what it follows go, when it does.
        ("Camera2D", "drag_left_margin" | "drag_right_margin") => {
            matches!(
                tree.property(h, "drag_horizontal_enabled"),
                Some(Variant::Bool(true))
            )
        }
        ("Camera2D", "drag_top_margin" | "drag_bottom_margin") => {
            matches!(
                tree.property(h, "drag_vertical_enabled"),
                Some(Variant::Bool(true))
            )
        }
        // What a shadow is like, of a light that casts one.
        (
            "DirectionalLight3D" | "OmniLight3D" | "SpotLight3D" | "AreaLight3D",
            "shadow_opacity" | "shadow_blur" | "shadow_caster_mask",
        ) => matches!(
            tree.property(h, "shadow_enabled"),
            Some(Variant::Bool(true))
        ),
        // The states of a model say what it plays.
        (
            "MeshInstance3D",
            "model_animation" | "model_playing" | "model_loop" | "model_blend" | "model_speed"
            | "model_time" | "model_mix" | "model_mix_amount",
        ) if orbe_runtime::States::of(tree, h).is_some() => false,
        // A model file brings its own shape and materials, and may bring animations.
        (
            "MeshInstance3D",
            "size" | "albedo" | "texture" | "normal_map" | "uv_scale" | "uv_offset" | "metallic"
            | "roughness" | "emission" | "emission_energy" | "alpha_mode" | "alpha_cutoff"
            | "soft_distance" | "unlit" | "double_sided",
        ) if is_model_path(&text("mesh")) => false,
        ("Camera2D", "position_smoothing_speed" | "limit_smoothed") => matches!(
            tree.property(h, "position_smoothing_enabled"),
            Some(Variant::Bool(true))
        ),
        ("Camera2D", "rotation_smoothing_enabled") => matches!(
            tree.property(h, "ignore_rotation"),
            Some(Variant::Bool(false))
        ),
        ("Camera2D", "rotation_smoothing_speed") => {
            relevant(kind, "rotation_smoothing_enabled", tree, h)
                && matches!(
                    tree.property(h, "rotation_smoothing_enabled"),
                    Some(Variant::Bool(true))
                )
        }
        ("WorldEnvironment", "sky_top_color" | "sky_horizon_color" | "ground_color") => {
            matches!(tree.property(h, "sky_enabled"), Some(Variant::Bool(true)))
        }
        // A container says where what it holds goes, and anything else leaves it to its anchors.
        (_, "size_flags_horizontal" | "size_flags_vertical" | "size_flags_stretch_ratio") => {
            orbe_ui::is_held(tree, h)
        }
        (
            _,
            "anchors_preset" | "anchor_left" | "anchor_top" | "anchor_right" | "anchor_bottom"
            | "offset_left" | "offset_top" | "offset_right" | "offset_bottom" | "grow_horizontal"
            | "grow_vertical",
        ) => !orbe_ui::is_held(tree, h),
        ("ReflectionProbe", "ambient_color" | "ambient_color_energy") => {
            matches!(tree.property(h, "ambient_mode"), Some(Variant::Int(2)))
        }
        (_, "distance_fade_begin" | "distance_fade_length" | "distance_fade_shadow") => matches!(
            tree.property(h, "distance_fade_enabled"),
            Some(Variant::Bool(true))
        ),
        (_, "visibility_range_begin_margin" | "visibility_range_end_margin") => matches!(
            tree.property(h, "visibility_range_fade_mode"),
            Some(Variant::Int(1 | 2))
        ),
        ("WorldEnvironment", "background_color") => {
            !matches!(tree.property(h, "sky_enabled"), Some(Variant::Bool(true)))
        }
        ("WorldEnvironment", "fog_light_color" | "fog_density") => {
            matches!(tree.property(h, "fog_enabled"), Some(Variant::Bool(true)))
        }
        (
            "WorldEnvironment",
            "volumetric_fog_density"
            | "volumetric_fog_albedo"
            | "volumetric_fog_anisotropy"
            | "volumetric_fog_length"
            | "volumetric_fog_ambient_inject"
            | "volumetric_fog_emission"
            | "volumetric_fog_emission_energy",
        ) => matches!(
            tree.property(h, "volumetric_fog_enabled"),
            Some(Variant::Bool(true))
        ),
        // One that is everywhere has no size and no edges.
        ("FogVolume", "size" | "edge_fade") => {
            !matches!(tree.property(h, "shape"), Some(Variant::Int(4)))
        }
        // A gradient takes the place of the colour.
        ("Line2D", "color") => orbe_core::Ramp::read(tree.property(h, "gradient")).is_empty(),
        ("Line2D", "sharp_limit") => {
            matches!(tree.property(h, "joint_mode"), Some(Variant::Int(0)))
        }
        ("Line2D", "round_precision") => {
            !matches!(tree.property(h, "joint_mode"), Some(Variant::Int(0 | 1)))
                || ["begin_cap_mode", "end_cap_mode"]
                    .iter()
                    .any(|k| matches!(tree.property(h, k), Some(Variant::Int(2))))
        }
        (
            "Line2D" | "Polygon2D",
            "texture_mode" | "texture_filter" | "texture_offset" | "texture_rotation"
            | "texture_scale" | "texture_repeat",
        ) => !text("texture").is_empty(),
        (_, "region_rect") => matches!(
            tree.property(h, "region_enabled"),
            Some(Variant::Bool(true))
        ),
        (_, "soft_distance") => !matches!(text("alpha_mode").as_str(), "opaque" | "cut"),
        (_, "alpha_cutoff") => text("alpha_mode") == "cut",
        (crate::reach::LIMB, _) => crate::reach::relevant(key, tree, h),
        // The cells of a grid are painted in the view.
        ("GridMap", "cells") => false,
        (orbe_land::SCATTER, _) => crate::plants::relevant(key, tree, h),
        (orbe_land::WATER, _) => crate::water::relevant(key, tree, h),
        // The ground is shaped in the view.
        ("Terrain3D", "land") => false,
        ("MeshInstance3D", "model_animation" | "model_over" | "shape_weights" | LENDERS) => {
            is_model_path(&text("mesh"))
        }
        (
            "MeshInstance3D",
            "model_playing" | "model_loop" | "model_blend" | "model_speed" | "model_time"
            | "model_mix" | "model_root",
        ) => is_model_path(&text("mesh")) && !text("model_animation").is_empty(),
        ("MeshInstance3D", "model_root_turns") => {
            is_model_path(&text("mesh"))
                && !text("model_animation").is_empty()
                && !text("model_root").is_empty()
        }
        ("MeshInstance3D", "model_mix_amount") => {
            is_model_path(&text("mesh"))
                && !text("model_animation").is_empty()
                && !text("model_mix").is_empty()
        }
        (
            "MeshInstance3D",
            "model_over_from" | "model_over_adds" | "model_over_amount" | "model_over_fade"
            | "model_over_loop" | "model_over_time",
        ) => is_model_path(&text("mesh")) && !text("model_over").is_empty(),
        ("MeshInstance3D", "size") => !matches!(
            text("mesh").as_str(),
            "sphere" | "capsule" | "cylinder" | "cone" | "ring"
        ),
        ("MeshInstance3D", "radius") => {
            matches!(
                text("mesh").as_str(),
                "sphere" | "capsule" | "cylinder" | "cone"
            )
        }
        ("MeshInstance3D", "height") => {
            matches!(text("mesh").as_str(), "capsule" | "cylinder" | "cone")
        }
        ("MeshInstance3D", "inner_radius" | "outer_radius") => text("mesh") == "ring",
        ("MeshInstance3D", "ridge") => text("mesh") == "prism",
        ("MeshInstance3D", "top_radius") => text("mesh") == "cylinder",
        _ => emitters::relevant(kind, key, tree, h) && physical::relevant(key, tree, h),
    }
}

/// A section's title with its fold arrow; true while it is open.
fn section_header(ui: &mut Ui, look: &Look, title: &str, start_open: bool) -> bool {
    let p = &look.palette;
    let id = ui.make_persistent_id(("section", title));
    let open: bool = ui.data(|d| d.get_temp(id)).unwrap_or(start_open);
    ui.add_space(4.0);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(title)));
    if response.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(layout::CONTROL_RADIUS),
            color(p.control_bg_hover).gamma_multiply(0.5),
        );
    }
    let arrow = Rect::from_min_size(
        pos2(rect.left() + 4.0, rect.center().y - 8.0),
        vec2(16.0, 16.0),
    );
    glyph::paint(
        ui,
        arrow,
        if open {
            "chevron-down"
        } else {
            "chevron-right"
        },
        color(p.text_tertiary),
    );
    let galley = ui.painter().layout_no_wrap(
        tr(title),
        FontId::new(13.0, look.strong.clone()),
        color(p.text_primary),
    );
    ui.painter().galley(
        pos2(arrow.right() + 6.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color(p.text_primary),
    );
    let next = if response.clicked() { !open } else { open };
    if next != open {
        ui.data_mut(|d| d.insert_temp(id, next));
    }
    next
}

/// One labelled row: the field, and a reset arrow when the scene sets the property.
fn property(
    ui: &mut Ui,
    look: &Look,
    (own, tree): (&SceneTree, &SceneTree),
    h: Handle<Node>,
    spec: &Spec,
    (salt, names, others): (Id, &Names<'_>, &Others),
    actions: &mut Vec<Action>,
) {
    let p = &look.palette;
    let current = tree.property(h, spec.key);
    // A value a held scene brings is shown, and is not one this scene set.
    let set = spec.keys().any(|key| own.property(h, key).is_some());
    let value = shown(spec.field, current.unwrap_or(&spec.default), &spec.default);
    let says = Says {
        set,
        mixed: others.unlike(tree, spec, &value),
    };
    let lines = match spec.field {
        Field::Rect => 2.0,
        Field::Layers if ui.data(|d| d.get_temp(salt.with(spec.key))) == Some(true) => 4.0,
        Field::Curve => CURVE_ROWS,
        // A row for each, and one to add another.
        Field::Motions => match &value {
            Variant::Array(items) => items.len().min(MAX_ROWS) as f32 + 1.0,
            _ => 1.0,
        },
        // The length, a row for each, and the one that adds.
        Field::Ramp => colors::rows(&value),
        Field::List(_) if ui.data(|d| d.get_temp(salt.with(spec.key))) == Some(true) => {
            match &value {
                Variant::Array(items) => items.len().min(MAX_ROWS) as f32 + 2.0,
                _ => 1.0,
            }
        }
        Field::Runs if ui.data(|d| d.get_temp(salt.with(spec.key))) == Some(true) => match &value {
            Variant::Dict(all) => all.len().min(MAX_RUNS) as f32 * 3.0 + 3.0,
            _ => 1.0,
        },
        _ => 1.0,
    };
    let (row, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), ROW_HEIGHT * lines),
        Sense::hover(),
    );
    let label_ink = if set {
        color(p.text_primary)
    } else {
        color(p.text_secondary)
    };
    let mut name = egui::text::LayoutJob::simple_singleline(
        tr(spec.label),
        FontId::new(12.5, look.medium.clone()),
        label_ink,
    );
    // A long name ends in dots before the field, and is read whole under the pointer.
    name.wrap = egui::text::TextWrapping::truncate_at_width(LABEL_WIDTH - 10.0);
    let galley = ui.painter().layout_job(name);
    if galley.elided || says.mixed != 0 {
        let words = Rect::from_min_size(row.min, vec2(LABEL_WIDTH - 6.0, row.height()));
        let mut told = Vec::new();
        if galley.elided {
            told.push(tr(spec.label));
        }
        if says.mixed != 0 {
            told.push(tr("The picked nodes differ here"));
        }
        ui.interact(words, salt.with(("name", spec.key)), Sense::hover())
            .on_hover_text(told.join("\n"));
    }
    // The open layer boxes are named beside their first line.
    let middle = if matches!(
        spec.field,
        Field::Layers | Field::List(_) | Field::Ramp | Field::Runs | Field::Motions
    ) {
        row.top() + ROW_HEIGHT / 2.0
    } else {
        row.center().y
    };
    ui.painter().galley(
        pos2(row.left() + 4.0, middle - galley.size().y / 2.0),
        galley,
        label_ink,
    );
    let field = Rect::from_min_max(
        pos2(
            row.left() + LABEL_WIDTH,
            row.center().y - FIELD_HEIGHT / 2.0 - ROW_HEIGHT * (lines - 1.0) / 2.0,
        ),
        pos2(
            row.right() - RESET_WIDTH - 4.0,
            row.center().y + FIELD_HEIGHT / 2.0 + ROW_HEIGHT * (lines - 1.0) / 2.0,
        ),
    );
    let id = salt.with(spec.key);
    let (edit, ended) = if let Field::Span {
        high,
        min,
        max,
        speed,
    } = spec.field
    {
        let least = number(&value).unwrap_or(0.0);
        let highest =
            Variant::Float(number(tree.property(h, high).unwrap_or(&value)).unwrap_or(0.0));
        let top = Spec {
            key: high,
            ..spec.clone()
        };
        let most_mixed = others.unlike(tree, &top, &highest);
        let most = tree.property(h, high).and_then(number);
        let was = [least, most.or(number(&spec.default)).unwrap_or(0.0)];
        let mut now = was;
        let each = (field.width() - 6.0) / 2.0;
        let mut ended = false;
        for (i, n) in now.iter_mut().enumerate() {
            let left = field.left() + (each + 6.0) * i as f32;
            let cell = Rect::from_min_size(pos2(left, field.top()), vec2(each, field.height()));
            let (_, e) = drag(
                &mut aside(ui, if i == 0 { "least" } else { "most" }),
                look,
                n,
                speed,
                (min, max),
                cell,
                None,
                Says {
                    mixed: if i == 0 { says.mixed } else { most_mixed },
                    ..says
                },
                "",
                false,
            );
            ended |= e;
        }
        let mut change = |key: &str, n: f64| {
            actions.push(Action::SetValue(key.to_string(), Variant::Float(n)));
        };
        // Either end takes the other along when it goes past it.
        if now[0] != was[0] {
            change(spec.key, now[0]);
            if now[0] > now[1] {
                change(high, now[0]);
            }
        } else if now[1] != was[1] {
            change(high, now[1]);
            if now[1] < now[0] {
                change(spec.key, now[1]);
            }
        }
        (None, ended)
    } else if matches!(
        spec.field,
        Field::Body | Field::Emitter | Field::Shape | Field::Place
    ) {
        let (none, others) = match spec.field {
            Field::Body => ("The scene", physical::bodies(tree, h)),
            Field::Shape => ("None", physical::shaped(tree, h)),
            Field::Place => ("None", physical::placed(tree, h)),
            _ => ("Itself", physical::emitters(tree, h)),
        };
        let named = match &value {
            Variant::Str(path) => path.as_str(),
            _ => "",
        };
        let mut rows = vec![(String::new(), tr(none))];
        rows.extend(others);
        let picked = pick_one(ui, look, &rows, named, field, id);
        let changed = picked.is_some();
        (picked.map(Variant::Str), changed)
    } else if matches!(spec.field, Field::Clip | Field::Bone) {
        let named = match &value {
            Variant::Str(name) => name.as_str(),
            _ => "",
        };
        let mut rows = vec![(String::new(), tr("None"))];
        let of = if spec.field == Field::Clip {
            &names.clips
        } else {
            &names.bones
        };
        rows.extend(of.iter().map(|c| (c.to_string(), c.to_string())));
        let picked = pick_one(ui, look, &rows, named, field, id);
        let changed = picked.is_some();
        (picked.map(Variant::Str), changed)
    } else if let (Field::Motions, Some(project)) = (spec.field, &names.project) {
        let mut place = aside(ui, "files");
        if says.mixed != 0 {
            place.multiply_opacity(0.45);
        }
        let now = motions(&mut place, look, &value, (names, project), (field, id));
        let changed = now.is_some();
        (now, changed)
    } else if let (Field::File(_) | Field::Model(_), Some(project)) = (spec.field, &names.project) {
        let (sort, fixed) = match spec.field {
            Field::Model(shapes) => {
                let shapes = shapes.iter().map(|(key, name)| (key.to_string(), tr(name)));
                (Sort::Model, shapes.collect())
            }
            Field::File(sort) => (sort, vec![(String::new(), tr("Nothing"))]),
            _ => (Sort::Image, Vec::new()),
        };
        let named = match &value {
            Variant::Str(path) => path.as_str(),
            _ => "",
        };
        let mut place = aside(ui, "file");
        if says.mixed != 0 {
            place.multiply_opacity(0.45);
        }
        let of = (sort, fixed.as_slice());
        let did = pickers::field(&mut place, look, of, named, project, (field, id));
        if did.listen {
            actions.push(Action::Listen(named.to_string()));
        }
        let changed = did.chose.is_some();
        (did.chose.map(Variant::Str), changed)
    } else if says.mixed != 0 && !spec.field.is_numbers() {
        // What is not a number is shown faint: it is what only one of them has.
        let mut faint = aside(ui, "mixed");
        faint.multiply_opacity(0.45);
        editor(&mut faint, look, spec, &value, says, field, id)
    } else {
        editor(ui, look, spec, &value, says, field, id)
    };
    if set {
        let reset = Rect::from_center_size(
            pos2(row.right() - RESET_WIDTH / 2.0, middle),
            vec2(RESET_WIDTH, ROW_HEIGHT),
        );
        let response = ui.interact(reset, id.with("reset"), Sense::click());
        let ink = if response.hovered() {
            color(p.text_primary)
        } else {
            color(p.text_tertiary)
        };
        glyph::paint(
            ui,
            Rect::from_center_size(reset.center(), vec2(14.0, 14.0)),
            "undo",
            ink,
        );
        if response.on_hover_text(tr("Reset")).clicked() {
            let all = spec.keys().filter(|key| own.property(h, key).is_some());
            actions.extend(all.map(|key| Action::RemoveProperty(key.to_string())));
        }
    }
    if let Some(v) = edit {
        actions.push(Action::SetValue(spec.key.to_string(), v));
    }
    if ended {
        actions.push(Action::EndDrag);
    }
}

/// The model files `value` lists, one under the other, and an empty field to add one more.
fn motions(
    ui: &mut Ui,
    look: &Look,
    value: &Variant,
    (names, project): (&Names<'_>, &Project<'_>),
    (rect, id): (Rect, Id),
) -> Edit {
    let Variant::Array(items) = value else {
        return None;
    };
    let mut edit = None;
    let none = [(String::new(), tr("Nothing"))];
    for i in 0..=items.len().min(MAX_ROWS) {
        let named = match items.get(i) {
            Some(Variant::Str(path)) => path.as_str(),
            _ => "",
        };
        let top = rect.top() + ROW_HEIGHT * i as f32;
        let mut row = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), FIELD_HEIGHT));
        if names.strange.contains(&named) {
            let mark =
                Rect::from_center_size(pos2(row.right() - 8.0, row.center().y), vec2(16.0, 16.0));
            row.max.x -= 22.0;
            glyph::paint(ui, mark, "warning", color(look.palette.status_warning_fg));
            ui.interact(mark, id.with(("strange", i)), Sense::hover())
                .on_hover_text(tr("None of its animations fit this model’s bones"));
        }
        let of = (Sort::Model, none.as_slice());
        let did = pickers::field(ui, look, of, named, project, (row, id.with(i)));
        if let Some(chose) = did.chose {
            edit = Some(Variant::Array(relisted(items, i, chose)));
        }
    }
    edit
}

/// `items` with `chose` in the place `i`, or after them all: none leaves the list, and what is in
/// it already is not in it twice.
fn relisted(items: &[Variant], i: usize, chose: String) -> Vec<Variant> {
    let mut all = items.to_vec();
    let empty = chose.is_empty();
    let chose = Variant::Str(chose);
    let useless = empty || all.contains(&chose);
    match all.get_mut(i) {
        Some(_) if useless => {
            all.remove(i);
        }
        Some(at) => *at = chose,
        None if useless => {}
        None => all.push(chose),
    }
    all
}

/// Whether the opacity of a colour does something: that of a light does not.
fn lets_through(key: &str) -> bool {
    !matches!(
        key,
        "ambient" | "ambient_color" | "emission" | "fog_light_color" | "light_color"
    )
}

/// The widget of a field, drawn in `rect`. Returns the edit and whether a drag or a typed entry
/// just ended.
pub(crate) fn editor(
    ui: &mut Ui,
    look: &Look,
    spec: &Spec,
    value: &Variant,
    says: Says,
    rect: Rect,
    id: Id,
) -> (Edit, bool) {
    let set = says.set;
    match spec.field {
        Field::Bool => {
            let mut on = matches!(value, Variant::Bool(true));
            let changed = toggle(ui, look, &mut on, rect, id);
            (changed.then_some(Variant::Bool(on)), changed)
        }
        Field::Int => {
            let mut n = number(value).unwrap_or(0.0);
            let range = (i64::MIN as f64, i64::MAX as f64);
            let (changed, ended) = drag(ui, look, &mut n, 0.1, range, rect, None, says, "", true);
            (changed.then_some(Variant::Int(n.round() as i64)), ended)
        }
        Field::Float { min, max, speed } => {
            let mut n = number(value).unwrap_or(0.0);
            let (changed, ended) = drag(
                ui,
                look,
                &mut n,
                speed,
                (min, max),
                rect,
                None,
                says,
                "",
                false,
            );
            (changed.then_some(Variant::Float(n)), ended)
        }
        Field::Angle => {
            let mut deg = number(value).unwrap_or(0.0).to_degrees();
            let range = (-1.0e5, 1.0e5);
            let (changed, ended) =
                drag(ui, look, &mut deg, 0.5, range, rect, None, says, "°", false);
            (changed.then_some(Variant::Float(deg.to_radians())), ended)
        }
        Field::Vec2 => {
            let mut v = pair(value).unwrap_or([0.0; 2]);
            let (changed, ended) = axes(ui, look, &mut v, rect, says, false);
            (
                changed.then(|| Variant::Vec2(Vec2::new(v[0] as f32, v[1] as f32))),
                ended,
            )
        }
        Field::Vec3 | Field::Euler => {
            let euler = spec.field == Field::Euler;
            let mut v = triple(value).unwrap_or([0.0; 3]);
            if euler {
                v = v.map(f64::to_degrees);
            }
            let (changed, ended) = axes(ui, look, &mut v, rect, says, euler);
            if euler {
                v = v.map(f64::to_radians);
            }
            (
                changed.then(|| Variant::Vec3(Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32))),
                ended,
            )
        }
        Field::Rect => {
            let [x, y, w, h] = value.as_rect().unwrap_or([0.0; 4]).map(f64::from);
            let line = |n: f32| {
                Rect::from_min_size(
                    pos2(rect.left(), rect.top() + ROW_HEIGHT * n),
                    vec2(rect.width(), FIELD_HEIGHT),
                )
            };
            let (mut corner, mut size) = ([x, y], [w, h]);
            let top = axes(
                &mut aside(ui, "corner"),
                look,
                &mut corner,
                line(0.0),
                says,
                false,
            );
            let low = labelled_axes(
                &mut aside(ui, "size"),
                look,
                &mut size,
                ["W", "H"],
                line(1.0),
                Says {
                    mixed: says.mixed >> 2,
                    ..says
                },
                false,
            );
            let changed = top.0 || low.0;
            let numbers = [corner[0], corner[1], size[0], size[1]].map(|n| n as f32);
            (changed.then(|| Variant::rect(numbers)), top.1 || low.1)
        }
        Field::Color => {
            let c = match value {
                Variant::Color(c) => *c,
                _ => WHITE,
            };
            let mut rgba = colors::on_screen(c);
            let clear = lets_through(spec.key);
            let (changed, ended) = colors::swatch(ui, look, &mut rgba, clear, rect, id);
            (changed.then(|| Variant::Color(colors::stored(rgba))), ended)
        }
        // Files are picked by `property` once the scene is in a project.
        Field::Text | Field::File(_) => text(ui, look, value, set, rect, id),
        Field::Choice(options) => {
            let current = match value {
                Variant::Str(s) => s.as_str(),
                _ => "",
            };
            let picked = segments(ui, look, options, current, rect, id);
            let changed = picked.is_some();
            (picked.map(|s| Variant::Str(s.to_string())), changed)
        }
        Field::Pick(options) | Field::Model(options) => {
            let current = match value {
                Variant::Str(s) => s.as_str(),
                _ => "",
            };
            let rows: Vec<(String, String)> = options
                .iter()
                .map(|(key, name)| (key.to_string(), tr(name)))
                .collect();
            let picked = pick_one(ui, look, &rows, current, rect, id);
            let changed = picked.is_some();
            (picked.map(Variant::Str), changed)
        }
        Field::Bus => {
            let current = match value {
                Variant::Str(s) if s != orbe_speaker::MASTER => s.as_str(),
                _ => "",
            };
            let mut rows = vec![(String::new(), orbe_speaker::MASTER.to_string())];
            let names = crate::app::mixer::names(ui.ctx());
            rows.extend(names.into_iter().map(|name| (name.clone(), name)));
            let picked = pick_one(ui, look, &rows, current, rect, id);
            let changed = picked.is_some();
            (picked.map(Variant::Str), changed)
        }
        Field::Enum(options) => {
            let current = match value {
                Variant::Int(i) => i.to_string(),
                _ => String::new(),
            };
            let picked = pick_one(ui, look, &numbered(options), &current, rect, id);
            let changed = picked.is_some();
            (
                picked.and_then(|s| s.parse().ok()).map(Variant::Int),
                changed,
            )
        }
        // Drawn by `property`, which knows the scene and the model.
        Field::Body
        | Field::Emitter
        | Field::Shape
        | Field::Place
        | Field::Clip
        | Field::Bone
        | Field::Span { .. } => (None, false),
        Field::List(item) => match value {
            Variant::Array(items) => list(ui, look, item, items, set, rect, id),
            _ => (None, false),
        },
        Field::Ramp => colors::gradient(ui, look, value, rect, id),
        // Drawn by `property` too.
        Field::Motions => (None, false),
        Field::Curve => match value {
            Variant::Array(items) => {
                let height = ROW_HEIGHT * CURVE_ROWS - (ROW_HEIGHT - FIELD_HEIGHT);
                let area = Rect::from_min_size(rect.min, vec2(rect.width(), height));
                curves::graph(ui, look, items, area, id)
            }
            _ => (None, false),
        },
        Field::Runs => match value {
            Variant::Dict(all) => runs(ui, look, all, set, rect, id),
            _ => (None, false),
        },
        Field::Layers => {
            let bits = match value {
                Variant::Int(i) => *i,
                _ => 0,
            };
            let flipped = layers(ui, look, bits, spec.key == "grounds", rect, id);
            let changed = flipped.is_some();
            (flipped.map(Variant::Int), changed)
        }
        Field::IntChoice(options) => {
            let current = match value {
                Variant::Int(i) => i.to_string(),
                _ => String::new(),
            };
            let picked = segments(ui, look, options, &current, rect, id);
            let changed = picked.is_some();
            (
                picked.and_then(|s| s.parse().ok()).map(Variant::Int),
                changed,
            )
        }
    }
}

/// What `size_flags_horizontal` and `size_flags_vertical` may say: 1 fills, 2 takes spare room,
/// 4 sits in the middle and 8 at the end.
const SIZE_FLAGS: &str = "At the start:0,Fill:1,Expand:2,Fill and expand:3,Centred:4,\
Centred and expand:6,At the end:8,At the end and expand:10";

/// The values of a class property and their shown names, from `"Name,Other:5,Next"`: a name
/// without a number follows the one before, from zero.
fn numbered(options: &str) -> Vec<(String, String)> {
    let mut next = 0_i64;
    options
        .split(',')
        .map(|part| {
            let (name, value) = match part.rsplit_once(':') {
                Some((name, value)) => value.parse().map_or((part, next), |v| (name, v)),
                None => (part, next),
            };
            next = value.saturating_add(1);
            // As an easing curve, "Back" is a name, not the way back.
            let shown = if name == "Back" && options.contains("Bounce") {
                name.to_string()
            } else {
                tr(name)
            };
            (value.to_string(), shown)
        })
        .collect()
}

/// A rounded field box at `rect`; `inside` draws in the space right of the optional `tag`.
pub(crate) fn field_box(
    ui: &mut Ui,
    look: &Look,
    rect: Rect,
    tag: Option<(&str, Color32)>,
    inside: impl FnOnce(&mut Ui),
) {
    let p = &look.palette;
    let hovered = ui.rect_contains_pointer(rect);
    let rounding = CornerRadius::same(layout::FIELD_RADIUS);
    ui.painter()
        .rect_filled(rect, rounding, color(field_fill(p)));
    if hovered {
        ui.painter().rect_filled(
            rect,
            rounding,
            color(p.control_bg_hover).gamma_multiply(0.35),
        );
    }
    let mut inner = rect.shrink2(vec2(4.0, 0.0));
    if let Some((letter, ink)) = tag {
        let galley = ui.painter().layout_no_wrap(
            letter.to_owned(),
            FontId::new(11.0, look.strong.clone()),
            ink,
        );
        ui.painter().galley(
            pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0),
            galley,
            ink,
        );
        inner.min.x = rect.left() + 18.0;
    }
    let inner = Rect::from_center_size(inner.center(), vec2(inner.width(), 20.0));
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
    );
    child.spacing_mut().interact_size.y = inner.height();
    child.spacing_mut().button_padding = vec2(2.0, 0.0);
    inside(&mut child);
}

/// A number dragged or typed into a field box. Returns whether it changed and whether the
/// drag or the entry ended.
#[allow(clippy::too_many_arguments)]
pub(crate) fn drag(
    ui: &mut Ui,
    look: &Look,
    value: &mut f64,
    speed: f64,
    range: (f64, f64),
    rect: Rect,
    tag: Option<(&str, Color32)>,
    says: impl Into<Says>,
    suffix: &str,
    whole: bool,
) -> (bool, bool) {
    let p = &look.palette;
    let says = says.into();
    let ink = if says.set {
        color(p.text_primary)
    } else {
        color(p.text_tertiary)
    };
    let mut changed = false;
    let mut ended = false;
    field_box(ui, look, rect, tag, |ui| {
        let v = ui.visuals_mut();
        v.override_text_color = Some(ink);
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
        ] {
            w.weak_bg_fill = Color32::TRANSPARENT;
            w.bg_fill = Color32::TRANSPARENT;
            w.bg_stroke = egui::Stroke::NONE;
        }
        v.widgets.hovered.fg_stroke.color = color(p.text_primary);
        let mut widget = DragValue::new(value)
            .speed(speed)
            .range(range.0..=range.1)
            .max_decimals(match (whole, suffix.is_empty()) {
                (true, _) => 0,
                // A step this fine would not show in two.
                (false, true) if speed < 0.005 => 3,
                (false, true) => 2,
                (false, false) => 1,
            });
        if says.mixed & 1 != 0 {
            widget = widget.custom_formatter(|_, _| "—".into());
        } else if !suffix.is_empty() {
            widget = widget.suffix(suffix);
        }
        let r = ui.add(widget);
        changed = r.changed();
        ended = r.drag_stopped() || r.lost_focus();
    });
    (changed, ended)
}

/// Two or three numbers side by side across `rect`, each tagged with its axis in the colour the
/// handles use.
fn axes<const N: usize>(
    ui: &mut Ui,
    look: &Look,
    values: &mut [f64; N],
    rect: Rect,
    says: Says,
    degrees: bool,
) -> (bool, bool) {
    labelled_axes(ui, look, values, ["X", "Y", "Z"], rect, says, degrees)
}

/// Number boxes side by side, each with its letter.
pub(crate) fn labelled_axes<const N: usize, const L: usize>(
    ui: &mut Ui,
    look: &Look,
    values: &mut [f64; N],
    names: [&str; L],
    rect: Rect,
    says: Says,
    degrees: bool,
) -> (bool, bool) {
    let p = &look.palette;
    let tints = [p.status_danger_fg, p.status_success_fg, p.status_info_fg];
    let gap = 6.0;
    let each = ((rect.width() - gap * (N.saturating_sub(1)) as f32) / N.max(1) as f32).max(24.0);
    let mut changed = false;
    let mut ended = false;
    for (i, v) in values.iter_mut().enumerate() {
        let cell = Rect::from_min_size(
            pos2(rect.left() + (each + gap) * i as f32, rect.top()),
            vec2(each, rect.height()),
        );
        let tint = tints.get(i).copied().map(color);
        let name = names.get(i).copied().unwrap_or("");
        let (c, e) = drag(
            ui,
            look,
            v,
            if degrees { 0.5 } else { 0.05 },
            (-1.0e7, 1.0e7),
            cell,
            tint.map(|t| (name, t)),
            says.part(i),
            if degrees { "°" } else { "" },
            false,
        );
        changed |= c;
        ended |= e;
    }
    (changed, ended)
}

/// A switch: a pill with a knob, filled with the accent while on.
pub(crate) fn toggle(ui: &mut Ui, look: &Look, on: &mut bool, rect: Rect, id: Id) -> bool {
    let p = &look.palette;
    let size = vec2(36.0, 20.0);
    let pill = Rect::from_min_size(pos2(rect.left(), rect.center().y - size.y / 2.0), size);
    let response = ui.interact(pill, id, Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, *on, ""));
    let mut changed = false;
    if response.clicked() {
        *on = !*on;
        changed = true;
    }
    let t = ui.ctx().animate_bool_with_time(id, *on, 0.12);
    let track = if *on {
        color(p.accent_default)
    } else {
        color(p.control_track)
    };
    ui.painter()
        .rect_filled(pill, CornerRadius::same(10), track);
    let knob = pill.left() + 10.0 + t * (size.x - 20.0);
    ui.painter().circle_filled(
        pos2(knob, pill.center().y),
        7.0,
        if *on {
            color(p.text_on_accent)
        } else {
            color(p.surface_panel)
        },
    );
    changed
}

/// A text field that commits when it loses focus.
pub(crate) fn text(
    ui: &mut Ui,
    look: &Look,
    value: &Variant,
    set: bool,
    rect: Rect,
    id: Id,
) -> (Edit, bool) {
    let p = &look.palette;
    let stored = match value {
        Variant::Str(s) => s.clone(),
        _ => String::new(),
    };
    let mut buffer: String = ui
        .data(|d| d.get_temp(id))
        .unwrap_or_else(|| stored.clone());
    let mut edit = None;
    let mut ended = false;
    field_box(ui, look, rect, None, |ui| {
        ui.visuals_mut().override_text_color = Some(if set {
            color(p.text_primary)
        } else {
            color(p.text_tertiary)
        });
        let r = ui.add(
            egui::TextEdit::singleline(&mut buffer)
                .frame(egui::Frame::NONE)
                .desired_width(f32::INFINITY)
                // The box is taller than a line; the text sits in its middle.
                .align(egui::Align2::LEFT_CENTER),
        );
        if r.has_focus() {
            ui.data_mut(|d| d.insert_temp(id, buffer.clone()));
        }
        if r.lost_focus() {
            ui.data_mut(|d| d.remove_temp::<String>(id));
            if buffer != stored {
                edit = Some(Variant::Str(buffer.clone()));
            }
            ended = true;
        }
    });
    (edit, ended)
}

/// Whether every one of `names` can be read whole in `each` points, in the letters of a choice.
fn side_by_side(ui: &Ui, look: &Look, names: &[String], each: f32) -> bool {
    let font = FontId::new(12.0, look.strong.clone());
    names.iter().all(|name| {
        let line = ui
            .painter()
            .layout_no_wrap(name.clone(), font.clone(), Color32::WHITE);
        line.size().x + 8.0 <= each
    })
}

/// A few choices side by side, the current one filled, or a menu of them where the words of the
/// language do not fit. Returns the one just picked.
fn segments(
    ui: &mut Ui,
    look: &Look,
    options: &[(&'static str, &'static str)],
    current: &str,
    rect: Rect,
    id: Id,
) -> Option<&'static str> {
    let p = &look.palette;
    let count = options.len().max(1) as f32;
    let each = (rect.width() - 4.0) / count;
    let names: Vec<String> = options.iter().map(|(_, name)| tr(name)).collect();
    if !side_by_side(ui, look, &names, each) {
        let keys = options.iter().map(|(key, _)| key.to_string());
        let rows: Vec<(String, String)> = keys.zip(names).collect();
        let picked = pick_one(ui, look, &rows, current, rect, id)?;
        return options
            .iter()
            .map(|(key, _)| *key)
            .find(|key| *key == picked);
    }
    let rounding = CornerRadius::same(layout::FIELD_RADIUS);
    ui.painter()
        .rect_filled(rect, rounding, color(field_fill(p)));
    let inner_round = CornerRadius::same(layout::FIELD_RADIUS.saturating_sub(2));
    let mut picked = None;
    for (i, (value, name)) in options.iter().enumerate() {
        let cell = Rect::from_min_size(
            pos2(rect.left() + 2.0 + each * i as f32, rect.top() + 2.0),
            vec2(each, rect.height() - 4.0),
        );
        let response = ui.interact(cell, id.with(*value), Sense::click());
        let on = *value == current;
        if on {
            ui.painter()
                .rect_filled(cell, inner_round, color(p.control_bg_hover));
        } else if response.hovered() {
            ui.painter().rect_filled(
                cell,
                inner_round,
                color(p.control_bg_hover).gamma_multiply(0.5),
            );
        }
        let ink = if on {
            color(p.text_primary)
        } else {
            color(p.text_secondary)
        };
        let family = if on {
            look.strong.clone()
        } else {
            look.medium.clone()
        };
        let galley = ui
            .painter()
            .layout_no_wrap(tr(name), FontId::new(12.0, family), ink);
        ui.painter()
            .galley(cell.center() - galley.size() / 2.0, galley, ink);
        if response.clicked() && !on {
            picked = Some(*value);
        }
    }
    picked
}

/// A field that opens a menu of `rows`, each what is stored and the name shown. Returns what was
/// just picked. A stored value that is none of them is shown as it is.
pub(crate) fn pick_one(
    ui: &mut Ui,
    look: &Look,
    rows: &[(String, String)],
    current: &str,
    rect: Rect,
    id: Id,
) -> Option<String> {
    let p = &look.palette;
    let name = rows
        .iter()
        .find(|(key, _)| key == current)
        .map_or(current, |(_, name)| name.as_str());
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, name));
    let rounding = CornerRadius::same(layout::FIELD_RADIUS);
    ui.painter()
        .rect_filled(rect, rounding, color(field_fill(p)));
    let arrow =
        Rect::from_center_size(pos2(rect.right() - 13.0, rect.center().y), vec2(12.0, 12.0));
    glyph::paint(ui, arrow, "chevron-down", color(p.text_tertiary));
    let words = Rect::from_min_max(rect.min, pos2(arrow.left() - 4.0, rect.bottom()));
    ui.painter().with_clip_rect(words).text(
        pos2(rect.left() + 8.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        name,
        FontId::new(12.5, look.medium.clone()),
        color(p.text_primary),
    );
    let mut picked = None;
    egui::Popup::menu(&response).show(|ui| {
        // As wide as its field, and wider only for a name that needs it.
        let longest = rows.iter().fold(0.0_f32, |widest, (_, name)| {
            let font = FontId::new(13.0, look.medium.clone());
            let words = ui
                .painter()
                .layout_no_wrap(name.clone(), font, Color32::PLACEHOLDER);
            widest.max(words.size().x)
        });
        let margin = ui.spacing().menu_margin.sum().x;
        ui.set_width((longest + 40.0).clamp(rect.width() - margin, 280.0));
        ui.spacing_mut().item_spacing.y = 2.0;
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .show(ui, |ui| {
                for (key, name) in rows {
                    if menu_line(ui, look, name, key == current).clicked() {
                        picked = (key != current).then(|| key.clone());
                        ui.close();
                    }
                }
            });
    });
    picked
}

/// A row of a field's menu, with a check on the one in force.
pub(crate) fn menu_line(ui: &mut Ui, look: &Look, name: &str, on: bool) -> egui::Response {
    let p = &look.palette;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(layout::CONTROL_RADIUS),
            color(p.control_bg_hover),
        );
    }
    ui.painter().text(
        pos2(rect.left() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        name,
        FontId::new(13.0, look.medium.clone()),
        color(p.text_primary),
    );
    if on {
        let mark = pos2(rect.right() - 14.0, rect.center().y);
        let mark = Rect::from_center_size(mark, vec2(14.0, 14.0));
        glyph::paint(ui, mark, "check", color(p.text_secondary));
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    response
}

/// A place to draw widgets with ids of their own without taking room: the row's space is already
/// theirs.
fn aside(ui: &mut Ui, salt: impl egui::AsIdSalt) -> Ui {
    ui.new_child(UiBuilder::new().id_salt(salt))
}

/// The most named runs the inspector shows.
const MAX_RUNS: usize = 24;

/// Named runs of frames: a button with how many there are, then for each its name with a cross, its
/// first frame, last frame and speed, and whether it repeats; and a button that adds one.
fn runs(
    ui: &mut Ui,
    look: &Look,
    all: &BTreeMap<String, Variant>,
    set: bool,
    rect: Rect,
    id: Id,
) -> (Edit, bool) {
    let open = ui.data(|d| d.get_temp(id)) == Some(true);
    let line = |n: usize| {
        Rect::from_min_size(
            pos2(rect.left(), rect.top() + ROW_HEIGHT * n as f32),
            vec2(rect.width(), FIELD_HEIGHT),
        )
    };
    let count = tr_with("{} animations", &all.len().to_string());
    if row_button(ui, look, &count, line(0), id.with("open")) {
        ui.data_mut(|d| d.insert_temp(id, !open));
    }
    if !open {
        return (None, false);
    }
    let mut edit = None;
    let mut ended = false;
    // What the three numbers of each animation are.
    let header = line(1);
    for (n, words) in ["First", "Last", "FPS"].iter().enumerate() {
        ui.painter().text(
            pos2(
                header.left() + header.width() * (n as f32 + 0.5) / 3.0,
                header.center().y,
            ),
            egui::Align2::CENTER_CENTER,
            tr(words),
            FontId::new(11.0, look.medium.clone()),
            color(look.palette.text_tertiary),
        );
    }
    for (i, (name, run)) in all.iter().take(MAX_RUNS).enumerate() {
        let Variant::Dict(run) = run else { continue };
        let top = line(i * 3 + 2);
        let cross = Rect::from_min_max(pos2(top.right() - 22.0, top.top()), top.max);
        let field = Rect::from_min_max(top.min, pos2(cross.left() - 4.0, top.bottom()));
        let stored = Variant::Str(name.clone());
        let (renamed, over) = text(
            &mut aside(ui, (id, i, "name")),
            look,
            &stored,
            set,
            field,
            id.with((i, "name")),
        );
        ended |= over;
        if let Some(Variant::Str(new)) = renamed {
            let new = new.trim();
            if !new.is_empty() && !all.contains_key(new) {
                let mut next = all.clone();
                if let Some(kept) = next.remove(name) {
                    next.insert(new.to_string(), kept);
                    edit = Some(Variant::Dict(next));
                }
            }
        }
        let response = ui.interact(cross, id.with(("remove", i)), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Remove")));
        let ink = if response.hovered() {
            look.palette.text_primary
        } else {
            look.palette.text_tertiary
        };
        glyph::paint(
            ui,
            Rect::from_center_size(cross.center(), vec2(14.0, 14.0)),
            "delete",
            color(ink),
        );
        if response.on_hover_text(tr("Remove")).clicked() {
            let mut next = all.clone();
            next.remove(name);
            edit = Some(Variant::Dict(next));
        }
        let numbers = line(i * 3 + 3);
        let third = (numbers.width() - 8.0) / 3.0;
        let cell = |n: f32| {
            Rect::from_min_size(
                pos2(numbers.left() + (third + 4.0) * n, numbers.top()),
                vec2(third, numbers.height()),
            )
        };
        let repeat = line(i * 3 + 4);
        let parts: [(&str, Field, Variant, Rect); 4] = [
            ("first", Field::Int, Variant::Int(0), cell(0.0)),
            ("last", Field::Int, Variant::Int(-1), cell(1.0)),
            (
                "fps",
                between(0.0, 1000.0, 0.5),
                Variant::Float(10.0),
                cell(2.0),
            ),
            (
                "loop",
                Field::Bool,
                Variant::Bool(true),
                Rect::from_min_size(repeat.min, vec2(40.0, repeat.height())),
            ),
        ];
        for (key, field, default, at) in parts {
            let one = spec("", "", field, default);
            let value = shown(field, run.get(key).unwrap_or(&one.default), &one.default);
            let (changed, over) = editor(
                &mut aside(ui, (id, i, key)),
                look,
                &one,
                &value,
                set.into(),
                at,
                id.with((i, key)),
            );
            ended |= over;
            if let Some(changed) = changed {
                let mut next = all.clone();
                if let Some(Variant::Dict(run)) = next.get_mut(name) {
                    run.insert(key.to_string(), changed);
                    edit = Some(Variant::Dict(next));
                }
            }
        }
        ui.painter().text(
            pos2(repeat.left() + 48.0, repeat.center().y),
            egui::Align2::LEFT_CENTER,
            tr("Loop"),
            FontId::new(12.0, look.medium.clone()),
            color(look.palette.text_secondary),
        );
    }
    let add = line(all.len().min(MAX_RUNS) * 3 + 2);
    if all.len() < MAX_RUNS && row_button(ui, look, &tr("Add animation"), add, id.with("add")) {
        let name = (1..=MAX_RUNS + 1)
            .map(|n| format!("animation_{n}"))
            .find(|n| !all.contains_key(n));
        if let Some(name) = name {
            let mut next = all.clone();
            next.insert(
                name,
                Variant::Dict(BTreeMap::from([
                    ("first".to_string(), Variant::Int(0)),
                    ("last".to_string(), Variant::Int(-1)),
                    ("fps".to_string(), Variant::Float(10.0)),
                    ("loop".to_string(), Variant::Bool(true)),
                ])),
            );
            edit = Some(Variant::Dict(next));
        }
    }
    (edit, ended)
}

/// A list: a button with its length that opens it, then a row for each value with a cross to
/// take it out, and a button that adds one like the last.
fn list(
    ui: &mut Ui,
    look: &Look,
    item: Item,
    items: &[Variant],
    set: bool,
    rect: Rect,
    id: Id,
) -> (Edit, bool) {
    let open = ui.data(|d| d.get_temp(id)) == Some(true);
    let line = |n: usize| {
        Rect::from_min_size(
            pos2(rect.left(), rect.top() + ROW_HEIGHT * n as f32),
            vec2(rect.width(), FIELD_HEIGHT),
        )
    };
    let count = tr_with("{} items", &items.len().to_string());
    if row_button(ui, look, &count, line(0), id.with("open")) {
        ui.data_mut(|d| d.insert_temp(id, !open));
    }
    if !open {
        return (None, false);
    }
    let mut edit = None;
    let mut ended = false;
    let one = spec("", "", item.field(), item.blank());
    for (i, value) in items.iter().take(MAX_ROWS).enumerate() {
        let row = line(i + 1);
        let cross = Rect::from_min_max(pos2(row.right() - 22.0, row.top()), row.max);
        let field = Rect::from_min_max(row.min, pos2(cross.left() - 4.0, row.bottom()));
        let value = shown(one.field, value, &one.default);
        let (changed, over) = editor(
            &mut aside(ui, (id, i)),
            look,
            &one,
            &value,
            set.into(),
            field,
            id.with(i),
        );
        ended |= over;
        if let Some(changed) = changed {
            let mut all = items.to_vec();
            if let Some(slot) = all.get_mut(i) {
                *slot = changed;
                edit = Some(Variant::Array(all));
            }
        }
        let response = ui.interact(cross, id.with(("remove", i)), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Remove")));
        let ink = if response.hovered() {
            look.palette.text_primary
        } else {
            look.palette.text_tertiary
        };
        glyph::paint(
            ui,
            Rect::from_center_size(cross.center(), vec2(12.0, 12.0)),
            "delete",
            color(ink),
        );
        if response.clicked() {
            let mut all = items.to_vec();
            all.remove(i);
            edit = Some(Variant::Array(all));
            ended = true;
        }
    }
    let after = line(items.len().min(MAX_ROWS) + 1);
    if row_button(ui, look, &tr("Add item"), after, id.with("add")) {
        let mut all = items.to_vec();
        all.push(items.last().cloned().unwrap_or_else(|| item.blank()));
        edit = Some(Variant::Array(all));
        ended = true;
    }
    (edit, ended)
}

/// A button filling a field's place.
pub(crate) fn row_button(ui: &mut Ui, look: &Look, label: &str, rect: Rect, id: Id) -> bool {
    let p = &look.palette;
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let fill = if response.hovered() {
        p.control_bg_hover
    } else {
        field_fill(p)
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(layout::FIELD_RADIUS), color(fill));
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::new(12.5, look.medium.clone()),
        color(p.text_secondary),
    );
    response.clicked()
}

/// The layer boxes: eight to a row, one row until the arrow at the end opens all 32.
/// The boxes of a set of layers; with `few`, only the four of a terrain.
fn layers(ui: &mut Ui, look: &Look, bits: i64, few: bool, rect: Rect, id: Id) -> Option<i64> {
    let p = &look.palette;
    let open = ui.data(|d| d.get_temp(id)) == Some(true);
    let arrow_width = 18.0;
    let each = (rect.width() - arrow_width) / 8.0;
    let mut out = None;
    let many = match (few, open) {
        (true, _) => 4,
        (_, true) => 32_u8,
        _ => 8,
    };
    for i in 0..many {
        let on = bits & (1_i64 << i) != 0;
        let number = (i + 1).to_string();
        let left = rect.left() + each * f32::from(i % 8);
        let top = rect.top() + 2.0 + ROW_HEIGHT * f32::from(i / 8);
        let cell = Rect::from_min_size(pos2(left, top), vec2(each, 22.0)).shrink2(vec2(1.0, 0.0));
        let response = ui.interact(cell, id.with(i), Sense::click());
        response
            .widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &number));
        let fill = match (on, response.hovered()) {
            (true, _) => p.accent_default,
            (false, true) => p.control_bg_hover,
            (false, false) => field_fill(p),
        };
        let ink = if on {
            p.text_on_accent
        } else {
            p.text_secondary
        };
        ui.painter()
            .rect_filled(cell, CornerRadius::same(5), color(fill));
        ui.painter().text(
            cell.center(),
            egui::Align2::CENTER_CENTER,
            number,
            FontId::new(if i < 9 { 11.0 } else { 10.0 }, look.strong.clone()),
            color(ink),
        );
        if response.clicked() {
            out = Some(bits ^ (1_i64 << i));
        }
    }
    if few {
        return out;
    }
    let arrow = Rect::from_min_size(
        pos2(rect.right() - arrow_width, rect.top() + 2.0),
        vec2(arrow_width, 22.0),
    );
    let response = ui.interact(arrow, id.with("more"), Sense::click());
    let words = tr(if open {
        "Fewer layers"
    } else {
        "All 32 layers"
    });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &words));
    // A layer set out of sight is told by the arrow.
    let hidden = !open && bits >> 8 != 0;
    let ink = if hidden {
        p.accent_default
    } else if response.hovered() {
        p.text_primary
    } else {
        p.text_tertiary
    };
    glyph::paint(
        ui,
        Rect::from_center_size(arrow.center(), vec2(14.0, 14.0)),
        if open {
            "chevron-down"
        } else {
            "chevron-right"
        },
        color(ink),
    );
    if response.on_hover_text(words).clicked() {
        ui.data_mut(|d| d.insert_temp(id, !open));
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_values_of_a_property_are_numbered_as_the_class_says() {
        let values = |o: &str| numbered(o).into_iter().map(|r| r.0).collect::<Vec<_>>();
        assert_eq!(values("Off,On,Auto"), ["0", "1", "2"]);
        assert_eq!(
            values("Custom:-1,Full Rect:15,Top Left:0,Top Right"),
            ["-1", "15", "0", "1"]
        );
        assert_eq!(values("Ellipsis (6+ Characters),Off"), ["0", "1"]);
    }

    use super::*;
    use crate::i18n;
    use orbe_editor::NODE_KINDS;

    fn all_kinds() -> Vec<(&'static str, bool)> {
        NODE_KINDS
            .iter()
            .flat_map(|k| [(*k, false), (*k, true)])
            .collect()
    }

    #[test]
    fn a_colour_is_picked_as_the_screen_shows_it() {
        let screen = [51.0 / 255.0, 140.0 / 255.0, 230.0 / 255.0, 0.5];
        let linear = colors::stored(screen);
        assert!(linear.g < 0.3, "stored in linear light: {linear:?}");
        assert_eq!(colors::on_screen(linear), screen);
    }

    #[test]
    fn every_class_in_the_table_gets_typed_fields_without_a_key_twice() {
        for class in orbe_classes::instantiable() {
            for root in [false, true] {
                let mut keys: Vec<&str> = Vec::new();
                let all = sections(class.name, root)
                    .into_iter()
                    .chain(generic_sections(class.name, root));
                for section in all {
                    for s in &section.specs {
                        keys.push(s.key);
                        let fits = match s.field {
                            Field::Rect => s.default.as_rect().is_some(),
                            Field::Bool => matches!(s.default, Variant::Bool(_)),
                            Field::IntChoice(_) | Field::Layers => {
                                matches!(s.default, Variant::Int(_))
                            }
                            Field::Int | Field::Enum(_) => matches!(s.default, Variant::Int(_)),
                            Field::Float { .. } | Field::Span { .. } | Field::Angle => {
                                matches!(s.default, Variant::Float(_))
                            }
                            Field::Vec2 => matches!(s.default, Variant::Vec2(_)),
                            Field::Vec3 | Field::Euler => matches!(s.default, Variant::Vec3(_)),
                            Field::Color => matches!(s.default, Variant::Color(_)),
                            Field::List(_) | Field::Ramp | Field::Curve | Field::Motions => {
                                matches!(s.default, Variant::Array(_))
                            }
                            Field::Runs => matches!(s.default, Variant::Dict(_)),
                            Field::Text
                            | Field::File(_)
                            | Field::Model(_)
                            | Field::Choice(_)
                            | Field::Pick(_)
                            | Field::Body
                            | Field::Emitter
                            | Field::Shape
                            | Field::Place
                            | Field::Clip
                            | Field::Bone
                            | Field::Bus => {
                                matches!(s.default, Variant::Str(_))
                            }
                        };
                        assert!(fits, "{}.{}", class.name, s.key);
                    }
                }
                let n = keys.len();
                keys.sort_unstable();
                keys.dedup();
                assert_eq!(keys.len(), n, "{} lists a property twice", class.name);
            }
        }
    }

    #[test]
    fn a_model_lends_its_animations_once() {
        let list =
            |files: &[&str]| -> Vec<Variant> { files.iter().map(|f| Variant::from(*f)).collect() };
        let now = list(&["a.glb", "b.glb"]);
        for (i, chose, then) in [
            (2, "c.glb", &["a.glb", "b.glb", "c.glb"][..]),
            (0, "c.glb", &["c.glb", "b.glb"]),
            (0, "", &["b.glb"]),
            (0, "b.glb", &["b.glb"]),
            (2, "a.glb", &["a.glb", "b.glb"]),
            (2, "", &["a.glb", "b.glb"]),
        ] {
            assert_eq!(relisted(&now, i, chose.into()), list(then), "{i} {chose}");
        }
    }

    #[test]
    fn lists_say_what_they_hold() {
        assert_eq!(Item::of("PackedVector2Array()"), Some(Item::Vec2));
        assert_eq!(Item::of("Array[int]([])"), Some(Item::Int));
        assert_eq!(Item::of("PackedStringArray()"), Some(Item::Text));
        assert_eq!(Item::of("Array[Texture2D]([])"), None);
        assert_eq!(Item::of("Transform2D(1, 0, 0, 1, 0, 0)"), None);
        assert_eq!(Item::of("PackedColorArray()"), Some(Item::Color));
        let listed = polygon_section()
            .specs
            .iter()
            .any(|s| s.key == "vertex_colors" && s.field == Field::List(Item::Color));
        assert!(listed, "vertex colours");
    }

    #[test]
    fn layer_sets_are_ticked_and_plain_numbers_are_typed() {
        for name in [
            "collision_mask",
            "layers",
            "light_cull_mask",
            "avoidance_layers",
        ] {
            assert!(is_layer_set(name), "{name}");
        }
        for name in ["layer", "button_mask", "z_index", "justification_flags"] {
            assert!(!is_layer_set(name), "{name}");
        }
    }

    #[test]
    fn a_button_shows_what_its_ancestors_declare_after_what_it_adds() {
        let first = arranged("Button", false);
        let first: Vec<(&str, bool)> = first.iter().map(|(s, open)| (s.title, *open)).collect();
        assert_eq!(
            first.get(..3),
            Some(&[("Button", true), ("BaseButton", false), ("Layout", true)][..])
        );
        assert!(first.contains(&("Theme", false)));
        let titles: Vec<&str> = generic_sections("Button", false)
            .iter()
            .map(|s| s.title)
            .collect();
        assert_eq!(titles.first(), Some(&"Button"));
        assert_eq!(
            titles.get(1..),
            Some(
                &[
                    "BaseButton",
                    "Layout",
                    "Anchors",
                    "Offsets",
                    "In its container",
                    "Mouse",
                    "Keyboard focus",
                    "Appearance",
                    "Behaviour",
                    crate::named::IDLE,
                ][..]
            )
        );
        let keys = known("Button", false);
        assert!(keys.contains(&"text") && keys.contains(&"custom_minimum_size"));
    }

    #[test]
    fn every_default_is_of_the_type_its_field_edits() {
        for (kind, root) in all_kinds() {
            for section in sections(kind, root) {
                for s in &section.specs {
                    let fits = match s.field {
                        Field::Rect => s.default.as_rect().is_some(),
                        Field::Bool => matches!(s.default, Variant::Bool(_)),
                        Field::Int | Field::Enum(_) => matches!(s.default, Variant::Int(_)),
                        Field::Float { .. } | Field::Span { .. } | Field::Angle => {
                            matches!(s.default, Variant::Float(_))
                        }
                        Field::Vec2 => matches!(s.default, Variant::Vec2(_)),
                        Field::Vec3 | Field::Euler => matches!(s.default, Variant::Vec3(_)),
                        Field::Color => matches!(s.default, Variant::Color(_)),
                        Field::Text
                        | Field::File(_)
                        | Field::Model(_)
                        | Field::Choice(_)
                        | Field::Pick(_)
                        | Field::Body
                        | Field::Emitter
                        | Field::Shape
                        | Field::Place
                        | Field::Clip
                        | Field::Bone
                        | Field::Bus => {
                            matches!(s.default, Variant::Str(_))
                        }
                        Field::IntChoice(_) | Field::Layers => matches!(s.default, Variant::Int(_)),
                        Field::List(_) | Field::Ramp | Field::Curve | Field::Motions => {
                            matches!(s.default, Variant::Array(_))
                        }
                        Field::Runs => matches!(s.default, Variant::Dict(_)),
                    };
                    assert!(fits, "{kind}.{} has a default of another type", s.key);
                }
            }
        }
    }

    #[test]
    fn no_key_is_listed_twice_for_one_kind() {
        for (kind, root) in all_kinds() {
            let mut keys = known(kind, root);
            let n = keys.len();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), n, "{kind} lists a property twice");
        }
    }

    #[test]
    fn every_text_the_inspector_shows_has_its_spanish() {
        for (kind, root) in all_kinds() {
            for section in sections(kind, root) {
                assert!(i18n::is_translated(section.title), "{}", section.title);
                for s in &section.specs {
                    assert!(i18n::is_translated(s.label), "{}", s.label);
                    if let Field::Choice(options)
                    | Field::IntChoice(options)
                    | Field::Pick(options) = s.field
                    {
                        for (_, name) in options {
                            // A size in figures reads the same in every language.
                            let said = name.contains(char::is_alphabetic);
                            assert!(!said || i18n::is_translated(name), "{name}");
                        }
                    }
                }
            }
        }
        for text in ["The scene", "Reset", "More properties", "Add property"] {
            assert!(i18n::is_translated(text), "{text}");
        }
    }

    #[test]
    fn the_space_family_has_a_transform_in_degrees_and_the_flat_one_in_radians() {
        let space = sections("MeshInstance3D", false);
        let rotation = space
            .iter()
            .flat_map(|s| &s.specs)
            .find(|s| s.key == "rotation");
        assert_eq!(rotation.map(|s| s.field), Some(Field::Euler));
        let flat = sections("Sprite2D", false);
        let rotation = flat
            .iter()
            .flat_map(|s| &s.specs)
            .find(|s| s.key == "rotation");
        assert_eq!(rotation.map(|s| s.field), Some(Field::Angle));
        assert!(sections("Node", false).is_empty());
    }

    #[test]
    fn a_soft_body_shows_the_measures_of_its_mesh_and_what_it_is_like() {
        let all = known("SoftBody3D", false);
        for key in ["mesh", "pins", "wind", "friction", "albedo"] {
            assert!(all.contains(&key), "{key}");
        }
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let h = t.add_child(t.root(), "Ball", "SoftBody3D").unwrap();
        t.set_property(h, "mesh", Variant::Str("sphere".into()))
            .unwrap();
        assert!(relevant("SoftBody3D", "radius", &t, h));
        assert!(!relevant("SoftBody3D", "size", &t, h));
        assert!(relevant("SoftBody3D", "friction", &t, h));
    }

    #[test]
    fn scene_settings_belong_to_the_root_only() {
        assert!(known("Node3D", true).contains(&"ambient"));
        assert!(!known("Node3D", false).contains(&"ambient"));
        assert!(known("Node2D", true).contains(&"gravity"));
        assert!(!known("MeshInstance3D", false).contains(&"ambient"));
    }

    #[test]
    fn a_stored_value_of_another_type_is_shown_as_the_default() {
        let default = Variant::Float(1.0);
        let field = between(0.0, 1.0, 0.1);
        assert_eq!(shown(field, &Variant::Str("x".into()), &default), default);
        assert_eq!(
            shown(field, &Variant::Float(0.25), &default),
            Variant::Float(0.25)
        );
        assert_eq!(
            shown(Field::Vec2, &Variant::Float(3.0), &Variant::Nil),
            Variant::Float(3.0)
        );
        assert_eq!(pair(&Variant::Float(3.0)), Some([3.0, 3.0]));
    }

    #[test]
    fn every_light_has_shadows_and_only_one_name_for_its_colour() {
        for kind in [
            "DirectionalLight3D",
            "OmniLight3D",
            "SpotLight3D",
            "AreaLight3D",
        ] {
            let keys = known(kind, false);
            assert!(keys.contains(&"shadow_enabled") && keys.contains(&"energy"));
            assert!(!keys.contains(&"light_color") && !keys.contains(&"light_energy"));
        }
        assert!(known("SpotLight3D", false).contains(&"spot_angle"));
        let throws = |kind| {
            let specs = light_section(kind).specs;
            specs.iter().any(|s| s.key == "light_projector")
        };
        assert!(throws("SpotLight3D") && throws("OmniLight3D"));
        assert!(!throws("DirectionalLight3D") && !throws("AreaLight3D"));
    }
}
