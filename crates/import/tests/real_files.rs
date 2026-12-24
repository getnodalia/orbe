// SPDX-License-Identifier: MIT
//! Reads files the C++ editor saved, so the reader is tested against real bytes and not only
//! against the layout the unit tests write themselves. `data/t.scn` is a `Node2D` root with a
//! `Sprite2D` (position, modulate, group `Player`) and an `Area2D` holding a
//! `CollisionShape2D` that uses a `CircleShape2D` of radius 0.1; `data/t.res` is that circle on
//! its own; `data/g.res` is a compressed resource and `data/big.scn` a compressed scene of 401 nodes (seven blocks).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use orbe_core::Variant;
use orbe_import::{
    import_binary_resource, import_binary_scene, import_scene, is_binary, resources_to_properties,
};
use orbe_math::{Color, Vec2, Vec3};

#[test]
fn a_scene_the_editor_saved_imports_with_its_nodes_properties_and_resources() {
    let data = include_bytes!("data/t.scn");
    assert!(is_binary(data));
    let s = import_binary_scene(data).unwrap();
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    let t = &s.tree;
    let root = t.root();
    assert_eq!(t.node(root).unwrap().kind(), "Node2D");
    assert_eq!(t.node(root).unwrap().name(), "Root");
    assert_eq!(
        t.property(root, "position"),
        Some(&Variant::Vec2(Vec2::new(10.5, 20.0)))
    );
    let kid = t.find(root, "Kid").unwrap();
    assert_eq!(t.node(kid).unwrap().kind(), "Sprite2D");
    assert_eq!(
        t.property(kid, "position"),
        Some(&Variant::Vec2(Vec2::new(3.5, -2.0)))
    );
    assert_eq!(
        t.property(kid, "modulate"),
        Some(&Variant::Color(Color::new(1.0, 0.5, 0.0, 1.0)))
    );
    assert_eq!(
        t.property(kid, "meta/groups"),
        Some(&Variant::Array(vec![Variant::Str("Player".into())]))
    );
    let shape = t.find(root, "Zone/Shape").unwrap();
    assert_eq!(t.node(shape).unwrap().kind(), "CollisionShape2D");
    let Some(Variant::Dict(d)) = t.property(shape, "shape") else {
        panic!("the shape is not a sub-resource marker");
    };
    let Some(Variant::Str(id)) = d.get("$sub") else {
        panic!("no sub-resource id");
    };
    let circle = &s.sub_resources[id];
    assert_eq!(circle.kind, "CircleShape2D");
    assert_eq!(circle.properties["radius"], Variant::Float(0.1));
}

#[test]
fn a_resource_the_editor_saved_imports() {
    let r = import_binary_resource(include_bytes!("data/t.res")).unwrap();
    assert_eq!(r.kind, "CircleShape2D");
    assert_eq!(r.properties["radius"], Variant::Float(0.1));
}

#[test]
fn a_compressed_resource_the_editor_saved_imports() {
    let data = include_bytes!("data/g.res");
    assert!(is_binary(data));
    let r = import_binary_resource(data).unwrap();
    assert_eq!(r.kind, "Gradient");
    assert_eq!(r.properties.get("script"), Some(&Variant::Nil));
    // Damage anywhere in the compressed bytes is an error or an import, never a panic.
    for i in 0..data.len() {
        let mut bad = data.to_vec();
        bad[i] ^= 0xff;
        let _ = import_binary_resource(&bad);
        let _ = import_binary_resource(&data[..i]);
    }
}

#[test]
fn a_compressed_scene_of_seven_blocks_imports_every_node() {
    let data = include_bytes!("data/big.scn");
    assert_eq!(&data[..4], b"RSCC");
    let s = import_binary_scene(data).unwrap();
    assert_eq!(s.tree.subtree(s.tree.root()).len(), 401);
    let last = s
        .tree
        .subtree(s.tree.root())
        .into_iter()
        .find(|h| s.tree.node(*h).is_some_and(|n| n.name() == "Kid399"))
        .unwrap();
    assert_eq!(
        s.tree.property(last, "position"),
        Some(&Variant::Vec2(Vec2::new(399.0, -399.0)))
    );
    for cut in [20, 100, data.len() / 2, data.len() - 6] {
        assert!(import_binary_scene(&data[..cut]).is_err());
    }
}

#[test]
fn the_ground_of_a_scene_lands_on_its_regions() {
    let mut s = import_scene(include_str!("data/navigation.tscn")).unwrap();
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    resources_to_properties(&mut s.tree, &s.sub_resources);
    let mesh = |path: &str, key: &str| {
        let h = s.tree.find(s.tree.root(), path).unwrap();
        match s.tree.property(h, key) {
            Some(Variant::Dict(d)) => d.clone(),
            other => panic!("{other:?}"),
        }
    };
    let list = |v: &Variant| match v {
        Variant::Array(a) => a.clone(),
        other => panic!("{other:?}"),
    };
    let ints = |n: [i64; 4]| Variant::Array(n.map(Variant::Int).to_vec());
    let ground = mesh("Ground", "navigation_mesh");
    let corners = list(&ground["vertices"]);
    assert_eq!(corners.len(), 6);
    assert_eq!(corners[4], Variant::Vec3(Vec3::new(8.0, 1.0, 0.0)));
    assert_eq!(
        list(&ground["polygons"]),
        [ints([0, 1, 2, 3]), ints([1, 4, 5, 2])]
    );
    let flat = mesh("Flat", "navigation_polygon");
    assert_eq!(list(&flat["polygons"]), [ints([0, 1, 2, 3])]);
    assert_eq!(list(&list(&flat["outlines"])[0]).len(), 4);
    let jump = s.tree.find(s.tree.root(), "Jump").unwrap();
    assert_eq!(
        s.tree.property(jump, "end_position"),
        Some(&Variant::Vec3(Vec3::new(0.0, 2.0, 3.0)))
    );
}
