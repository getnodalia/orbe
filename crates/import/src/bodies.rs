// SPDX-License-Identifier: MIT
//! Puts the shapes and the surfaces an imported scene keeps as resources onto the nodes that use
//! them, which is where Orbe's physics reads them.

use crate::animations::{self, Notes};
use crate::curves;
use crate::frames;
use crate::graphs;
use crate::import::SubResource;
use crate::ramps;
use crate::space;
use crate::tiles;
use orbe_core::Variant;
use orbe_math::Vec2;
use orbe_scene::SceneTree;
use std::collections::BTreeMap;

pub(crate) type Resources = BTreeMap<String, SubResource>;
pub(crate) type Values = Vec<(&'static str, Variant)>;

/// What the original engine takes when a scene says nothing and Orbe takes something else.
const FRICTION: f64 = 1.0;
const LINEAR_DAMP: f64 = 0.1;
const FLAT_ANGULAR_DAMP: f64 = 1.0;
const SPACE_ANGULAR_DAMP: f64 = 0.1;

/// Replaces the collision shapes, the physics materials, the meshes and the surfaces that are
/// resources of the scene's own file by properties of the nodes that use them, spelling out the values the original engine
/// assumes. A shape Orbe does not have keeps its marker and is disabled. The transform
/// of a 3D node becomes its `position`, `rotation` and `scale`. Paths to other nodes become
/// plain text. Animations go to the `animations` of their player and to the `tree_root` of their
/// tree. Returns what was left out of the animations, a sentence each.
pub fn resources_to_properties(tree: &mut SceneTree, resources: &Resources) -> Vec<String> {
    let mut notes = Notes::new();
    for h in tree.subtree(tree.root()) {
        let Some(node) = tree.node(h) else { continue };
        let kind = node.kind();
        let (mut set, mut gone) = space::values(node, resources);
        if matches!(kind, "Path2D" | "Path3D") {
            let curve = node.properties().get("curve");
            let flat = kind == "Path2D";
            if let Some((points, handles)) = curve
                .and_then(|v| used(v, resources))
                .and_then(|c| curves::points(c, flat))
            {
                set.push(("points", points));
                set.extend(handles.map(|handles| ("handles", handles)));
                gone.push("curve");
            }
        }
        if kind.starts_with("AudioStreamPlayer") {
            let given = node.properties();
            if let Some(db) = given.get("volume_db").and_then(number) {
                // Decibels to the plain loudness Orbe keeps.
                set.push(("volume", Variant::Float(10f64.powf(db / 20.0).min(4.0))));
                gone.push("volume_db");
            }
            if let Some(pitch) = given.get("pitch_scale").and_then(number) {
                set.push(("pitch", Variant::Float(pitch)));
                gone.push("pitch_scale");
            }
            // One at a time unless it says otherwise; Orbe has no limit of its own.
            if !given.contains_key("max_polyphony") {
                set.push(("max_polyphony", Variant::Int(1)));
            }
            if matches!(given.get("doppler_tracking"), Some(Variant::Int(1..))) {
                set.push(("doppler", Variant::Float(1.0)));
                gone.push("doppler_tracking");
            }
        }
        if kind == "AnimatedSprite2D" || kind == "AnimatedSprite3D" {
            let given = node.properties();
            let read = given.get("sprite_frames").and_then(|frames| {
                let (animation, autoplay) = (given.get("animation"), given.get("autoplay"));
                frames::sprite(frames, animation, autoplay, resources, &mut notes)
            });
            if let Some(values) = read {
                set.extend(values);
                gone.extend(["sprite_frames", "autoplay"]);
            }
        }
        // A dialog of the original waits to be popped up.
        if matches!(kind, "AcceptDialog" | "ConfirmationDialog")
            && !node.properties().contains_key("visible")
        {
            set.push(("visible", Variant::Bool(false)));
        }
        if kind.starts_with("CPUParticles") {
            let given = node.properties();
            set.extend(ramps::KEYS.into_iter().filter_map(|key| {
                let resource = used(given.get(key)?, resources)?;
                Some((key, ramps::read(resource, resources)?))
            }));
        }
        // What it leaves unsaid there is not what it is here.
        if kind == "Label3D" {
            let given = node.properties();
            let usual = [
                ("font_size", Variant::Int(32)),
                ("pixel_size", Variant::Float(0.005)),
                ("outline_size", Variant::Int(12)),
            ];
            set.extend(
                usual
                    .into_iter()
                    .filter(|(key, _)| !given.contains_key(*key)),
            );
        }
        if kind == "Line2D" {
            let given = node.properties();
            set.extend(["gradient", "width_curve"].into_iter().filter_map(|key| {
                let resource = used(given.get(key)?, resources)?;
                Some((key, ramps::read(resource, resources)?))
            }));
            // Its corners are sharp unless the file says otherwise, and Orbe's are round.
            if !given.contains_key("joint_mode") {
                set.push(("joint_mode", Variant::Int(0)));
            }
            if let Some(color) = given.get("default_color") {
                set.push(("color", color.clone()));
                gone.push("default_color");
            }
        }
        if kind == "TileMapLayer" {
            let given = node.properties();
            let read = given
                .get("tile_map_data")
                .and_then(|data| tiles::layer(data, given.get("tile_set"), resources, &mut notes));
            if let Some(values) = read {
                set.extend(values);
                gone.extend(["tile_map_data", "tile_set"]);
            }
        }
        if matches!(kind, "CollisionShape2D" | "ShapeCast2D") {
            set.extend(
                match node
                    .properties()
                    .get("shape")
                    .and_then(|v| used(v, resources))
                {
                    Some(shape) => shape_values(shape),
                    // Nothing to collide with, where Orbe would take a box.
                    None => vec![("disabled", Variant::Bool(true))],
                },
            );
        }
        if matches!(
            kind.trim_end_matches("2D").trim_end_matches("3D"),
            "RigidBody" | "VehicleBody" | "StaticBody" | "AnimatableBody"
        ) {
            let key = "physics_material_override";
            let given = node.properties().get(key);
            let material = given.and_then(|v| used(v, resources));
            set.extend(surface(material));
            if material.is_some() {
                gone.push(key);
            }
        }
        if matches!(kind, "RigidBody2D" | "RigidBody3D" | "VehicleBody3D") {
            let turning = if kind == "RigidBody2D" {
                FLAT_ANGULAR_DAMP
            } else {
                SPACE_ANGULAR_DAMP
            };
            for (key, mode, usual) in [
                ("linear_damp", "linear_damp_mode", LINEAR_DAMP),
                ("angular_damp", "angular_damp_mode", turning),
            ] {
                let own = node.properties().get(key).and_then(number).unwrap_or(0.0);
                let alone = node.properties().get(mode).and_then(number) == Some(1.0);
                let whole = if alone { own } else { own + usual };
                set.push((key, Variant::Float(whole)));
            }
        }
        let paths: Vec<(String, String)> = node
            .properties()
            .iter()
            .filter_map(|(key, value)| match value {
                Variant::Dict(d) if d.len() == 1 => match d.get("$nodepath") {
                    Some(Variant::Str(path)) => Some((key.clone(), path.clone())),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        for (key, path) in paths {
            let _ = tree.set_property(h, &key, Variant::Str(path));
        }
        for (key, value) in set {
            let _ = tree.set_property(h, key, value);
        }
        for key in gone {
            tree.remove_property(h, key);
        }
    }
    space::link_emitters(tree);
    // An animation looks at the nodes it moves, so these come once all of them are as Orbe has them.
    for h in tree.subtree(tree.root()) {
        match tree.node(h).map(|n| n.kind()) {
            Some("AnimationPlayer") => animations::player(tree, h, resources, &mut notes),
            Some("AnimationTree") => {
                // One without a player has animations of its own.
                let player = tree.property(h, "anim_player");
                if matches!(player, Some(Variant::Str(p)) if !p.is_empty()) {
                    tree.remove_property(h, "libraries");
                } else {
                    animations::player(tree, h, resources, &mut notes);
                }
                graphs::graph(tree, h, resources, &mut notes);
            }
            _ => {}
        }
    }
    notes.said
}

/// The resource of the same file that `value` names.
pub(crate) fn used<'a>(value: &Variant, resources: &'a Resources) -> Option<&'a SubResource> {
    match value {
        Variant::Dict(d) => match d.get("$sub") {
            Some(Variant::Str(id)) => resources.get(id),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn number(v: &Variant) -> Option<f64> {
    match v {
        Variant::Float(f) => Some(*f),
        Variant::Int(i) => Some(*i as f64),
        _ => None,
    }
}

fn shape_values(shape: &SubResource) -> Values {
    let of = |key: &str, default: Variant| shape.properties.get(key).cloned().unwrap_or(default);
    let at = |x: f32, y: f32| Variant::Vec2(Vec2::new(x, y));
    let named = |name: &str| ("shape", Variant::Str(name.into()));
    let none = || Variant::Array(Vec::new());
    match shape.kind.as_str() {
        "RectangleShape2D" => vec![named("box"), ("size", of("size", at(20.0, 20.0)))],
        "CircleShape2D" => vec![
            named("circle"),
            ("radius", of("radius", Variant::Float(10.0))),
        ],
        "CapsuleShape2D" => vec![
            named("capsule"),
            ("radius", of("radius", Variant::Float(10.0))),
            ("height", of("height", Variant::Float(30.0))),
        ],
        "SegmentShape2D" => vec![
            named("segment"),
            ("a", of("a", at(0.0, 0.0))),
            ("b", of("b", at(0.0, 10.0))),
        ],
        "WorldBoundaryShape2D" => vec![
            named("boundary"),
            ("normal", of("normal", at(0.0, -1.0))),
            ("distance", of("distance", Variant::Float(0.0))),
        ],
        "ConvexPolygonShape2D" => vec![named("polygon"), ("polygon", of("points", none()))],
        "ConcavePolygonShape2D" => vec![named("lines"), ("segments", of("segments", none()))],
        // Not a shape Orbe has: it stops nothing rather than being taken for a box.
        _ => vec![("disabled", Variant::Bool(true))],
    }
}

fn surface(material: Option<&SubResource>) -> Values {
    let of = |key: &str| material.and_then(|m| m.properties.get(key));
    let mut out = vec![(
        "friction",
        Variant::Float(of("friction").and_then(number).unwrap_or(FRICTION)),
    )];
    if let Some(bounce) = of("bounce").and_then(number) {
        out.push(("restitution", Variant::Float(bounce)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import_scene;

    fn scene(text: &str) -> SceneTree {
        let mut s = import_scene(text).unwrap();
        resources_to_properties(&mut s.tree, &s.sub_resources);
        s.tree
    }

    fn read<'a>(t: &'a SceneTree, path: &str, key: &str) -> Option<&'a Variant> {
        t.property(t.find(t.root(), path)?, key)
    }

    #[test]
    fn a_sound_keeps_its_loudness_and_pitch() {
        let t = scene(
            "[gd_scene format=3]\n\
             [node name=\"Root\" type=\"Node\"]\n\
             [node name=\"Boom\" type=\"AudioStreamPlayer\" parent=\".\"]\n\
             volume_db = -20.0\n\
             pitch_scale = 2.0\n\
             [node name=\"Car\" type=\"AudioStreamPlayer3D\" parent=\".\"]\n\
             doppler_tracking = 2\n\
             max_polyphony = 4\n",
        );
        assert_eq!(read(&t, "Boom", "max_polyphony"), Some(&Variant::Int(1)));
        assert_eq!(read(&t, "Car", "max_polyphony"), Some(&Variant::Int(4)));
        assert_eq!(read(&t, "Car", "doppler"), Some(&Variant::Float(1.0)));
        assert_eq!(read(&t, "Boom", "volume"), Some(&Variant::Float(0.1)));
        assert_eq!(read(&t, "Boom", "pitch"), Some(&Variant::Float(2.0)));
        assert_eq!(read(&t, "Boom", "volume_db"), None);
    }

    #[test]
    fn shapes_materials_and_paths_land_on_the_nodes() {
        let t = scene(
            "[gd_scene format=3]\n\
             [sub_resource type=\"RectangleShape2D\" id=\"box\"]\n\
             [sub_resource type=\"CapsuleShape2D\" id=\"pill\"]\nradius = 6.0\n\
             [sub_resource type=\"ConvexPolygonShape2D\" id=\"rock\"]\npoints = PackedVector2Array(0, 0, 9, 0, 0, 9)\n\
             [sub_resource type=\"SeparationRayShape2D\" id=\"other\"]\n\
             [sub_resource type=\"PhysicsMaterial\" id=\"ice\"]\nfriction = 0.1\nbounce = 0.5\n\
             [node name=\"Root\" type=\"Node2D\"]\n\
             [node name=\"Body\" type=\"RigidBody2D\" parent=\".\"]\nphysics_material_override = SubResource(\"ice\")\nlinear_damp = 0.4\nangular_damp = 2.0\nangular_damp_mode = 1\n\
             [node name=\"A\" type=\"CollisionShape2D\" parent=\"Body\"]\nshape = SubResource(\"box\")\n\
             [node name=\"B\" type=\"CollisionShape2D\" parent=\"Body\"]\nshape = SubResource(\"pill\")\n\
             [node name=\"C\" type=\"CollisionShape2D\" parent=\"Body\"]\nshape = SubResource(\"rock\")\n\
             [node name=\"D\" type=\"CollisionShape2D\" parent=\"Body\"]\nshape = SubResource(\"other\")\n\
             [node name=\"E\" type=\"CollisionShape2D\" parent=\"Body\"]\n\
             [node name=\"Ground\" type=\"StaticBody2D\" parent=\".\"]\n\
             [node name=\"Pin\" type=\"PinJoint2D\" parent=\".\"]\nnode_a = NodePath(\"../Body\")\n",
        );
        let float = |n: f64| Some(Variant::Float(n));
        let text = |s: &str| Some(Variant::Str(s.into()));
        let got = |path: &str, key: &str| read(&t, path, key).cloned();
        assert_eq!(got("Body/A", "shape"), text("box"));
        assert_eq!(
            got("Body/A", "size"),
            Some(Variant::Vec2(Vec2::new(20.0, 20.0)))
        );
        assert_eq!(got("Body/B", "shape"), text("capsule"));
        assert_eq!(got("Body/B", "radius"), float(6.0));
        assert_eq!(got("Body/B", "height"), float(30.0));
        assert_eq!(got("Body/C", "shape"), text("polygon"));
        assert!(
            matches!(got("Body/C", "polygon"), Some(Variant::Array(p)) if p.len() == 3
            && p.iter().all(|v| matches!(v, Variant::Vec2(_))))
        );
        assert!(matches!(got("Body/D", "shape"), Some(Variant::Dict(_))));
        assert_eq!(got("Body/D", "disabled"), Some(Variant::Bool(true)));
        assert_eq!(got("Body/E", "disabled"), Some(Variant::Bool(true)));
        assert_eq!(got("Body", "friction"), float(0.1));
        assert_eq!(got("Body", "restitution"), float(0.5));
        assert_eq!(got("Body", "physics_material_override"), None);
        assert_eq!(got("Body", "linear_damp"), float(0.5));
        assert_eq!(got("Body", "angular_damp"), float(2.0));
        assert_eq!(got("Ground", "friction"), float(1.0));
        assert_eq!(got("Pin", "node_a"), text("../Body"));
    }
}
