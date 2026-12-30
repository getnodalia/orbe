// SPDX-License-Identifier: MIT
//! Makes an imported scene read the way Orbe's own scenes do.

use orbe_core::Variant;
use orbe_scene::{SceneTree, INSTANCE_KEY};

/// Replaces every `{"$ext": "res://path"}` property value with the plain `res://path` string,
/// which is how Orbe's own scenes name a texture, a font or a script, and removes the ones whose
/// resource could not be found. Resources inside the file (`$sub`), node paths and the other
/// markers stay as they are. A node that held another scene is pointed at that scene's Orbe file,
/// the one saving the converted scene writes.
pub fn externals_to_paths(tree: &mut SceneTree) {
    for h in tree.subtree(tree.root()) {
        let Some(node) = tree.node(h) else { continue };
        let changes: Vec<(String, Option<String>)> = node
            .properties()
            .iter()
            .filter_map(|(key, value)| match value {
                Variant::Dict(d) if d.len() == 1 => match d.get("$ext") {
                    Some(Variant::Str(path)) => Some((key.clone(), Some(path.clone()))),
                    Some(Variant::Nil) => Some((key.clone(), None)),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        for (key, path) in changes {
            match path {
                Some(path) => {
                    let _ = tree.set_property(h, &key, Variant::Str(path));
                }
                None => {
                    tree.remove_property(h, &key);
                }
            }
        }
        if let Some(Variant::Str(path)) = tree.property(h, "meta/scene") {
            let stem = path
                .strip_suffix(".tscn")
                .or_else(|| path.strip_suffix(".scn"));
            if let Some(native) = stem.map(|stem| format!("{stem}.{}", orbe_scene::EXTENSION)) {
                let _ = tree.set_property(h, INSTANCE_KEY, Variant::Str(native));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import_scene;

    #[test]
    fn external_resources_become_plain_paths_and_missing_ones_disappear() {
        let mut s = import_scene(
            "[gd_scene format=3]\n\
             [ext_resource type=\"Texture2D\" path=\"res://icon.png\" id=\"1\"]\n\
             [node name=\"Root\" type=\"Node2D\"]\n\
             [node name=\"Kid\" type=\"Sprite2D\" parent=\".\"]\n\
             texture = ExtResource(\"1\")\n\
             material = ExtResource(\"9\")\n\
             frames = SubResource(\"s\")\n",
        )
        .unwrap();
        externals_to_paths(&mut s.tree);
        let kid = s.tree.find(s.tree.root(), "Kid").unwrap();
        assert_eq!(
            s.tree.property(kid, "texture"),
            Some(&Variant::Str("res://icon.png".to_string()))
        );
        assert_eq!(s.tree.property(kid, "material"), None);
        assert!(matches!(
            s.tree.property(kid, "frames"),
            Some(Variant::Dict(_))
        ));
    }

    #[test]
    fn an_instanced_scene_is_held_by_its_orbe_file() {
        let text = "[gd_scene format=3]\n\
                    [ext_resource type=\"PackedScene\" path=\"res://e/enemy.tscn\" id=\"1\"]\n\
                    [node name=\"R\" type=\"Node2D\"]\n\
                    [node name=\"E\" parent=\".\" instance=ExtResource(\"1\")]\n";
        let mut tree = import_scene(text).unwrap().tree;
        externals_to_paths(&mut tree);
        let e = tree.find(tree.root(), "E").unwrap();
        assert_eq!(
            tree.property(e, "instance"),
            Some(&Variant::from("res://e/enemy.orb"))
        );
    }
}
