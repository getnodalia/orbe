// SPDX-License-Identifier: MIT
//! Words that stand in space: the letters of a `Label3D`, drawn with a real font on a picture of
//! their own, and another one for their outline.

use crate::mesh::Mesh;
use crate::model::{Blend, Models, Skin};
use crate::scene::{alpha_of, color, facing, float, is_on, string_of, Material, Object, Showing};
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Mat4, Vec2, Vec3};
use orbe_render::{Block, Fonts, Texture};
use orbe_scene::{Node, SceneTree};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

/// How big letters are when nobody says: as high as the pixel ones.
const SIZE: f32 = 8.0;
/// How long a side of a letter's square is on its picture, when there is room.
const FINE: f32 = 96.0;
/// The most dots the picture of a text has.
const MOST_DOTS: f32 = 1_000_000.0;
/// The longest side of that picture.
const MOST_SIDE: f32 = 4096.0;
/// How many texts are kept once drawn.
const KEPT: usize = 256;

/// What a text looks like, apart from its colours.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    text: String,
    font: String,
    /// The size of its letters, its outline, the gap between its lines, the width they wrap at
    /// and where it is moved to, bit by bit.
    numbers: [u32; 6],
    /// How it wraps, and how it is aligned across and down.
    ways: [u8; 3],
}

/// A text drawn.
#[derive(Debug)]
struct Printed {
    /// The rectangle it is on, in pixels of the label.
    mesh: Arc<Mesh>,
    letters: Arc<Texture>,
    outline: Option<Arc<Texture>>,
}

/// The fonts of the words in space and the texts drawn with them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Words {
    fonts: Fonts,
    done: Arc<Mutex<Done>>,
}

/// The texts drawn, with when each was last asked for, and how many times one was.
#[derive(Debug, Default)]
struct Done {
    texts: HashMap<Key, (Arc<Printed>, u64)>,
    asked: u64,
}

impl Words {
    /// Draws what comes with `fonts`.
    pub(crate) fn set_fonts(&mut self, fonts: &Fonts) {
        if !self.fonts.same(fonts) {
            *self = Words {
                fonts: fonts.clone(),
                done: Arc::default(),
            };
        }
    }

    /// The text `key` is, drawn now or before.
    fn printed(&self, key: Key) -> Option<Arc<Printed>> {
        let mut done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        done.asked += 1;
        let asked = done.asked;
        if let Some((text, last)) = done.texts.get_mut(&key) {
            *last = asked;
            return Some(Arc::clone(text));
        }
        let text = Arc::new(self.print(&key)?);
        if done.texts.len() >= KEPT {
            // The half that was asked for longest ago goes.
            let mut times: Vec<u64> = done.texts.values().map(|(_, last)| *last).collect();
            times.sort_unstable();
            let half = times.get(times.len() / 2).copied().unwrap_or(0);
            done.texts.retain(|_, (_, last)| *last > half);
        }
        done.texts.insert(key, (Arc::clone(&text), asked));
        Some(text)
    }

    fn print(&self, key: &Key) -> Option<Printed> {
        let font = self.fonts.get(&key.font)?;
        let [size, outline, gap, width, x, y] = key.numbers.map(f32::from_bits);
        let [wraps, across, down] = key.ways;
        let (advances, tall) = font.metrics(&key.text, size)?;
        let advances: HashMap<char, f32> = advances.into_iter().collect();
        let lines = orbe_ui::wrap(
            &key.text,
            width,
            orbe_ui::Wrap::from_value(Some(&Variant::Int(i64::from(wraps)))),
            &|c| advances.get(&c).copied().unwrap_or(0.0),
        );
        let long = |line: &String| -> f32 { line.chars().filter_map(|c| advances.get(&c)).sum() };
        let widest = lines.iter().map(long).fold(0.0, f32::max);
        let high = (lines.len().max(1) as f32 - 1.0) * (tall + gap).max(0.0) + tall;
        // As fine as the picture has room for.
        let (w, h) = (widest + 2.0 * outline, high + 2.0 * outline);
        let fine = (FINE.max(size) / size)
            .min((MOST_DOTS / (w * h).max(1e-6)).sqrt())
            .min(MOST_SIDE * 0.95 / w.max(h).max(1e-6));
        let margin = (outline * fine).ceil() + 2.0;
        let align = f32::from(across.min(2)) * 0.5;
        let block = Block {
            align,
            gap: gap * fine,
            margin,
        };
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let drawn = font.block(&lines, size * fine, &block)?;
        let picture = |alpha: &[u8]| {
            Texture::from_alpha(drawn.width, drawn.height, alpha)
                .ok()
                .map(Arc::new)
        };
        let left = -widest * align - margin / fine + x;
        let top = high * f32::from(down.min(2)) * 0.5 + margin / fine + y;
        let right = left + drawn.width as f32 / fine;
        let bottom = top - drawn.height as f32 / fine;
        let corners = [(left, bottom), (right, bottom), (right, top), (left, top)];
        let mesh = Mesh::new(
            corners.map(|(x, y)| Vec3::new(x, y, 0.0)).to_vec(),
            vec![Vec3::Z; 4],
            vec![0, 1, 2, 0, 2, 3],
        )
        .and_then(|m| m.with_uvs(vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]))
        .ok()?;
        Some(Printed {
            mesh: Arc::new(mesh),
            letters: picture(&drawn.alpha)?,
            outline: if outline > 0.0 {
                picture(&drawn.grown(outline * fine).alpha)
            } else {
                None
            },
        })
    }
}

/// What a `Label3D` shows: its outline, when it has one, and its letters over it.
pub(crate) fn label(
    tree: &SceneTree,
    h: Handle<Node>,
    models: &Models,
    world: Mat4,
) -> Vec<Object> {
    let Some(Variant::Str(text)) = tree.property(h, "text") else {
        return Vec::new();
    };
    let text = if is_on(tree, h, "uppercase") {
        text.to_uppercase()
    } else {
        text.clone()
    };
    let number = |key, or: f32| float(tree, h, key).unwrap_or(or);
    let pixel = Some(number("pixel_size", 0.05))
        .filter(|s| *s > 0.0)
        .unwrap_or(0.05);
    let way = |key, or: i64| match tree.property(h, key) {
        Some(Variant::Int(i)) => u8::try_from(*i).unwrap_or(0),
        _ => or as u8,
    };
    let offset = match tree.property(h, "offset") {
        Some(Variant::Vec2(v)) if v.is_finite() => *v,
        _ => Vec2::ZERO,
    };
    let white = Color::new(1.0, 1.0, 1.0, 1.0);
    let paint = color(tree, h, "modulate").unwrap_or(white);
    let material = Material {
        albedo: paint,
        unlit: !is_on(tree, h, "shaded"),
        ..Material::default()
    };
    let object = |mesh: &Arc<Mesh>, albedo, skin| Object {
        mesh: Arc::clone(mesh),
        world: world * Mat4::from_scale(Vec3::new(pixel, pixel, pixel)),
        material: Material { albedo, ..material },
        skin: over(tree, h, skin),
        source: Some(h),
        facing: facing(tree, h),
        showing: Showing::default(),
    };
    let key = Key {
        text,
        font: string_of(tree, h, "font").unwrap_or("").to_string(),
        numbers: [
            number("font_size", SIZE).clamp(1.0, 4096.0),
            // Half of it is on each side of the edge of the letters, and half of that outside.
            (number("outline_size", 0.0) / 4.0).clamp(0.0, 256.0),
            number("line_spacing", 0.0).clamp(-4096.0, 4096.0),
            number("width", 500.0).clamp(0.0, 1e6),
            offset.x,
            offset.y,
        ]
        .map(f32::to_bits),
        ways: [
            way("autowrap_mode", 0),
            way("horizontal_alignment", 1),
            way("vertical_alignment", 1),
        ],
    };
    if models.words.fonts.get(&key.font).is_none() {
        let clear = paint.a < 1.0;
        let skin = Skin {
            double_sided: true,
            blend: alpha_of(tree, h, clear).0,
            ..Skin::default()
        };
        let mesh = pixels(&key.text, offset).map(Arc::new);
        return mesh
            .iter()
            .map(|m| object(m, paint, skin.clone()))
            .collect();
    }
    let Some(printed) = models.words.printed(key) else {
        return Vec::new();
    };
    let skin = |texture: &Arc<Texture>| Skin {
        texture: Some(Arc::clone(texture)),
        double_sided: !matches!(tree.property(h, "double_sided"), Some(Variant::Bool(false))),
        blend: Blend::Mix,
        ..Skin::default()
    };
    let black = Color::new(0.0, 0.0, 0.0, 1.0);
    let edge = color(tree, h, "outline_modulate").unwrap_or(black);
    let edge = Color {
        a: edge.a * paint.a,
        ..edge
    };
    let outline = printed.outline.iter().map(|t| (t, edge));
    outline
        .chain([(&printed.letters, paint)])
        .map(|(texture, tint)| object(&printed.mesh, tint, skin(texture)))
        .collect()
}

/// `skin` as a node that may be seen over everything, or before others, wears it.
pub(crate) fn over(tree: &SceneTree, h: Handle<Node>, skin: Skin) -> Skin {
    let over = is_on(tree, h, "no_depth_test");
    Skin {
        over,
        // What does not look at the depth has to be drawn after all that does.
        blend: if over && !skin.see_through() {
            Blend::Mix
        } else {
            skin.blend
        },
        turn: float(tree, h, "render_priority")
            .unwrap_or(0.0)
            .clamp(-128.0, 127.0) as i16,
        ..skin
    }
}

/// `text` in the built-in letters made of square pixels, centred, as one small rectangle per lit
/// run of them.
fn pixels(text: &str, offset: Vec2) -> Option<Mesh> {
    let bounds = orbe_render::measure_text(text);
    let (mut positions, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for (x, y, wide) in orbe_render::text_runs(text) {
        let left = x as f32 - bounds.x / 2.0 + offset.x;
        let right = left + wide as f32;
        let top = bounds.y / 2.0 - y as f32 + offset.y;
        let bottom = top - 1.0;
        let first = u32::try_from(positions.len()).ok()?;
        positions.extend([
            Vec3::new(left, bottom, 0.0),
            Vec3::new(right, bottom, 0.0),
            Vec3::new(right, top, 0.0),
            Vec3::new(left, top, 0.0),
        ]);
        normals.extend([Vec3::Z; 4]);
        indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
    }
    Mesh::new(positions, normals, indices).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_scene3d_with, face_camera, render3d, Camera3d};
    use orbe_render::{Font, Textures};

    fn written(values: &[(&str, Variant)], models: &Models) -> Vec<Object> {
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let root = t.root();
        let l = t.add_child(root, "Name", "Label3D").unwrap();
        for (key, value) in values {
            t.set_property(l, key, value.clone()).unwrap();
        }
        build_scene3d_with(&t, models).objects
    }

    fn models() -> Models {
        let mut textures = Textures::new();
        textures.set_plain_font(Font::from_bytes(nodalia_arco::UI[1].to_vec()).unwrap());
        let mut models = Models::default();
        models.set_fonts(textures.fonts());
        models
    }

    fn text(s: &str) -> (&'static str, Variant) {
        ("text", Variant::Str(s.into()))
    }

    #[test]
    fn words_are_drawn_with_a_font_over_their_outline() {
        let models = models();
        let plain = written(&[text("Nodalia")], &models);
        assert_eq!(plain.len(), 1);
        assert!(plain[0].material.unlit && plain[0].skin.double_sided);
        let (low, high) = plain[0].mesh.bounds();
        // Centred, wider than it is tall, and about as tall as its letters.
        assert!((low + high).length() < 0.2, "{low:?} {high:?}");
        assert!(high.x > high.y * 2.0 && high.y > 4.0 && high.y < 8.0);

        let red = Color::new(1.0, 0.0, 0.0, 0.5);
        let edged = [
            text("Nodalia"),
            ("outline_size", Variant::Float(4.0)),
            ("outline_modulate", Variant::Color(red)),
        ];
        let edged = written(&edged, &models);
        assert_eq!(edged.len(), 2);
        assert_eq!(edged[0].material.albedo, red);
        assert!(Arc::ptr_eq(&edged[0].mesh, &edged[1].mesh));
        assert!(edged[0].mesh.bounds().1.x > high.x + 0.9);
        // Asked for again, they are the ones drawn before, until other letters come.
        let again = written(&[text("Nodalia")], &models);
        assert!(Arc::ptr_eq(&plain[0].mesh, &again[0].mesh));
        assert!(written(&[text("")], &models).is_empty());
    }

    #[test]
    fn words_are_aligned_wrapped_and_moved() {
        let models = models();
        let bounds = |more: &[(&str, Variant)]| {
            let mut all = vec![text("one two three")];
            all.extend(more.iter().cloned());
            written(&all, &models)[0].mesh.bounds()
        };
        let middle = bounds(&[]);
        let left = bounds(&[("horizontal_alignment", Variant::Int(0))]);
        assert!(left.0.x > -0.5 && left.1.x > middle.1.x * 1.9);
        let right = bounds(&[("horizontal_alignment", Variant::Int(2))]);
        assert!(right.1.x < 0.5);
        let hung = bounds(&[("vertical_alignment", Variant::Int(0))]);
        assert!(hung.1.y < 0.5 && hung.0.y < middle.0.y);
        let folded = [
            ("autowrap_mode", Variant::Int(2)),
            ("width", Variant::Float(25.0)),
        ];
        let folded = bounds(&folded);
        assert!(folded.1.x < middle.1.x && folded.1.y > middle.1.y * 1.8);
        let moved = bounds(&[("offset", Variant::Vec2(Vec2::new(3.0, 2.0)))]);
        assert!((moved.0 - middle.0 - Vec3::new(3.0, 2.0, 0.0)).length() < 1e-3);
        let hostile = [
            ("font_size", Variant::Float(f64::NAN)),
            ("width", Variant::Float(f64::INFINITY)),
            ("outline_size", Variant::Float(1e30)),
            ("line_spacing", Variant::Float(-1e30)),
            ("autowrap_mode", Variant::Int(-7)),
            ("horizontal_alignment", Variant::Int(99)),
            ("render_priority", Variant::Int(i64::MIN)),
            text(&"wide\n".repeat(3000)),
        ];
        let _ = written(&hostile, &models);
    }

    #[test]
    fn words_can_be_seen_through_what_is_before_them() {
        let models = models();
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let root = t.root();
        let wall = t.add_child(root, "Wall", "MeshInstance3D").unwrap();
        t.set_property(wall, "mesh", Variant::Str("cube".into()))
            .unwrap();
        t.set_property(wall, "size", Variant::Vec3(Vec3::new(4.0, 4.0, 1.0)))
            .unwrap();
        t.set_property(
            wall,
            "albedo",
            Variant::Color(Color::new(0.0, 0.0, 0.0, 1.0)),
        )
        .unwrap();
        let l = t.add_child(root, "Name", "Label3D").unwrap();
        t.set_property(l, "text", Variant::Str("MMM".into()))
            .unwrap();
        t.set_property(l, "pixel_size", Variant::Float(0.2))
            .unwrap();
        let at = Variant::Vec3(Vec3::new(0.0, 0.0, -3.0));
        t.set_property(l, "position", at).unwrap();
        let brightest = |t: &SceneTree| {
            let mut scene = build_scene3d_with(t, &models);
            let camera = Camera3d {
                world: Mat4::from_translation(Vec3::new(0.0, 0.0, 5.0)),
                ..Camera3d::default()
            };
            face_camera(&mut scene, &camera);
            scene.camera = Some(camera);
            let image = render3d(&scene, 64, 64, Color::new(0.0, 0.0, 0.0, 1.0)).unwrap();
            image.pixels().iter().step_by(4).copied().max()
        };
        let hidden = brightest(&t);
        t.set_property(l, "no_depth_test", Variant::Bool(true))
            .unwrap();
        let seen = brightest(&t);
        assert!(
            seen > Some(200) && hidden < Some(120),
            "{hidden:?} {seen:?}"
        );
    }

    #[test]
    fn words_of_a_fixed_size_look_the_same_from_afar() {
        let models = models();
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let root = t.root();
        let l = t.add_child(root, "Name", "Label3D").unwrap();
        t.set_property(l, "text", Variant::Str("M".into())).unwrap();
        t.set_property(l, "fixed_size", Variant::Bool(true))
            .unwrap();
        let mut scene = build_scene3d_with(&t, &models);
        // Turned to two cameras in a row: what the first did is undone.
        for far in [10.0, 40.0, 10.0] {
            let camera = Camera3d {
                world: Mat4::from_translation(Vec3::new(0.0, 0.0, far)),
                ..Camera3d::default()
            };
            face_camera(&mut scene, &camera);
            let wide = scene.objects[0].world.transform_vector(Vec3::X).length();
            assert!((wide - 0.05 * far).abs() < 1e-3, "{far}: {wide}");
        }
    }
}
