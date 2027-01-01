// SPDX-License-Identifier: MIT
//! What grows over a terrain (`Scatter3D`) in the editor: how each plant usually grows, what the
//! inspector shows of it, and the pictures it is chosen by.

use crate::i18n::tr;
use crate::inspector::{between, layer_set, spec, Field, Section, Spec};
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use orbe_core::{Handle, Variant};
use orbe_land::{Plant, Scatter, SCATTER};
use orbe_math::Color;
use orbe_scene::{Node, SceneError, SceneTree};

/// The side of the picture of a plant, in pixels: twice what is shown, for sharp screens.
const SIDE: u32 = 96;

/// As high and as deep as grounds go.
const MOST: f64 = 4096.0;

/// What a plant is called.
pub(crate) fn name(plant: Plant) -> &'static str {
    match plant {
        Plant::Grass => "Grass",
        Plant::Flowers => "Flowers",
        Plant::Bush => "Bushes",
        Plant::Tree => "Trees",
        Plant::Fir => "Firs",
        Plant::Stone => "Stones",
    }
}

/// The colour `#rrggbb` as nodes keep it.
pub(crate) fn shade(hex: u32) -> Color {
    let part = |by: u32| f64::from((hex >> by) & 255) / 255.0;
    let linear = |v: f64| match v <= 0.040_45 {
        true => v / 12.92,
        false => ((v + 0.055) / 1.055).powf(2.4),
    };
    let tidy = |by: u32| ((linear(part(by)) * 1e4).round() / 1e4) as f32;
    Color::new(tidy(16), tidy(8), tidy(0), 1.0)
}

/// The usual colours of a plant.
fn colors(plant: Plant) -> [Color; 2] {
    let (leaf, other) = match plant {
        Plant::Grass => return [orbe_render3d::LEAF, orbe_render3d::OTHER],
        Plant::Flowers => (0x5f_80_38, 0xe0_a8_2e),
        Plant::Bush => (0x55_70_2f, 0x6b_52_40),
        Plant::Tree => (0x5d_7a_35, 0x6b_52_40),
        Plant::Fir => (0x3c_5a_38, 0x5a_45_35),
        Plant::Stone => (0x8b_87_7f, 0x8b_87_7f),
    };
    [shade(leaf), shade(other)]
}

/// How a plant usually grows.
fn usual(plant: Plant) -> Vec<(&'static str, Variant)> {
    // How many over 100 m², from how far they are seen, and how much they gather, lean with the
    // ground and stand steep places.
    let (density, distance, clumps, lean, steepest) = match plant {
        Plant::Grass => (1200.0, 60.0, 0.4, 0.5, 35.0),
        Plant::Flowers => (60.0, 60.0, 0.8, 0.3, 35.0),
        Plant::Bush => (1.2, 150.0, 0.7, 0.3, 40.0),
        Plant::Tree => (0.6, 400.0, 0.6, 0.05, 30.0),
        Plant::Fir => (0.8, 400.0, 0.6, 0.05, 38.0),
        Plant::Stone => (0.8, 150.0, 0.7, 1.0, 60.0),
    };
    // Stones lie on every layer, rock included.
    let grounds = if plant == Plant::Stone { 15 } else { 1 };
    let [leaf, other] = colors(plant);
    let trunk = plant.trunk();
    let (radius, tall) = trunk.unwrap_or((0.25, 3.0));
    let float = |v: f32| Variant::Float((f64::from(v) * 100.0).round() / 100.0);
    vec![
        ("density", Variant::Float(density)),
        ("distance", Variant::Float(distance)),
        ("clumps", Variant::Float(clumps)),
        ("lean", Variant::Float(lean)),
        ("steepest", Variant::Float(steepest)),
        ("grounds", Variant::Int(grounds)),
        ("leaf_color", Variant::Color(leaf)),
        ("other_color", Variant::Color(other)),
        ("use_collision", Variant::Bool(trunk.is_some())),
        ("collision_radius", float(radius)),
        ("collision_height", float(tall)),
    ]
}

/// What else changes when `h` is made to sow the plant `n`: all goes to how that one grows.
pub(crate) fn turned(tree: &SceneTree, h: Handle<Node>, n: i64) -> Vec<(&'static str, Variant)> {
    let plant = usize::try_from(n).ok().and_then(|n| Plant::ALL.get(n));
    match (plant, tree.node(h).map(Node::kind)) {
        (Some(plant), Some(SCATTER)) => usual(*plant),
        _ => Vec::new(),
    }
}

/// What sows `plant` over the terrain `ground` already.
pub(crate) fn sower(tree: &SceneTree, ground: Handle<Node>, plant: Plant) -> Option<Handle<Node>> {
    let children = tree.node(ground)?.children();
    children.iter().copied().find(|&h| {
        orbe_land::sown_on(tree, h) == Some(ground)
            && orbe_land::seeds(tree, h).is_empty()
            && Scatter::of(tree, h).plant == plant
    })
}

/// A tree whose only child sows `plant` as it usually grows.
pub(crate) fn branch(plant: Plant) -> Result<SceneTree, SceneError> {
    let mut set = SceneTree::new("Plants", "Node3D")?;
    let node = set.add_child(set.root(), &tr(name(plant)), SCATTER)?;
    let n = Plant::ALL.iter().position(|p| *p == plant).unwrap_or(0);
    set.set_property(node, "plant", Variant::Int(n as i64))?;
    for (key, value) in usual(plant) {
        set.set_property(node, key, value)?;
    }
    Ok(set)
}

/// A picture of each plant.
pub(crate) fn pictures(ctx: &Context) -> Vec<TextureHandle> {
    let none = Color::new(0.0, 0.0, 0.0, 0.0);
    let all = Plant::ALL.into_iter().map(|plant| {
        let scene = orbe_render3d::portrait(plant, colors(plant));
        let image = orbe_render3d::render3d(&scene, SIDE, SIDE, none).ok();
        let size = [SIDE as usize, SIDE as usize];
        let image = match image {
            Some(image) => ColorImage::from_rgba_unmultiplied(size, image.pixels()),
            None => ColorImage::filled(size, egui::Color32::TRANSPARENT),
        };
        ctx.load_texture(name(plant), image, TextureOptions::LINEAR)
    });
    all.collect()
}

/// Whether a field of the scatter `h` does something as it is.
pub(crate) fn relevant(key: &str, tree: &SceneTree, h: Handle<Node>) -> bool {
    let own = orbe_land::seeds(tree, h).is_empty();
    let plant = Scatter::of(tree, h).plant;
    match key {
        // The ground says where they are.
        "position" | "rotation" | "scale" => false,
        "plant" | "leaf_color" => own,
        "other_color" => own && !matches!(plant, Plant::Grass | Plant::Bush | Plant::Stone),
        "wind" => own && plant != Plant::Stone,
        "collision_radius" | "collision_height" | "collision_layer" | "collision_mask" => {
            tree.property(h, "use_collision") == Some(&Variant::Bool(true))
        }
        _ => true,
    }
}

/// What the inspector shows of a scatter.
pub(crate) fn sections() -> Vec<Section> {
    let like = Scatter::default();
    let number = |key, label, field, usual: f32| -> Spec {
        let usual = (f64::from(usual) * 100.0).round() / 100.0;
        spec(key, label, field, Variant::Float(usual))
    };
    let part = || between(0.0, 1.0, 0.005);
    let high = || between(-MOST, MOST, 0.25);
    vec![
        Section {
            title: "Plants",
            specs: vec![
                spec(
                    "plant",
                    "Plant",
                    Field::Enum("Grass,Flowers,Bushes,Trees,Firs,Stones"),
                    Variant::Int(0),
                ),
                number(
                    "density",
                    "On 100 m²",
                    between(0.0, 4000.0, 0.1),
                    like.density,
                ),
                number("size", "Size", between(0.01, 100.0, 0.01), like.size),
                number("size_variety", "Variety", part(), like.variety),
                number("clumps", "In groups", part(), like.clumps),
                number("lean", "Lean", part(), like.lean),
                number("wind", "Wind", between(0.0, 4.0, 0.01), 1.0),
                spec(
                    "leaf_color",
                    "Colour",
                    Field::Color,
                    Variant::Color(orbe_render3d::LEAF),
                ),
                spec(
                    "other_color",
                    "Second colour",
                    Field::Color,
                    Variant::Color(orbe_render3d::OTHER),
                ),
                number(
                    "distance",
                    "Seen up to",
                    between(1.0, 10_000.0, 1.0),
                    like.distance,
                ),
                spec("seed", "Seed", Field::Int, Variant::Int(1)),
            ],
        },
        Section {
            title: "Where they grow",
            specs: vec![
                layer_set("grounds", "On layers", 1),
                number(
                    "steepest",
                    "Slope up to",
                    between(0.0, 90.0, 0.5),
                    like.steepest,
                ),
                number("lowest", "From height", high(), like.heights.0),
                number("highest", "Up to height", high(), like.heights.1),
            ],
        },
        Section {
            title: "Collision",
            specs: vec![
                spec("use_collision", "Solid", Field::Bool, Variant::Bool(false)),
                number(
                    "collision_radius",
                    "Radius",
                    between(0.01, 100.0, 0.01),
                    0.25,
                ),
                number(
                    "collision_height",
                    "Height",
                    between(0.01, 100.0, 0.02),
                    3.0,
                ),
                layer_set("collision_layer", "Is on", 1),
                layer_set("collision_mask", "Looks at", 1),
            ],
        },
    ]
}
