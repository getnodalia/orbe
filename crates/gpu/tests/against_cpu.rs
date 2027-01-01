// SPDX-License-Identifier: MIT
//! The GPU backend must agree with the CPU rasteriser. The tests skip when the machine has no
//! graphics adapter.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use orbe_core::Variant;
use orbe_gpu::{Gpu, GpuError};
use orbe_math::Transform2D;
use orbe_math::{Color, Vec2};
use orbe_render::{build_draw_list, render, DrawItem, DrawList, Filter, Image, Shape, Texture};
use orbe_scene::SceneTree;
use std::sync::Arc;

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

fn scene() -> SceneTree {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let a = t.add_child(root, "Red", "ColorRect").unwrap();
    t.set_property(a, "position", Variant::Vec2(Vec2::new(4.0, 4.0)))
        .unwrap();
    t.set_property(a, "size", Variant::Vec2(Vec2::new(16.0, 12.0)))
        .unwrap();
    t.set_property(a, "color", Variant::Color(Color::new(1.0, 0.0, 0.0, 1.0)))
        .unwrap();
    let b = t.add_child(root, "GlassGreen", "ColorRect").unwrap();
    t.set_property(b, "position", Variant::Vec2(Vec2::new(12.0, 8.0)))
        .unwrap();
    t.set_property(b, "size", Variant::Vec2(Vec2::new(16.0, 16.0)))
        .unwrap();
    t.set_property(b, "color", Variant::Color(Color::new(0.0, 1.0, 0.0, 0.5)))
        .unwrap();
    let p = t.add_child(root, "Tri", "Polygon2D").unwrap();
    let flat: Vec<Variant> = [2.0, 28.0, 14.0, 28.0, 2.0, 16.0]
        .iter()
        .map(|f| Variant::Float(*f))
        .collect();
    t.set_property(p, "polygon", Variant::Array(flat)).unwrap();
    t.set_property(p, "color", Variant::Color(Color::new(0.2, 0.4, 1.0, 1.0)))
        .unwrap();
    t
}

/// Largest per-channel difference over pixels whose neighbourhood is flat (edges differ by the
/// anti-aliasing pattern, which is not specified to match).
fn max_interior_difference(a: &Image, b: &Image) -> u8 {
    let (w, h) = (a.width(), a.height());
    let mut worst = 0;
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let flat = |img: &Image| {
                let c = img.pixel(x, y).unwrap();
                [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)]
                    .iter()
                    .all(|(dx, dy)| {
                        img.pixel((x as i32 + dx) as u32, (y as i32 + dy) as u32) == Some(c)
                    })
            };
            if !flat(a) || !flat(b) {
                continue;
            }
            let (pa, pb) = (a.pixel(x, y).unwrap(), b.pixel(x, y).unwrap());
            for i in 0..4 {
                worst = worst.max(pa[i].abs_diff(pb[i]));
            }
        }
    }
    worst
}

#[test]
fn matches_the_cpu_rasteriser() {
    let Some(gpu) = gpu() else { return };
    let list = build_draw_list(&scene());
    let clear = Color::new(0.05, 0.05, 0.08, 1.0);
    let cpu = render(&list, 32, 32, clear).unwrap();
    let on_gpu = gpu.render(&list, 32, 32, clear).unwrap();
    assert_eq!((on_gpu.width(), on_gpu.height()), (32, 32));
    // Sanity: the picture is not blank.
    assert_eq!(on_gpu.pixel(6, 6), cpu.pixel(6, 6));
    assert_eq!(on_gpu.pixel(0, 0), cpu.pixel(0, 0));
    let worst = max_interior_difference(&cpu, &on_gpu);
    assert!(worst <= 2, "interior pixels differ by {worst}");
    // Edges: a handful of pixels may differ, but not many.
    let differing = cpu
        .pixels()
        .chunks(4)
        .zip(on_gpu.pixels().chunks(4))
        .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 24))
        .count();
    assert!(differing < 80, "{differing} pixels differ noticeably");
}

#[test]
fn empty_lists_and_transparent_backgrounds() {
    let Some(gpu) = gpu() else { return };
    let empty = DrawList::default();
    let img = gpu
        .render(&empty, 4, 4, Color::new(0.0, 0.0, 0.0, 0.0))
        .unwrap();
    assert_eq!(img.pixel(1, 1), Some([0, 0, 0, 0]));
    let img = gpu
        .render(&empty, 3, 5, Color::new(1.0, 1.0, 1.0, 1.0))
        .unwrap();
    assert_eq!(img.pixel(2, 4), Some([255, 255, 255, 255]));
    // A width that is not a multiple of the copy alignment still reads back correctly.
    assert_eq!(img.pixels().len(), 3 * 5 * 4);
}

#[test]
fn refuses_bad_sizes() {
    let Some(gpu) = gpu() else { return };
    let l = DrawList::default();
    assert!(gpu.render(&l, 0, 4, Color::default()).is_err());
    assert!(gpu.render(&l, 100_000, 4, Color::default()).is_err());
}

fn sprite_list(texture: Texture, filter: Filter, tint: Color, world: Transform2D) -> DrawList {
    DrawList {
        items: vec![
            DrawItem {
                world: Transform2D::IDENTITY,
                z: 0,
                shape: Shape::Rect(Vec2::new(32.0, 32.0)),
                color: Color::new(0.0, 0.0, 0.5, 1.0),
                fixed: false,
                coat: None,
            },
            DrawItem {
                world,
                z: 1,
                shape: Shape::Sprite {
                    size: Vec2::new(16.0, 16.0),
                    texture: Arc::new(texture),
                    filter,
                    uv: orbe_render::FULL_UV,
                },
                color: tint,
                fixed: false,
                coat: None,
            },
        ],
        camera: None,
        lighting: None,
        time: 0.0,
    }
}

fn checker() -> Texture {
    // Red, translucent green / blue, white.
    Texture::from_rgba8(
        2,
        2,
        &[
            255, 0, 0, 255, 0, 255, 0, 128, //
            0, 0, 255, 255, 255, 255, 255, 255,
        ],
    )
    .unwrap()
}

fn close(a: [u8; 4], b: [u8; 4], tolerance: u8) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= tolerance)
}

#[test]
fn sprites_match_the_cpu_rasteriser() {
    let Some(gpu) = gpu() else { return };
    let clear = Color::new(0.1, 0.1, 0.1, 1.0);
    let at = Transform2D::from_rotation_scale_origin(0.0, Vec2::ONE, Vec2::new(8.0, 8.0));
    for filter in [Filter::Nearest, Filter::Linear] {
        let list = sprite_list(checker(), filter, Color::new(1.0, 1.0, 1.0, 1.0), at);
        let cpu = render(&list, 32, 32, clear).unwrap();
        let on_gpu = gpu.render(&list, 32, 32, clear).unwrap();
        // Pixels well inside the sprite and outside it, away from edges and texel seams.
        for (x, y) in [
            (10, 10),
            (13, 10),
            (20, 10),
            (10, 13),
            (10, 20),
            (20, 20),
            (2, 2),
            (30, 30),
        ] {
            let (c, g) = (cpu.pixel(x, y).unwrap(), on_gpu.pixel(x, y).unwrap());
            assert!(
                close(c, g, 3),
                "{filter:?} at ({x},{y}): cpu {c:?} gpu {g:?}"
            );
        }
    }
}

#[test]
fn a_frame_of_a_sheet_and_a_mirrored_sprite_match_the_cpu_rasteriser() {
    let Some(gpu) = gpu() else { return };
    let clear = Color::new(0.1, 0.1, 0.1, 1.0);
    let at = Transform2D::from_rotation_scale_origin(0.0, Vec2::ONE, Vec2::new(8.0, 8.0));
    for uv in [
        [0.5, 0.0, 1.0, 0.5],
        [0.0, 0.5, 0.5, 1.0],
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 1.0, 1.0, 0.0],
    ] {
        let mut list = sprite_list(
            checker(),
            Filter::Nearest,
            Color::new(1.0, 1.0, 1.0, 1.0),
            at,
        );
        if let Some(DrawItem {
            shape: Shape::Sprite { uv: slot, .. },
            ..
        }) = list.items.get_mut(1)
        {
            *slot = uv;
        }
        let cpu = render(&list, 32, 32, clear).unwrap();
        let on_gpu = gpu.render(&list, 32, 32, clear).unwrap();
        for (x, y) in [(10, 10), (13, 10), (20, 10), (10, 20), (20, 20), (2, 2)] {
            let (c, g) = (cpu.pixel(x, y).unwrap(), on_gpu.pixel(x, y).unwrap());
            assert!(close(c, g, 3), "{uv:?} at ({x},{y}): cpu {c:?} gpu {g:?}");
        }
    }
}

#[test]
fn sprites_are_tinted_and_keep_alpha() {
    let Some(gpu) = gpu() else { return };
    let clear = Color::new(0.0, 0.0, 0.0, 1.0);
    let at = Transform2D::from_rotation_scale_origin(0.0, Vec2::ONE, Vec2::new(8.0, 8.0));
    let list = sprite_list(
        checker(),
        Filter::Nearest,
        Color::new(0.5, 1.0, 1.0, 0.5),
        at,
    );
    let cpu = render(&list, 32, 32, clear).unwrap();
    let on_gpu = gpu.render(&list, 32, 32, clear).unwrap();
    for (x, y) in [(10, 10), (20, 10), (10, 20), (20, 20)] {
        let (c, g) = (cpu.pixel(x, y).unwrap(), on_gpu.pixel(x, y).unwrap());
        assert!(close(c, g, 3), "tinted at ({x},{y}): cpu {c:?} gpu {g:?}");
    }
}

#[test]
fn rotated_sprites_keep_their_orientation() {
    let Some(gpu) = gpu() else { return };
    let clear = Color::new(0.0, 0.0, 0.0, 1.0);
    let at = Transform2D::from_rotation_scale_origin(
        std::f32::consts::FRAC_PI_2,
        Vec2::ONE,
        Vec2::new(24.0, 8.0),
    );
    let list = sprite_list(
        checker(),
        Filter::Nearest,
        Color::new(1.0, 1.0, 1.0, 1.0),
        at,
    );
    let cpu = render(&list, 32, 32, clear).unwrap();
    let on_gpu = gpu.render(&list, 32, 32, clear).unwrap();
    for (x, y) in [(20, 10), (20, 20), (10, 10), (10, 20), (16, 12)] {
        let (c, g) = (cpu.pixel(x, y).unwrap(), on_gpu.pixel(x, y).unwrap());
        assert!(close(c, g, 3), "rotated at ({x},{y}): cpu {c:?} gpu {g:?}");
    }
}

#[test]
fn many_sprites_and_degenerate_ones_do_not_fail() {
    let Some(gpu) = gpu() else { return };
    let tex = Arc::new(checker());
    let mut items = Vec::new();
    for i in 0..200 {
        items.push(DrawItem {
            world: Transform2D::from_rotation_scale_origin(
                i as f32,
                Vec2::ONE,
                Vec2::new((i % 16) as f32 * 2.0, (i / 16) as f32 * 2.0),
            ),
            z: i,
            shape: Shape::Sprite {
                size: Vec2::new(if i % 7 == 0 { 0.0 } else { 3.0 }, 3.0),
                texture: Arc::clone(&tex),
                filter: if i % 2 == 0 {
                    Filter::Linear
                } else {
                    Filter::Nearest
                },
                uv: orbe_render::FULL_UV,
            },
            color: Color::new(1.0, 1.0, 1.0, if i % 11 == 0 { f32::NAN } else { 1.0 }),
            fixed: false,
            coat: None,
        });
    }
    let list = DrawList {
        items,
        camera: None,
        lighting: None,
        time: 0.0,
    };
    let img = gpu.render(&list, 40, 40, Color::default()).unwrap();
    assert_eq!((img.width(), img.height()), (40, 40));
}

/// A sprite, shapes, a label-like fixed box and the lights of a dark room, one with a picture.
fn dark_room() -> DrawList {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let v2 = |x: f32, y: f32| Variant::Vec2(Vec2::new(x, y));
    let mut add = |parent, name: &str, class: &str, props: Vec<(&str, Variant)>| {
        let h = t.add_child(parent, name, class).unwrap();
        for (key, value) in props {
            t.set_property(h, key, value).unwrap();
        }
        h
    };
    let color = |r, g, b| Variant::Color(Color::new(r, g, b, 1.0));
    add(
        root,
        "Floor",
        "ColorRect",
        vec![
            ("position", v2(-100.0, -80.0)),
            ("size", v2(200.0, 160.0)),
            ("color", color(0.8, 0.7, 0.6)),
        ],
    );
    add(
        root,
        "Dark",
        "CanvasModulate",
        vec![("color", color(0.1, 0.1, 0.2))],
    );
    add(
        root,
        "Camera",
        "Camera2D",
        vec![("position", v2(5.0, -3.0)), ("zoom", v2(1.5, 1.5))],
    );
    add(
        root,
        "Lamp",
        "PointLight2D",
        vec![
            ("position", v2(-20.0, 0.0)),
            ("color", color(1.0, 0.7, 0.3)),
            ("energy", Variant::Float(1.5)),
            ("texture_scale", Variant::Float(0.4)),
            ("shadow_enabled", Variant::Bool(true)),
        ],
    );
    add(
        root,
        "Shaped",
        "PointLight2D",
        vec![
            ("position", v2(30.0, 10.0)),
            ("rotation", Variant::Float(0.4)),
            ("texture", Variant::Str("res://glow.png".into())),
            ("texture_scale", Variant::Float(16.0)),
            ("color", color(0.2, 0.5, 1.0)),
        ],
    );
    let corners = [0.0, -14.0, 6.0, -14.0, 6.0, 10.0, 0.0, 10.0];
    let outline = Variant::Array(corners.iter().map(|f| Variant::Float(*f)).collect());
    add(root, "Wall", "LightOccluder2D", vec![("polygon", outline)]);
    let layer = add(root, "Hud", "CanvasLayer", vec![]);
    add(
        layer,
        "Bar",
        "ColorRect",
        vec![
            ("position", v2(4.0, 4.0)),
            ("size", v2(40.0, 8.0)),
            ("color", color(0.9, 0.9, 0.9)),
        ],
    );
    let mut textures = orbe_render::Textures::default();
    let glow = [
        [255, 255, 255, 255],
        [255, 120, 60, 200],
        [60, 255, 90, 120],
        [255, 255, 255, 30],
    ];
    let glow = Texture::from_rgba8(2, 2, &glow.concat()).unwrap();
    assert!(textures.insert("res://glow.png", glow));
    orbe_render::build_draw_list_with(&t, &textures)
}

#[test]
fn lights_and_their_shadows_match_the_cpu_rasteriser() {
    let list = dark_room();
    let lighting = list.lighting.as_ref().unwrap();
    assert_eq!((lighting.lights.len(), lighting.walls.len()), (2, 4));
    let Some(gpu) = gpu() else { return };
    let clear = Color::new(0.0, 0.0, 0.0, 1.0);
    let (w, h) = (160, 120);
    let cpu = render(&list, w, h, clear).unwrap();
    // Twice: the second picture uses the textures that are already on the card.
    for _ in 0..2 {
        let on_gpu = gpu.render(&list, w, h, clear).unwrap();
        let differing = cpu
            .pixels()
            .chunks(4)
            .zip(on_gpu.pixels().chunks(4))
            .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 2))
            .count();
        assert!(differing <= 12, "{differing} pixels differ");
    }
    // The picture has light, darkness and a shadow behind the wall.
    let brightness = |x, y| {
        let p = cpu.pixel(x, y).unwrap();
        u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
    };
    assert!(brightness(45, 64) > 2 * brightness(2, 118));
    // What a canvas layer holds is not darkened.
    assert_eq!(
        gpu.render(&list, w, h, clear).unwrap().pixel(20, 8),
        cpu.pixel(20, 8)
    );
}

#[test]
fn a_turned_camera_sees_the_same_on_the_card_and_lights_turn_with_it() {
    let mut list = dark_room();
    let camera = list.camera.as_mut().unwrap();
    (camera.turn, camera.zoom) = (0.6, Vec2::new(1.5, 1.1));
    let (w, h) = (160, 120);
    let clear = Color::new(0.0, 0.0, 0.0, 1.0);
    let cpu = render(&list, w, h, clear).unwrap();
    // The lamp, which stands at (-20, 0), is where the view says it is.
    let at = list.camera.unwrap().view(w, h).show(Vec2::new(-20.0, 0.0));
    let brightness = |x: f32, y: f32| {
        let p = cpu.pixel(x as u32, y as u32).unwrap();
        p[..3].iter().map(|c| u32::from(*c)).sum::<u32>()
    };
    assert!(brightness(at.x, at.y) > 2 * brightness(2.0, 2.0));
    let Some(gpu) = gpu() else { return };
    let on_gpu = gpu.render(&list, w, h, clear).unwrap();
    let differing = cpu
        .pixels()
        .chunks(4)
        .zip(on_gpu.pixels().chunks(4))
        .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 3))
        .count();
    // The edges of the turned floor are smoothed a little differently.
    assert!(differing <= 300, "{differing} pixels differ");
}

#[test]
fn a_shape_that_crosses_itself_is_refused_rather_than_left_out() {
    let Some(gpu) = gpu() else { return };
    let corners = [(0.0, 0.0), (8.0, 8.0), (8.0, 0.0), (0.0, 8.0)];
    let list = DrawList {
        items: vec![DrawItem {
            world: Transform2D::default(),
            z: 0,
            shape: Shape::Polygon(corners.iter().map(|(x, y)| Vec2::new(*x, *y)).collect()),
            color: Color::new(1.0, 1.0, 1.0, 1.0),
            fixed: false,
            coat: None,
        }],
        camera: None,
        lighting: None,
        time: 0.0,
    };
    let refused = gpu.render(&list, 8, 8, Color::default());
    assert!(matches!(refused, Err(GpuError::Shape)));
}

#[test]
fn a_flat_picture_left_on_the_card_is_the_one_that_is_read_back() {
    let Some(gpu) = gpu() else { return };
    let (room, clear) = (dark_room(), Color::new(0.1, 0.1, 0.1, 1.0));
    let mut onto = None;
    let subject = orbe_gpu::Subject::Flat(&room);
    assert!(gpu.draw_onto(subject, 121, 95, clear, &mut onto).unwrap());
    let shown = gpu.read(onto.as_ref().unwrap()).unwrap();
    let reference = gpu.render(&room, 121, 95, clear).unwrap();
    let pairs = reference.pixels().iter().zip(shown.pixels());
    let worst = pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(worst <= 1, "{worst}");
}

/// Sprites, shapes and text that wear `source`: a sheet's frame, one flipped, one turned, in the
/// view of a camera and beside a light.
fn painted_room(source: &str) -> DrawList {
    use orbe_render::{build_draw_list_with, Coat, Textures};
    let mut tree = SceneTree::new("Root", "Node2D").unwrap();
    let root = tree.root();
    let v2 = |x: f32, y: f32| Variant::Vec2(Vec2::new(x, y));
    let text = |s: &str| Variant::Str(s.to_owned());
    let mut add = |name: &str, class: &str, props: Vec<(&str, Variant)>| {
        let h = tree.add_child(root, name, class).unwrap();
        for (key, value) in props {
            tree.set_property(h, key, value).unwrap();
        }
    };
    let worn = || ("paint", text("a.paint"));
    let sprite = |x: f32, y: f32| {
        vec![
            worn(),
            ("texture", text("sheet.png")),
            ("position", v2(x, y)),
            ("scale", v2(2.0, 2.0)),
        ]
    };
    let mut frame = sprite(24.0, 24.0);
    frame.extend([("hframes", Variant::Int(2)), ("frame", Variant::Int(1))]);
    add("Frame", "Sprite2D", frame);
    let mut flipped = sprite(72.0, 24.0);
    flipped.push(("flip_h", Variant::Bool(true)));
    add("Flipped", "Sprite2D", flipped);
    let mut turned = sprite(28.0, 72.0);
    turned.extend([
        ("rotation", Variant::Float(0.6)),
        ("modulate", Variant::Color(Color::new(1.0, 0.7, 0.5, 0.8))),
        ("texture_filter", text("nearest")),
    ]);
    add("Turned", "Sprite2D", turned);
    let round = (0..12).flat_map(|i| {
        let (sin, cos) = (i as f32 * std::f32::consts::TAU / 12.0).sin_cos();
        [cos * 18.0, sin * 18.0].map(|v| Variant::Float(f64::from(v)))
    });
    let shape = vec![
        worn(),
        ("polygon", Variant::Array(round.collect())),
        ("position", v2(74.0, 72.0)),
        ("color", Variant::Color(Color::new(0.3, 0.6, 0.9, 1.0))),
    ];
    add("Shape", "Polygon2D", shape);
    let lamp = vec![
        ("position", v2(48.0, 48.0)),
        ("color", Variant::Color(Color::new(1.0, 0.9, 0.7, 1.0))),
    ];
    add("Lamp", "PointLight2D", lamp);
    let night = Variant::Color(Color::new(0.4, 0.4, 0.6, 1.0));
    add("Night", "CanvasModulate", vec![("color", night)]);
    let bytes: Vec<u8> = (0..16 * 16)
        .flat_map(|i| {
            let (x, y) = (i % 16, i / 16);
            let inside = (2..14).contains(&x) && (2..14).contains(&y);
            [
                if x % 4 < 2 { 40 } else { 220 },
                200,
                60 + y as u8 * 10,
                u8::from(inside) * 255,
            ]
        })
        .collect();
    let mut textures = Textures::default();
    textures.insert("sheet.png", Texture::from_rgba8(16, 16, &bytes).unwrap());
    let paint = orbe_paint::Paint::parse(source).unwrap();
    let picture = Arc::new(checker());
    let pictures = std::array::from_fn(|_| Some(Arc::clone(&picture)));
    textures.insert_coat("a.paint", Arc::new(Coat::new(paint, pictures)));
    let mut list = build_draw_list_with(&tree, &textures);
    assert!(list.items.iter().all(|i| i.coat.is_some()));
    assert!(list.lighting.is_some());
    list.time = 1.25;
    list
}

/// How far apart two pictures are: the mean difference of a channel, and the part of the pixels
/// that are more than `far` apart.
fn apart(a: &Image, b: &Image, far: u8) -> (f32, f32) {
    let all = a.pixels().iter().zip(b.pixels());
    let sum: f32 = all.map(|(x, y)| f32::from(x.abs_diff(*y))).sum();
    let count = a
        .pixels()
        .chunks(4)
        .zip(b.pixels().chunks(4))
        .filter(|(p, q)| p.iter().zip(*q).any(|(x, y)| x.abs_diff(*y) > far))
        .count();
    let pixels = a.pixels().len() as f32;
    (sum / pixels, count as f32 * 4.0 / pixels)
}

#[test]
fn paints_match_the_cpu_rasteriser() {
    let Some(gpu) = gpu() else { return };
    let clear = Color::new(0.05, 0.05, 0.08, 1.0);
    let bent = "orbe_paint 1
picture cloth = \"cloth.png\"
let there = drawn(uv + vec2(0.05, 0.1) * sin(time + uv.y * 6))
move = vec3(sin(place.y * 0.2 + time) * 4, cos(origin.x), 0)
color = there.xyz * cloth(uv * 2).rgb + vec3(pixel, 0) * 0.5
glow = vec3(0, 0, fract(world.x / 40)) * 0.3
alpha = there.w
";
    let examples = orbe_paint::EXAMPLES;
    let all = examples.iter().copied().chain([("Bent", bent)]);
    for (name, source) in all {
        let list = painted_room(source);
        let cpu = render(&list, 96, 96, clear).unwrap();
        let card = gpu.render(&list, 96, 96, clear).unwrap();
        let (mean, far) = apart(&cpu, &card, 40);
        eprintln!("{name}: {mean} on average, {far} far apart");
        assert!(mean < 1.5 && far < 0.03, "{name}: {mean} {far}");
        // And it shows.
        let bare = painted_room("orbe_paint 1\n");
        let bare = render(&bare, 96, 96, clear).unwrap();
        assert!(apart(&cpu, &bare, 3).0 > 0.2, "{name} changes nothing");
    }
}

/// Lines with colours and a width that change, with every kind of corner and end, and polygons
/// with colours at their corners and pictures.
fn drawn_lines() -> orbe_render::DrawList {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let places = |all: &[(f32, f32)]| {
        let all = all.iter().map(|(x, y)| Variant::Vec2(Vec2::new(*x, *y)));
        Variant::Array(all.collect())
    };
    let color = |r, g, b, a| Variant::Color(Color::new(r, g, b, a));
    let ramp = Variant::Array(vec![
        color(1.0, 0.2, 0.1, 1.0),
        color(0.2, 0.9, 0.3, 0.6),
        color(0.1, 0.3, 1.0, 1.0),
    ]);
    for (i, turn) in (0i64..3).zip([0.0f32, 1.0, 2.0]) {
        let x = 4.0 + turn * 50.0;
        let set = [
            (
                "points",
                places(&[(x, 8.0), (x + 30.0, 12.0), (x + 4.0, 34.0)]),
            ),
            ("width", Variant::Float(9.0)),
            ("joint_mode", Variant::Int(i)),
            ("begin_cap_mode", Variant::Int(i)),
            ("end_cap_mode", Variant::Int(2 - i)),
            ("gradient", ramp.clone()),
            ("sharp_limit", Variant::Float(4.0)),
        ];
        let l = t.add_child(root, &format!("L{i}"), "Line2D").unwrap();
        for (key, v) in set {
            t.set_property(l, key, v).unwrap();
        }
        if i == 1 {
            let curve = places(&[(0.0, 0.2), (0.5, 1.0), (1.0, 0.1)]);
            t.set_property(l, "width_curve", curve).unwrap();
        }
    }
    let dashes = t.add_child(root, "Dashes", "Line2D").unwrap();
    for (key, v) in [
        ("points", places(&[(6.0, 50.0), (80.0, 50.0), (80.0, 90.0)])),
        ("width", Variant::Float(6.0)),
        ("texture", Variant::from("res://four.png")),
        ("texture_mode", Variant::Int(1)),
    ] {
        t.set_property(dashes, key, v).unwrap();
    }
    for (i, filter) in (0i64..2).zip(["nearest", "linear"]) {
        let x = 92.0 + 34.0 * i as f32;
        let p = t.add_child(root, &format!("P{i}"), "Polygon2D").unwrap();
        for (key, v) in [
            (
                "polygon",
                places(&[(x, 50.0), (x + 28.0, 46.0), (x + 20.0, 92.0)]),
            ),
            ("texture", Variant::from("res://four.png")),
            ("texture_filter", Variant::from(filter)),
            ("texture_repeat", Variant::Int(2)),
            ("texture_scale", Variant::Vec2(Vec2::new(0.21, 0.23))),
            ("texture_rotation", Variant::Float(0.3)),
            ("vertex_colors", ramp.clone()),
        ] {
            t.set_property(p, key, v).unwrap();
        }
    }
    let mut textures = orbe_render::Textures::default();
    let four = [
        [255, 255, 255, 255],
        [255, 120, 60, 200],
        [60, 255, 90, 120],
        [40, 60, 255, 255],
    ];
    let four = Texture::from_rgba8(2, 2, &four.concat()).unwrap();
    assert!(textures.insert("res://four.png", four));
    orbe_render::build_draw_list_with(&t, &textures)
}

#[test]
fn lines_and_coloured_polygons_match_the_cpu_rasteriser() {
    let list = drawn_lines();
    assert_eq!(list.items.len(), 6);
    let Some(gpu) = gpu() else { return };
    let clear = Color::new(0.1, 0.1, 0.1, 1.0);
    let cpu = render(&list, 160, 100, clear).unwrap();
    let card = gpu.render(&list, 160, 100, clear).unwrap();
    let far = |by: u8| {
        let pairs = cpu.pixels().chunks(4).zip(card.pixels().chunks(4));
        pairs
            .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > by))
            .count()
    };
    // Edges have other samples, and a crisp texel may fall on the other side of its edge.
    eprintln!("{} {}", far(4), far(60));
    assert!(far(4) <= 900, "{}", far(4));
    assert!(far(60) <= 160, "{}", far(60));
}

/// Things cut to the shape of a star, of a turned picture and of a box with round corners, some of
/// them half see-through.
fn masked() -> DrawList {
    let mut t = SceneTree::new("Root", "Node2D").unwrap();
    let root = t.root();
    let star = (0..10).map(|i| {
        let far = if i % 2 == 0 { 24.0 } else { 10.0 };
        let (x, y) = (i as f32 * std::f32::consts::TAU / 10.0).sin_cos();
        Variant::Vec2(Vec2::new(28.0 + x * far, 28.0 - y * far))
    });
    let at = |x, y| Variant::Vec2(Vec2::new(x, y));
    let round = [
        ("bg_color", Variant::Color(Color::new(0.1, 0.2, 0.4, 1.0))),
        ("corner_radius", Variant::Float(14.0)),
    ];
    let round = round.into_iter().map(|(k, v)| (k.to_owned(), v));
    for (kind, sets) in [
        (
            "Polygon2D",
            vec![("polygon", Variant::Array(star.collect()))],
        ),
        (
            "Sprite2D",
            vec![
                ("texture", Variant::from("res://disc.png")),
                ("texture_filter", Variant::from("linear")),
                ("position", at(90.0, 30.0)),
                ("rotation", Variant::Float(0.4)),
            ],
        ),
        (
            "Panel",
            vec![
                ("position", at(20.0, 62.0)),
                ("size", at(90.0, 34.0)),
                (
                    "theme_override_styles/panel",
                    Variant::Dict(round.collect()),
                ),
            ],
        ),
    ] {
        let mask = t.add_child(root, kind, kind).unwrap();
        for (key, v) in sets {
            t.set_property(mask, key, v).unwrap();
        }
        t.set_property(mask, "clip_children", Variant::Int(2))
            .unwrap();
        let held = t.add_child(mask, "Held", "ColorRect").unwrap();
        for (key, v) in [
            ("position", at(-20.0, 8.0)),
            ("size", at(200.0, 14.0)),
            ("rotation", Variant::Float(0.1)),
            ("color", Variant::Color(Color::new(1.0, 0.3, 0.1, 0.5))),
        ] {
            t.set_property(held, key, v).unwrap();
        }
    }
    let disc: Vec<u8> = (0..40 * 40)
        .flat_map(|i| {
            let (x, y) = ((i % 40) as f32 - 19.5, (i / 40) as f32 - 19.5);
            let inside = (19.0 - x.hypot(y)).clamp(0.0, 1.0);
            [90, 160, 90, (inside * 255.0) as u8]
        })
        .collect();
    let mut textures = orbe_render::Textures::default();
    assert!(textures.insert(
        "res://disc.png",
        Texture::from_rgba8(40, 40, &disc).unwrap()
    ));
    orbe_render::build_draw_list_with(&t, &textures)
}

#[test]
fn masks_match_the_cpu_rasteriser_and_show_no_seams() {
    let list = masked();
    let clear = Color::new(0.1, 0.1, 0.1, 1.0);
    let cpu = render(&list, 130, 100, clear).unwrap();
    // Down the middle of the disc and of its bar there is one colour: no line where pieces meet.
    let middle = cpu.pixel(90, 28).unwrap();
    for x in 80..100 {
        assert!(close(cpu.pixel(x, 28).unwrap(), middle, 1), "at {x}");
    }
    let Some(gpu) = gpu() else { return };
    let card = gpu.render(&list, 130, 100, clear).unwrap();
    let inner = max_interior_difference(&cpu, &card);
    assert!(inner <= 3, "{inner}");
    let (_, some) = apart(&cpu, &card, 4);
    assert!(some < 0.06, "{some}");
}
