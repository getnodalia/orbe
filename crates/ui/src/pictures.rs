// SPDX-License-Identifier: MIT
//! The room the controls that show a picture need for it.

use crate::controls::FIELD_PADDING;
use crate::{font_size, is_held, num, vec2};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};

fn on(tree: &SceneTree, h: Handle<Node>, key: &str) -> bool {
    matches!(tree.property(h, key), Some(Variant::Bool(true)))
}

/// How big the picture `h` names in `key` is.
fn natural(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<Vec2> {
    match tree.property(h, key)? {
        Variant::Str(path) => tree.picture_size(path),
        _ => None,
    }
}

/// How the room of the `TextureRect` `h` follows its picture (`expand_mode`), when it says so.
fn mode(tree: &SceneTree, h: Handle<Node>) -> Option<i64> {
    let node = tree.node(h)?;
    match (node.kind(), tree.property(h, "expand_mode")) {
        ("TextureRect", Some(Variant::Int(i))) => Some(*i),
        _ => None,
    }
}

/// Whether one side of `h` follows the other: `Some(true)` when its width follows its height, and
/// `Some(false)` when its height follows its width.
pub(crate) fn across(tree: &SceneTree, h: Handle<Node>) -> Option<bool> {
    match mode(tree, h)? {
        2 | 3 => Some(true),
        4 | 5 => Some(false),
        _ => None,
    }
}

/// The room a control that only shows a picture needs, and `None` for every other. `side` is how
/// long the side is that the other follows, once it is known.
///
/// One that nobody gave a size is as big as its picture, and one that was given a width or a
/// height keeps its shape.
pub(crate) fn min(tree: &SceneTree, h: Handle<Node>, side: Option<f32>) -> Option<Vec2> {
    let kind = tree.node(h)?.kind();
    let margin = |side: &str| {
        let margin = num(tree.property(h, &format!("patch_margin_{side}")));
        margin.unwrap_or(0.0).max(0.0)
    };
    let whole = match kind {
        "TextureRect" => natural(tree, h, "texture"),
        "TextureButton" if on(tree, h, "ignore_texture_size") => None,
        "TextureButton" => natural(tree, h, "texture_normal"),
        "TextureProgressBar" if on(tree, h, "nine_patch_stretch") => None,
        "TextureProgressBar" => {
            natural(tree, h, "texture_under").or_else(|| natural(tree, h, "texture_progress"))
        }
        "NinePatchRect" => Some(Vec2::new(
            margin("left") + margin("right"),
            margin("top") + margin("bottom"),
        )),
        _ => return None,
    };
    let whole = whole.unwrap_or(Vec2::ZERO);
    let side = side.unwrap_or(0.0);
    let per = |a: f32, b: f32| if b > 0.0 { a / b } else { 0.0 };
    match mode(tree, h) {
        Some(0) => return Some(whole),
        Some(1) => return Some(Vec2::ZERO),
        Some(2) => return Some(Vec2::new(side, 0.0)),
        Some(3) => return Some(Vec2::new(side * per(whole.x, whole.y), 0.0)),
        Some(4) => return Some(Vec2::new(0.0, side)),
        Some(5) => return Some(Vec2::new(0.0, side * per(whole.y, whole.x))),
        _ => {}
    }
    let asked = |key: &str| vec2(tree, h, key).unwrap_or(Vec2::ZERO);
    let (least, own) = (asked("custom_minimum_size"), asked("size"));
    let own = if is_held(tree, h) { Vec2::ZERO } else { own };
    Some(match (least.x.max(own.x), least.y.max(own.y)) {
        (x, y) if x > 0.0 && y > 0.0 => Vec2::ZERO,
        (x, _) if x > 0.0 && kind != "NinePatchRect" => Vec2::new(0.0, x * per(whole.y, whole.x)),
        (_, y) if y > 0.0 && kind != "NinePatchRect" => Vec2::new(y * per(whole.x, whole.y), 0.0),
        _ => whole,
    })
}

/// `own`, the room the text of a button needs, with that of its `icon`, which is at most as tall
/// as a line unless the button is made taller.
pub(crate) fn beside(tree: &SceneTree, h: Handle<Node>, own: Vec2) -> Vec2 {
    let Some(icon) = natural(tree, h, "icon").filter(|i| i.x > 0.0 && i.y > 0.0) else {
        return own;
    };
    let line = font_size(tree, h) * 1.25;
    let wide = icon.x * (line / icon.y).min(1.0);
    let text = matches!(tree.property(h, "text"), Some(Variant::Str(t)) if !t.is_empty());
    let gap = if text { FIELD_PADDING } else { 0.0 };
    Vec2::new(own.x + wide + gap, own.y.max(line))
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_scene::Letters;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn scene(holder: &str, kind: &str, key: &str) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("Root", holder).unwrap();
        t.set_property(t.root(), "size", Variant::Vec2(Vec2::new(300.0, 200.0)))
            .unwrap();
        let h = t.add_child(t.root(), "P", kind).unwrap();
        t.set_property(h, key, Variant::from("wide.png")).unwrap();
        let sizes = BTreeMap::from([("wide.png".to_string(), Vec2::new(80.0, 40.0))]);
        t.set_letters(Some(
            Letters::new(|_, _| None).with_pictures(Arc::new(sizes)),
        ));
        (t, h)
    }

    fn put(t: &mut SceneTree, h: Handle<Node>, key: &str, x: f32, y: f32) {
        t.set_property(h, key, Variant::Vec2(Vec2::new(x, y)))
            .unwrap();
    }

    fn size(t: &SceneTree, h: Handle<Node>) -> Vec2 {
        crate::layout(t).get(h).unwrap().size
    }

    #[test]
    fn a_picture_nobody_sized_is_as_big_as_it_is() {
        for (kind, key) in [
            ("TextureRect", "texture"),
            ("TextureButton", "texture_normal"),
            ("TextureProgressBar", "texture_under"),
        ] {
            let (mut t, h) = scene("Control", kind, key);
            assert_eq!(size(&t, h), Vec2::new(80.0, 40.0), "{kind}");
            // A size of its own counts, even if it is smaller.
            put(&mut t, h, "size", 20.0, 30.0);
            assert_eq!(size(&t, h), Vec2::new(20.0, 30.0), "{kind}");
            put(&mut t, h, "size", 20.0, 0.0);
            assert_eq!(size(&t, h), Vec2::new(20.0, 10.0), "{kind}");
        }
    }

    #[test]
    fn a_picture_in_a_row_takes_its_room() {
        let (mut t, h) = scene("HBoxContainer", "TextureRect", "texture");
        t.set_property(h, "size_flags_vertical", Variant::Int(0))
            .unwrap();
        assert_eq!(size(&t, h), Vec2::new(80.0, 40.0));
        put(&mut t, h, "custom_minimum_size", 0.0, 20.0);
        assert_eq!(size(&t, h), Vec2::new(40.0, 20.0));
        put(&mut t, h, "custom_minimum_size", 16.0, 16.0);
        assert_eq!(size(&t, h), Vec2::new(16.0, 16.0));
        t.set_property(h, "expand_mode", Variant::Int(0)).unwrap();
        assert_eq!(size(&t, h), Vec2::new(80.0, 40.0));
    }

    #[test]
    fn one_side_follows_the_other_when_it_is_told_to() {
        for (holder, mode, want) in [
            ("HBoxContainer", 2, Vec2::new(200.0, 200.0)),
            ("HBoxContainer", 3, Vec2::new(400.0, 200.0)),
            ("VBoxContainer", 4, Vec2::new(300.0, 300.0)),
            ("VBoxContainer", 5, Vec2::new(300.0, 150.0)),
            ("VBoxContainer", 1, Vec2::new(300.0, 0.0)),
        ] {
            let (mut t, h) = scene(holder, "TextureRect", "texture");
            t.set_property(h, "expand_mode", Variant::Int(mode))
                .unwrap();
            assert_eq!(size(&t, h), want, "{mode}");
        }
    }

    #[test]
    fn a_button_has_room_for_its_icon() {
        let (mut t, h) = scene("Control", "Button", "icon");
        t.set_property(h, "text", Variant::from("Save")).unwrap();
        let with = crate::min_size(&t, h, 0);
        t.remove_property(h, "icon").unwrap();
        let without = crate::min_size(&t, h, 0);
        let line = font_size(&t, h) * 1.25;
        assert!((with.x - without.x - line * 2.0 - FIELD_PADDING).abs() < 1e-3);
        assert_eq!(with.y, without.y);
    }
}
