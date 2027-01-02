// SPDX-License-Identifier: MIT
//! The tiles of an imported layer. The original engine keeps them as bytes and describes their
//! sheet in a tile set resource; Orbe's layers hold both as properties.

use crate::animations::Notes;
use crate::bodies::{number, used, Resources, Values};
use crate::import::SubResource;
use orbe_core::{base64, Variant};
use orbe_math::Vec2;
use std::collections::BTreeMap;

/// Bytes of one cell: column, row, source, sheet column, sheet row and variant.
const CELL: usize = 12;
/// Most cells a layer takes, as many as Orbe's layers hold.
const MOST: usize = 65_536;
/// Bits of a variant that mirror or transpose its tile.
const TURNED: u16 = 0x7000;

/// The bytes of a `PackedByteArray`, listed as numbers (binary files) or kept as written text:
/// a list of numbers or one base64 string.
fn bytes(value: &Variant) -> Option<Vec<u8>> {
    match value {
        Variant::Array(items) if items.len() <= MOST * CELL + 2 => items
            .iter()
            .map(|v| match v {
                Variant::Int(i) => u8::try_from(*i).ok(),
                _ => None,
            })
            .collect(),
        Variant::Dict(d) => {
            let Some(Variant::Str(text)) = d.get("$raw") else {
                return None;
            };
            let inside = text
                .strip_prefix("PackedByteArray(")?
                .strip_suffix(')')?
                .trim();
            if inside.len() > MOST * CELL * 5 {
                return None;
            }
            if let Some(quoted) = inside.strip_prefix('"') {
                return base64::decode(quoted.strip_suffix('"')?);
            }
            if inside.is_empty() {
                return Some(Vec::new());
            }
            inside.split(',').map(|n| n.trim().parse().ok()).collect()
        }
        _ => None,
    }
}

/// The source of a tile set whose number is `id`.
fn source<'a>(set: &SubResource, id: u16, resources: &'a Resources) -> Option<&'a SubResource> {
    set.properties
        .get(&format!("sources/{id}"))
        .and_then(|v| used(v, resources))
        .filter(|s| s.kind == "TileSetAtlasSource")
}

fn size(resource: &SubResource, key: &str) -> Vec2 {
    match resource.properties.get(key) {
        Some(Variant::Vec2(v)) => *v,
        _ => Vec2::new(16.0, 16.0),
    }
}

/// The sides a land may go on by, in the order `orbe-tiles` keeps them.
const SIDES: [&str; 8] = [
    "top_side",
    "top_right_corner",
    "right_side",
    "bottom_right_corner",
    "bottom_side",
    "bottom_left_corner",
    "left_side",
    "top_left_corner",
];
/// Most lands of one sheet.
const LANDS: i64 = 8;

/// What each tile of a sheet does, as `orbe-tiles` keeps it, and whether some of them block.
fn rules(atlas: &SubResource, tile: Vec2, notes: &mut Notes) -> (BTreeMap<String, Variant>, bool) {
    // The properties of each tile, by its place in the sheet: `3:1/animation_columns` and,
    // of its first variant, `3:1/0/terrain`.
    let mut tiles: BTreeMap<(u16, u16), BTreeMap<&str, &Variant>> = BTreeMap::new();
    for (key, value) in &atlas.properties {
        let Some((place, rest)) = key.split_once('/') else {
            continue;
        };
        let place = place.split_once(':');
        let Some((Ok(x), Ok(y))) = place.map(|(x, y)| (x.parse(), y.parse())) else {
            continue;
        };
        if tiles.len() < MOST || tiles.contains_key(&(x, y)) {
            let rest = rest.strip_prefix("0/").unwrap_or(rest);
            tiles.entry((x, y)).or_default().insert(rest, value);
        }
    }
    let is_shape = |key: &str| key.starts_with("physics_layer_") && key.ends_with("/points");
    let solid = tiles.values().flat_map(|t| t.keys()).any(|k| is_shape(k));
    let int = |v: Option<&&Variant>| v.and_then(|v| number(v)).map(|n| n as i64);
    let mut out = BTreeMap::new();
    for ((x, y), told) in &tiles {
        let mut rule = BTreeMap::new();
        let shapes: Vec<(&str, Vec<Vec2>)> = told
            .iter()
            .filter(|(key, _)| is_shape(key))
            .map(|(key, value)| (key.trim_end_matches("points"), corners(value)))
            .filter(|(_, corners)| corners.len() >= 3)
            .collect();
        if shapes.len() > 1 {
            notes.say("a tile with several shapes blocks with the first one".into());
        }
        match shapes.first() {
            Some((of, corners)) => {
                let share = |v: f32, whole: f32| f64::from((v / whole + 0.5).clamp(0.0, 1.0));
                let flat: Vec<f64> = corners
                    .iter()
                    .flat_map(|p| [share(p.x, tile.x), share(p.y, tile.y)])
                    .collect();
                if !whole(&flat) {
                    let flat = flat.into_iter().map(Variant::Float).collect();
                    rule.insert("blocks", Variant::Array(flat));
                }
                if told.get(format!("{of}one_way").as_str()) == Some(&&Variant::Bool(true)) {
                    rule.insert("one_way", Variant::Bool(true));
                }
            }
            None if solid => {
                rule.insert("blocks", Variant::Bool(false));
            }
            None => {}
        }
        let frames = int(told.get("animation_frames_count")).unwrap_or(1);
        if frames > 1 {
            let columns = int(told.get("animation_columns")).unwrap_or(0);
            if (columns != 0 && columns < frames) || told.contains_key("animation_separation") {
                notes.say("a moving tile takes its pictures from one row, side by side".into());
            }
            let real = |key: &str| told.get(key).and_then(|v| number(v)).filter(|n| *n > 0.0);
            let speed = real("animation_speed").unwrap_or(1.0);
            let each = real("animation_frame_0/duration").unwrap_or(1.0);
            rule.insert("frames", Variant::Int(frames));
            rule.insert("rate", Variant::Float(speed / each));
        }
        let set = int(told.get("terrain_set")).unwrap_or(-1);
        let terrain = int(told.get("terrain")).unwrap_or(-1);
        if terrain >= 0 && set == 0 && terrain < LANDS {
            rule.insert("land", Variant::Int(terrain + 1));
            let joins = SIDES
                .iter()
                .enumerate()
                .filter(|(_, side)| {
                    int(told.get(format!("terrains_peering_bit/{side}").as_str())) == Some(terrain)
                })
                .fold(0, |all, (i, _)| all | 1i64 << i);
            rule.insert("joins", Variant::Int(joins));
        } else if terrain >= 0 {
            notes.say("only the first eight terrains of a sheet's first set are kept".into());
        }
        if !rule.is_empty() {
            let rule = rule.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
            out.insert(format!("{x},{y}"), Variant::Dict(rule));
        }
    }
    (out, solid)
}

/// The corners of a shape, from the middle of its tile.
fn corners(value: &Variant) -> Vec<Vec2> {
    let Variant::Array(items) = value else {
        return Vec::new();
    };
    let corner = |v: &Variant| match v {
        Variant::Vec2(p) if p.is_finite() => Some(*p),
        _ => None,
    };
    items
        .iter()
        .map(corner)
        .collect::<Option<_>>()
        .unwrap_or_default()
}

/// Whether these corners, across and down, are those of the whole tile.
fn whole(flat: &[f64]) -> bool {
    let pairs = flat.as_chunks::<2>().0;
    pairs.len() == 4
        && [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
            .iter()
            .all(|c| pairs.contains(c))
}

/// The `cells`, `texture`, `tile_size`, `tile_rules` and `solid` of a layer, from its `tile_map_data` and its
/// tile set. What cannot be kept is told to `notes`.
pub(crate) fn layer(
    data: &Variant,
    set: Option<&Variant>,
    resources: &Resources,
    notes: &mut Notes,
) -> Option<Values> {
    let data = bytes(data)?;
    let cells: Vec<[u16; 6]> = data
        .get(2..)
        .unwrap_or(&[])
        .as_chunks::<CELL>()
        .0
        .iter()
        .take(MOST)
        .filter_map(|c| {
            let mut words = c.as_chunks::<2>().0.iter().map(|w| u16::from_le_bytes(*w));
            let mut next = || words.next();
            Some([next()?, next()?, next()?, next()?, next()?, next()?])
        })
        .collect();
    // Orbe draws one sheet per layer: the one most cells come from.
    let mut uses: BTreeMap<u16, usize> = BTreeMap::new();
    for [_, _, from, ..] in &cells {
        *uses.entry(*from).or_default() += 1;
    }
    let main = uses.iter().max_by_key(|(_, n)| **n).map(|(id, _)| *id);
    if uses.len() > 1 {
        notes.say("a tile layer draws from several sheets; only the most used one is kept".into());
    }
    let kept = cells
        .iter()
        .filter(|c| Some(c[2]) == main)
        .flat_map(|&[x, y, _, ax, ay, turned]| {
            // Cells left of or above the origin have negative numbers.
            let signed = |v: u16| i64::from(i16::from_le_bytes(v.to_le_bytes()));
            // `orbe-tiles` keeps how a tile is turned in the same bits of its sheet column.
            let column = (ax & !TURNED) | (turned & TURNED);
            [signed(x), signed(y), i64::from(column), i64::from(ay)].map(Variant::Int)
        })
        .collect();
    let mut out: Values = vec![("cells", Variant::Array(kept))];
    let Some(set) = set.and_then(|v| used(v, resources)) else {
        notes.say("the tile set of a layer is in its own file and was not read".into());
        return Some(out);
    };
    let tile = size(set, "tile_size");
    out.push(("tile_size", Variant::Vec2(tile)));
    if let Some(atlas) = main.and_then(|id| source(set, id, resources)) {
        if let Some(Variant::Dict(d)) = atlas.properties.get("texture") {
            if let Some(Variant::Str(path)) = d.get("$ext") {
                out.push(("texture", Variant::Str(path.clone())));
            }
        }
        if size(atlas, "texture_region_size") != tile
            || atlas.properties.contains_key("margins")
            || atlas.properties.contains_key("separation")
        {
            notes.say("a tile sheet with margins, gaps or its own region size may look off".into());
        }
        let (rules, solid) = rules(atlas, tile, notes);
        if !rules.is_empty() {
            out.push(("tile_rules", Variant::Dict(rules)));
        }
        if solid {
            out.push(("solid", Variant::Bool(true)));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use crate::{import_scene, resources_to_properties};
    use orbe_core::Variant;
    use orbe_math::Vec2;

    fn cell(x: i16, y: i16, source: u16, ax: u16, ay: u16) -> String {
        [x as u16, y as u16, source, ax, ay, 0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .map(|b| b.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    }

    #[test]
    fn a_painted_layer_keeps_its_tiles_and_its_sheet() {
        let data = format!("0, 0, {}, {}", cell(-1, 2, 0, 3, 1), cell(4, 0, 0, 0, 0));
        let mut s = import_scene(&format!(
            "[gd_scene format=3]\n\
             [ext_resource type=\"Texture2D\" path=\"res://sheet.png\" id=\"1\"]\n\
             [sub_resource type=\"TileSetAtlasSource\" id=\"a\"]\n\
             texture = ExtResource(\"1\")\n\
             texture_region_size = Vector2i(8, 8)\n\
             0:0/0 = 0\n\
             0:0/0/physics_layer_0/polygon_0/points = PackedVector2Array(-4, 4, 4, -4, 4, 4)\n\
             0:0/0/physics_layer_0/polygon_0/one_way = true\n\
             1:0/0 = 0\n\
             1:0/0/physics_layer_0/polygon_0/points = PackedVector2Array(-4, -4, 4, -4, 4, 4, -4, 4)\n\
             3:1/animation_frames_count = 4\n\
             3:1/animation_speed = 5.0\n\
             3:1/0 = 0\n\
             3:1/0/terrain_set = 0\n\
             3:1/0/terrain = 1\n\
             3:1/0/terrains_peering_bit/right_side = 1\n\
             3:1/0/terrains_peering_bit/bottom_side = 0\n\
             [sub_resource type=\"TileSet\" id=\"t\"]\n\
             tile_size = Vector2i(8, 8)\n\
             sources/0 = SubResource(\"a\")\n\
             [node name=\"Root\" type=\"Node2D\"]\n\
             [node name=\"Ground\" type=\"TileMapLayer\" parent=\".\"]\n\
             tile_map_data = PackedByteArray({data})\n\
             tile_set = SubResource(\"t\")\n"
        ))
        .unwrap();
        let notes = resources_to_properties(&mut s.tree, &s.sub_resources);
        let t = s.tree;
        let h = t.find(t.root(), "Ground").unwrap();
        let read = |key: &str| t.property(h, key);
        assert_eq!(
            read("cells"),
            Some(&Variant::Array(
                [-1, 2, 3, 1, 4, 0, 0, 0].map(Variant::Int).to_vec()
            ))
        );
        assert_eq!(read("tile_size"), Some(&Variant::Vec2(Vec2::new(8.0, 8.0))));
        assert_eq!(read("texture"), Some(&Variant::from("res://sheet.png")));
        assert_eq!(read("solid"), Some(&Variant::Bool(true)));
        let rule = |items: &[(&str, Variant)]| {
            Variant::Dict(
                items
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.clone()))
                    .collect(),
            )
        };
        let ramp = [0.0, 1.0, 1.0, 0.0, 1.0, 1.0].map(Variant::Float).to_vec();
        // The tile at 1, 0 blocks whole, as a plain one does.
        let rules = rule(&[
            (
                "0,0",
                rule(&[
                    ("blocks", Variant::Array(ramp)),
                    ("one_way", Variant::Bool(true)),
                ]),
            ),
            (
                "3,1",
                rule(&[
                    ("blocks", Variant::Bool(false)),
                    ("frames", Variant::Int(4)),
                    ("rate", Variant::Float(5.0)),
                    ("land", Variant::Int(2)),
                    ("joins", Variant::Int(4)),
                ]),
            ),
        ]);
        assert_eq!(read("tile_rules"), Some(&rules));
        assert_eq!(read("tile_map_data"), None);
        assert_eq!(read("tile_set"), None);
        assert!(notes.is_empty(), "{notes:?}");
    }

    #[test]
    fn a_turned_tile_keeps_how_it_is_turned() {
        let mut bytes = vec![0, 0];
        for v in [1u16, 0, 0, 2, 1, 0x5000] {
            bytes.extend(v.to_le_bytes());
        }
        let data = Variant::Dict(
            [(
                "$raw".to_string(),
                Variant::Str(format!(
                    "PackedByteArray({})",
                    bytes
                        .iter()
                        .map(u8::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
            )]
            .into_iter()
            .collect(),
        );
        let out = super::layer(
            &data,
            None,
            &Default::default(),
            &mut crate::animations::Notes::new(),
        )
        .unwrap();
        let column = i64::from(2u16 | 0x5000);
        assert_eq!(
            out.first(),
            Some(&(
                "cells",
                Variant::Array([1, 0, column, 1].map(Variant::Int).to_vec())
            ))
        );
    }

    #[test]
    fn bytes_are_read_from_base64_too() {
        let raw = Variant::Dict(
            [(
                "$raw".to_string(),
                Variant::from("PackedByteArray(\"AAAB\")"),
            )]
            .into(),
        );
        assert_eq!(super::bytes(&raw), Some(vec![0, 0, 1]));
    }
}
