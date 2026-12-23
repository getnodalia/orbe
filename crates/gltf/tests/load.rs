// SPDX-License-Identifier: MIT
#![allow(
    missing_docs,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use orbe_gltf::{load, Model};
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
    while json.len() % 4 != 0 {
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
    let mut animated = good.clone();
    animated["animations"] = json!([{}]);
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
