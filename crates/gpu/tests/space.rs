// SPDX-License-Identifier: MIT
//! The 3D pass must agree with the CPU rasteriser. The tests skip when the machine has no
//! graphics adapter.
#![allow(
    missing_docs,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use orbe_gpu::{Gpu, GpuError};
use orbe_math::{Color, Mat4, Vec3};
use orbe_render::{Image, Texture};
use orbe_render3d::{
    render3d, Blend, Camera3d, Casts, Coat, Environment, Fog, Light, LightKind, Material, Mesh,
    Object, Probe, Probes, Projector, Scene3d, Skin, Sky, Slide, Tonemap, When, MAX_LIGHTS,
};
use orbe_render3d::{Cloud, CloudShape, Decal, Laid, Mist};
use std::sync::Arc;

const CLEAR: Color = Color::new(0.1, 0.1, 0.15, 1.0);

fn gpu() -> Option<Gpu> {
    match Gpu::new() {
        Ok(g) => {
            eprintln!("using adapter: {}", g.adapter_name());
            Some(g)
        }
        // A card that refuses what Orbe asks for is a fault of Orbe's, not a machine without one.
        Err(GpuError::Device(e)) if e.contains("Validation") => panic!("{e}"),
        Err(GpuError::NoAdapter | GpuError::Device(_)) => {
            eprintln!("skipped: no usable graphics adapter");
            None
        }
        Err(e) => panic!("unexpected error: {e}"),
    }
}

fn object(mesh: Mesh, at: Vec3, albedo: Color, skin: Skin) -> Object {
    Object {
        mesh: Arc::new(mesh),
        world: Mat4::from_translation(at) * Mat4::from_scale(Vec3::new(1.0, 1.3, 1.0)),
        material: Material {
            albedo,
            metallic: 0.3,
            roughness: 0.35,
            unlit: false,
            emission: Color::new(0.0, 0.0, 0.0, 1.0),
        },
        skin,
        source: None,
        facing: None,
        showing: orbe_render3d::Showing::default(),
    }
}

/// A sphere, a cube with a picture that has holes, a floor that crosses the near plane, and two
/// lights.
fn scene() -> Scene3d {
    let texels: Vec<u8> = (0..16)
        .flat_map(|i| {
            if (i / 4 + i % 4) % 2 == 0 {
                [240, 200, 40, 255]
            } else {
                [30, 90, 200, if i == 5 { 0 } else { 255 }]
            }
        })
        .collect();
    let picture = Skin {
        texture: Some(Arc::new(Texture::from_rgba8(4, 4, &texels).unwrap())),
        cutoff: Some(0.5),
        double_sided: true,
        ..Skin::default()
    };
    let cube = Mesh::cuboid(Vec3::new(1.2, 1.2, 1.2)).unwrap();
    let uvs = (0..cube.positions().len())
        .map(|i| [[0.0, 0.0], [1.5, 0.0], [1.5, 1.5], [0.0, 1.5]][i % 4])
        .collect();
    let cube = cube.with_uvs(uvs).unwrap();
    let mut turned = object(
        cube,
        Vec3::new(1.0, 0.1, -4.0),
        Color::new(1.0, 1.0, 1.0, 1.0),
        picture,
    );
    turned.world =
        turned.world * Mat4::from_quat(orbe_math::Quat::from_axis_angle(Vec3::Y, 0.6).unwrap());
    Scene3d {
        decals: Vec::new(),
        clouds: Vec::new(),
        objects: vec![
            object(
                Mesh::sphere(0.8, 24, 12).unwrap(),
                Vec3::new(-0.9, 0.0, -4.0),
                Color::new(0.9, 0.2, 0.2, 1.0),
                Skin::default(),
            ),
            turned,
            object(
                Mesh::plane(30.0, 30.0).unwrap(),
                Vec3::new(0.0, -1.2, 0.0),
                Color::new(0.6, 0.6, 0.6, 1.0),
                Skin::default(),
            ),
        ],
        lights: vec![
            Light::directional(
                Vec3::new(-0.3, -1.0, -0.6),
                Color::new(1.0, 0.95, 0.9, 1.0),
                3.0,
            ),
            Light::directional(
                Vec3::new(1.0, 0.0, -0.2),
                Color::new(0.2, 0.3, 1.0, 1.0),
                1.0,
            ),
        ],
        camera: Some(Camera3d::default()),
        ambient: Color::new(0.1, 0.1, 0.1, 1.0),
        environment: Environment::default(),
        panorama: None,
        probes: Vec::new(),
        time: 0.0,
    }
}

/// The share of pixels that differ by more than `by` in any channel.
fn differing(a: &Image, b: &Image, by: u8) -> f64 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    let pixels = a
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.pixels().as_chunks::<4>().0);
    let off = pixels
        .filter(|(x, y)| x.iter().zip(y.iter()).any(|(p, q)| p.abs_diff(*q) > by))
        .count();
    off as f64 / f64::from(a.width() * a.height())
}

/// A normal map of four tilts and a glow picture, on the sphere-sized cube that already has
/// coordinates.
#[test]
fn normal_and_glow_maps_look_the_same_on_the_card_as_on_the_processor() {
    let Some(gpu) = gpu() else { return };
    let map = |bytes: [[u8; 4]; 4]| Arc::new(Texture::from_data8(2, 2, &bytes.concat()).unwrap());
    let normals = map([
        [200, 128, 230, 255],
        [56, 128, 230, 255],
        [128, 200, 230, 255],
        [128, 56, 230, 255],
    ]);
    let glow = map([
        [255, 0, 0, 255],
        [0, 0, 0, 255],
        [0, 0, 0, 255],
        [0, 255, 0, 255],
    ]);
    let plain = scene();
    let mut mapped = plain.clone();
    let cube = &mut mapped.objects[1];
    cube.skin.normal = Some((normals, 1.0));
    cube.skin.glow = Some(glow);
    cube.material.emission = Color::new(0.5, 0.5, 0.5, 1.0);
    cube.material.metallic = 1.0;
    cube.material.roughness = 0.8;
    cube.skin.metal_rough = Some(map([
        [0, 80, 255, 255],
        [0, 255, 0, 255],
        [0, 160, 128, 255],
        [0, 60, 40, 255],
    ]));
    for (w, h) in [(160, 120), (97, 131)] {
        let reference = render3d(&mapped, w, h, CLEAR).unwrap();
        let drawn = gpu.render3d(&mapped, w, h, CLEAR).unwrap();
        let share = differing(&reference, &drawn, 4);
        assert!(share < 0.02, "{w}x{h}: {share} of the pixels differ");
        let without = render3d(&plain, w, h, CLEAR).unwrap();
        assert!(differing(&reference, &without, 8) > 0.02);
    }
}

#[test]
fn a_panorama_sky_looks_the_same_on_the_card_as_on_the_processor() {
    let Some(gpu) = gpu() else { return };
    let texels: Vec<u8> = (0..32_u8)
        .flat_map(|i| [i * 7, 255 - i * 7, 120, 255])
        .collect();
    let mut outdoors = scene();
    outdoors.environment.sky = Some(Sky {
        top: CLEAR,
        horizon: CLEAR,
        ground: CLEAR,
    });
    outdoors.panorama = Some(Arc::new(Texture::from_rgba8(8, 4, &texels).unwrap()));
    let reference = render3d(&outdoors, 160, 120, CLEAR).unwrap();
    let drawn = gpu.render3d(&outdoors, 160, 120, CLEAR).unwrap();
    let share = differing(&reference, &drawn, 4);
    assert!(share < 0.02, "{share} of the pixels differ");
}

#[test]
fn see_through_things_look_the_same_on_the_card_as_on_the_processor() {
    let Some(gpu) = gpu() else { return };
    let texels: Vec<u8> = (0..16_u8)
        .flat_map(|i| [255, 200, 90, [0, 90, 170, 255][usize::from(i % 4)]])
        .collect();
    let puff = Skin {
        texture: Some(Arc::new(Texture::from_rgba8(4, 4, &texels).unwrap())),
        double_sided: true,
        soft: 0.3,
        ..Skin::default()
    };
    let mut full = scene();
    full.lights[0].shadows = true;
    full.environment.fog = Some(Fog {
        color: Color::new(0.5, 0.6, 0.7, 1.0),
        density: 0.05,
    });
    full.environment.contact = Some(orbe_render3d::ContactShadow {
        radius: 0.6,
        strength: 1.5,
    });
    let bare = full.clone();
    let quad = |at, color, blend, skin: &Skin| {
        let mesh = Mesh::plane(1.4, 1.4).unwrap();
        let uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let mut o = object(
            mesh.with_uvs(uvs).unwrap(),
            at,
            color,
            Skin {
                blend,
                ..skin.clone()
            },
        );
        o.world =
            o.world * Mat4::from_quat(orbe_math::Quat::from_axis_angle(Vec3::X, 1.3).unwrap());
        o
    };
    let white = |a| Color::new(1.0, 1.0, 1.0, a);
    full.objects.insert(
        0,
        quad(Vec3::new(0.2, 0.3, -2.5), white(0.9), Blend::Add, &puff),
    );
    full.objects.insert(
        1,
        quad(Vec3::new(-0.6, 0.2, -3.0), white(0.8), Blend::Mix, &puff),
    );
    full.objects.push(object(
        Mesh::sphere(0.7, 24, 12).unwrap(),
        Vec3::new(0.3, 0.2, -3.2),
        Color::new(0.2, 0.7, 0.9, 0.6),
        Skin {
            blend: Blend::Mix,
            soft: 0.5,
            ..Skin::default()
        },
    ));
    for clear in [CLEAR, Color::new(0.0, 0.0, 0.0, 0.0)] {
        let reference = render3d(&full, 160, 120, clear).unwrap();
        let drawn = gpu.render3d(&full, 160, 120, clear).unwrap();
        let share = differing(&reference, &drawn, 4);
        assert!(share < 0.02, "{share} of the pixels differ");
        let without = render3d(&bare, 160, 120, clear).unwrap();
        assert!(differing(&reference, &without, 8) > 0.1);
    }
}

/// Two shapes taking turns, some see-through, so that objects drawn in one go are not neighbours
/// and those that must keep their order are.
#[test]
fn what_is_seen_over_everything_looks_the_same_on_the_card_as_on_the_processor() {
    let Some(gpu) = gpu() else { return };
    let mut scene = scene();
    let board = |x: f32, z: f32, albedo, turn| {
        object(
            Mesh::cuboid(Vec3::new(1.5, 0.8, 0.01)).unwrap(),
            Vec3::new(x, 0.1, z),
            albedo,
            Skin {
                blend: Blend::Mix,
                over: true,
                turn,
                ..Skin::default()
            },
        )
    };
    // Both behind the rest; the farther one is drawn later because it says so.
    let plain = render3d(&scene, 160, 120, CLEAR).unwrap();
    scene
        .objects
        .push(board(0.6, -9.0, Color::new(1.0, 0.1, 0.1, 0.9), 1));
    scene
        .objects
        .push(board(0.0, -7.0, Color::new(0.1, 1.0, 0.1, 0.9), 0));
    let reference = render3d(&scene, 160, 120, CLEAR).unwrap();
    assert!(differing(&plain, &reference, 8) > 0.01);
    let drawn = gpu.render3d(&scene, 160, 120, CLEAR).unwrap();
    let share = differing(&reference, &drawn, 4);
    assert!(share < 0.01, "{share} of the pixels differ");
}

#[test]
fn a_fine_picture_far_away_is_its_mean_colour() {
    let Some(gpu) = gpu() else { return };
    // Black and white dots one by one: seen from afar, an even grey.
    let dots: Vec<u8> = (0..256 * 256)
        .flat_map(|i| [[0, 0, 0, 255], [255; 4]][(i / 256 + i) % 2])
        .collect();
    let wall = Mesh::cuboid(Vec3::new(2.0, 2.0, 2.0)).unwrap();
    let uvs = (0..wall.positions().len())
        .map(|i| [[0.0, 0.0], [3.0, 0.0], [3.0, 3.0], [0.0, 3.0]][i % 4])
        .collect();
    let mut wall = object(
        wall.with_uvs(uvs).unwrap(),
        Vec3::new(0.0, 0.0, -4.0),
        Color::new(1.0, 1.0, 1.0, 1.0),
        Skin {
            texture: Some(Arc::new(Texture::from_rgba8(256, 256, &dots).unwrap())),
            ..Skin::default()
        },
    );
    wall.material.unlit = true;
    let mut scene = scene();
    scene.objects = vec![wall];
    let drawn = gpu.render3d(&scene, 160, 120, CLEAR).unwrap();
    let inside: Vec<u8> = (50..70)
        .flat_map(|y| (70..90).map(move |x| (y * 160 + x) * 4))
        .map(|at| drawn.pixels()[at])
        .collect();
    let (low, high) = (inside.iter().min().unwrap(), inside.iter().max().unwrap());
    // Half of the light is 188 of 255 as it is stored.
    assert!(*low >= 184 && *high <= 192, "{low} to {high}");
}

#[test]
fn a_crowd_that_shares_its_shapes_looks_the_same_as_one_by_one() {
    let Some(gpu) = gpu() else { return };
    let mut crowd = scene();
    crowd.objects.clear();
    crowd.lights[0].shadows = true;
    let ball = Arc::new(Mesh::sphere(0.3, 16, 8).unwrap());
    let block = Arc::new(Mesh::cuboid(Vec3::new(0.4, 0.4, 0.4)).unwrap());
    for i in 0..255_usize {
        let (x, z) = ((i % 20) as f32, (i / 20) as f32);
        let mut one = object(
            Mesh::cuboid(Vec3::ONE).unwrap(),
            Vec3::new(x * 0.6 - 6.0, (i % 3) as f32 * 0.4 - 1.0, -z * 0.7 - 2.0),
            Color::new(x / 20.0, z / 15.0, 0.5, if i % 5 == 0 { 0.5 } else { 1.0 }),
            Skin {
                blend: [Blend::Mix, Blend::Opaque][usize::from(i % 5 != 0)],
                ..Skin::default()
            },
        );
        one.mesh = Arc::clone([&ball, &block][i % 2]);
        crowd.objects.push(one);
    }
    let reference = render3d(&crowd, 160, 120, CLEAR).unwrap();
    let drawn = gpu.render3d(&crowd, 160, 120, CLEAR).unwrap();
    let share = differing(&reference, &drawn, 4);
    assert!(share < 0.02, "{share} of the pixels differ");
}

#[test]
fn a_scene_looks_the_same_on_the_card_as_on_the_processor() {
    let Some(gpu) = gpu() else { return };
    let scene = scene();
    for (w, h) in [(160, 120), (97, 131)] {
        let reference = render3d(&scene, w, h, CLEAR).unwrap();
        let drawn = gpu.render3d(&scene, w, h, CLEAR).unwrap();
        let share = differing(&reference, &drawn, 3);
        // Only samples exactly on an edge may fall to the other side.
        assert!(share < 0.005, "{w}x{h}: {share} of the pixels differ");
    }
    // Sky, fog and exposure agree too.
    let mut outdoors = scene.clone();
    outdoors.environment = Environment {
        background: None,
        sky_light: 0.7,
        sky_energy: 1.5,
        contact: None,
        reflections: None,
        mist: None,
        glow: Some(orbe_render3d::Glow {
            intensity: 1.0,
            threshold: 0.5,
        }),
        sky: Some(Sky {
            top: Color::new(0.1, 0.2, 0.6, 1.0),
            horizon: Color::new(0.6, 0.6, 0.6, 1.0),
            ground: Color::new(0.1, 0.08, 0.05, 1.0),
        }),
        fog: Some(Fog {
            color: Color::new(0.5, 0.55, 0.6, 1.0),
            density: 0.15,
        }),
        exposure: 0.8,
        tonemap: Tonemap::Aces,
    };
    let reference = render3d(&outdoors, 160, 120, CLEAR).unwrap();
    let drawn = gpu.render3d(&outdoors, 160, 120, CLEAR).unwrap();
    let share = differing(&reference, &drawn, 3);
    assert!(share < 0.005, "outdoors: {share} of the pixels differ");
    assert!(differing(&reference, &render3d(&scene, 160, 120, CLEAR).unwrap(), 8) > 0.2);
    // The second picture of the same scene comes from what is already on the card.
    let again = gpu.render3d(&scene, 160, 120, CLEAR).unwrap();
    assert_eq!(again, gpu.render3d(&scene, 160, 120, CLEAR).unwrap());
}

#[test]
fn hostile_scenes_are_drawn_or_refused_without_panicking() {
    let Some(gpu) = gpu() else { return };
    let empty = gpu.render3d(&Scene3d::default(), 8, 8, CLEAR).unwrap();
    assert_eq!(empty, render3d(&Scene3d::default(), 8, 8, CLEAR).unwrap());
    assert!(gpu.render3d(&scene(), 0, 8, CLEAR).is_err());
    assert!(gpu.render3d(&scene(), 100_000, 8, CLEAR).is_err());
    let mut broken = scene();
    broken.objects[0].world = Mat4::from_scale(Vec3::ZERO);
    broken.objects[1].material.roughness = f32::NAN;
    broken.objects[2].world = Mat4::from_translation(Vec3::new(f32::INFINITY, 0.0, 0.0));
    broken.lights[0].energy = f32::NAN;
    broken.ambient = Color::new(f32::NAN, 0.0, 0.0, 1.0);
    gpu.render3d(&broken, 16, 16, CLEAR).unwrap();
    // Lights past the limit are left out, and a card is not asked for more maps than it has.
    let mut bright = scene();
    bright.lights = vec![bright.lights[0].clone(); MAX_LIGHTS + 1];
    for light in &mut bright.lights {
        light.shadows = true;
    }
    gpu.render3d(&bright, 16, 16, CLEAR).unwrap();
}

/// The same scene lit by a sun, a bulb, a spotlight and a wide spotlight, all casting shadows.
#[test]
fn shadows_bulbs_and_spotlights_match_the_processor() {
    let Some(gpu) = gpu() else { return };
    let above = Vec3::new(0.4, 2.5, -3.0);
    let spot = |angle: f32| LightKind::Spot {
        position: above,
        direction: Vec3::new(-0.2, -1.0, -0.4),
        range: 12.0,
        attenuation: 1.0,
        angle: angle.to_radians(),
        angle_attenuation: 1.0,
    };
    let kinds = [
        LightKind::Directional {
            direction: Vec3::new(-0.5, -1.0, -0.3),
        },
        LightKind::Point {
            position: above,
            range: 12.0,
            attenuation: 1.0,
        },
        spot(35.0),
        spot(80.0),
        LightKind::Area {
            position: above,
            right: Vec3::new(0.9, 0.3, 0.0),
            up: Vec3::new(0.0, 0.1, -0.4),
            range: 12.0,
            attenuation: 1.0,
        },
        // A tube on its side.
        LightKind::Area {
            position: Vec3::new(-1.0, 1.5, -3.0),
            right: Vec3::new(1.0, 0.0, 0.2),
            up: Vec3::new(0.0, 0.05, -0.1),
            range: 9.0,
            attenuation: 0.5,
        },
    ];
    let mut scene = scene();
    // A floor small enough for the sun's map to be fine.
    scene.objects[2] = object(
        Mesh::plane(8.0, 8.0).unwrap(),
        Vec3::new(0.0, -1.2, -4.0),
        Color::new(0.6, 0.6, 0.6, 1.0),
        Skin::default(),
    );
    for kind in kinds {
        let light = Light {
            shine: 1.0,
            darkness: 1.0,
            mist: 1.0,
            kind,
            color: Color::new(1.0, 1.0, 1.0, 1.0),
            energy: 6.0,
            shadows: true,
            blur: 2.0,
            layers: orbe_render3d::ALL_LAYERS,
            casters: orbe_render3d::ALL_LAYERS,
            projector: None,
            far: None,
        };
        scene.lights = vec![light.clone()];
        let reference = render3d(&scene, 160, 120, CLEAR).unwrap();
        let drawn = gpu.render3d(&scene, 160, 120, CLEAR).unwrap();
        let share = differing(&reference, &drawn, 4);
        assert!(share < 0.01, "{kind:?}: {share} of the pixels differ");
        // Things on other layers than those of the light, its shadows and the camera.
        let mut picky = scene.clone();
        for (i, o) in picky.objects.iter_mut().enumerate() {
            o.showing.layers = 1 << (i % 3);
            o.showing.casts = [Casts::On, Casts::Only, Casts::Off][i / 3 % 3];
        }
        for (layers, casters, seen) in [(1, 6, 7), (6, 3, 7), (1 << 2, 7, 5), (7, 1, 6)] {
            picky.lights[0].layers = layers;
            picky.lights[0].casters = casters;
            if let Some(camera) = &mut picky.camera {
                camera.layers = seen;
            }
            let reference = render3d(&picky, 160, 120, CLEAR).unwrap();
            let drawn = gpu.render3d(&picky, 160, 120, CLEAR).unwrap();
            let share = differing(&reference, &drawn, 4);
            assert!(
                share < 0.01,
                "{kind:?} {layers}: {share} of the pixels differ"
            );
        }
        // A faint shadow with strong highlights, and a light that takes light away from another.
        let mut two = scene.clone();
        two.lights[0].darkness = 0.4;
        two.lights[0].shine = 3.5;
        two.lights.push(Light {
            energy: -1.5,
            ..Light::directional(
                Vec3::new(0.3, -1.0, -0.6),
                Color::new(1.0, 0.5, 0.2, 1.0),
                1.0,
            )
        });
        let changed = render3d(&two, 160, 120, CLEAR).unwrap();
        let drawn = gpu.render3d(&two, 160, 120, CLEAR).unwrap();
        let share = differing(&changed, &drawn, 4);
        assert!(share < 0.01, "{kind:?}: {share} of the pixels differ");
        assert!(differing(&reference, &changed, 8) > 0.01, "{kind:?}");
        // And the shadow really is there.
        scene.lights = vec![Light {
            shadows: false,
            blur: 1.0,
            ..light.clone()
        }];
        let open = render3d(&scene, 160, 120, CLEAR).unwrap();
        assert!(differing(&reference, &open, 8) > 0.01, "{kind:?}");
    }
    // A scene that stops casting after one that did still draws.
    gpu.render3d(&scene, 64, 48, CLEAR).unwrap();
}

/// Lights that throw pictures of several sizes, turned and through a hole, over the scene.
#[test]
fn thrown_pictures_match_the_processor() {
    let Some(gpu) = gpu() else { return };
    let window = |across: u32, down: u32| {
        let texels: Vec<u8> = (0..across * down)
            .flat_map(|i| {
                let (x, y) = (i % across, i / across);
                let (r, g) = (x * 255 / across, y * 255 / down);
                [r as u8, g as u8, 200, if x == y { 0 } else { 255 }]
            })
            .collect();
        Arc::new(Slide::new(
            &Texture::from_rgba8(across, down, &texels).unwrap(),
        ))
    };
    let slides = [window(5, 3), window(9, 24), window(700, 40)];
    let turned = (Vec3::new(0.8, 0.0, 0.6), Vec3::new(-0.6, 0.0, 0.8));
    let light = |kind, slide: &Arc<Slide>, (right, up)| Light {
        shine: 1.0,
        darkness: 1.0,
        mist: 1.0,
        kind,
        color: Color::new(1.0, 1.0, 1.0, 1.0),
        energy: 6.0,
        shadows: true,
        blur: 1.0,
        layers: orbe_render3d::ALL_LAYERS,
        casters: orbe_render3d::ALL_LAYERS,
        far: None,
        projector: Some(Projector {
            slide: Arc::clone(slide),
            right,
            up,
        }),
    };
    let spot = LightKind::Spot {
        position: Vec3::new(0.5, 4.0, -3.0),
        direction: -Vec3::Y,
        range: 15.0,
        attenuation: 1.0,
        angle: 0.6,
        angle_attenuation: 1.0,
    };
    let bulb = LightKind::Point {
        position: Vec3::new(-0.5, 2.0, -1.5),
        range: 12.0,
        attenuation: 1.0,
    };
    let mut scene = scene();
    let plain = render3d(&scene, 160, 120, CLEAR).unwrap();
    for lights in [
        vec![light(spot, &slides[0], turned)],
        vec![light(bulb, &slides[1], (Vec3::X, Vec3::Y))],
        vec![
            light(bulb, &slides[2], (Vec3::Z, Vec3::Y)),
            light(spot, &slides[1], turned),
            light(spot, &slides[0], (Vec3::X, -Vec3::Z)),
        ],
    ] {
        scene.lights = lights;
        let reference = render3d(&scene, 160, 120, CLEAR).unwrap();
        let drawn = gpu.render3d(&scene, 160, 120, CLEAR).unwrap();
        let share = differing(&reference, &drawn, 4);
        assert!(share < 0.01, "{share} of the pixels differ");
        assert!(differing(&reference, &plain, 8) > 0.05);
    }
}

/// Decals of every kind over one another, turned, faded, tinted and kept from a layer.
#[test]
fn decals_match_the_processor() {
    let Some(gpu) = gpu() else { return };
    let picture = |across: u32, down: u32, of: fn(u32, u32) -> [u8; 4]| {
        let texels: Vec<u8> = (0..down)
            .flat_map(|y| (0..across).map(move |x| (x, y)))
            .flat_map(|(x, y)| of(x, y))
            .collect();
        Texture::from_rgba8(across, down, &texels).unwrap()
    };
    let stain = picture(6, 4, |x, y| {
        [(x * 40) as u8, 60, (y * 60) as u8, 255 - (x * 30) as u8]
    });
    let bumps = picture(8, 8, |x, y| {
        [(x * 32) as u8, 255 - (y * 32) as u8, 230, 255]
    });
    let parts = picture(3, 3, |x, y| [(x * 100) as u8, (y * 100) as u8, 200, 255]);
    let [stain, bumps, parts] = [
        Slide::new(&stain),
        Slide::numbers(&bumps),
        Slide::numbers(&parts),
    ]
    .map(Arc::new);
    let decal = |at: Vec3, turn: Vec3, pictures: Laid| Decal {
        world: Mat4::from_translation(at)
            * Mat4::from_quat(orbe_math::Quat::from_axis_angle(turn, 0.9).unwrap()),
        size: Vec3::new(3.0, 4.0, 2.5),
        pictures,
        tint: Color::new(1.0, 0.8, 0.9, 0.9),
        mix: 0.9,
        glow: 0.6,
        fade: [0.3, 1.2],
        facing: 0.0,
        far: None,
        layers: orbe_render3d::ALL_LAYERS,
    };
    let color = |s: &Arc<Slide>| Laid {
        color: Some(Arc::clone(s)),
        ..Laid::default()
    };
    let mut scene = scene();
    let plain = render3d(&scene, 160, 120, CLEAR).unwrap();
    let middle = Vec3::new(0.0, 0.0, -3.5);
    let full = Laid {
        normal: Some(Arc::clone(&bumps)),
        surface: Some(parts),
        ..color(&stain)
    };
    let glowing = Laid {
        glow: Some(Arc::clone(&stain)),
        ..Laid::default()
    };
    let bare = Laid {
        normal: Some(bumps),
        ..Laid::default()
    };
    for decals in [
        vec![decal(middle, Vec3::X, color(&stain))],
        vec![decal(middle, Vec3::Z, full)],
        vec![
            decal(middle, Vec3::X, bare),
            Decal {
                facing: 0.4,
                far: Some((2.0, 4.0)),
                ..decal(Vec3::new(0.5, 0.2, -3.0), Vec3::Y, glowing)
            },
            Decal {
                layers: 2,
                ..decal(middle, Vec3::Y, color(&stain))
            },
        ],
    ] {
        scene.decals = decals;
        let reference = render3d(&scene, 160, 120, CLEAR).unwrap();
        let drawn = gpu.render3d(&scene, 160, 120, CLEAR).unwrap();
        let share = differing(&reference, &drawn, 4);
        assert!(share < 0.01, "{share} of the pixels differ");
        let changed = differing(&reference, &plain, 8);
        assert!(changed > 0.03, "{changed}");
    }
}

/// A sun over a scene that reaches far, which takes several views, over shiny things that show
/// the sky in different sharpness.
#[test]
fn far_reaching_shadows_and_reflections_match_the_processor() {
    let Some(gpu) = gpu() else { return };
    let mut scene = scene();
    scene.objects[2] = object(
        Mesh::plane(8.0, 8.0).unwrap(),
        Vec3::new(0.0, -1.2, -4.0),
        Color::new(0.6, 0.6, 0.6, 1.0),
        Skin::default(),
    );
    let far = Object {
        world: Mat4::from_translation(Vec3::new(0.0, 0.0, -200.0)),
        ..scene.objects[1].clone()
    };
    scene.objects.push(far);
    scene.environment.sky = Some(Sky {
        top: Color::new(0.1, 0.2, 0.8, 1.0),
        horizon: Color::new(0.8, 0.7, 0.6, 1.0),
        ground: Color::new(0.2, 0.15, 0.1, 1.0),
    });
    scene.lights = vec![Light {
        shine: 1.0,
        darkness: 1.0,
        mist: 1.0,
        kind: LightKind::Directional {
            direction: Vec3::new(-0.5, -1.0, -0.3),
        },
        color: Color::new(1.0, 1.0, 1.0, 1.0),
        energy: 2.0,
        shadows: true,
        blur: 1.0,
        layers: orbe_render3d::ALL_LAYERS,
        casters: orbe_render3d::ALL_LAYERS,
        projector: None,
        far: None,
    }];
    assert!(orbe_render3d::rig(&scene, 4.0 / 3.0).views.len() > 1);
    for roughness in [0.0, 0.1, 0.4, 0.75, 1.0] {
        for object in &mut scene.objects {
            object.material.metallic = 1.0;
            object.material.roughness = roughness;
        }
        let reference = render3d(&scene, 160, 120, CLEAR).unwrap();
        let drawn = gpu.render3d(&scene, 160, 120, CLEAR).unwrap();
        let share = differing(&reference, &drawn, 4);
        assert!(share < 0.01, "{roughness}: {share} of the pixels differ");
    }
}

#[test]
fn contact_shadows_match_the_processor() {
    let Some(gpu) = gpu() else { return };
    let mut scene = scene();
    scene.ambient = Color::new(0.5, 0.5, 0.5, 1.0);
    scene.lights.clear();
    let plain = gpu.render3d(&scene, 160, 120, CLEAR).unwrap();
    scene.environment.contact = Some(orbe_render3d::ContactShadow {
        radius: 0.8,
        strength: 2.0,
    });
    let reference = render3d(&scene, 160, 120, CLEAR).unwrap();
    let drawn = gpu.render3d(&scene, 160, 120, CLEAR).unwrap();
    // A look at the very edge of a thing may find it or miss it, which is a small part of a pixel.
    let share = differing(&reference, &drawn, 8);
    assert!(share < 0.01, "{share} of the pixels differ");
    assert!(differing(&plain, &drawn, 8) > 0.01);
}

/// Not a check: prints how long each renderer takes. Run with
/// `cargo test --release -p orbe-gpu --test space -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn timing() {
    let Some(gpu) = gpu() else { return };
    let scene = scene();
    for (w, h) in [(640, 360), (1280, 720)] {
        gpu.render3d(&scene, w, h, CLEAR).unwrap();
        let start = std::time::Instant::now();
        for _ in 0..20 {
            gpu.render3d(&scene, w, h, CLEAR).unwrap();
        }
        let card = start.elapsed() / 20;
        let start = std::time::Instant::now();
        for _ in 0..5 {
            render3d(&scene, w, h, CLEAR).unwrap();
        }
        let processor = start.elapsed() / 5;
        eprintln!("{w}x{h}: card {card:?}, processor {processor:?}");
    }
}

/// The largest difference between two pictures of the same size, in stored bytes.
fn apart(a: &orbe_render::Image, b: &orbe_render::Image) -> u8 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    let pairs = a.pixels().iter().zip(b.pixels());
    pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap()
}

#[test]
fn a_picture_left_on_the_card_is_the_one_that_is_read_back() {
    use orbe_gpu::Subject;
    let Some(gpu) = gpu() else { return };
    let pale = Color::new(0.9, 0.9, 0.95, 1.0);
    let mut onto = None;
    for (clear, glow) in [(CLEAR, None), (CLEAR, Some(0.4)), (pale, Some(0.4))] {
        let mut lit = scene();
        lit.environment.glow = glow.map(|threshold| orbe_render3d::Glow {
            intensity: 0.8,
            threshold,
        });
        // An odd size, so the small pictures of the glow end in part of a block.
        let reference = gpu.render3d(&lit, 163, 121, clear).unwrap();
        let first = onto.is_none();
        let fresh = gpu.draw_onto(Subject::Space(&lit), 163, 121, clear, &mut onto);
        assert_eq!(fresh.unwrap(), first, "the texture is used again");
        let shown = gpu.read(onto.as_ref().unwrap()).unwrap();
        let worst = apart(&reference, &shown);
        assert!(worst <= 3, "{glow:?}: {worst}");
        assert!(shown.pixels().iter().any(|b| *b > 60 && *b < 255));
    }
    let scene = scene();
    assert!(gpu
        .draw_onto(Subject::Space(&scene), 0, 5, CLEAR, &mut onto)
        .is_err());
    assert!(gpu
        .draw_onto(Subject::Space(&scene), 40, 30, CLEAR, &mut onto)
        .unwrap());
    assert_eq!(onto.unwrap().size(), (40, 30));
}

#[test]
fn menus_lie_over_a_scene_as_the_processor_lays_them() {
    use orbe_render::{DrawItem, DrawList, Shape};
    let Some(gpu) = gpu() else { return };
    let mut lit = scene();
    lit.environment.glow = Some(orbe_render3d::Glow {
        intensity: 0.8,
        threshold: 0.4,
    });
    let bar = |x: f32, color| DrawItem {
        world: orbe_math::Transform2D::from_rotation_scale_origin(
            0.0,
            orbe_math::Vec2::ONE,
            orbe_math::Vec2::new(x, 10.0),
        ),
        z: 0,
        shape: Shape::Rect(orbe_math::Vec2::new(40.0, 90.0)),
        color,
        fixed: true,
        coat: None,
    };
    let list = DrawList {
        items: vec![
            bar(10.0, Color::new(1.0, 1.0, 1.0, 1.0)),
            bar(60.0, Color::new(1.0, 0.2, 0.1, 0.5)),
        ],
        ..DrawList::default()
    };
    let nothing = Color::new(0.0, 0.0, 0.0, 0.0);
    // Over a see-through backdrop too.
    for clear in [CLEAR, nothing] {
        let mut expected = gpu.render3d(&lit, 160, 120, clear).unwrap();
        expected.lay(&orbe_render::render(&list, 160, 120, nothing).unwrap());
        let mut onto = None;
        let both = orbe_gpu::Subject::Both(&lit, &list);
        gpu.draw_onto(both, 160, 120, clear, &mut onto).unwrap();
        let shown = gpu.read(onto.as_ref().unwrap()).unwrap();
        // What stays on the card has its colours multiplied by how opaque they are.
        let multiplied = expected.pixels().as_chunks::<4>().0.iter().flat_map(|p| {
            let by = |c: u8| (f32::from(c) * f32::from(p[3]) / 255.0 + 0.5) as u8;
            [by(p[0]), by(p[1]), by(p[2]), p[3]]
        });
        let expected = Image::from_rgba(160, 120, multiplied.collect()).unwrap();
        let worst = apart(&expected, &shown);
        assert!(worst <= 4, "{clear:?}: {worst}");
        assert_eq!(shown.pixel(20, 40), Some([255; 4]), "nothing glows over it");
    }
}

#[test]
fn reflections_of_the_scene_match_the_processor() {
    let Some(gpu) = gpu() else { return };
    let mut scene = scene();
    scene.environment.reflections = Some(orbe_render3d::Reflections {
        reach: 20.0,
        thickness: 0.4,
    });
    for (roughness, unlike) in [(0.05, 0.03), (0.4, 0.03)] {
        for o in &mut scene.objects {
            o.material.roughness = roughness;
            o.material.metallic = 0.8;
        }
        let reference = render3d(&scene, 160, 120, CLEAR).unwrap();
        let drawn = gpu.render3d(&scene, 160, 120, CLEAR).unwrap();
        let share = differing(&reference, &drawn, 6);
        assert!(share < unlike, "{share} of the pixels differ");
        let mut without = scene.clone();
        without.environment.reflections = None;
        let without = render3d(&without, 160, 120, CLEAR).unwrap();
        let changed = differing(&reference, &without, 8);
        assert!(
            changed > 0.02,
            "only {changed} of the picture shows a reflection"
        );
    }
}

/// Two probes over the scene, one of them turned and with its walls in place, in front of a sky.
#[test]
fn probes_look_the_same_on_the_card_as_on_the_processor() {
    let Some(gpu) = gpu() else { return };
    let mut scene = scene();
    scene.environment.sky = Some(Sky {
        top: Color::new(0.1, 0.3, 0.8, 1.0),
        horizon: Color::new(0.7, 0.8, 0.9, 1.0),
        ground: Color::new(0.2, 0.2, 0.15, 1.0),
    });
    scene.environment.sky_light = 1.0;
    for object in &mut scene.objects {
        object.material.metallic = 0.8;
        object.material.roughness = 0.15;
    }
    let turn = orbe_math::Quat::from_axis_angle(Vec3::Y, 0.5).unwrap();
    let at = |x: f32, y: f32| Mat4::from_translation(Vec3::new(x, y, -3.0));
    let plain = render3d(&scene, 160, 120, CLEAR).unwrap();
    scene.probes = vec![
        Probe {
            world: at(-1.0, 1.0) * Mat4::from_quat(turn),
            size: Vec3::new(5.0, 6.0, 5.0),
            boxed: true,
            ..Probe::default()
        },
        Probe {
            world: at(2.0, 0.8),
            size: Vec3::new(4.0, 6.0, 7.0),
            intensity: 1.5,
            blend: 2.0,
            ..Probe::default()
        },
    ];
    // Nodes tell probes apart, and these have none.
    let mut first = scene.clone();
    first.probes.truncate(1);
    let mut second = scene.clone();
    second.probes.remove(0);
    for s in [&mut first, &mut second] {
        Probes::default().look(s, When::Now);
    }
    scene.probes = [first.probes, second.probes].concat();
    let cpu = render3d(&scene, 160, 120, CLEAR).unwrap();
    let card = gpu.render3d(&scene, 160, 120, CLEAR).unwrap();
    let off = differing(&cpu, &card, 3);
    assert!(off < 0.01, "{off}");
    let changed = differing(&cpu, &plain, 8);
    assert!(changed > 0.2, "{changed}");
}

/// A paint, with a small picture for each of those it has.
fn paint(source: &str) -> Option<Arc<Coat>> {
    let dots = [
        [255, 40, 40, 255],
        [40, 255, 40, 128],
        [40, 40, 255, 255],
        [250, 250, 250, 20],
    ];
    let dots = Arc::new(Texture::from_rgba8(2, 2, &dots.concat()).unwrap());
    let head = "orbe_paint 1\n";
    let source = format!("{head}{}", source.trim_start_matches(head));
    let none = &mut |_: &str| Err("not here".to_string());
    let read = orbe_render3d::Model3d::read(source.as_bytes(), none);
    let mut coat = Coat::clone(&read.unwrap().coat.unwrap());
    for (_, to) in coat.paint.pictures().iter().zip(&mut coat.pictures) {
        *to = Some(Arc::clone(&dots));
    }
    Some(Arc::new(coat))
}

/// A scene whose floor heaves, whose sphere has holes and whose cube wears the pictures of a
/// paint.
fn painted() -> Scene3d {
    let mut scene = scene();
    let waves = "param high = 0.4\n\
        move = vec3(0, sin(world.x * 2 + time) * cos(world.z * 1.5) * high, 0)\n\
        color = mix(color, color(\"#3aa5b8\"), clouds(world * 2))\n\
        roughness = 0.3 + noise(place * 3) * 0.4";
    let holes = "move = normal * noise(place * 4 + time) * 0.3\n\
        alpha = step(0.45, noise(place * 5))\n\
        glow = hue(uv.x, 1, 1) * fresnel(2)";
    let worn = "picture one = \"a.png\"\npicture two = \"a.png\" as numbers\n\
        color = one(uv * 2 + time * 0.1).rgb\nmetallic = two(turn(uv, 0.4)).b\n\
        alpha = 0.3 + one(uv).a * 0.7\n\
        normal = normalize(normal + vec3(cells(uv * 6) * 0.4, 0, 0))";
    let floor = scene.objects.len() - 1;
    for (i, source) in [(0, holes), (1, worn), (floor, waves)] {
        let object = &mut scene.objects[i];
        object.skin.coat = paint(source);
    }
    scene.objects[0].skin.double_sided = true;
    scene.objects[0].skin.blend = Blend::Mix;
    scene.objects[1].skin.blend = Blend::Mix;
    scene.objects[1].skin.cutoff = None;
    // Enough corners to heave.
    let side = 24u32;
    let at = |i: u32| i as f32 / side as f32 * 8.0 - 4.0;
    let (mut points, mut uvs, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for z in 0..=side {
        for x in 0..=side {
            points.push(Vec3::new(at(x), 0.0, at(z)));
            uvs.push([at(x), at(z)]);
            if x < side && z < side {
                let (a, b) = (z * (side + 1) + x, (z + 1) * (side + 1) + x);
                indices.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
    }
    let normals = vec![Vec3::Y; points.len()];
    let mesh = Mesh::new(points, normals, indices).unwrap().with_uvs(uvs);
    scene.objects[floor].mesh = Arc::new(mesh.unwrap());
    scene.time = 1.7;
    scene
}

#[test]
fn paints_look_the_same_on_the_card_as_on_the_processor() {
    let Some(gpu) = gpu() else { return };
    let scene = painted();
    let mut later = scene.clone();
    later.time = 3.0;
    let mut plain = scene.clone();
    for object in &mut plain.objects {
        object.skin.coat = None;
    }
    let mut mirrored = scene.clone();
    mirrored.environment.reflections = Some(orbe_render3d::Reflections {
        reach: 8.0,
        thickness: 0.3,
    });
    mirrored.lights[0].shadows = true;
    mirrored.environment.contact = Some(orbe_render3d::ContactShadow {
        radius: 0.5,
        strength: 1.0,
    });
    for (name, scene) in [
        ("painted", &scene),
        ("later", &later),
        ("mirrored", &mirrored),
    ] {
        let reference = render3d(scene, 160, 120, CLEAR).unwrap();
        let drawn = gpu.render3d(scene, 160, 120, CLEAR).unwrap();
        if let Ok(to) = std::env::var("ORBE_SHOTS") {
            for (who, image) in [("cpu", &reference), ("card", &drawn)] {
                let rgb = image.pixels().as_chunks::<4>().0.iter();
                let mut ppm = b"P6 160 120 255\n".to_vec();
                ppm.extend(rgb.flat_map(|[r, g, b, _]| [*r, *g, *b]));
                std::fs::write(format!("{to}/{name}-{who}.ppm"), ppm).unwrap();
            }
        }
        let share = differing(&reference, &drawn, 6);
        assert!(share < 0.02, "{name}: {share} of the pixels differ");
        let without = render3d(&plain, 160, 120, CLEAR).unwrap();
        assert!(differing(&reference, &without, 8) > 0.2, "{name}");
    }
}

/// The scene with a paint that sees behind on the sphere and on the cube, one of them lit by
/// nothing.
fn seeing(source: &str) -> Scene3d {
    let mut scene = scene();
    for i in [0, 1] {
        scene.objects[i].skin = Skin {
            coat: paint(source),
            blend: Blend::Mix,
            ..Skin::default()
        };
        scene.objects[i].world = Mat4::from_translation(Vec3::new(0.0, 0.0, 0.6))
            * scene.objects[i].world
            * Mat4::from_scale(Vec3::new(1.2, 1.2, 1.2));
    }
    scene.objects[1].material.unlit = true;
    for (i, x) in [-1.5f32, -0.5, 0.5, 1.5].into_iter().enumerate() {
        let red = i as f32 / 3.0;
        let mut post = object(
            Mesh::cuboid(Vec3::new(0.3, 3.0, 0.3)).unwrap(),
            Vec3::new(x, 0.0, -2.0),
            Color::new(red, 0.4, 1.0 - red, 1.0),
            Skin::default(),
        );
        post.material.emission = Color::new(red, 0.1, 0.4, 1.0);
        scene.objects.push(post);
    }
    scene.time = 1.3;
    scene
}

#[test]
fn paints_that_see_behind_look_the_same_on_the_card_as_on_the_processor() {
    let Some(gpu) = gpu() else { return };
    let mut cases = Vec::new();
    for (name, source) in orbe_paint::EXAMPLES {
        if orbe_paint::Paint::parse(source).unwrap().sees_behind() {
            cases.push((name, seeing(source)));
        }
    }
    assert_eq!(cases.len(), 3);
    let bent = "glow = behind(screen + vec2(12, 3) / screen_size) * 0.8\n\
        color = color * 0.3";
    let curves = [
        ("Reinhard", Tonemap::Reinhard),
        ("Filmic", Tonemap::Filmic),
        ("Aces", Tonemap::Aces),
    ];
    for (name, tonemap) in curves {
        let mut scene = seeing(bent);
        scene.environment.tonemap = tonemap;
        scene.environment.exposure = 1.7;
        scene.environment.reflections = Some(orbe_render3d::Reflections {
            reach: 8.0,
            thickness: 0.3,
        });
        cases.push((name, scene));
    }
    let fading = "let deep = exp(-gap(screen) * 0.4)\n\
        color = vec3(0, 0, away / 12)\nglow = behind(screen) * deep + vec3(1 - deep, 0, 0) * 0.3";
    cases.push(("Deep", seeing(fading)));
    let mut flat = seeing(fading);
    if let Some(camera) = &mut flat.camera {
        camera.tall = Some(4.0);
    }
    cases.push(("Deep and flat", flat));
    for (name, scene) in cases {
        let reference = render3d(&scene, 160, 120, CLEAR).unwrap();
        let drawn = gpu.render3d(&scene, 160, 120, CLEAR).unwrap();
        let share = differing(&reference, &drawn, 6);
        eprintln!("{name}: {share}");
        let mut plain = scene.clone();
        for object in &mut plain.objects {
            object.skin.coat = None;
        }
        let without = render3d(&plain, 160, 120, CLEAR).unwrap();
        assert!(share < 0.02, "{name}: {share} of the pixels differ");
        assert!(differing(&reference, &without, 8) > 0.1, "{name}");
    }
}

#[test]
fn a_drawing_over_a_scene_can_see_it() {
    use orbe_render::{render_on, DrawItem, DrawList, Shape};
    let Some(gpu) = gpu() else { return };
    let (_, filter) = orbe_paint::EXAMPLES[12];
    let filter = filter.replace("param contrast = 1.1", "param contrast = 2");
    let mut lit = scene();
    for glow in [None, Some(0.4)] {
        lit.environment.glow = glow.map(|threshold| orbe_render3d::Glow {
            intensity: 0.8,
            threshold,
        });
        let mut tree = orbe_scene::SceneTree::new("Menu", "Node2D").unwrap();
        let sheet = tree.add_child(tree.root(), "Sheet", "ColorRect").unwrap();
        let size = orbe_core::Variant::Vec2(orbe_math::Vec2::new(160.0, 100.0));
        tree.set_property(sheet, "size", size).unwrap();
        tree.set_property(sheet, "paint", orbe_core::Variant::from("a.paint"))
            .unwrap();
        let mut textures = orbe_render::Textures::default();
        textures.insert_coat("a.paint", paint(&filter).unwrap());
        let mut list: DrawList = orbe_render::build_draw_list_with(&tree, &textures);
        list.items.push(DrawItem {
            world: orbe_math::Transform2D::IDENTITY,
            z: 0,
            shape: Shape::Rect(orbe_math::Vec2::new(20.0, 20.0)),
            color: Color::new(1.0, 1.0, 1.0, 1.0),
            fixed: true,
            coat: None,
        });
        assert!(list.sees_behind());
        let under = gpu.render3d(&lit, 160, 120, CLEAR).unwrap();
        let expected = render_on(&list, &under).unwrap();
        let mut onto = None;
        let both = orbe_gpu::Subject::Both(&lit, &list);
        gpu.draw_onto(both, 160, 120, CLEAR, &mut onto).unwrap();
        let shown = gpu.read(onto.as_ref().unwrap()).unwrap();
        let share = differing(&expected, &shown, 6);
        assert!(share < 0.02, "{glow:?}: {share}");
        assert!(differing(&under, &shown, 8) > 0.2);
        assert_eq!(shown.pixel(10, 10), Some([255; 4]));
    }
}

/// A camera that shows things as large wherever they stand, over everything that reads how far
/// a dot of the picture is: the sky, the fog, shadows near and wide, and reflections.
#[test]
fn a_flat_camera_sees_the_same_on_the_card_as_on_the_processor() {
    let Some(gpu) = gpu() else { return };
    let mut scene = scene();
    let camera = scene.camera.as_mut().unwrap();
    camera.tall = Some(4.5);
    camera.world = Mat4::from_translation(Vec3::new(0.0, 2.0, 1.0))
        * Mat4::from_quat(orbe_math::Quat::from_axis_angle(Vec3::X, -0.4).unwrap());
    let close = |scene: &Scene3d, what: &str, by: u8, most: f64| {
        let reference = render3d(scene, 160, 120, CLEAR).unwrap();
        let drawn = gpu.render3d(scene, 160, 120, CLEAR).unwrap();
        let share = differing(&reference, &drawn, by);
        assert!(share < most, "{what}: {share} of the pixels differ");
        reference
    };
    let plain = close(&scene, "plain", 3, 0.005);
    scene.environment.sky = Some(Sky {
        top: Color::new(0.1, 0.2, 0.6, 1.0),
        horizon: Color::new(0.6, 0.6, 0.6, 1.0),
        ground: Color::new(0.1, 0.08, 0.05, 1.0),
    });
    scene.environment.fog = Some(Fog {
        color: Color::new(0.5, 0.55, 0.6, 1.0),
        density: 0.1,
    });
    close(&scene, "sky and fog", 3, 0.005);
    // One that was drawn back counts the fog from where it is taken to stand.
    scene.camera.as_mut().unwrap().drawn_back = 2.0;
    let back = close(&scene, "fog from ahead", 3, 0.005);
    scene.camera.as_mut().unwrap().drawn_back = 0.0;
    let whole = render3d(&scene, 160, 120, CLEAR).unwrap();
    let share = differing(&whole, &back, 3);
    assert!(share > 0.1, "{share}");
    scene.environment.fog = None;
    scene.lights[0].shadows = true;
    let shaded = close(&scene, "shadows", 4, 0.01);
    assert!(differing(&plain, &shaded, 8) > 0.01);
    scene.environment.contact = Some(orbe_render3d::ContactShadow {
        radius: 0.8,
        strength: 2.0,
    });
    close(&scene, "contact shadows", 8, 0.01);
    scene.environment.contact = None;
    scene.environment.reflections = Some(orbe_render3d::Reflections {
        reach: 20.0,
        thickness: 0.4,
    });
    let before = {
        let mut without = scene.clone();
        without.environment.reflections = None;
        for o in &mut without.objects {
            o.material.roughness = 0.05;
            o.material.metallic = 0.8;
        }
        render3d(&without, 160, 120, CLEAR).unwrap()
    };
    for o in &mut scene.objects {
        o.material.roughness = 0.05;
        o.material.metallic = 0.8;
    }
    let mirrored = close(&scene, "reflections", 6, 0.03);
    assert!(differing(&before, &mirrored, 8) > 0.01);
}

#[test]
fn water_looks_the_same_on_the_card_as_on_the_processor() {
    use orbe_core::Variant;
    use orbe_math::Vec2;
    let Some(gpu) = gpu() else { return };
    let mut tree = orbe_scene::SceneTree::new("World", "Node3D").unwrap();
    let root = tree.root();
    let mut add = |name: &str, kind: &str, set: &[(&str, Variant)]| {
        let h = tree.add_child(root, name, kind).unwrap();
        for (key, value) in set {
            tree.set_property(h, key, value.clone()).unwrap();
        }
        h
    };
    let three = |x, y, z| Variant::Vec3(Vec3::new(x, y, z));
    add(
        "Water",
        "Water3D",
        &[
            ("size", Variant::Vec2(Vec2::new(300.0, 300.0))),
            ("wave_height", Variant::Float(0.8)),
        ],
    );
    add(
        "Rock",
        "MeshInstance3D",
        &[
            ("mesh", Variant::from("sphere")),
            ("position", three(0.5, -0.4, -4.0)),
            ("scale", three(3.0, 3.0, 3.0)),
        ],
    );
    add(
        "World",
        "WorldEnvironment",
        &[("sky_enabled", Variant::Bool(true))],
    );
    let eye = add(
        "Eye",
        "Camera3D",
        &[
            ("position", three(0.0, 2.0, 2.0)),
            ("rotation", three(-0.3, 0.0, 0.0)),
        ],
    );
    for y in [2.0, -0.9] {
        tree.set_property(eye, "position", three(0.0, y, 2.0))
            .unwrap();
        let orbit = orbe_render3d::Orbit::default();
        let mut scene = orbe_render3d::prepare(&tree, &orbit, false);
        scene.time = 2.5;
        orbe_render3d::dive(&tree, &mut scene);
        let reference = render3d(&scene, 160, 120, CLEAR).unwrap();
        let drawn = gpu.render3d(&scene, 160, 120, CLEAR).unwrap();
        let share = differing(&reference, &drawn, 10);
        eprintln!("{y}: {share}");
        assert!(share < 0.02, "{y}: {share} of the pixels differ");
        // Water is painted and see-through, and wears the fog before it.
        scene.environment.mist = Some(Mist {
            density: 0.08,
            soft: 1.0,
            ..Mist::default()
        });
        let hazy = render3d(&scene, 160, 120, CLEAR).unwrap();
        let drawn = gpu.render3d(&scene, 160, 120, CLEAR).unwrap();
        let share = differing(&hazy, &drawn, 10);
        assert!(share < 0.02, "in fog {y}: {share} of the pixels differ");
        assert!(differing(&reference, &hazy, 10) > 0.3);
    }
}

#[test]
fn fog_with_a_body_looks_the_same_on_the_card_as_on_the_processor() {
    let Some(gpu) = gpu() else { return };
    let cloud = |x: f32, shape, fade| Cloud {
        world: Mat4::from_translation(Vec3::new(x, 0.2, -5.0)),
        size: Vec3::new(1.4, 2.0, 1.4),
        shape,
        density: 2.0,
        color: Color::new(0.9, 0.7, 0.5, 1.0),
        glow: Color::new(0.0, 0.05, 0.1, 1.0),
        falloff: 0.5,
        fade,
    };
    let clouds = vec![
        cloud(-2.0, CloudShape::Ellipsoid, 0.5),
        cloud(-0.6, CloudShape::Cone, 0.3),
        cloud(0.8, CloudShape::Cylinder, 0.1),
        cloud(2.2, CloudShape::Box, 0.0),
        Cloud {
            density: 0.02,
            ..cloud(0.0, CloudShape::World, 0.0)
        },
        Cloud {
            density: -3.0,
            ..cloud(0.1, CloudShape::Ellipsoid, 0.0)
        },
    ];
    let air = Mist {
        density: 0.06,
        lean: 0.5,
        reach: 30.0,
        soft: 0.5,
        ..Mist::default()
    };
    let light = |kind, energy| Light {
        kind,
        energy,
        shadows: true,
        mist: 1.5,
        ..Light::directional(Vec3::Y, Color::new(1.0, 0.8, 0.6, 1.0), 1.0)
    };
    let mut full = scene();
    full.lights.truncate(1);
    full.lights[0].shadows = true;
    full.lights.extend([
        light(
            LightKind::Point {
                position: Vec3::new(0.0, 1.0, -3.0),
                range: 6.0,
                attenuation: 1.0,
            },
            3.0,
        ),
        light(
            LightKind::Spot {
                position: Vec3::new(-2.0, 2.5, -3.0),
                direction: Vec3::new(0.4, -1.0, -0.3),
                range: 8.0,
                attenuation: 1.0,
                angle: 0.5,
                angle_attenuation: 1.0,
            },
            12.0,
        ),
        light(
            LightKind::Area {
                position: Vec3::new(2.0, 2.5, -4.0),
                right: Vec3::X,
                up: -Vec3::Z,
                range: 8.0,
                attenuation: 1.0,
            },
            8.0,
        ),
    ]);
    for (at, blend) in [(-0.4, Blend::Mix), (0.9, Blend::Add)] {
        full.objects.push(object(
            Mesh::sphere(0.6, 24, 12).unwrap(),
            Vec3::new(at, 0.3, -2.8),
            Color::new(0.2, 0.7, 0.9, 0.5),
            Skin {
                blend,
                ..Skin::default()
            },
        ));
    }
    let clear = render3d(&full, 160, 120, CLEAR).unwrap();
    for (name, mist, clouds) in [
        ("air", Some(air), vec![]),
        ("clouds", None, clouds.clone()),
        ("both", Some(air), clouds),
    ] {
        full.environment.mist = mist;
        full.clouds = clouds;
        for (w, h) in [(160, 120), (97, 131)] {
            let reference = render3d(&full, w, h, CLEAR).unwrap();
            let drawn = gpu.render3d(&full, w, h, CLEAR).unwrap();
            let share = differing(&reference, &drawn, 5);
            eprintln!("{name}: {share}");
            assert!(share < 0.02, "{name} {w}x{h}: {share} of the pixels differ");
            if w == 160 {
                assert!(differing(&reference, &clear, 8) > 0.1, "{name}");
            }
        }
    }
    // A flat camera, which has no eye to look from.
    if let Some(camera) = &mut full.camera {
        camera.tall = Some(6.0);
    }
    let reference = render3d(&full, 160, 120, CLEAR).unwrap();
    let drawn = gpu.render3d(&full, 160, 120, CLEAR).unwrap();
    let share = differing(&reference, &drawn, 5);
    assert!(share < 0.02, "flat: {share} of the pixels differ");
}
