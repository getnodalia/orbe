// SPDX-License-Identifier: MIT
//! Draws a courtyard with everything the 3D renderer has, to be looked at:
//! `cargo run --release -p orbe-gpu --example look3d -- out.ppm`.

use orbe_gpu::Gpu;
use orbe_math::{Color, Mat4, Vec3};
use orbe_render::Image;
use orbe_render3d::{
    render3d, Camera3d, ContactShadow, Environment, Light, LightKind, Material, Mesh, Object,
    Scene3d, Sky, Tonemap,
};
use std::error::Error;
use std::sync::Arc;

fn main() -> Result<(), Box<dyn Error>> {
    let path = std::env::args().nth(1).ok_or("the picture to write")?;
    let mut objects = Vec::new();
    let mut add = |mesh: Mesh, at: Vec3, c: [f32; 3], metallic: f32, roughness: f32| {
        objects.push(Object {
            mesh: Arc::new(mesh),
            world: Mat4::from_translation(at),
            material: Material {
                albedo: Color::new(c[0], c[1], c[2], 1.0),
                metallic,
                roughness,
                ..Material::default()
            },
            skin: Default::default(),
            source: None,
            facing: None,
            showing: orbe_render3d::Showing::default(),
        });
    };
    let stone = [0.55, 0.5, 0.44];
    add(Mesh::plane(400.0, 400.0)?, Vec3::ZERO, stone, 0.0, 0.9);
    for i in 0..5 {
        let x = i as f32 * 1.3 - 2.6;
        let rough = i as f32 / 4.0;
        let ball = || Mesh::sphere(0.5, 48, 24);
        add(
            ball()?,
            Vec3::new(x, 0.5, 0.0),
            [0.95, 0.75, 0.4],
            1.0,
            rough,
        );
        add(
            ball()?,
            Vec3::new(x, 0.5, 1.4),
            [0.1, 0.25, 0.6],
            0.0,
            rough,
        );
    }
    add(
        Mesh::cuboid(Vec3::new(8.0, 2.4, 0.4))?,
        Vec3::new(0.0, 1.2, -1.6),
        [0.7; 3],
        0.0,
        0.8,
    );
    for i in 0..30 {
        let z = -4.0 - i as f32 * 6.0;
        for x in [-5.0, 5.0] {
            add(
                Mesh::cuboid(Vec3::new(0.7, 4.0, 0.7))?,
                Vec3::new(x, 2.0, z),
                stone,
                0.0,
                0.8,
            );
        }
    }
    let eye = Vec3::new(0.0, 2.6, 6.5);
    let (sin, cos) = (-0.22_f32).sin_cos();
    let mut world = Mat4::from_translation(eye);
    world.cols[1] = [0.0, cos, sin, 0.0];
    world.cols[2] = [0.0, -sin, cos, 0.0];
    let scene = Scene3d {
        objects,
        lights: vec![Light {
            kind: LightKind::Directional {
                direction: Vec3::new(-0.6, -0.8, -0.35),
            },
            color: Color::new(1.0, 0.93, 0.82, 1.0),
            energy: 3.0,
            shine: 1.0,
            darkness: 1.0,
            mist: 1.0,
            shadows: true,
            blur: 1.0,
            layers: orbe_render3d::ALL_LAYERS,
            casters: orbe_render3d::ALL_LAYERS,
            projector: None,
            far: None,
        }],
        camera: Some(Camera3d {
            world,
            fov_y: 0.9,
            ..Camera3d::default()
        }),
        environment: Environment {
            sky: Some(Sky {
                top: Color::new(0.12, 0.27, 0.6, 1.0),
                horizon: Color::new(0.6, 0.68, 0.75, 1.0),
                ground: Color::new(0.2, 0.17, 0.13, 1.0),
            }),
            contact: Some(ContactShadow {
                radius: 0.6,
                strength: 2.0,
            }),
            tonemap: Tonemap::Aces,
            ..Environment::default()
        },
        ..Scene3d::default()
    };
    let clear = Color::new(0.0, 0.0, 0.0, 1.0);
    let drawn: Image = match Gpu::new() {
        Ok(gpu) => gpu.render3d(&scene, 1280, 720, clear)?,
        Err(_) => render3d(&scene, 1280, 720, clear)?,
    };
    // A PPM, which most viewers open.
    let mut out = format!("P6 {} {} 255\n", drawn.width(), drawn.height()).into_bytes();
    out.extend(drawn.pixels().chunks(4).flat_map(|p| p.iter().take(3)));
    std::fs::write(path, out)?;
    Ok(())
}
