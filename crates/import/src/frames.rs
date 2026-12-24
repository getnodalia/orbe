// SPDX-License-Identifier: MIT
//! The named runs of an imported `AnimatedSprite2D`. The original engine keeps them in a resource
//! of pictures, each often a cut of one sheet; Orbe's sprites keep them in their `animations`.

use crate::animations::Notes;
use crate::bodies::{used, Resources, Values};
use orbe_core::Variant;
use std::collections::BTreeMap;

/// Most runs and most pictures of one run.
const MOST_RUNS: usize = 256;
const MOST_FRAMES: usize = 4096;

fn path(value: &Variant) -> Option<&str> {
    match value {
        Variant::Dict(d) => match d.get("$ext") {
            Some(Variant::Str(path)) => Some(path),
            _ => None,
        },
        _ => None,
    }
}

/// The picture a frame names: its file, and the part of it when it is a cut of a sheet.
fn picture(value: &Variant, resources: &Resources) -> Option<BTreeMap<String, Variant>> {
    let mut shot = BTreeMap::new();
    if let Some(file) = path(value) {
        shot.insert("texture".to_string(), Variant::from(file));
        return Some(shot);
    }
    let cut = used(value, resources).filter(|r| r.kind == "AtlasTexture")?;
    let file = cut.properties.get("atlas").and_then(path)?;
    let region = cut
        .properties
        .get("region")
        .filter(|r| r.as_rect().is_some())?;
    shot.insert("texture".to_string(), Variant::from(file));
    shot.insert("region".to_string(), region.clone());
    Some(shot)
}

fn number(value: Option<&Variant>, default: f64) -> f64 {
    match value {
        Some(Variant::Float(f)) if f.is_finite() => *f,
        Some(Variant::Int(i)) => *i as f64,
        _ => default,
    }
}

/// The `animations` of a sprite from its frames resource, and what it shows before it plays.
/// `animation` and `autoplay` are the ones the node names.
pub(crate) fn sprite(
    frames: &Variant,
    animation: Option<&Variant>,
    autoplay: Option<&Variant>,
    resources: &Resources,
    notes: &mut Notes,
) -> Option<Values> {
    let resource = used(frames, resources).filter(|r| r.kind == "SpriteFrames")?;
    let Some(Variant::Array(list)) = resource.properties.get("animations") else {
        return None;
    };
    let mut runs = BTreeMap::new();
    let mut lost = false;
    for entry in list.iter().take(MOST_RUNS) {
        let Variant::Dict(entry) = entry else {
            continue;
        };
        let Some(Variant::Str(name)) = entry.get("name") else {
            continue;
        };
        let Some(Variant::Array(all)) = entry.get("frames") else {
            continue;
        };
        let mut shots = Vec::new();
        for frame in all.iter().take(MOST_FRAMES) {
            let Variant::Dict(frame) = frame else {
                continue;
            };
            let Some(mut shot) = frame.get("texture").and_then(|t| picture(t, resources)) else {
                lost = true;
                continue;
            };
            let time = number(frame.get("duration"), 1.0);
            if time != 1.0 {
                shot.insert("time".to_string(), Variant::Float(time));
            }
            shots.push(Variant::Dict(shot));
        }
        if shots.is_empty() {
            continue;
        }
        let looping = !matches!(
            entry.get("loop"),
            Some(Variant::Bool(false) | Variant::Int(0))
        );
        let run: BTreeMap<String, Variant> = [
            ("frames".to_string(), Variant::Array(shots)),
            (
                "fps".to_string(),
                Variant::Float(number(entry.get("speed"), 5.0)),
            ),
            ("loop".to_string(), Variant::Bool(looping)),
        ]
        .into();
        runs.insert(name.clone(), Variant::Dict(run));
    }
    if lost {
        notes.say("some sprite frames are pictures kept inside the file and were left out".into());
    }
    let text = |v: Option<&Variant>| match v {
        Some(Variant::Str(s)) if !s.is_empty() => Some(s.clone()),
        _ => None,
    };
    let started = text(autoplay).filter(|name| runs.contains_key(name));
    let shown = started
        .clone()
        .or_else(|| text(animation))
        .or_else(|| Some("default".to_string()))
        .filter(|name| runs.contains_key(name))
        .or_else(|| runs.keys().next().cloned())?;
    let mut out: Values = Vec::new();
    if let Some(Variant::Dict(run)) = runs.get(&shown) {
        if let Some(Variant::Array(shots)) = run.get("frames") {
            if let Some(Variant::Dict(first)) = shots.first() {
                if let Some(texture) = first.get("texture") {
                    out.push(("texture", texture.clone()));
                }
                if let Some(region) = first.get("region") {
                    out.push(("region_rect", region.clone()));
                    out.push(("region_enabled", Variant::Bool(true)));
                }
            }
        }
    }
    out.push(("animation", Variant::from(shown.as_str())));
    out.push(("playing", Variant::Bool(started.is_some())));
    // Said so that naming the run does not count as a change, which would start it.
    out.push(("frame_animation", Variant::from(shown.as_str())));
    out.push(("animations", Variant::Dict(runs)));
    Some(out)
}

#[cfg(test)]
mod tests {
    use crate::{import_scene, resources_to_properties};
    use orbe_core::Variant;

    #[test]
    fn an_animated_sprite_keeps_its_runs_and_their_cuts() {
        let mut s = import_scene(
            "[gd_scene format=3]\n\
             [ext_resource type=\"Texture2D\" path=\"res://sheet.png\" id=\"1\"]\n\
             [sub_resource type=\"AtlasTexture\" id=\"a\"]\n\
             atlas = ExtResource(\"1\")\n\
             region = Rect2(16, 0, 16, 16)\n\
             [sub_resource type=\"SpriteFrames\" id=\"f\"]\n\
             animations = [{\"frames\": [{\"duration\": 2.0, \"texture\": SubResource(\"a\")}, \
             {\"duration\": 1.0, \"texture\": ExtResource(\"1\")}], \"loop\": false, \
             \"name\": &\"run\", \"speed\": 8.0}]\n\
             [node name=\"Root\" type=\"Node2D\"]\n\
             [node name=\"Hero\" type=\"AnimatedSprite2D\" parent=\".\"]\n\
             sprite_frames = SubResource(\"f\")\n\
             autoplay = \"run\"\n",
        )
        .unwrap();
        let notes = resources_to_properties(&mut s.tree, &s.sub_resources);
        assert!(notes.is_empty(), "{notes:?}");
        let t = s.tree;
        let h = t.find(t.root(), "Hero").unwrap();
        let read = |key: &str| t.property(h, key);
        assert_eq!(read("sprite_frames"), None);
        assert_eq!(read("playing"), Some(&Variant::Bool(true)));
        assert_eq!(read("texture"), Some(&Variant::from("res://sheet.png")));
        assert_eq!(
            read("region_rect"),
            Some(&Variant::rect([16.0, 0.0, 16.0, 16.0]))
        );
        let Some(Variant::Dict(all)) = read("animations") else {
            panic!("no animations");
        };
        let Some(Variant::Dict(run)) = all.get("run") else {
            panic!("{all:?}");
        };
        assert_eq!(run.get("fps"), Some(&Variant::Float(8.0)));
        assert_eq!(run.get("loop"), Some(&Variant::Bool(false)));
        let Some(Variant::Array(shots)) = run.get("frames") else {
            panic!("{run:?}");
        };
        assert_eq!(shots.len(), 2);
    }
}
