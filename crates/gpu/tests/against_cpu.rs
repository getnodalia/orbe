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
            },
        ],
        camera: None,
        lighting: None,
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
        });
    }
    let list = DrawList {
        items,
        camera: None,
        lighting: None,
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
        }],
        camera: None,
        lighting: None,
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
