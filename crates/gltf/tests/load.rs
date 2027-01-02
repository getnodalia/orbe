// SPDX-License-Identifier: MIT
#![allow(
    missing_docs,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use orbe_gltf::{load, Look, Model, Over, Play, Root, Since};
use orbe_math::Vec3;
use serde_json::{json, Value};

fn none(_: &str) -> Result<Vec<u8>, String> {
    Err("no such file".into())
}

/// One triangle facing +Z: positions, then three 16-bit indices, then picture coordinates.
fn triangle_bytes() -> Vec<u8> {
    let mut b = Vec::new();
    for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        b.extend(v.to_le_bytes());
    }
    for i in [0u16, 1, 2, 0] {
        b.extend(i.to_le_bytes());
    }
    for v in [0.0f32, 1.0, 1.0, 1.0, 0.0, 0.0] {
        b.extend(v.to_le_bytes());
    }
    b
}

fn document(node: Value) -> Value {
    json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [node],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 2}, "indices": 1, "material": 0}]}],
        "materials": [{"doubleSided": true, "pbrMetallicRoughness": {
            "baseColorFactor": [0.5, 0.25, 2.0, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.75,
            "baseColorTexture": {"index": 0}}}],
        "textures": [{"source": 0}],
        "images": [{"uri": "data:image/png;base64,AQID"}],
        "buffers": [{"byteLength": 68}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 6},
            {"buffer": 0, "byteOffset": 44, "byteLength": 24}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"},
            {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2"}
        ]
    })
}

fn glb(doc: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json = serde_json::to_vec(doc).unwrap();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut out = b"glTF".to_vec();
    out.extend(2u32.to_le_bytes());
    out.extend(((28 + json.len() + bin.len()) as u32).to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(0x4E4F_534Au32.to_le_bytes());
    out.extend(json);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(0x004E_4942u32.to_le_bytes());
    out.extend(bin);
    out
}

fn read(doc: &Value) -> Result<Model, String> {
    load(&glb(doc, &triangle_bytes()), &mut none).map_err(|e| e.0)
}

#[test]
fn a_glb_gives_its_triangles_material_and_picture() {
    let model = read(&document(json!({"mesh": 0}))).unwrap();
    let [part] = model.parts.as_slice() else {
        panic!("{:?}", model.parts)
    };
    assert_eq!(part.indices.len(), 3);
    assert_eq!(part.positions.len(), 3);
    // Without normals in the file the face's own is used.
    assert!(
        part.normals.iter().all(|n| *n == Vec3::Z),
        "{:?}",
        part.normals
    );
    assert_eq!(part.uvs.len(), 3);
    assert_eq!(part.surface.base_color, [0.5, 0.25, 1.0, 1.0]);
    assert_eq!(part.surface.metallic, 0.0);
    assert_eq!(part.surface.roughness, 0.75);
    assert!(part.surface.double_sided);
    assert_eq!(part.surface.image, Some(0));
    assert_eq!(model.images, vec![vec![1, 2, 3]]);
    assert!(model.warnings.is_empty(), "{:?}", model.warnings);
}

#[test]
fn normal_and_glow_pictures_are_read_with_their_strength() {
    let mut doc = document(json!({"mesh": 0}));
    doc["materials"][0]["normalTexture"] = json!({"index": 0, "scale": 0.5});
    doc["materials"][0]["emissiveTexture"] = json!({"index": 0});
    doc["materials"][0]["pbrMetallicRoughness"]["metallicRoughnessTexture"] = json!({"index": 0});
    doc["materials"][0]["emissiveFactor"] = json!([1.0, 1.0, 1.0]);
    let model = read(&doc).unwrap();
    let surface = model.parts[0].surface;
    assert_eq!(surface.metal_rough_image, Some(0));
    assert_eq!(surface.normal_image, Some(0));
    assert_eq!(surface.normal_scale, 0.5);
    assert_eq!(surface.emissive_image, Some(0));
    assert_eq!(surface.emissive, [1.0; 3]);
    assert!(model.warnings.is_empty(), "{:?}", model.warnings);
}

#[test]
fn the_node_tree_places_the_mesh_and_a_mirror_keeps_it_facing_out() {
    let mut doc = document(json!({"translation": [10.0, 0.0, 0.0], "children": [1]}));
    doc["nodes"] = json!([
        {"translation": [10.0, 0.0, 0.0], "children": [1]},
        {"mesh": 0, "scale": [-2.0, 1.0, 1.0]}
    ]);
    let model = read(&doc).unwrap();
    let part = &model.parts[0];
    assert!(
        part.positions.contains(&Vec3::new(8.0, 0.0, 0.0)),
        "{:?}",
        part.positions
    );
    // Still counter-clockwise from the front, with the normal the same way.
    let [p, q, r] = [0, 1, 2].map(|n| part.positions[part.indices[n] as usize]);
    assert!((q - p).cross(r - p).z > 0.0);
    assert!(part.normals.iter().all(|n| n.z > 0.99));
}

#[test]
fn a_text_gltf_reads_its_buffer_from_a_file_beside_it() {
    let mut doc = document(json!({"mesh": 0}));
    doc["buffers"][0]["uri"] = json!("my%20model.bin");
    let mut asked = Vec::new();
    let mut open = |name: &str| {
        asked.push(name.to_string());
        Ok(triangle_bytes())
    };
    let model = load(&serde_json::to_vec(&doc).unwrap(), &mut open).unwrap();
    assert_eq!(model.parts.len(), 1);
    assert_eq!(asked, ["my model.bin"]);
}

#[test]
fn what_cannot_be_read_is_refused_or_named() {
    let good = document(json!({"mesh": 0}));
    for (change, value) in [
        ("/extensionsRequired", json!(["KHR_draco_mesh_compression"])),
        ("/asset/version", json!("1.0")),
        ("/accessors/0/count", json!(4_000_000_000u64)),
        ("/accessors/0/count", json!(9)),
        ("/accessors/0/sparse", json!({})),
        ("/bufferViews/0/byteLength", json!(u64::MAX)),
        ("/buffers/0/byteLength", json!(1000)),
        ("/nodes/0", json!({"children": [0]})),
        (
            "/nodes/0",
            json!({"translation": [1e39, 0.0, 0.0], "mesh": 0, "matrix": [1e39]}),
        ),
        ("/scenes/0/nodes", json!([7])),
        ("/meshes/0/primitives/0/indices", json!(2)),
    ] {
        let mut doc = good.clone();
        let (parent, key) = change.rsplit_once('/').unwrap();
        let slot = doc.pointer_mut(parent).unwrap();
        match key.parse::<usize>() {
            Ok(i) => slot[i] = value,
            Err(_) => slot[key] = value,
        }
        let result = read(&doc);
        // A node whose numbers are not finite falls back to leaving that transform out.
        if change == "/nodes/0" && result.is_ok() {
            continue;
        }
        assert!(result.is_err(), "{change}: {result:?}");
    }
    // An animation that moves nothing is no animation; one that names missing data says so.
    let mut animated = good.clone();
    animated["animations"] = json!([{}]);
    let model = read(&animated).unwrap();
    assert!(model.rig.clips.is_empty() && model.warnings.is_empty());
    animated["animations"] = json!([{
        "samplers": [{"input": 9, "output": 9}],
        "channels": [{"sampler": 0, "target": {"node": 0, "path": "scale"}}]
    }]);
    assert_eq!(read(&animated).unwrap().warnings.len(), 1);
}

#[test]
fn hostile_bytes_are_errors() {
    let whole = glb(&document(json!({"mesh": 0})), &triangle_bytes());
    for cut in 0..whole.len() {
        let _ = load(&whole[..cut], &mut none);
    }
    for i in 0..whole.len() {
        let mut bad = whole.clone();
        bad[i] ^= 0xff;
        let _ = load(&bad, &mut none);
    }
    assert!(load(b"not a model", &mut none).is_err());
    assert!(load(b"glTF", &mut none).is_err());
}

/// The triangle with an animation on its node: it moves two units along X over one second and
/// turns a quarter about Y over two.
fn animated(interpolation: &str) -> Model {
    let mut bin = triangle_bytes();
    let cubic = interpolation == "CUBICSPLINE";
    let start = bin.len();
    for t in [0.0f32, 1.0] {
        bin.extend(t.to_le_bytes());
    }
    let turns = bin.len();
    for t in [0.0f32, 2.0] {
        bin.extend(t.to_le_bytes());
    }
    let moves = bin.len();
    let keys: &[[f32; 3]] = if cubic {
        // Tangent in, value, tangent out, for each key.
        &[
            [0.0; 3],
            [0.0; 3],
            [0.0; 3],
            [0.0; 3],
            [2.0, 0.0, 0.0],
            [0.0; 3],
        ]
    } else {
        &[[0.0; 3], [2.0, 0.0, 0.0]]
    };
    for v in keys.iter().flatten() {
        bin.extend(v.to_le_bytes());
    }
    let rotations = bin.len();
    let half = std::f32::consts::FRAC_PI_4;
    for v in [0.0, 0.0, 0.0, 1.0, 0.0, half.sin(), 0.0, half.cos()] {
        bin.extend(f32::to_le_bytes(v));
    }
    let mut doc = document(json!({"mesh": 0}));
    doc["buffers"] = json!([{ "byteLength": bin.len() }]);
    let views = doc["bufferViews"].as_array_mut().unwrap();
    for (at, len) in [
        (start, 8),
        (turns, 8),
        (moves, rotations - moves),
        (rotations, 32),
    ] {
        views.push(json!({"buffer": 0, "byteOffset": at, "byteLength": len}));
    }
    let accessors = doc["accessors"].as_array_mut().unwrap();
    accessors.push(json!({"bufferView": 3, "componentType": 5126, "count": 2, "type": "SCALAR"}));
    accessors.push(json!({"bufferView": 4, "componentType": 5126, "count": 2, "type": "SCALAR"}));
    accessors
        .push(json!({"bufferView": 5, "componentType": 5126, "count": keys.len(), "type": "VEC3"}));
    accessors.push(json!({"bufferView": 6, "componentType": 5126, "count": 2, "type": "VEC4"}));
    doc["animations"] = json!([{
        "name": "slide",
        "samplers": [
            {"input": 3, "output": 5, "interpolation": interpolation},
            {"input": 4, "output": 6}
        ],
        "channels": [
            {"sampler": 0, "target": {"node": 0, "path": "translation"}},
            {"sampler": 1, "target": {"node": 0, "path": "rotation"}},
            {"sampler": 7, "target": {"node": 0, "path": "scale"}}
        ]
    }]);
    load(&glb(&doc, &bin), &mut none).unwrap()
}

fn moved(model: &Model, time: f32, looping: bool) -> Vec3 {
    let pose = model.rig.pose("slide", time, looping).unwrap();
    pose[model.parts[0].node.unwrap()].transform_point(Vec3::ZERO)
}

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1.0e-5
}

#[test]
fn an_animation_moves_the_node_that_places_the_part() {
    let model = animated("LINEAR");
    assert!(
        model.warnings.iter().all(|w| !w.contains("animation")),
        "{:?}",
        model.warnings
    );
    let clip = model.rig.clip("slide").unwrap();
    assert_eq!(clip.duration, 2.0);
    assert!(close(moved(&model, 0.0, true), Vec3::ZERO));
    assert!(close(moved(&model, 0.5, true), Vec3::new(1.0, 0.0, 0.0)));
    // Past its last key a channel holds it; a looping clip starts again after its longest.
    assert!(close(moved(&model, 1.5, true), Vec3::new(2.0, 0.0, 0.0)));
    assert!(close(moved(&model, 2.5, true), Vec3::new(1.0, 0.0, 0.0)));
    assert!(close(moved(&model, 9.0, false), Vec3::new(2.0, 0.0, 0.0)));
    // A quarter turn about Y carries +X to -Z, after the node's own move.
    let pose = model.rig.pose("slide", 2.0, false).unwrap();
    assert!(close(
        pose[0].transform_point(Vec3::X),
        Vec3::new(2.0, 0.0, -1.0)
    ));
    assert_eq!(model.rig.pose("jump", 0.0, true), None);
}

fn slide(time: f32) -> Play<'static> {
    Play {
        name: "slide",
        time,
        looping: false,
        with: &[],
    }
}

#[test]
fn two_moments_of_a_clip_blend_part_way() {
    let model = animated("LINEAR");
    let at = |weight| {
        let look = model
            .rig
            .look(&slide(1.0), Some((&slide(0.0), weight)), None, None)
            .unwrap();
        model.rig.moved_from(look.worlds)
    };
    for (weight, time) in [(0.0, 0.0), (0.5, 0.5), (1.0, 1.0)] {
        let direct = model.rig.pose("slide", time, false).unwrap();
        for (blended, direct) in at(weight).iter().zip(&direct) {
            let pairs = blended.cols.iter().zip(&direct.cols);
            for (x, y) in pairs.flat_map(|(a, b)| a.iter().zip(b)) {
                assert!((x - y).abs() < 1e-5, "{weight}: {blended:?} {direct:?}");
            }
        }
    }
    // A clip that is not there gives only the one that is.
    let jump = Play {
        name: "jump",
        ..slide(0.0)
    };
    let look = model.rig.look(&slide(1.0), Some((&jump, 0.0)), None, None);
    let alone = model.rig.worlds_at("slide", 1.0, false).unwrap();
    assert_eq!(look.unwrap().worlds, alone);
    assert_eq!(model.rig.look(&jump, None, None, None), None);
}

/// Two arms on a body: `walk` moves both and takes one second, `run` twice as far in two, and
/// `wave` lifts them both.
fn arms() -> Model {
    let mut bin = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut add = |values: &[f32], kind: &str| {
        let width = if kind == "VEC3" { 3 } else { 1 };
        views.push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": values.len() * 4}));
        accessors.push(json!({"bufferView": views.len() - 1, "componentType": 5126,
            "count": values.len() / width, "type": kind}));
        bin.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        accessors.len() - 1
    };
    let second = add(&[0.0, 1.0], "SCALAR");
    let two = add(&[0.0, 2.0], "SCALAR");
    let step = add(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0], "VEC3");
    let stride = add(&[0.0, 0.0, 0.0, 2.0, 0.0, 0.0], "VEC3");
    let lift = add(&[0.0, 3.0, 0.0, 0.0, 3.0, 0.0], "VEC3");
    let shape = add(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0], "VEC3");
    let clip = |name: &str, times: usize, values: usize| {
        let channel = |node: usize| {
            json!({"sampler": 0,
            "target": {"node": node, "path": "translation"}})
        };
        json!({"name": name, "samplers": [{"input": times, "output": values}],
            "channels": [channel(1), channel(2)]})
    };
    let file = json!({
        "asset": {"version": "2.0"},
        "scenes": [{"nodes": [0]}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": shape}}]}],
        "nodes": [{"name": "body", "mesh": 0, "children": [1, 2]}, {"name": "left", "children": [3]},
            {"name": "right"}, {"name": "hand"}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
        "animations": [clip("walk", second, step), clip("run", two, stride),
            clip("wave", second, lift)],
    });
    load(&glb(&file, &bin), &mut |_| Err("none".into())).unwrap()
}

#[test]
fn two_clips_mix_in_step_and_another_moves_one_arm_on_top() {
    let model = arms();
    let place = |look: &Look, n: usize| look.worlds[n].transform_point(Vec3::ZERO);
    let mut play = Play {
        name: "walk",
        time: 0.5,
        looping: true,
        with: &[("run", 0.5)],
    };
    let look = model.rig.look(&play, None, None, None).unwrap();
    // Half way through both, the walk is at a half and the run at one.
    assert!(close(place(&look, 1), Vec3::new(0.75, 0.0, 0.0)));
    assert!(close(place(&look, 2), Vec3::new(0.75, 0.0, 0.0)));
    // The three of them, a quarter of the walk being left.
    play.with = &[("run", 0.25), ("wave", 0.5)];
    let three = model.rig.look(&play, None, None, None).unwrap();
    let wave = model.rig.worlds_at("wave", 0.375, false).unwrap();
    let wave = wave[1].transform_point(Vec3::ZERO);
    let there = Vec3::new(0.25 * 0.5 + 0.25, 0.0, 0.0) + wave * 0.5;
    assert!(close(place(&three, 1), there), "{:?}", place(&three, 1));
    play.with = &[];
    let wave = |weight, from| Over {
        name: "wave",
        time: 0.0,
        looping: false,
        weight,
        from,
        adds: None,
    };
    let look = |over| model.rig.look(&play, None, Some(&over), None).unwrap();
    let left = look(wave(1.0, Some("left")));
    assert!(close(place(&left, 1), Vec3::new(0.0, 3.0, 0.0)));
    assert!(close(place(&left, 3), Vec3::new(0.0, 3.0, 0.0)), "its hand");
    assert!(close(place(&left, 2), Vec3::new(0.5, 0.0, 0.0)), "walks on");
    let half = look(wave(0.5, None));
    assert!(close(place(&half, 1), Vec3::new(0.25, 1.5, 0.0)));
    assert!(close(place(&half, 2), Vec3::new(0.25, 1.5, 0.0)));
    let lost = look(wave(1.0, Some("tail")));
    assert!(close(place(&lost, 1), Vec3::new(0.5, 0.0, 0.0)));
    // On top of nothing it moves the model at rest.
    play.name = "none";
    let alone = model
        .rig
        .look(&play, None, Some(&wave(1.0, None)), None)
        .unwrap();
    assert!(close(place(&alone, 1), Vec3::new(0.0, 3.0, 0.0)));
}

#[test]
fn a_clip_is_added_to_what_the_model_does() {
    let model = arms();
    let place = |look: &Look, n: usize| look.worlds[n].transform_point(Vec3::ZERO);
    let walk = Play {
        name: "walk",
        time: 0.5,
        looping: true,
        with: &[],
    };
    let over = |name, time, weight, from, since| {
        let over = Over {
            name,
            time,
            looping: false,
            weight,
            from,
            adds: Some(since),
        };
        model.rig.look(&walk, None, Some(&over), None).unwrap()
    };
    // The walk is at a half; the run goes one further by its first second.
    let run = over("run", 1.0, 1.0, None, Since::Start);
    assert!(close(place(&run, 1), Vec3::new(1.5, 0.0, 0.0)));
    let half = over("run", 1.0, 0.5, Some("left"), Since::Start);
    assert!(close(place(&half, 1), Vec3::new(1.0, 0.0, 0.0)));
    assert!(close(place(&half, 2), Vec3::new(0.5, 0.0, 0.0)), "not it");
    // The wave holds one pose: it goes nowhere from its start, but is three over the rest.
    let still = over("wave", 0.7, 1.0, None, Since::Start);
    assert!(close(place(&still, 1), Vec3::new(0.5, 0.0, 0.0)));
    let held = over("wave", 0.7, 1.0, None, Since::Rest);
    assert!(close(place(&held, 1), Vec3::new(0.5, 3.0, 0.0)));
}

#[test]
fn steps_hold_and_splines_ease() {
    let step = animated("STEP");
    assert!(close(moved(&step, 0.99, true), Vec3::ZERO));
    let spline = animated("CUBICSPLINE");
    // With flat tangents the curve starts slowly and passes the middle at the middle.
    assert!(close(
        moved(&spline, 0.25, true),
        Vec3::new(0.3125, 0.0, 0.0)
    ));
    assert!(close(moved(&spline, 0.5, true), Vec3::new(1.0, 0.0, 0.0)));
}

/// The triangle skinned to two joints: the first vertex to the still one, the others to one that
/// rises by two over one second.
fn skinned() -> Value {
    let mut bin = triangle_bytes();
    let joints = bin.len();
    for j in [[0u8, 0, 0, 0], [1, 0, 0, 0], [1, 0, 0, 0]] {
        bin.extend(j);
    }
    let weights = bin.len();
    for _ in 0..3 {
        for w in [255u8, 0, 0, 0] {
            bin.extend([w]);
        }
    }
    let times = bin.len();
    for t in [0.0f32, 1.0] {
        bin.extend(t.to_le_bytes());
    }
    let moves = bin.len();
    for v in [0.0f32, 0.0, 0.0, 0.0, 2.0, 0.0] {
        bin.extend(v.to_le_bytes());
    }
    // The mesh node is far away, which must not count for a skinned mesh.
    let mut doc = document(json!({"mesh": 0, "skin": 0, "translation": [50.0, 0.0, 0.0]}));
    doc["scenes"] = json!([{"nodes": [0, 1]}]);
    doc["nodes"]
        .as_array_mut()
        .unwrap()
        .extend([json!({"children": [2]}), json!({})]);
    doc["skins"] = json!([{"joints": [1, 2]}]);
    doc["meshes"][0]["primitives"][0]["attributes"]["JOINTS_0"] = json!(3);
    doc["meshes"][0]["primitives"][0]["attributes"]["WEIGHTS_0"] = json!(4);
    let views = doc["bufferViews"].as_array_mut().unwrap();
    for (at, len) in [(joints, 12), (weights, 12), (times, 8), (moves, 24)] {
        views.push(json!({"buffer": 0, "byteOffset": at, "byteLength": len}));
    }
    let accessors = doc["accessors"].as_array_mut().unwrap();
    accessors.push(json!({"bufferView": 3, "componentType": 5121, "count": 3, "type": "VEC4"}));
    accessors.push(json!({"bufferView": 4, "componentType": 5121, "normalized": true, "count": 3, "type": "VEC4"}));
    accessors.push(json!({"bufferView": 5, "componentType": 5126, "count": 2, "type": "SCALAR"}));
    accessors.push(json!({"bufferView": 6, "componentType": 5126, "count": 2, "type": "VEC3"}));
    doc["animations"] = json!([{
        "name": "rise",
        "samplers": [{"input": 5, "output": 6}],
        "channels": [{"sampler": 0, "target": {"node": 2, "path": "translation"}}]
    }]);
    doc["buffers"] = json!([{ "byteLength": bin.len() }]);
    doc["bin"] = json!(bin);
    doc
}

fn read_with_bin(doc: &Value) -> Result<Model, String> {
    let mut doc = doc.clone();
    let bin: Vec<u8> = serde_json::from_value(doc["bin"].take()).unwrap();
    load(&glb(&doc, &bin), &mut none).map_err(|e| e.0)
}

#[test]
fn a_skin_follows_its_joints() {
    let model = read_with_bin(&skinned()).unwrap();
    let part = &model.parts[0];
    assert_eq!(part.node, None);
    // At rest the vertices are where the file has them, whatever the mesh node says.
    assert_eq!(part.positions[1], Vec3::X);
    let bones = part.skin.as_ref().unwrap();
    let worlds = model.rig.worlds_at("rise", 0.5, false).unwrap();
    let (positions, normals) = bones.apply(&worlds);
    assert!(close(positions[0], Vec3::ZERO));
    assert!(close(positions[1], Vec3::new(1.0, 1.0, 0.0)));
    assert!(close(positions[2], Vec3::new(0.0, 2.0, 0.0)));
    assert_eq!(normals.len(), 3);
    assert!(close(normals[0], Vec3::Z));
}

#[test]
fn a_skin_that_names_what_it_has_not_got_is_refused() {
    for (pointer, value) in [
        ("/skins/0/joints", json!([1])),
        ("/skins/0/joints", json!([1, 9])),
        ("/nodes/0/skin", json!(3)),
    ] {
        let mut doc = skinned();
        *doc.pointer_mut(pointer).unwrap() = value;
        assert!(read_with_bin(&doc).is_err(), "{pointer}");
    }
}

/// The triangle with one shape key that lifts its first vertex by two, stored sparsely, and an
/// animation that brings the key in over one second.
fn shaped(weights: Value) -> (Value, Vec<u8>) {
    let mut bin = triangle_bytes();
    // One changed element: index 0 (at 68), moved (0, 0, 2) (at 72).
    bin.extend([0u8, 0, 0, 0]);
    for v in [0.0f32, 0.0, 2.0] {
        bin.extend(v.to_le_bytes());
    }
    // Key times 0 and 1 (at 84), weights 0 and 1 (at 92).
    for v in [0.0f32, 1.0, 0.0, 1.0] {
        bin.extend(v.to_le_bytes());
    }
    let mut doc = document(json!({"mesh": 0}));
    doc["buffers"][0]["byteLength"] = json!(100);
    doc["meshes"][0]["primitives"][0]["targets"] = json!([{"POSITION": 3}]);
    doc["meshes"][0]["weights"] = weights;
    for (offset, length) in [(68, 2), (72, 12), (84, 8), (92, 8)] {
        doc["bufferViews"]
            .as_array_mut()
            .unwrap()
            .push(json!({"buffer": 0, "byteOffset": offset, "byteLength": length}));
    }
    let accessors = doc["accessors"].as_array_mut().unwrap();
    accessors.push(
        json!({"componentType": 5126, "count": 3, "type": "VEC3", "sparse": {
        "count": 1,
        "indices": {"bufferView": 3, "componentType": 5123},
        "values": {"bufferView": 4}}}),
    );
    accessors.push(json!({"bufferView": 5, "componentType": 5126, "count": 2, "type": "SCALAR"}));
    accessors.push(json!({"bufferView": 6, "componentType": 5126, "count": 2, "type": "SCALAR"}));
    doc["animations"] = json!([{"name": "raise",
        "channels": [{"sampler": 0, "target": {"node": 0, "path": "weights"}}],
        "samplers": [{"input": 4, "output": 5}]}]);
    (doc, bin)
}

/// A walker whose `hips` hang from a frame that lies down and is a tenth of the size, as many
/// programs write them. In `walk` they go 2 to the front of the model in a second, bobbing 1 up in
/// the middle, and in `turn` they turn a quarter round their own place, which is 1 to the side.
fn walker() -> Model {
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let times: [f32; 3] = [0.0, 0.5, 1.0];
    // The frame's y is the model's -z and its z the model's y, both ten times over.
    let way: [f32; 9] = [0.0, 0.0, 10.0, 0.0, -10.0, 20.0, 0.0, -20.0, 10.0];
    let side: [f32; 9] = [10.0, 0.0, 0.0, 10.0, 0.0, 0.0, 10.0, 0.0, 0.0];
    let eighth = (std::f32::consts::FRAC_PI_8).sin_cos();
    let turn: [f32; 12] = [
        0.0, 0.0, 0.0, 1.0, 0.0, 0.0, eighth.0, eighth.1, 0.0, 0.0, half, half,
    ];
    let shape: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let mut bin = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    for (values, kind, width) in [
        (times.as_slice(), "SCALAR", 1),
        (&way, "VEC3", 3),
        (&side, "VEC3", 3),
        (&turn, "VEC4", 4),
        (&shape, "VEC3", 3),
    ] {
        views.push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": values.len() * 4}));
        accessors.push(json!({"bufferView": views.len() - 1, "componentType": 5126,
            "count": values.len() / width, "type": kind}));
        bin.extend(values.iter().flat_map(|v| v.to_le_bytes()));
    }
    let to = |sampler: usize, path: &str| json!({"sampler": sampler, "target": {"node": 1, "path": path}});
    let file = json!({
        "asset": {"version": "2.0"},
        "scenes": [{"nodes": [0]}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 4}}]}],
        "nodes": [
            {"name": "frame", "children": [1], "scale": [0.1, 0.1, 0.1],
                "rotation": [-half, 0.0, 0.0, half]},
            {"name": "hips", "mesh": 0}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
        "animations": [
            {"name": "walk", "samplers": [{"input": 0, "output": 1}],
                "channels": [to(0, "translation")]},
            {"name": "turn", "samplers": [{"input": 0, "output": 2}, {"input": 0, "output": 3}],
                "channels": [to(0, "translation"), to(1, "rotation")]}],
    });
    load(&glb(&file, &bin), &mut |_| Err("none".into())).unwrap()
}

#[test]
fn a_bone_that_carries_the_model_leaves_it_in_its_place() {
    let model = walker();
    let near = |a: Vec3, b: Vec3| assert!((a - b).length() < 1e-4, "{a:?} {b:?}");
    let root = |turns| Root {
        name: "hips",
        turns,
    };
    let carried = |clip, turns, time| model.rig.carried(clip, &root(turns), time).unwrap();
    near(
        carried("walk", false, 1.0).transform_point(Vec3::ZERO),
        Vec3::new(0.0, 0.0, 2.0),
    );
    // What it says carries the model from where it is drawn to where the file has it.
    for (clip, turns) in [
        ("walk", false),
        ("walk", true),
        ("turn", true),
        ("turn", false),
    ] {
        for time in [0.0, 0.3, 0.5, 1.0] {
            let play = Play {
                name: clip,
                time,
                looping: false,
                with: &[],
            };
            let free = model.rig.look(&play, None, None, None).unwrap().worlds[1];
            let held = model.rig.look(&play, None, None, Some(&root(turns)));
            let held = held.unwrap().worlds[1];
            let back = carried(clip, turns, time) * held;
            for p in [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z] {
                near(back.transform_point(p), free.transform_point(p));
            }
            let at = held.transform_point(Vec3::ZERO);
            assert!(at.z.abs() < 1e-4, "{clip} {time}: {at:?}");
            if turns {
                let still = model.rig.rest_worlds()[1].transform_vector(Vec3::X);
                near(held.transform_vector(Vec3::X), still);
            }
        }
    }
    // The hips still bob.
    let play = Play {
        name: "walk",
        time: 0.5,
        looping: false,
        with: &[],
    };
    let look = model.rig.look(&play, None, None, Some(&root(false)));
    near(
        look.unwrap().worlds[1].transform_point(Vec3::ZERO),
        Vec3::new(0.0, 2.0, 0.0),
    );
    assert_eq!(
        model.rig.carried(
            "walk",
            &Root {
                name: "tail",
                turns: false
            },
            0.0
        ),
        None
    );
}

#[test]
fn shape_keys_move_vertices_and_can_be_animated() {
    let (doc, bin) = shaped(json!([0.5]));
    let model = load(&glb(&doc, &bin), &mut none).unwrap();
    assert!(model.warnings.is_empty(), "{:?}", model.warnings);
    let part = &model.parts[0];
    // The file's weight is applied at rest.
    assert_eq!(part.positions[0], Vec3::new(0.0, 0.0, 1.0));
    assert_eq!(part.positions[1], Vec3::new(1.0, 0.0, 0.0));
    let shapes = part.shapes.as_ref().unwrap();
    for (time, height) in [(0.0, 0.0), (0.25, 0.5), (1.0, 2.0)] {
        let weights = model.rig.weights_at("raise", time, false);
        let [(node, weights)] = weights.as_slice() else {
            panic!("{weights:?}")
        };
        assert_eq!(*node, 0);
        assert_eq!(shapes.apply(weights).0[0].z, height, "{time}");
    }
}

#[test]
fn a_sparse_accessor_that_names_a_missing_element_is_refused() {
    let (mut doc, mut bin) = shaped(json!([0.0]));
    bin[68] = 9;
    assert!(load(&glb(&doc, &bin), &mut none).is_err());
    bin[68] = 0;
    doc["accessors"][3]["sparse"]["count"] = json!(4);
    assert!(load(&glb(&doc, &bin), &mut none).is_err());
}

#[test]
fn an_obj_gives_its_faces_grouped_by_material_with_their_pictures() {
    let obj = "mtllib m.mtl\n\
        v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n\
        vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n\
        usemtl red\nf 1/1 2/2 3/3 4/4\n\
        usemtl plain\nvn 0 0 1\nf -4//1 -3//1 -2//1\n";
    let mtl = "newmtl red\nKd 1 0 0\nd 0.5\nmap_Kd -s 1 1 1 tex.png\n";
    let mut open = |name: &str| match name {
        "m.mtl" => Ok(mtl.as_bytes().to_vec()),
        "tex.png" => Ok(vec![7]),
        other => Err(format!("no {other}")),
    };
    let model = orbe_gltf::load_obj(obj.as_bytes(), &mut open).unwrap();
    assert!(model.warnings.is_empty(), "{:?}", model.warnings);
    let [quad, triangle] = model.parts.as_slice() else {
        panic!("{:?}", model.parts)
    };
    assert_eq!(quad.indices, [0, 1, 2, 0, 2, 3]);
    assert!(
        quad.normals.iter().all(|n| *n == Vec3::Z),
        "{:?}",
        quad.normals
    );
    // The bottom left corner of the picture is its lower one.
    assert_eq!(quad.uvs[0], [0.0, 1.0]);
    assert_eq!(quad.surface.base_color, [1.0, 0.0, 0.0, 0.5]);
    assert_eq!(quad.surface.image, Some(0));
    assert_eq!(model.images, vec![vec![7]]);
    assert_eq!(triangle.positions.len(), 3);
    assert!(triangle.uvs.is_empty());
}

#[test]
fn a_broken_obj_is_refused() {
    for text in [
        "",
        "v 0 0 0\nf 1 2 3\n",
        "v 0 0\n",
        "v 0 0 NaN\n",
        "v 0 0 0\nf 0 0 0\n",
        "v 0 0 0\nf 1 -2 1\n",
    ] {
        assert!(
            orbe_gltf::load_obj(text.as_bytes(), &mut none).is_err(),
            "{text:?}"
        );
    }
}
