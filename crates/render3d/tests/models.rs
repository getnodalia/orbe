// SPDX-License-Identifier: MIT
#![allow(
    missing_docs,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use orbe_core::Variant;
use orbe_math::{Color, Vec3};
use orbe_render3d::{
    build_scene3d_with, model_paths, render3d, Camera3d, Material, Mesh, Model3d, ModelPart,
    Models, Skin,
};
use orbe_scene::SceneTree;
use std::sync::Arc;

fn scene() -> SceneTree {
    let mut t = SceneTree::new("World", "Node3D").unwrap();
    let root = t.root();
    for (name, x) in [("A", -1.0), ("B", 1.0)] {
        let n = t.add_child(root, name, "MeshInstance3D").unwrap();
        t.set_property(n, "mesh", Variant::from("art/Vase.GLB"))
            .unwrap();
        t.set_property(n, "position", Variant::Vec3(Vec3::new(x, 0.0, 0.0)))
            .unwrap();
    }
    t
}

/// A square facing +Z with a picture: red on the left, clear on the right.
fn picture_square(cutoff: Option<f32>, double_sided: bool) -> Model3d {
    let mesh = Mesh::new(
        vec![
            Vec3::new(-1.0, -1.0, 0.0),
            Vec3::new(1.0, -1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(-1.0, 1.0, 0.0),
        ],
        vec![Vec3::Z; 4],
        vec![0, 1, 2, 0, 2, 3],
    )
    .unwrap()
    .with_uvs(vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]])
    .unwrap();
    let texture = orbe_render::Texture::from_rgba8(
        4,
        1,
        &[255, 0, 0, 255, 255, 0, 0, 255, 0, 255, 0, 0, 0, 255, 0, 0],
    )
    .unwrap();
    Model3d::of(vec![ModelPart {
        node: None,
        bones: None,
        shapes: None,
        mesh: Arc::new(mesh),
        material: Material {
            albedo: Color::new(1.0, 1.0, 1.0, 1.0),
            ..Material::default()
        },
        skin: Skin {
            texture: Some(Arc::new(texture)),
            cutoff,
            double_sided,
            ..Skin::default()
        },
    }])
}

/// The picture of the square seen from `z`, sampled a quarter of the way in from each side.
fn seen(model: Model3d, z: f32) -> [[u8; 4]; 2] {
    let tree = scene();
    let mut models = Models::default();
    models.insert("art/Vase.GLB", model);
    let mut s = build_scene3d_with(&tree, &models);
    s.objects.truncate(1);
    s.objects[0].world = orbe_math::Mat4::IDENTITY;
    s.ambient = Color::new(1.0, 1.0, 1.0, 1.0);
    let turn = if z < 0.0 {
        orbe_math::Mat4::from_quat(
            orbe_math::Quat::from_axis_angle(Vec3::Y, std::f32::consts::PI).unwrap(),
        )
    } else {
        orbe_math::Mat4::IDENTITY
    };
    s.camera = Some(Camera3d {
        world: orbe_math::Mat4::from_translation(Vec3::new(0.0, 0.0, z)) * turn,
        ..Camera3d::default()
    });
    let image = render3d(&s, 40, 40, Color::new(0.0, 0.0, 1.0, 1.0)).unwrap();
    [15usize, 25].map(|x| {
        let at = (20 * 40 + x) * 4;
        image.pixels()[at..at + 4].try_into().unwrap()
    })
}

#[test]
fn every_part_of_a_model_is_placed_by_each_node_that_names_it() {
    let tree = scene();
    assert_eq!(
        model_paths(&tree).into_iter().collect::<Vec<_>>(),
        ["art/Vase.GLB"]
    );
    // Not read yet: nothing is drawn in its place.
    assert!(build_scene3d_with(&tree, &Models::default())
        .objects
        .is_empty());
    let mut models = Models::default();
    models.insert("art/Vase.GLB", picture_square(None, false));
    let s = build_scene3d_with(&tree, &models);
    assert_eq!(s.objects.len(), 2);
    assert!(s.objects.iter().all(|o| o.source.is_some()));
}

#[test]
fn the_picture_colours_the_surface_and_cuts_it() {
    // A little of the white light around shows on any surface.
    let [left, right] = seen(picture_square(None, false), 2.5);
    assert!(left[0] > 200 && left[1] < 60, "{left:?}");
    assert!(right[1] > 200 && right[0] < 60, "{right:?}");
    // With a cutoff the clear half shows what is behind.
    let [left, right] = seen(picture_square(Some(0.5), false), 2.5);
    assert!(left[0] > 200, "{left:?}");
    assert!(right[2] > 200 && right[1] < 40, "{right:?}");
}

#[test]
fn only_a_two_sided_surface_shows_its_back() {
    let [a, b] = seen(picture_square(None, false), -2.5);
    assert!(a[2] > 200 && b[2] > 200, "{a:?} {b:?}");
    let [a, b] = seen(picture_square(None, true), -2.5);
    assert!(a[2] < 60 && b[2] < 60, "{a:?} {b:?}");
}

#[test]
fn a_model_file_that_cannot_be_read_is_an_error() {
    assert!(Model3d::read(b"glTF", &mut |_| Err("none".into())).is_err());
}

#[test]
fn a_model_animation_the_file_does_not_have_leaves_it_at_rest() {
    let mut tree = scene();
    let mut models = Models::default();
    models.insert("art/Vase.GLB", picture_square(None, false));
    let rest = build_scene3d_with(&tree, &models);
    let nodes: Vec<_> = tree.subtree(tree.root());
    for h in nodes {
        tree.set_property(h, "model_animation", orbe_core::Variant::Str("walk".into()))
            .unwrap();
    }
    let asked = build_scene3d_with(&tree, &models);
    let worlds = |s: &orbe_render3d::Scene3d| s.objects.iter().map(|o| o.world).collect::<Vec<_>>();
    assert_eq!(worlds(&rest), worlds(&asked));
}

/// One triangle with a shape key that pulls its second corner one unit along X.
const MORPH: &str = r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":2,"targets":[{"POSITION":1}]}]}],"buffers":[{"byteLength":78,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAAAAAAAAAAAABAAIA"}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":36},{"buffer":0,"byteOffset":72,"byteLength":6}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},{"bufferView":1,"componentType":5126,"count":3,"type":"VEC3"},{"bufferView":2,"componentType":5123,"count":3,"type":"SCALAR"}]}"#;

#[test]
fn shape_weights_move_a_model_without_an_animation() {
    let mut tree = scene();
    let model = Model3d::read(MORPH.as_bytes(), &mut |_| Err("none".into())).unwrap();
    let mut models = Models::default();
    models.insert("art/Vase.GLB", model);
    let widest = |tree: &SceneTree| {
        let s = build_scene3d_with(tree, &models);
        s.objects[0]
            .mesh
            .positions()
            .iter()
            .fold(0.0_f32, |w, p| w.max(p.x))
    };
    assert_eq!(widest(&tree), 1.0);
    for h in tree.subtree(tree.root()) {
        let weights = Variant::Array(vec![Variant::Float(0.5)]);
        tree.set_property(h, "shape_weights", weights).unwrap();
    }
    assert_eq!(widest(&tree), 1.5);
}

/// One triangle whose node `body` has a bone `hand` that `reach` slides from one unit to three.
const ARM: &str = r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"name":"body","mesh":0,"children":[1]},{"name":"hand","translation":[1,0,0]}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}],"buffers":[{"byteLength":76,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAABAAIAAAAAAAAAAACAPwAAgD8AAAAAAAAAAAAAQEAAAAAAAAAAAA=="}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":6},{"buffer":0,"byteOffset":44,"byteLength":8},{"buffer":0,"byteOffset":52,"byteLength":24}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"},{"bufferView":2,"componentType":5126,"count":2,"type":"SCALAR"},{"bufferView":3,"componentType":5126,"count":2,"type":"VEC3"}],"animations":[{"name":"reach","samplers":[{"input":2,"output":3}],"channels":[{"sampler":0,"target":{"node":1,"path":"translation"}}]}]}"#;

#[test]
fn a_bone_attachment_follows_the_bone_of_its_parent() {
    let mut tree = scene();
    let model = Model3d::read(ARM.as_bytes(), &mut |_| Err("none".into())).unwrap();
    let mut models = Models::default();
    models.insert("art/Vase.GLB", model);
    let root = tree.root();
    let body = tree.child_named(root, "A").unwrap();
    let held = tree.add_child(body, "Held", "BoneAttachment3D").unwrap();
    tree.set_property(held, "bone_name", Variant::from("hand"))
        .unwrap();
    let thing = tree.add_child(held, "Thing", "MeshInstance3D").unwrap();
    tree.set_property(thing, "mesh", Variant::from("cube"))
        .unwrap();
    let across = |tree: &SceneTree| {
        let s = build_scene3d_with(tree, &models);
        let o = s.objects.iter().find(|o| o.source == Some(thing)).unwrap();
        o.world.transform_point(Vec3::ZERO).x
    };
    // The body stands at -1; the hand is one unit further along.
    assert_eq!(across(&tree), 0.0);
    tree.set_property(body, "model_animation", Variant::from("reach"))
        .unwrap();
    tree.set_property(body, "model_time", Variant::Float(1.0))
        .unwrap();
    tree.set_property(body, "model_loop", Variant::Bool(false))
        .unwrap();
    assert_eq!(across(&tree), 2.0);
}

#[test]
fn an_animation_on_top_adds_to_the_one_under_it() {
    let mut tree = scene();
    let model = Model3d::read(ARM.as_bytes(), &mut |_| Err("none".into())).unwrap();
    let mut models = Models::default();
    models.insert("art/Vase.GLB", model);
    let body = tree.child_named(tree.root(), "A").unwrap();
    let held = tree.add_child(body, "Held", "BoneAttachment3D").unwrap();
    let thing = tree.add_child(held, "Thing", "MeshInstance3D").unwrap();
    for (h, key, value) in [
        (held, "bone_name", "hand"),
        (thing, "mesh", "cube"),
        (body, "model_animation", "reach"),
        (body, "model_over", "reach"),
    ] {
        tree.set_property(h, key, Variant::from(value)).unwrap();
    }
    for (key, value) in [
        ("model_time", 0.5),
        ("model_over_time", 0.5),
        ("model_over_fade", 0.0),
    ] {
        tree.set_property(body, key, Variant::Float(value)).unwrap();
    }
    let mut across = |how: &str| {
        tree.set_property(body, "model_over_adds", Variant::from(how))
            .unwrap();
        let s = build_scene3d_with(&tree, &models);
        let o = s.objects.iter().find(|o| o.source == Some(thing)).unwrap();
        o.world.transform_point(Vec3::ZERO).x
    };
    // The clip takes the hand from one to three in a second, on a body that stands at -1.
    assert_eq!(across(""), 1.0);
    assert_eq!(across("start"), 2.0);
    assert_eq!(across("rest"), 2.0);
}

#[test]
fn an_animation_on_top_comes_in_and_goes_out() {
    let mut tree = scene();
    let model = Model3d::read(ARM.as_bytes(), &mut |_| Err("none".into())).unwrap();
    let mut models = Models::default();
    models.insert("art/Vase.GLB", model);
    let body = tree.child_named(tree.root(), "A").unwrap();
    let held = tree.add_child(body, "Held", "BoneAttachment3D").unwrap();
    let thing = tree.add_child(held, "Thing", "MeshInstance3D").unwrap();
    for (h, key, value) in [
        (held, "bone_name", "hand"),
        (thing, "mesh", "cube"),
        (body, "model_over", "reach"),
        (body, "model_over_from", "hand"),
    ] {
        tree.set_property(h, key, Variant::from(value)).unwrap();
    }
    tree.set_property(body, "model_over_fade", Variant::Float(0.5))
        .unwrap();
    let mut across = |time: f64| {
        tree.set_property(body, "model_over_time", Variant::Float(time))
            .unwrap();
        let s = build_scene3d_with(&tree, &models);
        let o = s.objects.iter().find(|o| o.source == Some(thing)).unwrap();
        o.world.transform_point(Vec3::ZERO).x
    };
    // The clip takes the hand from one to three in a second; it shows wholly at its middle.
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-5, "{a} is not {b}");
    near(across(0.0), 0.0);
    let (quarter, half) = (across(0.25), across(0.5));
    assert!(
        half > 0.0 && quarter > 0.0 && quarter < half,
        "{quarter} {half}"
    );
    near(across(1.0), 0.0);
}

#[test]
fn a_model_does_the_animations_of_the_ones_its_node_names() {
    let read = |text: &str| Model3d::read(text.as_bytes(), &mut |_| Err("none".into())).unwrap();
    let other = ARM.replace("reach", "wave");
    let mut tree = scene();
    let body = tree.child_named(tree.root(), "A").unwrap();
    let names = ["art/Vase.GLB", "moves/Reach.glb", "moves/late.glb", "cube"];
    let lenders = names.map(Variant::from).to_vec();
    tree.set_property(body, "model_clips", Variant::Array(lenders))
        .unwrap();
    assert_eq!(
        model_paths(&tree).into_iter().collect::<Vec<_>>(),
        ["art/Vase.GLB", "moves/Reach.glb", "moves/late.glb"]
    );
    let mut models = Models::default();
    assert!(!models.lend([&tree]));
    models.insert("art/Vase.GLB", read(&other));
    assert!(!models.lend([&tree]));
    models.insert("moves/Reach.glb", read(ARM));
    assert!(models.lend([&tree]));
    // Asked again with nothing new it does nothing.
    assert!(!models.lend([&tree]));
    let lent = models.lent("art/Vase.GLB");
    assert_eq!(lent.len(), 1);
    assert_eq!(
        (lent[0].0.as_str(), lent[0].1.clips),
        ("moves/Reach.glb", 1)
    );
    let clip = |models: &Models| {
        let model = models.get("art/Vase.GLB").unwrap();
        model.rig.clip("Reach").map(|c| c.duration)
    };
    assert_eq!(clip(&models), Some(1.0));
    assert_eq!(models.clip_lengths()["art/Vase.GLB"]["Reach"], 1.0);
    // A file read again is taken from anew, and one that is no longer named is forgotten.
    models.insert("moves/Reach.glb", read(&other.replace("hand", "wheel")));
    assert_eq!(clip(&models), None);
    assert!(models.lend([&tree]));
    assert_eq!(models.lent("art/Vase.GLB")[0].1.clips, 0);
    tree.set_property(body, "model_clips", Variant::Array(Vec::new()))
        .unwrap();
    assert!(models.lend([&tree]));
    assert!(models.lent("art/Vase.GLB").is_empty() && !models.lend([&tree]));
}

fn paint(source: &str) -> Model3d {
    let source = format!("orbe_paint 1\n{source}");
    Model3d::read(source.as_bytes(), &mut |name| Err(format!("no {name}"))).unwrap()
}

/// A cube that wears a paint, with what it sets of it.
fn worn(own: &[(&str, Variant)]) -> SceneTree {
    let mut t = SceneTree::new("World", "Node3D").unwrap();
    let root = t.root();
    let n = t.add_child(root, "Cube", "MeshInstance3D").unwrap();
    t.set_property(n, "mesh", Variant::from("box")).unwrap();
    t.set_property(n, "paint", Variant::from("a.paint"))
        .unwrap();
    for (name, value) in own {
        t.set_property(n, name, value.clone()).unwrap();
    }
    t
}

#[test]
fn a_node_wears_a_paint_and_sets_its_own_values() {
    let mut models = Models::default();
    let source = "param tint = color(\"#ff0000\")\nparam size = 2\npicture skin = \"s.png\"\n\
        color = tint * skin(uv * size).rgb";
    models.insert("a.paint", paint(source));
    assert_eq!(models.get("a.paint").unwrap().warnings, ["s.png: no s.png"]);
    let coat = |t: &SceneTree| {
        let scene = build_scene3d_with(t, &models);
        scene.objects[0].skin.coat.clone().unwrap()
    };
    let plain = worn(&[]);
    // Those that set nothing share it, so they can be drawn together.
    assert!(Arc::ptr_eq(&coat(&plain), &coat(&plain)));
    let set = [
        ("tint", Variant::Color(Color::new(0.0, 1.0, 0.0, 1.0))),
        ("size", Variant::Float(5.0)),
        ("skin", Variant::from("mine.png")),
        ("not there", Variant::Int(3)),
        ("bad", Variant::Nil),
    ];
    let set = set.map(|(k, v)| (k.to_string(), v)).into();
    let own = worn(&[("paint_values", Variant::Dict(set))]);
    assert_eq!(coat(&own).values.all()[0][..3], [0.0, 1.0, 0.0]);
    assert_eq!(coat(&own).values.all()[1][0], 5.0);
    let paths = model_paths(&own);
    assert!(paths.contains("a.paint") && paths.contains("mine.png"));
    // Without the paint its values name nothing.
    let mut bare = own.clone();
    let cube = bare.find(bare.root(), "Cube").unwrap();
    bare.set_property(cube, "paint", Variant::from("")).unwrap();
    assert!(!model_paths(&bare).contains("mine.png"));
}

#[test]
fn a_paint_that_says_how_much_there_is_lets_what_is_behind_through() {
    let mut models = Models::default();
    models.insert("a.paint", paint("alpha = 0.5"));
    let skin = |own: &[(&str, Variant)]| {
        let scene = build_scene3d_with(&worn(own), &models);
        scene.objects[0].skin.clone()
    };
    assert_eq!(skin(&[]).blend, orbe_render3d::Blend::Mix);
    let opaque = skin(&[("alpha_mode", Variant::from("opaque"))]);
    assert_eq!(opaque.blend, orbe_render3d::Blend::Opaque);
    let faded = skin(&[("transparency", Variant::Float(0.75))]);
    assert_eq!(faded.coat.unwrap().left, 0.25);
}

#[test]
fn a_paint_shows_what_is_behind_as_it_was_whatever_the_picture_makes_of_light() {
    let mut models = Models::default();
    models.insert(
        "a.paint",
        paint("color = vec3(0, 0, 0)\nglow = behind(screen)"),
    );
    models.insert("b.paint", paint("color = behind(screen)"));
    let look = |file: &str, tonemap, exposure| {
        let mut t = worn(&[
            ("paint", Variant::from(file)),
            ("metallic", Variant::Float(1.0)),
            ("roughness", Variant::Float(1.0)),
            ("alpha_mode", Variant::from("opaque")),
            ("unlit", Variant::Bool(file == "b.paint")),
        ]);
        let ball = t.add_child(t.root(), "Ball", "MeshInstance3D").unwrap();
        t.set_property(ball, "mesh", Variant::from("sphere"))
            .unwrap();
        t.set_property(ball, "position", Variant::Vec3(Vec3::new(0.3, 0.2, -2.0)))
            .unwrap();
        let mut scene = build_scene3d_with(&t, &models);
        assert_eq!(scene.objects[0].skin.blend, orbe_render3d::Blend::Mix);
        scene.objects[1].material.emission = Color::new(0.5, 0.2, 0.05, 1.0);
        scene.lights.clear();
        scene.ambient = Color::new(0.0, 0.0, 0.0, 1.0);
        scene.environment.tonemap = tonemap;
        scene.environment.exposure = exposure;
        scene.camera = Some(Camera3d {
            world: orbe_math::Mat4::from_translation(Vec3::new(0.0, 0.0, 3.0)),
            ..Camera3d::default()
        });
        let clear = Color::new(0.02, 0.05, 0.2, 1.0);
        let with = render3d(&scene, 48, 48, clear).unwrap();
        scene.objects.remove(0);
        (with, render3d(&scene, 48, 48, clear).unwrap())
    };
    use orbe_render3d::Tonemap::{Aces, Filmic, Linear, Reinhard};
    for tonemap in [Linear, Reinhard, Filmic, Aces] {
        for (file, exposure) in [("a.paint", 1.0), ("a.paint", 1.6), ("b.paint", 1.6)] {
            let (with, without) = look(file, tonemap, exposure);
            let pairs = with.pixels().iter().zip(without.pixels());
            let off = pairs.filter(|(a, b)| a.abs_diff(**b) > 2).count();
            // Only the edges of the ball, which are a little softer behind it.
            assert!(off < 48 * 48 / 4, "{file} {tonemap:?}: {off}");
        }
    }
    // No light at all is no trouble.
    let (dark, _) = look("a.paint", Aces, 0.0);
    assert_eq!(dark.pixel(24, 24), Some([0, 0, 0, 255]));
}

#[test]
fn a_moved_surface_faces_where_it_was_taken() {
    // A floor that climbs as it goes to the right turns to the left.
    let mut models = Models::default();
    models.insert(
        "a.paint",
        paint("move = vec3(0, world.x, 0)\ncolor = normal"),
    );
    let mut t = worn(&[("mesh", Variant::from("plane"))]);
    let cube = t.find(t.root(), "Cube").unwrap();
    // Unevenly scaled, which must not tilt it otherwise.
    let scale = Variant::Vec3(Vec3::new(3.0, 1.0, 0.5));
    t.set_property(cube, "scale", scale).unwrap();
    let mut scene = build_scene3d_with(&t, &models);
    for object in &mut scene.objects {
        object.material.unlit = true;
    }
    let mut world = orbe_math::Mat4::from_translation(Vec3::new(-0.5, 4.0, 0.0));
    world.cols[1] = [0.0, 0.0, -1.0, 0.0];
    world.cols[2] = [0.0, 1.0, 0.0, 0.0];
    scene.camera = Some(Camera3d {
        world,
        ..Camera3d::default()
    });
    let clear = Color::new(0.0, 0.0, 1.0, 1.0);
    let image = render3d(&scene, 9, 9, clear).unwrap();
    let middle = image.pixels().as_chunks::<4>().0[40];
    // The way it faces is (-0.71, 0.71, 0), and there is no colour below none.
    assert_eq!(middle[0], 0, "{middle:?}");
    assert_eq!(middle[2], 0, "{middle:?}");
    assert!(middle[1] > 100, "{middle:?}");
}
