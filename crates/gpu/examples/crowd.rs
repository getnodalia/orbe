// SPDX-License-Identifier: MIT
//! How long a scene of many nodes that wear the same shape takes, read again for each picture as
//! a running game does. Usage: `cargo run --release -p orbe-gpu --example crowd [how many]`.

use orbe_core::Variant;
use orbe_math::{Color, Mat4, Vec3};
use orbe_render3d::{build_scene3d, Camera3d};
use orbe_scene::SceneTree;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let many = std::env::args().nth(1).map_or(Ok(5000), |n| n.parse())?;
    let mut tree = SceneTree::new("Crowd", "Node3D")?;
    let side = f64::from(many).sqrt().ceil() as i32;
    for i in 0..many {
        let h = tree.add_child(tree.root(), &format!("Ball{i}"), "MeshInstance3D")?;
        let at = Vec3::new(
            (i % side - side / 2) as f32,
            0.0,
            -((i / side) as f32) - 3.0,
        );
        tree.set_property(h, "position", Variant::Vec3(at))?;
        tree.set_property(h, "mesh", Variant::from("sphere"))?;
        let color = Color::new((i % 7) as f32 / 7.0, 0.5, (i % 5) as f32 / 5.0, 1.0);
        tree.set_property(h, "albedo", Variant::Color(color))?;
    }
    let sun = tree.add_child(tree.root(), "Sun", "DirectionalLight3D")?;
    tree.set_property(sun, "rotation", Variant::Vec3(Vec3::new(-1.0, 0.5, 0.0)))?;
    let gpu = orbe_gpu::Gpu::new()?;
    println!("{}", gpu.adapter_name());
    for round in 0..4 {
        let start = Instant::now();
        let mut scene = build_scene3d(&tree);
        scene.camera = Some(Camera3d {
            world: Mat4::from_translation(Vec3::new(0.0, 4.0, 0.0)),
            ..Camera3d::default()
        });
        let read = start.elapsed();
        gpu.render3d(&scene, 320, 180, Color::new(0.1, 0.1, 0.1, 1.0))?;
        let all = start.elapsed();
        println!(
            "picture {round}: scene {read:.1?}, drawing {:.1?}",
            all - read
        );
    }
    Ok(())
}
