// SPDX-License-Identifier: MIT
//! How the controls a player uses look: buttons, check boxes, switches, sliders, progress bars and
//! text fields. Nothing is clipped here, so a text field only gives the letters that fit.

use crate::draw::{color, multiply, text_items, DrawItem, DrawList, Shape};
use crate::texture::Textures;
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Transform2D, Vec2};
use orbe_scene::{Node, SceneTree};
use orbe_ui::{Range, CHECK_GAP, FIELD_PADDING, GRABBER};
use std::collections::HashMap;

// Linear light, as every colour of a scene; the value on screen is beside each.
const FACE: Color = Color::new(0.013, 0.016, 0.0262, 1.0); // #1E222D
const FACE_FOCUSED: Color = Color::new(0.0232, 0.0369, 0.0844, 1.0); // #2A3652
const FACE_PRESSED: Color = Color::new(0.011, 0.0252, 0.1119, 1.0); // #1B2C5E
const TRACK: Color = Color::new(0.0423, 0.0529, 0.0844, 1.0); // #3A4152
const EDGE: Color = Color::new(0.1022, 0.1274, 0.1878, 1.0); // #5A6478
const FILL: Color = Color::new(0.0497, 0.1746, 0.7084, 1.0); // #3F74DB
const WHITE: Color = Color::new(1.0, 1.0, 1.0, 1.0);
const HINT: Color = Color::new(0.2789, 0.314, 0.3916, 1.0); // #9098A8
/// Thickness of a slider's track and of a caret.
const TRACK_WIDTH: f32 = 4.0;
const CARET_WIDTH: f32 = 2.0;

/// Whether `kind` is one of the controls [`draw`] paints.
pub(crate) fn is_widget(kind: &str) -> bool {
    matches!(kind, "HSlider" | "VSlider" | "ProgressBar" | "LineEdit")
        || orbe_classes::is_a(kind, "BaseButton")
}

/// Where a control is painted.
pub(crate) struct Place {
    pub node: Handle<Node>,
    pub size: Vec2,
    pub world: Transform2D,
    pub z: i64,
    pub modulate: Color,
}

struct Painter<'a> {
    tree: &'a SceneTree,
    textures: &'a Textures,
    at: &'a Place,
    list: &'a mut DrawList,
    nodes: &'a mut Vec<Handle<Node>>,
}

fn moved(world: Transform2D, x: f32, y: f32) -> Transform2D {
    world.then(Transform2D::from_rotation_scale_origin(
        0.0,
        Vec2::ONE,
        Vec2::new(x, y),
    ))
}

impl Painter<'_> {
    fn on(&self, key: &str) -> bool {
        matches!(
            self.tree.property(self.at.node, key),
            Some(Variant::Bool(true))
        )
    }

    fn off(&self, key: &str) -> bool {
        matches!(
            self.tree.property(self.at.node, key),
            Some(Variant::Bool(false))
        )
    }

    fn string(&self, key: &str) -> &str {
        match self.tree.property(self.at.node, key) {
            Some(Variant::Str(s)) => s,
            _ => "",
        }
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Color) {
        if w > 0.0 && h > 0.0 {
            self.shape(x, y, Shape::Rect(Vec2::new(w, h)), c);
        }
    }

    fn shape(&mut self, x: f32, y: f32, shape: Shape, c: Color) {
        self.list.items.push(DrawItem {
            world: moved(self.at.world, x, y),
            z: self.at.z,
            shape,
            color: multiply(c, self.at.modulate),
        });
        self.nodes.push(self.at.node);
    }

    /// A box with a thin edge, the edge in `edge`.
    fn framed(&mut self, [x, y, w, h]: [f32; 4], edge: Color, face: Color) {
        self.rect(x, y, w, h, edge);
        self.rect(x + 1.0, y + 1.0, w - 2.0, h - 2.0, face);
    }

    fn font_size(&self) -> f32 {
        orbe_ui::font_size(self.tree, self.at.node)
    }

    /// The width of each character of `text`, and whether they come from a real font.
    fn advances(&self, text: &str) -> (Vec<f32>, bool) {
        let fs = self.font_size();
        let real = match self.tree.property(self.at.node, "font") {
            Some(Variant::Str(path)) => self.textures.text_metrics(path, text, fs),
            _ => None,
        };
        let known = real.is_some();
        let widths: HashMap<char, f32> =
            real.map(|r| r.0.into_iter().collect()).unwrap_or_default();
        let advances = text
            .chars()
            .map(|c| widths.get(&c).copied().unwrap_or(fs * 0.75))
            .collect();
        (advances, known)
    }

    /// `text` starting at `x`, its capitals centred on the control's height.
    fn text(&mut self, x: f32, text: &str, c: Color) {
        let fs = self.font_size();
        let (_, real) = self.advances(text);
        // A real font's picture has room above and below its letters; the built-in one does not.
        let height = if real { fs * 1.25 } else { fs * 0.875 };
        let world = moved(self.at.world, x, (self.at.size.y - height) / 2.0);
        let c = multiply(c, self.at.modulate);
        text_items(
            self.tree,
            self.textures,
            self.at.node,
            world,
            self.at.z,
            c,
            text,
            self.list,
            self.nodes,
        );
    }

    /// `text` in the middle of the control.
    fn centred(&mut self, text: &str, c: Color) {
        let (advances, real) = self.advances(text);
        // The built-in letters end with an empty column.
        let last = if real { 0.0 } else { self.font_size() * 0.125 };
        let width = advances.iter().sum::<f32>() - last;
        self.text((self.at.size.x - width) / 2.0, text, c);
    }

    fn button(&mut self) {
        let face = if self.on("button_pressed") {
            FACE_PRESSED
        } else if self.on("focused") {
            FACE_FOCUSED
        } else {
            FACE
        };
        let face = color(self.tree, self.at.node, "color").unwrap_or(face);
        let size = self.at.size;
        self.rect(0.0, 0.0, size.x, size.y, face);
        let text = self.string("text").to_string();
        self.centred(&text, WHITE);
    }

    fn check(&mut self, switch: bool) {
        let on = self.on("button_pressed");
        let side = self.font_size();
        let y = (self.at.size.y - side) / 2.0;
        let accent = color(self.tree, self.at.node, "color").unwrap_or(FILL);
        let edge = if self.on("focused") {
            WHITE
        } else if on {
            accent
        } else {
            EDGE
        };
        let face = if on { accent } else { FACE };
        let width = if switch { side * 2.0 } else { side };
        self.framed([0.0, y, width, side], edge, face);
        if switch {
            let knob = side - 6.0;
            let x = if on { width - knob - 3.0 } else { 3.0 };
            self.rect(x, y + 3.0, knob, knob, WHITE);
        } else if on {
            let p = |x: f32, y: f32| Vec2::new(x * side, y * side);
            // The two strokes of the tick.
            let short = vec![p(0.2, 0.52), p(0.3, 0.42), p(0.49, 0.61), p(0.42, 0.75)];
            let long = vec![p(0.42, 0.75), p(0.35, 0.61), p(0.7, 0.24), p(0.81, 0.34)];
            self.shape(0.0, y, Shape::Polygon(short), WHITE);
            self.shape(0.0, y, Shape::Polygon(long), WHITE);
        }
        let text = self.string("text").to_string();
        self.text(width + CHECK_GAP, &text, WHITE);
    }

    fn slider(&mut self, vertical: bool) {
        let size = self.at.size;
        let fill = color(self.tree, self.at.node, "color").unwrap_or(FILL);
        let fraction = Range::read(self.tree, self.at.node).fraction();
        let g = orbe_ui::grabber(size, vertical, fraction);
        let half = GRABBER / 2.0;
        if vertical {
            let x = (size.x - TRACK_WIDTH) / 2.0;
            let middle = g.y + half;
            self.rect(x, 0.0, TRACK_WIDTH, size.y, TRACK);
            self.rect(x, middle, TRACK_WIDTH, size.y - middle, fill);
        } else {
            let y = (size.y - TRACK_WIDTH) / 2.0;
            self.rect(0.0, y, size.x, TRACK_WIDTH, TRACK);
            self.rect(0.0, y, g.x + half, TRACK_WIDTH, fill);
        }
        let edge = if self.on("focused") { fill } else { EDGE };
        let knob = if self.off("editable") { HINT } else { WHITE };
        self.rect(g.x, g.y, GRABBER, GRABBER, edge);
        self.rect(g.x + 2.0, g.y + 2.0, GRABBER - 4.0, GRABBER - 4.0, knob);
    }

    fn progress(&mut self) {
        let size = self.at.size;
        let fill = color(self.tree, self.at.node, "color").unwrap_or(FILL);
        let fraction = Range::read(self.tree, self.at.node).fraction();
        self.rect(0.0, 0.0, size.x, size.y, FACE);
        let (w, h) = (size.x * fraction, size.y * fraction);
        match self.tree.property(self.at.node, "fill_mode") {
            Some(Variant::Int(1)) => self.rect(size.x - w, 0.0, w, size.y, fill),
            Some(Variant::Int(2)) => self.rect(0.0, 0.0, size.x, h, fill),
            Some(Variant::Int(3)) => self.rect(0.0, size.y - h, size.x, h, fill),
            _ => self.rect(0.0, 0.0, w, size.y, fill),
        }
        if !self.off("show_percentage") {
            let text = format!("{}%", (fraction * 100.0).floor() as i64);
            self.centred(&text, WHITE);
        }
    }

    fn field(&mut self) {
        let size = self.at.size;
        let focused = self.on("focused");
        let edge = if focused { FILL } else { EDGE };
        let face = color(self.tree, self.at.node, "color").unwrap_or(FACE);
        self.framed([0.0, 0.0, size.x, size.y], edge, face);
        let mut text: Vec<char> = self.string("text").chars().collect();
        let hint = text.is_empty();
        if hint {
            text = self.string("placeholder_text").chars().collect();
        } else if self.on("secret") {
            // The built-in letters have no bullet.
            let real = self.advances("*").1;
            let own = self.string("secret_character").chars().next();
            let mark = own.unwrap_or(if real { '•' } else { '*' });
            text.fill(mark);
        }
        let whole: String = text.iter().collect();
        let (advances, _) = self.advances(&whole);
        let caret = match self.tree.property(self.at.node, "caret_column") {
            Some(Variant::Int(i)) if !hint => usize::try_from(*i).unwrap_or(0).min(advances.len()),
            _ => 0,
        };
        let room = (size.x - FIELD_PADDING * 2.0).max(0.0);
        let shown = orbe_ui::shown(&advances, caret, room);
        let before: f32 = advances.get(shown.start..caret).unwrap_or(&[]).iter().sum();
        let part: String = text.get(shown).unwrap_or(&[]).iter().collect();
        self.text(FIELD_PADDING, &part, if hint { HINT } else { WHITE });
        if focused && !self.off("editable") {
            let h = self.font_size() * 1.25;
            let y = (size.y - h) / 2.0;
            let x = FIELD_PADDING + before - CARET_WIDTH / 2.0;
            self.rect(x, y, CARET_WIDTH, h, WHITE);
        }
    }
}

/// Paints one control.
pub(crate) fn draw(
    tree: &SceneTree,
    textures: &Textures,
    kind: &str,
    at: &Place,
    list: &mut DrawList,
    nodes: &mut Vec<Handle<Node>>,
) {
    let mut p = Painter {
        tree,
        textures,
        at,
        list,
        nodes,
    };
    match kind {
        "HSlider" => p.slider(false),
        "VSlider" => p.slider(true),
        "ProgressBar" => p.progress(),
        "LineEdit" => p.field(),
        "CheckBox" => p.check(false),
        "CheckButton" => p.check(true),
        _ => p.button(),
    }
}

#[cfg(test)]
mod tests {
    use crate::{build_draw_list, render, Image};
    use orbe_core::Variant;
    use orbe_math::{Color, Vec2};
    use orbe_scene::SceneTree;

    fn picture(kind: &str, w: u32, h: u32, props: &[(&str, Variant)]) -> Image {
        let mut t = SceneTree::new("Control", kind).unwrap();
        let node = t.root();
        t.set_property(node, "size", Variant::Vec2(Vec2::new(w as f32, h as f32)))
            .unwrap();
        for (k, v) in props {
            t.set_property(node, k, v.clone()).unwrap();
        }
        let clear = Color::new(0.0, 0.0, 0.0, 1.0);
        render(&build_draw_list(&t), w, h, clear).unwrap()
    }

    /// How many pixels of these columns are close to white.
    fn white(p: &Image, xs: std::ops::Range<u32>) -> usize {
        let mut n = 0;
        for y in 0..p.height() {
            for x in xs.clone() {
                n += usize::from(p.pixel(x, y).is_some_and(|c| c[0] > 200 && c[1] > 200));
            }
        }
        n
    }

    fn blue(c: Option<[u8; 4]>) -> bool {
        c.is_some_and(|c| c[2] > 200 && c[0] < 180)
    }

    fn int(i: i64) -> Variant {
        Variant::Int(i)
    }

    fn float(f: f64) -> Variant {
        Variant::Float(f)
    }

    #[test]
    fn a_check_box_shows_its_tick_and_a_switch_its_side() {
        let on = ("button_pressed", Variant::Bool(true));
        assert_eq!(white(&picture("CheckBox", 100, 28, &[]), 0..100), 0);
        let ticked = picture("CheckBox", 100, 28, std::slice::from_ref(&on));
        assert!(white(&ticked, 0..16) > 10);
        let off = picture("CheckButton", 100, 28, &[]);
        assert!(white(&off, 0..16) > 50 && white(&off, 17..100) == 0);
        let on = picture("CheckButton", 100, 28, &[on]);
        assert!(white(&on, 0..16) == 0 && white(&on, 16..32) > 50);
    }

    #[test]
    fn a_slider_draws_its_grabber_at_its_value() {
        let p = picture("HSlider", 116, 16, &[("value", float(50.0))]);
        assert!(white(&p, 50..66) > 100);
        assert_eq!(white(&p, 0..49) + white(&p, 67..116), 0);
        assert!(blue(p.pixel(20, 8)) && !blue(p.pixel(90, 8)));
        // An upright one has its smallest value at the bottom.
        let p = picture("VSlider", 16, 116, &[]);
        assert!(p.pixel(8, 108).unwrap()[0] > 200 && p.pixel(8, 10).unwrap()[0] < 200);
    }

    #[test]
    fn a_progress_bar_fills_from_the_side_it_is_told() {
        let quarter = ("value", float(25.0));
        let plain = ("show_percentage", Variant::Bool(false));
        for (mode, inside, outside) in [
            (0, (10, 20), (90, 20)),
            (1, (90, 20), (10, 20)),
            (2, (50, 5), (50, 35)),
            (3, (50, 35), (50, 5)),
        ] {
            let props = [quarter.clone(), plain.clone(), ("fill_mode", int(mode))];
            let p = picture("ProgressBar", 100, 40, &props);
            assert!(blue(p.pixel(inside.0, inside.1)), "mode {mode}");
            assert!(!blue(p.pixel(outside.0, outside.1)), "mode {mode}");
        }
        assert!(white(&picture("ProgressBar", 100, 40, &[quarter]), 0..100) > 20);
    }

    #[test]
    fn a_field_keeps_its_text_inside_and_its_caret_in_sight() {
        let long = ("text", Variant::Str("M".repeat(100)));
        let caret = ("caret_column", int(100));
        let mut t = SceneTree::new("Name", "LineEdit").unwrap();
        let h = t.root();
        t.set_property(h, "size", Variant::Vec2(Vec2::new(100.0, 36.0)))
            .unwrap();
        for (k, v) in [long, caret, ("focused", Variant::Bool(true))] {
            t.set_property(h, k, v).unwrap();
        }
        let list = build_draw_list(&t);
        assert!(list.items.len() > 10);
        for i in &list.items {
            let crate::Shape::Rect(size) = i.shape else {
                panic!("a field is made of rectangles")
            };
            assert!(i.world.origin.x >= 0.0 && i.world.origin.x + size.x <= 100.0);
        }
        // The caret, drawn last, is after the last letter that fits (84 / 12 = 7 letters).
        assert_eq!(list.items.last().unwrap().world.origin.x, 8.0 + 84.0 - 1.0);
    }

    #[test]
    fn a_secret_field_never_draws_its_letters() {
        let secret = ("secret", Variant::Bool(true));
        let a = [("text", Variant::Str("abc".into())), secret.clone()];
        let b = [("text", Variant::Str("xyz".into())), secret];
        let (a, b) = (
            picture("LineEdit", 100, 36, &a),
            picture("LineEdit", 100, 36, &b),
        );
        assert_eq!(a.pixels(), b.pixels());
        assert!(white(&a, 0..100) > 10);
        let hint = [("placeholder_text", Variant::Str("Name".into()))];
        let hint = picture("LineEdit", 100, 36, &hint);
        let empty = picture("LineEdit", 100, 36, &[]);
        assert!(hint.pixels() != empty.pixels() && white(&hint, 0..100) == 0);
    }
}
