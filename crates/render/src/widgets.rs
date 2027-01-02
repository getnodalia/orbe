// SPDX-License-Identifier: MIT
//! How the controls a player uses look: buttons, check boxes, switches, sliders, progress bars and
//! text fields, pictures, separators and the grip of a split, and the bars, tabs and rows of those
//! that show a part of what they hold. Text is
//! never cut through a letter: only the letters that fit are drawn.

use crate::clip::Clip;
use crate::draw::FULL_UV;
use crate::draw::{color, multiply, text_items, DrawItem, DrawList, Shape};
use crate::pictures::{filled, flipped, nine, stretched, Piece};
use crate::texture::{Filter, Texture, Textures};
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Transform2D, Vec2};
use orbe_scene::{Node, SceneTree};
use orbe_ui::{
    wrap, Layout, Range, Rich, Scroll, Style, Wrap, ARROWS, BAR, CHECK_GAP, FIELD_PADDING, GRABBER,
    TAB_PADDING,
};
use std::collections::HashMap;
use std::sync::Arc;

// Linear light, as every colour of a scene; the value on screen is beside each.
const PANEL: Color = Color::new(0.007, 0.008, 0.0123, 1.0); // #15171C
const FACE: Color = Color::new(0.013, 0.016, 0.0262, 1.0); // #1E222D
const BUTTON: Color = Color::new(0.0232, 0.0296, 0.0467, 1.0); // #2A303D
const BUTTON_HOVERED: Color = Color::new(0.0369, 0.0482, 0.0762, 1.0); // #363E4E
const FACE_FOCUSED: Color = Color::new(0.0232, 0.0369, 0.0844, 1.0); // #2A3652
const FACE_PRESSED: Color = Color::new(0.011, 0.0252, 0.1119, 1.0); // #1B2C5E
const TRACK: Color = Color::new(0.0423, 0.0529, 0.0844, 1.0); // #3A4152
const EDGE: Color = Color::new(0.1022, 0.1274, 0.1878, 1.0); // #5A6478
const FILL: Color = Color::new(0.0497, 0.1746, 0.7084, 1.0); // #3F74DB
const PICKED: Color = Color::new(0.0319, 0.0865, 0.3095, 1.0); // #325496
const WHITE: Color = Color::new(1.0, 1.0, 1.0, 1.0);
const HINT: Color = Color::new(0.2789, 0.314, 0.3916, 1.0); // #9098A8
/// Thickness of a slider's track and of a caret.
const TRACK_WIDTH: f32 = 4.0;
const CARET_WIDTH: f32 = 2.0;
/// Straight pieces that make a rounded corner.
const CORNER_STEPS: usize = 6;

/// The width of each letter of `text` in the font of the control `h`, as it is drawn.
pub fn letter_widths(
    tree: &SceneTree,
    textures: &Textures,
    h: Handle<Node>,
    text: &str,
) -> Vec<f32> {
    advances(tree, textures, h, text).0
}

/// The same, and whether they come from a real font.
fn advances(
    tree: &SceneTree,
    textures: &Textures,
    h: Handle<Node>,
    text: &str,
) -> (Vec<f32>, bool) {
    let fs = orbe_ui::font_size(tree, h);
    let path = orbe_ui::font(tree, h).unwrap_or_default();
    let real = textures.text_metrics(path, text, fs);
    let known = real.is_some();
    let widths: HashMap<char, f32> = real.map(|r| r.0.into_iter().collect()).unwrap_or_default();
    let advances = text
        .chars()
        .map(|c| widths.get(&c).copied().unwrap_or(fs * 0.75))
        .collect();
    (advances, known)
}

/// The outline of a `w` by `h` box with its corners rounded: the radii of the top left, the top
/// right, the bottom right and the bottom left.
fn rounded(w: f32, h: f32, radii: [f32; 4]) -> Vec<Vec2> {
    let [tl, tr, br, bl] = radii.map(|r| r.min(w / 2.0).min(h / 2.0).max(0.0));
    let centres = [
        (tr, w - tr, tr),
        (br, w - br, h - br),
        (bl, bl, h - bl),
        (tl, tl, tl),
    ];
    let mut points = Vec::with_capacity(4 * (CORNER_STEPS + 1));
    for (corner, (r, x, y)) in centres.into_iter().enumerate() {
        for step in 0..=CORNER_STEPS {
            let turn = corner as f32 - 1.0 + step as f32 / CORNER_STEPS as f32;
            let (sin, cos) = (turn * std::f32::consts::FRAC_PI_2).sin_cos();
            points.push(Vec2::new(x + r * cos, y + r * sin));
        }
    }
    points
}

/// The outline of the box of a control that is drawn as one, in its own space; `None` for what is
/// drawn otherwise, such as a picture, a text or what is not a control.
pub(crate) fn outline(tree: &SceneTree, layout: &Layout, h: Handle<Node>) -> Option<Vec<Vec2>> {
    let kind = tree.node(h)?.kind();
    let name = match kind {
        "Panel" | "PanelContainer" => "panel",
        "Button" | "LineEdit" | "TextEdit" => "normal",
        "ProgressBar" => "background",
        "ColorRect" | "Label" | "RichTextLabel" | "TextureRect" | "NinePatchRect"
        | "TextureButton" | "TextureProgressBar" => return None,
        _ => "",
    };
    let size = layout.get(h)?.size;
    let radii = orbe_ui::theme_style(tree, h, None, name).map_or([0.0; 4], |s| s.radii);
    Some(rounded(size.x, size.y, radii))
}

/// What is between the outline `outer` and `inner`, inside it: round the outside, and back round
/// the inside.
fn ring(outer: &[Vec2], inner: &[Vec2]) -> Vec<Vec2> {
    let mut out = outer.to_vec();
    out.extend(outer.first());
    out.extend(inner.first());
    out.extend(inner.iter().rev());
    out
}

/// Most steps a shadow fades in.
const MAX_SHADOW_STEPS: f32 = 12.0;

/// Most marks a slider draws.
const MAX_TICKS: i64 = 256;
/// The length of a mark.
const TICK: f32 = 4.0;

/// Whether `kind` is one of the controls [`draw`] paints.
pub(crate) fn is_widget(kind: &str) -> bool {
    matches!(
        kind,
        "HSlider"
            | "VSlider"
            | "ProgressBar"
            | "TextureProgressBar"
            | "RichTextLabel"
            | "HScrollBar"
            | "AcceptDialog"
            | "ConfirmationDialog"
            | "VScrollBar"
            | "LineEdit"
            | "ScrollContainer"
            | "TabContainer"
            | "ItemList"
            | "SpinBox"
            | "TextEdit"
            | "CodeEdit"
            | "Tree"
            | "TextureRect"
            | "NinePatchRect"
            | "Panel"
            | "PanelContainer"
            | "PopupPanel"
            | "FoldableContainer"
            | "ReferenceRect"
            | "MenuBar"
            | "TabBar"
    ) || orbe_classes::is_a(kind, "Separator")
        || orbe_classes::is_a(kind, "SplitContainer")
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
    layout: &'a Layout,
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

impl<'a> Painter<'a> {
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

    /// A text property as it is shown: translated when it is a key.
    fn words(&self, key: &str) -> String {
        self.tree.said(self.at.node, self.string(key)).to_string()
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
            fixed: false,
            coat: None,
        });
        self.nodes.push(self.at.node);
    }

    /// A box with a thin edge, the edge in `edge`.
    fn framed(&mut self, [x, y, w, h]: [f32; 4], edge: Color, face: Color) {
        self.rect(x, y, w, h, edge);
        self.rect(x + 1.0, y + 1.0, w - 2.0, h - 2.0, face);
    }

    /// The colour a theme gives to `name`, or `default`.
    fn ink(&self, name: &str, default: Color) -> Color {
        orbe_ui::theme_color(self.tree, self.at.node, None, name).unwrap_or(default)
    }

    /// The box a theme gives to `name`. The control's own `color` goes before a theme, and an
    /// override of the control goes before both.
    fn style(&self, name: &str) -> Option<Style<'a>> {
        let (tree, h) = (self.tree, self.at.node);
        let own = || {
            tree.property(h, &format!("theme_override_styles/{name}"))
                .is_some()
        };
        if color(tree, h, "color").is_some() && !own() {
            return None;
        }
        orbe_ui::theme_style(tree, h, None, name)
    }

    /// A flat box, unless a theme says otherwise.
    fn boxed(&mut self, style: Option<Style<'_>>, [x, y, w, h]: [f32; 4], face: Color) {
        match style {
            Some(style) => self.styled([x, y, w, h], &style),
            None => self.rect(x, y, w, h, face),
        }
    }

    /// The control's whole box with a thin edge, or as a theme says and with a mark of the focus.
    fn whole(&mut self, name: &str, size: Vec2, face: Color) {
        let focused = self.on("focused");
        let all = [0.0, 0.0, size.x, size.y];
        if let Some(style) = self.style(name) {
            self.styled(all, &style);
            if focused {
                self.focus(all, style.radii);
            }
        } else {
            let marked = self.marks_focus();
            self.framed(all, if focused && !marked { FILL } else { EDGE }, face);
            if marked {
                self.focus(all, [0.0; 4]);
            }
        }
    }

    /// Whether it has the keyboard and a theme says how that is shown.
    fn marks_focus(&self) -> bool {
        self.on("focused") && self.style("focus").is_some()
    }

    /// What a themed control shows when it has the keyboard.
    fn focus(&mut self, all: [f32; 4], radii: [f32; 4]) {
        let style = self
            .style("focus")
            .unwrap_or(Style::outline(FILL, 2.0, radii));
        self.styled(all, &style);
    }

    fn styled(&mut self, [x, y, w, h]: [f32; 4], s: &Style<'_>) {
        let line = s.edge_width.min(w / 2.0).min(h / 2.0);
        let (iw, ih) = (w - line * 2.0, h - line * 2.0);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        if let Some(shadow) = &s.shadow {
            self.shadow([x, y, w, h], s.radii, shadow);
        }
        if s.radii == [0.0; 4] {
            if line > 0.0 {
                self.rect(x, y, w, line, s.edge);
                self.rect(x, y + h - line, w, line, s.edge);
                self.rect(x, y + line, line, ih, s.edge);
                self.rect(x + w - line, y + line, line, ih, s.edge);
            }
            if let Some(face) = s.face {
                self.rect(x + line, y + line, iw, ih, face);
            }
            self.box_picture([x, y, w, h], s);
            return;
        }
        let outer = rounded(w, h, s.radii);
        let inner: Vec<Vec2> = rounded(iw, ih, s.radii.map(|r| (r - line).max(0.0)))
            .into_iter()
            .map(|p| Vec2::new(p.x + line, p.y + line))
            .collect();
        if line > 0.0 {
            if s.face.is_some_and(|f| f.a >= 1.0) {
                self.shape(x, y, Shape::Polygon(outer), s.edge);
            } else {
                // Only the line, so that what is behind shows through the middle.
                self.shape(x, y, Shape::Polygon(ring(&outer, &inner)), s.edge);
            }
        }
        if let Some(face) = s.face {
            if iw > 0.0 && ih > 0.0 {
                self.shape(x, y, Shape::Polygon(inner), face);
            }
        }
        self.box_picture([x, y, w, h], s);
    }

    /// The shadow of a box: as dark as it gets under it, and lighter and lighter around.
    fn shadow(&mut self, [x, y, w, h]: [f32; 4], radii: [f32; 4], s: &orbe_ui::Shadow) {
        let (x, y) = (x + s.offset.x, y + s.offset.y);
        let grown = |by: f32| -> Vec<Vec2> {
            // A sharp corner gets round as the shadow goes away from it.
            rounded(w + by * 2.0, h + by * 2.0, radii.map(|r| r + by))
                .into_iter()
                .map(|p| Vec2::new(p.x - by, p.y - by))
                .collect()
        };
        let mut inner = grown(0.0);
        self.shape(x, y, Shape::Polygon(inner.clone()), s.color);
        let steps = (s.size / 2.0).ceil().clamp(0.0, MAX_SHADOW_STEPS) as usize;
        for step in 1..=steps {
            let part = step as f32 / steps as f32;
            let outer = grown(s.size * part);
            let left = 1.0 - (step as f32 - 0.5) / steps as f32;
            let c = Color::new(s.color.r, s.color.g, s.color.b, s.color.a * left * left);
            self.shape(x, y, Shape::Polygon(ring(&outer, &inner)), c);
            inner = outer;
        }
    }

    /// The picture a box is made of, its corners at their own size.
    fn box_picture(&mut self, [x, y, w, h]: [f32; 4], s: &Style<'_>) {
        let Some(texture) = s.picture.and_then(|path| self.textures.get(path)) else {
            return;
        };
        let full = Vec2::new(texture.width() as f32, texture.height() as f32);
        let mut pieces = nine(full, Vec2::new(w, h), s.picture_margins, true, [0, 0]);
        for p in &mut pieces {
            p.to[0] += x;
            p.to[1] += y;
        }
        self.tinted(&texture, pieces, s.picture_color);
    }

    /// The border of a `ReferenceRect`, for the game only when `editor_only` is off: the editor
    /// draws its own.
    fn reference(&mut self) {
        if self.tree.property(self.at.node, "editor_only") != Some(&Variant::Bool(false)) {
            return;
        }
        let size = self.at.size;
        let red = Color::new(1.0, 0.0, 0.0, 1.0);
        let c = color(self.tree, self.at.node, "border_color").unwrap_or(red);
        let w = match self.tree.property(self.at.node, "border_width") {
            Some(Variant::Float(w)) if w.is_finite() => (*w as f32).max(0.0),
            _ => 1.0,
        }
        .min(size.x / 2.0)
        .min(size.y / 2.0);
        self.rect(0.0, 0.0, size.x, w, c);
        self.rect(0.0, size.y - w, size.x, w, c);
        self.rect(0.0, w, w, size.y - w * 2.0, c);
        self.rect(size.x - w, w, w, size.y - w * 2.0, c);
    }

    fn panel(&mut self) {
        let size = self.at.size;
        let face = color(self.tree, self.at.node, "color").unwrap_or(PANEL);
        self.boxed(self.style("panel"), [0.0, 0.0, size.x, size.y], face);
    }

    fn font_size(&self) -> f32 {
        orbe_ui::font_size(self.tree, self.at.node)
    }

    /// The width of each character of `text`, and whether they come from a real font.
    fn advances(&self, text: &str) -> (Vec<f32>, bool) {
        advances(self.tree, self.textures, self.at.node, text)
    }

    /// `text` starting at `x`, its capitals centred on the control's height.
    fn text(&mut self, x: f32, text: &str, c: Color) {
        self.text_in(x, 0.0, self.at.size.y, text, c);
    }

    /// `text` starting at `x`, its capitals centred on the `band` that starts at `top`.
    fn text_in(&mut self, x: f32, top: f32, band: f32, text: &str, c: Color) {
        self.text_leaning(x, top, band, text, c, 0.0);
    }

    /// [`Self::text_in`] with letters that lean right by `lean` of their height, as italics do.
    fn text_leaning(&mut self, x: f32, top: f32, band: f32, text: &str, c: Color, lean: f32) {
        let fs = self.font_size();
        let path = orbe_ui::font(self.tree, self.at.node).unwrap_or_default();
        // A real font's picture has room above and below its letters; the built-in one does not.
        let line = self.textures.text_metrics(path, "", fs);
        let height = line.map_or(fs * 0.875, |(_, line)| line);
        let world = moved(self.at.world, x, top + (band - height) / 2.0).then(Transform2D {
            x: Vec2::new(1.0, 0.0),
            y: Vec2::new(-lean, 1.0),
            // The bottom of the letters stays where it was.
            origin: Vec2::new(lean * height, 0.0),
        });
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
        self.centred_in(text, 0.0, c);
    }

    /// The text in the middle, moved `by` to the right.
    fn centred_in(&mut self, text: &str, by: f32, c: Color) {
        let (advances, real) = self.advances(text);
        // The built-in letters end with an empty column.
        let last = if real { 0.0 } else { self.font_size() * 0.125 };
        let width = advances.iter().sum::<f32>() - last;
        self.text((self.at.size.x - width) / 2.0 + by, text, c);
    }

    /// A `RichTextLabel`: its text, wrapped to its width, with the looks its BBCode gives.
    /// Lines that start below the box are not drawn.
    fn rich(&mut self) {
        let size = self.at.size;
        let mut rich = Rich::read(self.tree, self.at.node);
        let shown = orbe_ui::shown_characters(self.tree, self.at.node, rich.looks.len());
        let fs = self.font_size();
        let (advances, _) = self.advances(&rich.text);
        let widths: HashMap<char, f32> = rich.text.chars().zip(advances).collect();
        let advance = |c: char| widths.get(&c).copied().unwrap_or(0.0);
        let mode = match self.tree.property(self.at.node, "autowrap_mode") {
            None => Wrap::WordSmart,
            value => Wrap::from_value(value),
        };
        let align = self.int("horizontal_alignment", 0);
        let lines = rich.place(size.x, mode, align, &advance);
        let characters: Vec<char> = rich.text.chars().collect();
        if let Some(shown) = shown {
            rich.looks.truncate(shown);
        }
        let band = fs * 1.25;
        let plain = self.ink("default_color", WHITE);
        let underlined = !matches!(
            self.tree.property(self.at.node, "meta_underlined"),
            Some(Variant::Bool(false))
        );
        for (row, placed) in lines.iter().enumerate() {
            let top = row as f32 * band;
            if top >= size.y && !self.on("fit_content") {
                break;
            }
            let end = (placed.start + placed.len).min(rich.looks.len());
            let Some(looks) = rich.looks.get(placed.start..end) else {
                break;
            };
            let line = characters
                .get(placed.start..placed.start + placed.len)
                .unwrap_or_default();
            let mut x = placed.x;
            let mut start = 0;
            while let Some(look) = looks.get(start).copied() {
                let length = looks.iter().skip(start).take_while(|l| **l == look).count();
                let run: String = line.iter().skip(start).take(length).collect();
                let wide: f32 = run.chars().map(advance).sum();
                let ink = look.color.unwrap_or(plain);
                let lean = if look.italic { 0.2 } else { 0.0 };
                self.text_leaning(x, top, band, &run, ink, lean);
                if look.bold {
                    self.text_leaning(x + (fs / 16.0).max(1.0), top, band, &run, ink, lean);
                }
                let thick = (fs / 16.0).max(1.0);
                if look.underline || (underlined && look.link.is_some()) {
                    self.rect(x, top + band - thick * 2.0, wide, thick, ink);
                }
                if look.strike {
                    self.rect(x, top + band / 2.0, wide, thick, ink);
                }
                x += wide;
                start += length;
            }
        }
    }

    /// An `AcceptDialog` or `ConfirmationDialog`: its title, message and answering buttons.
    fn dialog(&mut self, kind: &str) {
        let size = self.at.size;
        let face = color(self.tree, self.at.node, "color").unwrap_or(PANEL);
        self.boxed(self.style("panel"), [0.0, 0.0, size.x, size.y], face);
        let bar = orbe_ui::DIALOG_TITLE;
        self.boxed(self.style("title_panel"), [0.0, 0.0, size.x, bar], TRACK);
        let ink = self.ink("font_color", WHITE);
        let title = self.words("title");
        self.text_in(
            FIELD_PADDING * 2.0,
            0.0,
            bar,
            &title,
            self.ink("title_color", ink),
        );
        let text = self.words("dialog_text");
        let room = (size.x - FIELD_PADDING * 4.0).max(0.0);
        let (advances, _) = self.advances(&text);
        let widths: HashMap<char, f32> = text.chars().zip(advances).collect();
        let advance = |c: char| widths.get(&c).copied().unwrap_or(0.0);
        let band = self.font_size() * 1.25;
        for (i, line) in wrap(&text, room, Wrap::WordSmart, &advance)
            .iter()
            .enumerate()
        {
            let top = bar + FIELD_PADDING + i as f32 * band;
            if top + band > size.y - 36.0 {
                break;
            }
            self.text_in(FIELD_PADDING * 2.0, top, band, line, ink);
        }
        let (ok, cancel) = orbe_ui::dialog_buttons(kind, size);
        let hovered = self.int("hovered_button", 0);
        let buttons = [
            (Some(ok), "ok_button_text", "OK", 1),
            (cancel, "cancel_button_text", "Cancel", 2),
        ];
        for (rect, key, unset, number) in buttons {
            let Some([x, y, w, h]) = rect else { continue };
            let face = if hovered == number {
                BUTTON_HOVERED
            } else {
                BUTTON
            };
            // They look like the buttons of the game.
            let (tree, node) = (self.tree, self.at.node);
            let style = |name| orbe_ui::theme_style(tree, node, Some("Button"), name);
            let hover = (hovered == number).then(|| style("hover")).flatten();
            self.boxed(hover.or_else(|| style("normal")), [x, y, w, h], face);
            let ink = orbe_ui::theme_color(tree, node, Some("Button"), "font_color").unwrap_or(ink);
            let label = match self.string(key) {
                "" => unset,
                own => own,
            }
            .to_string();
            let (advances, _) = self.advances(&label);
            let wide: f32 = advances.iter().sum();
            self.text_in(x + (w - wide) / 2.0, y, h, &label, ink);
        }
    }

    /// A `LinkButton`: words in the accent colour, underlined unless `underline` says.
    fn link(&mut self) {
        let text = self
            .tree
            .said(self.at.node, self.string("text"))
            .to_string();
        let accent = color(self.tree, self.at.node, "color").unwrap_or(FILL);
        let ink = if self.on("disabled") {
            self.ink("font_disabled_color", HINT)
        } else if self.on("hovered") {
            self.ink("font_hover_color", WHITE)
        } else {
            self.ink("font_color", accent)
        };
        let (text, used) = self.fitting(&text, self.at.size.x);
        self.text(0.0, &text, ink);
        let underline = match self.int("underline", 0) {
            1 => self.on("hovered"),
            2 => false,
            _ => true,
        };
        if underline {
            let y = (self.at.size.y + self.font_size()) / 2.0 + 1.0;
            self.rect(0.0, y.floor(), used, 1.0, ink);
        }
        if self.on("focused") {
            let size = self.at.size;
            self.focus([0.0, 0.0, size.x, size.y], [0.0; 4]);
        }
    }

    fn button(&mut self) {
        self.face();
        let text = self
            .tree
            .said(self.at.node, self.string("text"))
            .to_string();
        let ink = self.button_ink();
        let Some(texture) = self.image("icon") else {
            // In the middle of the room its box leaves.
            let [left, _, right, _] =
                orbe_ui::padding(self.tree, self.at.node, "normal").unwrap_or_default();
            self.centred_in(&text, (left - right) / 2.0, ink);
            return;
        };
        self.icon_and_text(&texture, &text, ink);
    }

    /// A button's `icon` beside its text: at the left, the middle or the right as
    /// `icon_alignment` says, at its own size made to fit, or as tall as the button with
    /// `expand_icon`. A button without text shows it in the middle.
    fn icon_and_text(&mut self, texture: &Arc<Texture>, text: &str, ink: Color) {
        let size = self.at.size;
        let natural = Vec2::new(texture.width() as f32, texture.height() as f32);
        let room = Vec2::new(
            (size.x - FIELD_PADDING * 2.0).max(0.0),
            (size.y - FIELD_PADDING * 2.0).max(0.0),
        );
        let fit = (room.x / natural.x.max(1.0)).min(room.y / natural.y.max(1.0));
        let scale = if self.on("expand_icon") {
            fit
        } else {
            fit.min(1.0)
        };
        let icon = Vec2::new(natural.x * scale, natural.y * scale);
        let side = if text.is_empty() {
            1
        } else {
            self.int("icon_alignment", 0)
        };
        let x = match side {
            1 => (size.x - icon.x) / 2.0,
            2 => size.x - FIELD_PADDING - icon.x,
            _ => FIELD_PADDING,
        };
        let mut pieces = stretched(natural, icon, 0);
        for p in &mut pieces {
            p.to[0] += x;
            p.to[1] += (size.y - icon.y) / 2.0;
        }
        let shade = if self.on("disabled") { 0.4 } else { 1.0 };
        self.tinted(texture, pieces, Color::new(1.0, 1.0, 1.0, shade));
        if text.is_empty() {
            return;
        }
        // The words are centred in what the icon leaves.
        let taken = icon.x + FIELD_PADDING;
        let (left, width) = match side {
            1 => (0.0, size.x),
            2 => (0.0, size.x - taken),
            _ => (taken, size.x - taken),
        };
        let (advances, real) = self.advances(text);
        // The built-in letters end with an empty column.
        let last = if real { 0.0 } else { self.font_size() * 0.125 };
        let wide = advances.iter().sum::<f32>() - last;
        self.text(left + (width - wide) / 2.0, text, ink);
    }

    /// The colour of a button's text in the state it is in.
    fn button_ink(&self) -> Color {
        if self.on("disabled") {
            return self.ink("font_disabled_color", HINT);
        }
        let usual = self.ink("font_color", WHITE);
        if self.on("button_pressed") {
            self.ink("font_pressed_color", usual)
        } else if self.on("hovered") {
            self.ink("font_hover_color", usual)
        } else if self.on("focused") {
            self.ink("font_focus_color", usual)
        } else {
            usual
        }
    }

    fn face(&mut self) {
        let size = self.at.size;
        let state = if self.on("disabled") {
            "disabled"
        } else if self.on("button_pressed") {
            "pressed"
        } else if self.on("hovered") {
            "hover"
        } else {
            "normal"
        };
        // A flat button is only its text and icon until it is used.
        if state == "normal" && self.on("flat") {
            if self.on("focused") {
                self.focus([0.0, 0.0, size.x, size.y], [0.0; 4]);
            }
            return;
        }
        if let Some(style) = self.style(state).or_else(|| self.style("normal")) {
            let all = [0.0, 0.0, size.x, size.y];
            self.styled(all, &style);
            if self.on("focused") {
                self.focus(all, style.radii);
            }
            return;
        }
        let marked = self.marks_focus();
        let face = if self.on("button_pressed") {
            FACE_PRESSED
        } else if self.on("focused") && !marked {
            FACE_FOCUSED
        } else if self.on("hovered") && !self.on("disabled") {
            BUTTON_HOVERED
        } else {
            BUTTON
        };
        let face = color(self.tree, self.at.node, "color").unwrap_or(face);
        self.rect(0.0, 0.0, size.x, size.y, face);
        if marked {
            self.focus([0.0, 0.0, size.x, size.y], [0.0; 4]);
        }
    }

    /// A small triangle around (`x`, `y`) pointing up or down.
    fn arrow(&mut self, x: f32, y: f32, up: bool, c: Color) {
        let h = if up { -2.5 } else { 2.5 };
        let mut points = vec![Vec2::new(-5.0, -h), Vec2::new(5.0, -h), Vec2::new(0.0, h)];
        if up {
            points.reverse();
        }
        self.shape(x, y, Shape::Polygon(points), c);
    }

    fn option(&mut self) {
        // The button without a text of its own, then what is picked.
        let size = self.at.size;
        self.face();
        let picked = match self.int("selected", -1) {
            i if i >= 0 => {
                let row = usize::try_from(i).unwrap_or(usize::MAX);
                let text = orbe_ui::choice_text(self.tree, self.at.node, row);
                self.tree.said(self.at.node, text).to_string()
            }
            _ => self
                .tree
                .said(self.at.node, self.string("text"))
                .to_string(),
        };
        let fs = self.font_size();
        let ink = self.button_ink();
        let room = size.x - fs - FIELD_PADDING * 3.0;
        let (text, _) = self.fitting(&picked, room);
        self.text(FIELD_PADDING, &text, ink);
        let x = size.x - FIELD_PADDING - fs / 2.0;
        self.arrow(x, size.y / 2.0, self.on("popup_open"), ink);
    }

    /// The titles of a `MenuBar`, the one whose menu shows standing out.
    fn menu_bar(&mut self) {
        let size = self.at.size;
        let ink = self.button_ink();
        for title in orbe_ui::bar_titles(self.tree, self.at.node) {
            let open = matches!(
                self.tree.property(title.menu, "popup_open"),
                Some(Variant::Bool(true))
            );
            if open {
                self.rect(title.x, 0.0, title.width, size.y, FACE_PRESSED);
            }
            let text = self.tree.said(title.menu, &title.text).to_string();
            self.text(title.x + FIELD_PADDING * 1.5, &text, ink);
        }
    }

    /// A button showing the colour it holds, over a chequer while it lets through.
    fn swatch(&mut self) {
        self.face();
        let size = self.at.size;
        let color = orbe_ui::picker_color(self.tree, self.at.node);
        let at = [4.0, 4.0, size.x - 8.0, size.y - 8.0];
        if color.a < 1.0 {
            self.chequer(at);
        }
        let [x, y, w, h] = at;
        self.rect(x, y, w, h, color);
    }

    /// A `ColorPicker`.
    fn placed_picker(&mut self) {
        if let Some(picker) = orbe_ui::picker(self.tree, self.at.node, self.at.size) {
            self.picker(&picker);
        }
    }

    /// Light and dark squares, to show through what is not opaque.
    fn chequer(&mut self, [x, y, w, h]: [f32; 4]) {
        const SIDE: f32 = 6.0;
        self.rect(x, y, w, h, Color::new(0.8, 0.8, 0.8, 1.0));
        let dark = Color::new(0.5, 0.5, 0.5, 1.0);
        let cells = |long: f32| (long / SIDE).ceil().clamp(0.0, 512.0) as usize;
        for row in 0..cells(h) {
            for column in (row % 2..cells(w)).step_by(2) {
                let (dx, dy) = (column as f32 * SIDE, row as f32 * SIDE);
                self.rect(x + dx, y + dy, SIDE.min(w - dx), SIDE.min(h - dy), dark);
            }
        }
    }

    /// The panel of an open `ColorPickerButton`.
    fn picker(&mut self, p: &orbe_ui::Picker) {
        // Cells of the square and pieces of a strip.
        const CELLS: usize = 32;
        const PIECES: usize = 40;
        let (hue, saturation, value) = orbe_ui::picker_hsv(self.tree, self.at.node);
        let color = orbe_ui::picker_color(self.tree, self.at.node);
        self.framed(p.panel, EDGE, FACE);
        let [x, y, w, h] = p.square;
        let (cw, ch) = (w / CELLS as f32, h / CELLS as f32);
        for row in 0..CELLS {
            for column in 0..CELLS {
                let s = (column as f32 + 0.5) / CELLS as f32;
                let v = 1.0 - (row as f32 + 0.5) / CELLS as f32;
                let c = orbe_ui::from_hsv(hue, s, v, 1.0);
                self.rect(x + column as f32 * cw, y + row as f32 * ch, cw, ch, c);
            }
        }
        self.cross(x + saturation * w, y + (1.0 - value) * h);
        let [x, y, w, h] = p.hue;
        let step = h / PIECES as f32;
        for n in 0..PIECES {
            let c = orbe_ui::from_hsv((n as f32 + 0.5) / PIECES as f32, 1.0, 1.0, 1.0);
            self.rect(x, y + n as f32 * step, w, step, c);
        }
        self.level(x, y + hue * h, w);
        if let Some([x, y, w, h]) = p.alpha {
            self.chequer([x, y, w, h]);
            let step = h / PIECES as f32;
            for n in 0..PIECES {
                let a = 1.0 - (n as f32 + 0.5) / PIECES as f32;
                let c = Color::new(color.r, color.g, color.b, a);
                self.rect(x, y + n as f32 * step, w, step, c);
            }
            self.level(x, y + (1.0 - color.a) * h, w);
        }
    }

    /// Where the square's colour is: a small ring of white inside black.
    fn cross(&mut self, x: f32, y: f32) {
        let black = Color::new(0.0, 0.0, 0.0, 1.0);
        for (side, c) in [(5.0, black), (4.0, WHITE)] {
            self.rect(x - side, y - side, side * 2.0, 1.0, c);
            self.rect(x - side, y + side - 1.0, side * 2.0, 1.0, c);
            self.rect(x - side, y - side, 1.0, side * 2.0, c);
            self.rect(x + side - 1.0, y - side, 1.0, side * 2.0, c);
        }
    }

    /// Where a strip's value is.
    fn level(&mut self, x: f32, y: f32, w: f32) {
        self.rect(
            x - 2.0,
            y - 2.0,
            w + 4.0,
            4.0,
            Color::new(0.0, 0.0, 0.0, 1.0),
        );
        self.rect(x - 1.0, y - 1.0, w + 2.0, 2.0, WHITE);
    }

    /// The rows of an open drop-down and of its submenus.
    fn popup(&mut self) {
        for menu in orbe_ui::menus(self.tree, self.at.node, self.at.size) {
            self.menu(&menu);
        }
        if let Some(picker) = orbe_ui::picker(self.tree, self.at.node, self.at.size) {
            self.picker(&picker);
        }
    }

    /// The hint of the control, with letters of its own height.
    fn hint(&mut self, tip: &orbe_ui::Tip) {
        let h = self.at.node;
        let panel = orbe_ui::theme_style(self.tree, h, Some("TooltipPanel"), "panel");
        let ink = orbe_ui::theme_color(self.tree, h, Some("TooltipLabel"), "font_color");
        let frame = [tip.at.x, tip.at.y, tip.size.x, tip.size.y];
        match panel {
            Some(style) => self.styled(frame, &style),
            None => self.framed(frame, EDGE, FACE),
        }
        let scale = tip.letters / self.font_size();
        let world = moved(
            self.at.world,
            tip.at.x + tip.padding.x,
            tip.at.y + tip.padding.y,
        )
        .then(Transform2D::from_rotation_scale_origin(
            0.0,
            Vec2::new(scale, scale),
            Vec2::ZERO,
        ));
        let at = Place { world, ..*self.at };
        let mut text = Painter {
            layout: self.layout,
            tree: self.tree,
            textures: self.textures,
            at: &at,
            list: &mut *self.list,
            nodes: &mut *self.nodes,
        };
        let line = tip.line / scale;
        for (i, words) in tip.lines.iter().enumerate() {
            text.text_in(0.0, i as f32 * line, line, words, ink.unwrap_or(WHITE));
        }
    }

    fn menu(&mut self, menu: &orbe_ui::Menu) {
        // The drop-down says how all of them look.
        let h = self.at.node;
        let (at, s) = (menu.at, menu.scroll);
        let first_item = self.list.items.len();
        let height = orbe_ui::row_height(self.tree, h);
        let marked = match self.tree.property(menu.node, "popup_row") {
            Some(Variant::Int(i)) => usize::try_from(*i).ok(),
            _ => None,
        };
        let first = (s.offset.y / height).floor().max(0.0) as usize;
        let last = ((s.offset.y + s.view.y) / height).ceil().max(0.0) as usize;
        // The rows are themed under a name of their own, not the button's.
        let part = Some("PopupMenu");
        let ink = |name: &str| orbe_ui::theme_color(self.tree, h, part, name);
        let usual = ink("font_color").unwrap_or(WHITE);
        let off = ink("font_disabled_color").unwrap_or(HINT);
        let hovered = ink("font_hover_color").unwrap_or(usual);
        let line = ink("font_separator_color").unwrap_or(EDGE);
        for row in first..last.min(orbe_ui::row_count(self.tree, menu.node)) {
            let y = at.y + row as f32 * height - s.offset.y;
            let label = self
                .tree
                .said(menu.node, orbe_ui::choice_text(self.tree, menu.node, row));
            if label.is_empty() && orbe_ui::choice_divides(self.tree, menu.node, row) {
                let width = s.view.x - FIELD_PADDING * 2.0;
                let y = (y + height / 2.0).floor();
                self.rect(at.x + FIELD_PADDING, y, width, 1.0, line);
                continue;
            }
            let on = orbe_ui::choice_enabled(self.tree, menu.node, row);
            let picked = marked == Some(row) && on;
            if picked {
                let style = orbe_ui::theme_style(self.tree, h, part, "hover");
                self.boxed(style, [at.x, y, s.view.x, height], FACE_PRESSED);
            }
            let ink = match (on, picked) {
                (false, _) => off,
                (_, true) => hovered,
                _ => usual,
            };
            let room = s.view.x - FIELD_PADDING * 2.0 - menu.before - menu.after;
            let (text, _) = self.fitting(label, room);
            let x = at.x + FIELD_PADDING;
            self.text_in(x + menu.before, y, height, &text, ink);
            let side = self.font_size();
            if let Some((mark, true)) = orbe_ui::choice_mark(self.tree, menu.node, row) {
                self.mark(x, y + (height - side) / 2.0, side, mark, ink);
            }
            if orbe_ui::submenu(self.tree, menu.node, row).is_some() {
                let points = [(-2.5, -5.0), (2.5, 0.0), (-2.5, 5.0)];
                let points = points.map(|(x, y)| Vec2::new(x, y)).to_vec();
                let x = at.x + s.view.x - FIELD_PADDING - 2.5;
                self.shape(x, y + height / 2.0, Shape::Polygon(points), ink);
            }
        }
        let origin = moved(self.at.world, at.x, at.y);
        let clip = Clip::new(origin, s.view, None);
        let rows = self.list.items.split_off(first_item);
        self.nodes.truncate(first_item);
        let frame = [at.x - 1.0, at.y - 1.0, menu.width() + 2.0, s.view.y + 2.0];
        match orbe_ui::theme_style(self.tree, h, part, "panel") {
            Some(style) => self.styled(frame, &style),
            None => self.framed(frame, EDGE, FACE),
        }
        for item in rows.into_iter().flat_map(|i| clip.apply(i)) {
            self.list.items.push(item);
            self.nodes.push(h);
        }
        if s.bars.1 {
            let (start, length) = s.thumb(true);
            let x = at.x + s.view.x + 2.0;
            self.rect(x, at.y, BAR - 4.0, s.view.y, TRACK);
            self.rect(x, at.y + start, BAR - 4.0, length, HINT);
        }
    }

    /// A tick or a dot in a square of `side`.
    fn mark(&mut self, x: f32, y: f32, side: f32, mark: orbe_ui::Mark, c: Color) {
        let p = |x: f32, y: f32| Vec2::new(x * side, y * side);
        match mark {
            orbe_ui::Mark::Tick => {
                // Its two strokes.
                let short = vec![p(0.2, 0.52), p(0.3, 0.42), p(0.49, 0.61), p(0.42, 0.75)];
                let long = vec![p(0.42, 0.75), p(0.35, 0.61), p(0.7, 0.24), p(0.81, 0.34)];
                self.shape(x, y, Shape::Polygon(short), c);
                self.shape(x, y, Shape::Polygon(long), c);
            }
            orbe_ui::Mark::Dot => {
                let around = (0..16).map(|i| {
                    let (sin, cos) = (i as f32 * std::f32::consts::TAU / 16.0).sin_cos();
                    p(0.5 + cos * 0.2, 0.5 + sin * 0.2)
                });
                self.shape(x, y, Shape::Polygon(around.collect()), c);
            }
        }
    }

    fn check(&mut self, switch: bool) {
        let on = self.on("button_pressed");
        let side = self.font_size();
        let y = (self.at.size.y - side) / 2.0;
        let accent = color(self.tree, self.at.node, "color").unwrap_or(FILL);
        let marked = self.marks_focus();
        let edge = if self.on("focused") && !marked {
            WHITE
        } else if on {
            accent
        } else {
            EDGE
        };
        let face = if on { accent } else { FACE };
        let width = if switch { side * 2.0 } else { side };
        let ink = self.ink("check_color", WHITE);
        let whole = [0.0, y, width, side];
        match self.style(if on { "checked" } else { "unchecked" }) {
            Some(style) => {
                self.styled(whole, &style);
                if self.on("focused") {
                    self.focus(whole, style.radii);
                }
            }
            None => {
                self.framed(whole, edge, face);
                if marked {
                    self.focus(whole, [0.0; 4]);
                }
            }
        }
        if switch {
            let knob = side - 6.0;
            let x = if on { width - knob - 3.0 } else { 3.0 };
            // As round as the box it moves in.
            let radii = self.style("unchecked").map_or([0.0; 4], |s| s.radii);
            let round = Style {
                face: Some(ink),
                ..Style::outline(ink, 0.0, radii)
            };
            self.styled([x, y + 3.0, knob, knob], &round);
        } else if on {
            self.mark(0.0, y, side, orbe_ui::Mark::Tick, ink);
        }
        let text = self
            .tree
            .said(self.at.node, self.string("text"))
            .to_string();
        self.text(width + CHECK_GAP, &text, self.button_ink());
    }

    /// An `HScrollBar` or `VScrollBar` of its own.
    fn scroll_bar(&mut self, vertical: bool) {
        let size = self.at.size;
        let length = if vertical { size.y } else { size.x };
        let (start, long) = orbe_ui::bar_thumb(self.tree, self.at.node, length);
        let thumb = if self.on("focused") {
            color(self.tree, self.at.node, "color").unwrap_or(FILL)
        } else {
            HINT
        };
        self.boxed(self.style("scroll"), [0.0, 0.0, size.x, size.y], TRACK);
        let at = if vertical {
            [2.0, start, size.x - 4.0, long]
        } else {
            [start, 2.0, long, size.y - 4.0]
        };
        self.boxed(self.style("grabber"), at, thumb);
    }

    fn slider(&mut self, vertical: bool) {
        let size = self.at.size;
        let fill = color(self.tree, self.at.node, "color").unwrap_or(FILL);
        let fraction = Range::read(self.tree, self.at.node).fraction();
        let g = orbe_ui::grabber(size, vertical, fraction);
        let half = GRABBER / 2.0;
        let track = orbe_ui::theme_style(self.tree, self.at.node, None, "slider");
        let done = self.style("grabber_area");
        if vertical {
            let x = (size.x - TRACK_WIDTH) / 2.0;
            let middle = g.y + half;
            self.boxed(track, [x, 0.0, TRACK_WIDTH, size.y], TRACK);
            self.boxed(done, [x, middle, TRACK_WIDTH, size.y - middle], fill);
        } else {
            let y = (size.y - TRACK_WIDTH) / 2.0;
            self.boxed(track, [0.0, y, size.x, TRACK_WIDTH], TRACK);
            self.boxed(done, [0.0, y, g.x + half, TRACK_WIDTH], fill);
        }
        self.ticks(vertical);
        let edge = if self.on("focused") { fill } else { EDGE };
        let knob = if self.off("editable") { HINT } else { WHITE };
        if let Some(style) = self.style("grabber") {
            self.styled([g.x, g.y, GRABBER, GRABBER], &style);
            return;
        }
        self.rect(g.x, g.y, GRABBER, GRABBER, edge);
        self.rect(g.x + 2.0, g.y + 2.0, GRABBER - 4.0, GRABBER - 4.0, knob);
    }

    /// The marks of a slider with a `tick_count`, spread over the way the grabber travels; the two
    /// at the ends only with `ticks_on_borders`.
    fn ticks(&mut self, vertical: bool) {
        let count = match self.tree.property(self.at.node, "tick_count") {
            Some(Variant::Int(n)) => (*n).clamp(0, MAX_TICKS),
            _ => return,
        };
        if count < 2 {
            return;
        }
        let size = self.at.size;
        let borders = self.on("ticks_on_borders");
        for i in 0..count {
            if !borders && (i == 0 || i == count - 1) {
                continue;
            }
            let g = orbe_ui::grabber(size, vertical, i as f32 / (count - 1) as f32);
            if vertical {
                let y = (g.y + GRABBER / 2.0 - 0.5).round();
                let x = (size.x - TRACK_WIDTH) / 2.0 + TRACK_WIDTH + 2.0;
                self.rect(x, y, TICK, 1.0, HINT);
            } else {
                let x = (g.x + GRABBER / 2.0 - 0.5).round();
                let y = (size.y - TRACK_WIDTH) / 2.0 + TRACK_WIDTH + 2.0;
                self.rect(x, y, 1.0, TICK, HINT);
            }
        }
    }

    fn progress(&mut self) {
        let size = self.at.size;
        let fill = color(self.tree, self.at.node, "color").unwrap_or(FILL);
        let fraction = Range::read(self.tree, self.at.node).fraction();
        let back = orbe_ui::theme_style(self.tree, self.at.node, None, "background");
        self.boxed(back, [0.0, 0.0, size.x, size.y], FACE);
        if self.on("indeterminate") {
            self.busy(fill);
            return;
        }
        let (w, h) = (size.x * fraction, size.y * fraction);
        let done = match self.tree.property(self.at.node, "fill_mode") {
            Some(Variant::Int(1)) => [size.x - w, 0.0, w, size.y],
            Some(Variant::Int(2)) => [0.0, 0.0, size.x, h],
            Some(Variant::Int(3)) => [0.0, size.y - h, size.x, h],
            _ => [0.0, 0.0, w, size.y],
        };
        self.boxed(self.style("fill"), done, fill);
        if !self.off("show_percentage") {
            let text = format!("{}%", (fraction * 100.0).floor() as i64);
            self.centred(&text, self.ink("font_color", WHITE));
        }
    }

    /// A bar that cannot say how much is left: a piece that goes from one end to the other.
    fn busy(&mut self, fill: Color) {
        let size = self.at.size;
        let mode = self.int("fill_mode", 0);
        let part = match self.tree.property(self.at.node, "busy_at") {
            Some(Variant::Float(f)) if f.is_finite() => (*f as f32).clamp(0.0, 1.0),
            _ => 0.5,
        };
        let part = if matches!(mode, 1 | 3) {
            1.0 - part
        } else {
            part
        };
        // It comes in from before the start and leaves past the end.
        let long = 0.35;
        let start = part * (1.0 + long) - long;
        let (from, to) = (start.max(0.0), (start + long).min(1.0));
        if to <= from {
            return;
        }
        let piece = if matches!(mode, 2 | 3) {
            [0.0, size.y * from, size.x, size.y * (to - from)]
        } else {
            [size.x * from, 0.0, size.x * (to - from), size.y]
        };
        self.boxed(self.style("fill"), piece, fill);
    }

    /// A `TextureProgressBar`: the under picture, as much of the progress one as the value
    /// says, and the over one. The pictures are drawn at their own size, or stretched over the
    /// control with `nine_patch_stretch`.
    fn picture_progress(&mut self) {
        let fraction = Range::read(self.tree, self.at.node).fraction();
        let mode = self.int("fill_mode", 0);
        let stretch = self.on("nine_patch_stretch");
        let size = self.at.size;
        let offset = match self.tree.property(self.at.node, "texture_progress_offset") {
            Some(Variant::Vec2(v)) => *v,
            _ => Vec2::ZERO,
        };
        let number = |key: &str, default: f64| match self.tree.property(self.at.node, key) {
            Some(Variant::Float(f)) => *f as f32,
            Some(Variant::Int(i)) => *i as f32,
            _ => default as f32,
        };
        let sweep = (
            number("radial_initial_angle", 0.0),
            number("radial_fill_degrees", 360.0),
        );
        let shift = match self.tree.property(self.at.node, "radial_center_offset") {
            Some(Variant::Vec2(v)) => *v,
            _ => Vec2::ZERO,
        };
        for (key, tint) in [
            ("texture_under", "tint_under"),
            ("texture_progress", "tint_progress"),
            ("texture_over", "tint_over"),
        ] {
            let Some(texture) = self.image(key) else {
                continue;
            };
            let natural = Vec2::new(texture.width() as f32, texture.height() as f32);
            let area = if stretch { size } else { natural };
            let at = if key == "texture_progress" {
                offset
            } else {
                Vec2::ZERO
            };
            let whole = Piece {
                to: [at.x, at.y, area.x, area.y],
                uv: FULL_UV,
            };
            let pieces = if key == "texture_progress" {
                let centre =
                    Vec2::new(at.x + area.x / 2.0 + shift.x, at.y + area.y / 2.0 + shift.y);
                filled(whole, natural, mode, fraction, centre, sweep)
            } else {
                vec![whole]
            };
            let tint = color(self.tree, self.at.node, tint).unwrap_or(WHITE);
            self.tinted(&texture, pieces, tint);
        }
    }

    /// The start of `text` that fits in `width`, and its width.
    fn fitting(&self, text: &str, width: f32) -> (String, f32) {
        let (advances, _) = self.advances(text);
        let shown = orbe_ui::shown(&advances, 0, 0, width);
        let used = advances.get(shown.clone()).unwrap_or(&[]).iter().sum();
        (text.chars().take(shown.end).collect(), used)
    }

    /// The bars of a scrolled view.
    fn bars(&mut self, s: &Scroll) {
        let thin = BAR - 4.0;
        // Those of every control look the same.
        let (tree, h) = (self.tree, self.at.node);
        let style = |name| orbe_ui::theme_style(tree, h, Some("ScrollBar"), name);
        let (track, grabber) = (style("scroll"), style("grabber"));
        if s.bars.1 {
            let (start, length) = s.thumb(true);
            let x = s.view.x + 2.0;
            self.boxed(track, [x, 0.0, thin, s.view.y], TRACK);
            self.boxed(grabber, [x, start, thin, length], HINT);
        }
        if s.bars.0 {
            let (start, length) = s.thumb(false);
            let y = s.view.y + 2.0;
            self.boxed(track, [0.0, y, s.view.x, thin], TRACK);
            self.boxed(grabber, [start, y, length, thin], HINT);
        }
    }

    fn scrolled(&mut self) {
        if let Some(s) = orbe_ui::scroll(self.tree, self.layout, self.at.node, &|t, h, s| {
            advances(t, self.textures, h, s).0
        }) {
            self.bars(&s);
        }
    }

    fn tabs(&mut self) {
        let (h, size) = (self.at.node, self.at.size);
        let height = orbe_ui::tab_height(self.tree, h);
        let (strip, page) = orbe_ui::tab_tops(self.tree, h, size);
        let panel = orbe_ui::theme_style(self.tree, h, None, "panel");
        // A bar is only its row of tabs.
        if self.tree.node(h).map(Node::kind) == Some("TabContainer") {
            self.boxed(panel, [0.0, page, size.x, size.y - height], FACE);
        }
        if height <= 0.0 {
            return;
        }
        let accent = color(self.tree, h, "color").unwrap_or(FILL);
        let current = orbe_ui::current_tab(self.tree, h);
        for (i, tab) in orbe_ui::tabs(self.tree, h, size.x).iter().enumerate() {
            let on = i == current;
            let name = if on { "tab_selected" } else { "tab_unselected" };
            if let Some(style) = orbe_ui::theme_style(self.tree, h, None, name) {
                let all = [tab.left, strip, tab.width, height];
                self.styled(all, &style);
                if on && self.on("focused") {
                    self.focus(all, style.radii);
                }
            } else if on {
                self.rect(tab.left, strip, tab.width, height, FACE);
                let c = if self.on("focused") { WHITE } else { accent };
                // The mark is on the side away from the page.
                let y = if strip > 0.0 {
                    strip + height - 2.0
                } else {
                    0.0
                };
                self.rect(tab.left, y, tab.width, 2.0, c);
            }
            let pad = TAB_PADDING.min(tab.width / 4.0);
            let (title, used) = self.fitting(
                self.tree.said(self.at.node, &tab.title),
                tab.width - pad * 2.0,
            );
            let x = tab.left + (tab.width - used) / 2.0;
            let ink = if on {
                self.ink("font_selected_color", WHITE)
            } else {
                self.ink("font_unselected_color", HINT)
            };
            self.text_in(x, strip, height, &title, ink);
        }
    }

    /// A title bar with its arrow, and the panel of what it holds below or above it.
    fn foldable(&mut self) {
        let (h, size) = (self.at.node, self.at.size);
        let height = orbe_ui::fold_height(self.tree, h);
        let (title_top, page) = orbe_ui::fold_tops(self.tree, h, size);
        let folded = orbe_ui::is_folded(self.tree, h);
        if !folded {
            let panel = orbe_ui::theme_style(self.tree, h, None, "panel");
            self.boxed(panel, [0.0, page, size.x, size.y - height], FACE);
        }
        let name = if folded {
            "title_collapsed_panel"
        } else {
            "title_panel"
        };
        let bar = orbe_ui::theme_style(self.tree, h, None, name);
        let all = [0.0, title_top, size.x, height];
        self.boxed(bar, all, FACE_PRESSED);
        if self.on("focused") {
            self.focus(all, [0.0; 4]);
        }
        let middle = title_top + height / 2.0;
        self.fold_mark(FIELD_PADDING + 6.0, middle, folded);
        let room = size.x - orbe_ui::FOLD_MARK - FIELD_PADDING * 2.0;
        let (title, used) =
            self.fitting(self.tree.said(h, orbe_ui::fold_title(self.tree, h)), room);
        let left = FIELD_PADDING + orbe_ui::FOLD_MARK;
        let x = match self.tree.property(h, "title_alignment") {
            Some(Variant::Int(1)) => left + (room - used) / 2.0,
            Some(Variant::Int(2)) => left + room - used,
            _ => left,
        };
        let ink = self.ink("font_color", WHITE);
        self.text_in(x, title_top, height, &title, ink);
    }

    fn rows(&mut self) {
        let (h, size) = (self.at.node, self.at.size);
        let first_item = self.list.items.len();
        let s = orbe_ui::list_scroll(self.tree, h, size);
        let height = orbe_ui::row_height(self.tree, h);
        let first = (s.offset.y / height).floor().max(0.0) as usize;
        let last = ((s.offset.y + s.view.y) / height).ceil().max(0.0) as usize;
        let shown = orbe_ui::rows_shown(self.tree, h);
        let usual = self.ink("font_color", WHITE);
        let picked = self.ink("font_selected_color", usual);
        let mark = orbe_ui::theme_style(self.tree, h, None, "selected");
        for (place, row) in shown.into_iter().enumerate().take(last).skip(first) {
            let y = place as f32 * height - s.offset.y;
            let chosen = orbe_ui::row_is_picked(self.tree, h, row);
            if chosen {
                self.boxed(mark, [1.0, y, s.view.x - 2.0, height], FACE_PRESSED);
            }
            let mut left = orbe_ui::row_indent(self.tree, h, row);
            if orbe_ui::row_folds(self.tree, h, row) {
                let folded = orbe_ui::row_is_folded(self.tree, h, row);
                self.fold_mark(left - orbe_ui::INDENT / 2.0 - 2.0, y + height / 2.0, folded);
            }
            left += self.row_icon(row, left, y, height);
            let room = s.view.x - left - FIELD_PADDING;
            let (text, _) = self.fitting(orbe_ui::row_text(self.tree, h, row), room);
            let ink = if chosen { picked } else { usual };
            self.text_in(left, y, height, &text, ink);
        }
        self.seen_through(first_item, &s, "panel", FACE);
    }

    /// Frames the control in `face` under the items drawn since `first_item`, cut to the view: the
    /// first and the last row may be half in it.
    fn seen_through(&mut self, first_item: usize, s: &Scroll, name: &str, face: Color) {
        let (h, size) = (self.at.node, self.at.size);
        let clip = Clip::new(self.at.world, s.view, None);
        let rows = self.list.items.split_off(first_item);
        self.nodes.truncate(first_item);
        self.whole(name, size, face);
        for item in rows.into_iter().flat_map(|i| clip.apply(i)) {
            self.list.items.push(item);
            self.nodes.push(h);
        }
        self.bars(s);
    }

    /// The mark beside a row that has others inside: pointing right when it is folded, or down.
    fn fold_mark(&mut self, x: f32, y: f32, folded: bool) {
        if folded {
            let points = vec![
                Vec2::new(-2.5, -5.0),
                Vec2::new(2.5, 0.0),
                Vec2::new(-2.5, 5.0),
            ];
            self.shape(x, y, Shape::Polygon(points), HINT);
        } else {
            self.arrow(x, y, false, HINT);
        }
    }

    /// Text of several lines and its caret.
    fn area(&mut self) {
        let (h, size, tree) = (self.at.node, self.at.size, self.tree);
        let first_item = self.list.items.len();
        let textures = self.textures;
        let measure = |t: &SceneTree, h: Handle<Node>, s: &str| advances(t, textures, h, s).0;
        let s = orbe_ui::area_scroll(tree, h, size, &measure);
        let height = orbe_ui::line_height(tree, h);
        let (line, column) = orbe_ui::text_caret(tree, h);
        let lines = orbe_ui::text_lines(tree, h);
        let rows = orbe_ui::area_rows(tree, h, size, &measure);
        // The part of its line a row shows.
        let part = |r: &orbe_ui::Row| -> String {
            let text = lines.get(r.line).copied().unwrap_or("");
            text.chars().skip(r.start).take(r.len).collect()
        };
        let current = orbe_ui::area_row_of(&rows, line, column);
        let before: f32 = rows.get(current).map_or(0.0, |r| {
            let (advances, _) = self.advances(&part(r));
            advances.iter().take(column - r.start).sum()
        });
        let gutter = orbe_ui::gutter(tree, h);
        let left = gutter + FIELD_PADDING - orbe_ui::area_shift(tree, h, before, s.view.x);
        let top = orbe_ui::AREA_TOP - s.offset.y;
        if lines.iter().all(|l| l.is_empty()) && lines.len() == 1 {
            let hint = self.words("placeholder_text");
            for (i, hint) in hint.split('\n').enumerate() {
                let y = top + i as f32 * height;
                if y > size.y {
                    break;
                }
                let ink = self.ink("font_placeholder_color", HINT);
                self.text_in(gutter + FIELD_PADDING, y, height, hint, ink);
            }
        }
        let first = (-top / height).floor().max(0.0) as usize;
        let last = ((s.view.y - top) / height).ceil().max(0.0) as usize;
        let ink = self.ink("font_color", WHITE);
        let [from, to] = orbe_ui::area_selection(tree, h);
        let picked = self.ink("selection_color", PICKED);
        for (i, row) in rows.iter().enumerate().take(last).skip(first) {
            let text = part(row);
            let y = top + i as f32 * height;
            // The characters of the row that are selected.
            let ends = rows.get(i + 1).is_none_or(|next| next.line != row.line);
            let selected = self.on("focused")
                && from != to
                && from < (row.line, row.start + row.len + usize::from(ends))
                && to > (row.line, row.start);
            if selected {
                let (advances, _) = self.advances(&text);
                let up_to = |column: usize| advances.iter().take(column).sum::<f32>();
                let start = if from.0 == row.line {
                    up_to(from.1.saturating_sub(row.start))
                } else {
                    0.0
                };
                let end = if to.0 == row.line && to.1 <= row.start + row.len {
                    up_to(to.1.saturating_sub(row.start))
                } else if ends {
                    // The break at the end of a line is selected too.
                    up_to(usize::MAX) + self.font_size() / 4.0
                } else {
                    up_to(usize::MAX)
                };
                self.rect(left + start, y, end - start, height, picked);
            }
            self.text_in(left, y, height, &text, ink);
        }
        if self.on("focused") && !self.off("editable") {
            let x = left + before - CARET_WIDTH / 2.0;
            let y = top + current as f32 * height;
            self.rect(x, y, CARET_WIDTH, height, self.ink("caret_color", WHITE));
        }
        let face = color(tree, h, "color").unwrap_or(FACE);
        if gutter > 0.0 {
            // The numbers stand over what has been moved to the left of the text.
            self.rect(0.0, 0.0, gutter, s.view.y, face);
            let digits = orbe_ui::gutter_digits(tree, h);
            let zeros = matches!(
                tree.property(h, "gutters_zero_pad_line_numbers"),
                Some(Variant::Bool(true))
            );
            for (i, row) in rows.iter().enumerate().take(last).skip(first) {
                // A line broken over several rows is numbered once.
                if row.start != 0 {
                    continue;
                }
                let n = row.line + 1;
                let number = if zeros {
                    format!("{n:0digits$}")
                } else {
                    format!("{n:>digits$}")
                };
                let (advances, _) = self.advances(&number);
                let wide: f32 = advances.iter().sum();
                let x = (gutter - wide - FIELD_PADDING / 2.0).max(0.0);
                let ink = self.ink("line_number_color", HINT);
                self.text_in(x, top + i as f32 * height, height, &number, ink);
            }
        }
        self.seen_through(first_item, &s, "normal", face);
    }

    fn int(&self, key: &str, default: i64) -> i64 {
        match self.tree.property(self.at.node, key) {
            Some(Variant::Int(i)) => *i,
            _ => default,
        }
    }

    fn image(&self, key: &str) -> Option<Arc<Texture>> {
        self.textures.get(self.string(key))
    }

    fn pieces(&mut self, texture: &Arc<Texture>, pieces: Vec<Piece>) {
        let filter = match self.tree.property(self.at.node, "texture_filter") {
            Some(Variant::Str(s)) if s == "linear" => Filter::Linear,
            _ => Filter::Nearest,
        };
        let tint = color(self.tree, self.at.node, "color").unwrap_or(WHITE);
        self.tinted_with(texture, pieces, filter, tint);
    }

    /// As [`Painter::pieces`], multiplied by `tint`.
    fn tinted(&mut self, texture: &Arc<Texture>, pieces: Vec<Piece>, tint: Color) {
        let filter = match self.tree.property(self.at.node, "texture_filter") {
            Some(Variant::Str(s)) if s == "linear" => Filter::Linear,
            _ => Filter::Nearest,
        };
        self.tinted_with(texture, pieces, filter, tint);
    }

    fn tinted_with(
        &mut self,
        texture: &Arc<Texture>,
        pieces: Vec<Piece>,
        filter: Filter,
        tint: Color,
    ) {
        for p in pieces {
            let [x, y, w, h] = p.to;
            let shape = Shape::Sprite {
                size: Vec2::new(w, h),
                texture: Arc::clone(texture),
                filter,
                uv: p.uv,
            };
            self.shape(x, y, shape, tint);
        }
    }

    /// Draws the icon of a row (`item_<number>/icon`), as tall as the row allows, and returns the
    /// room it takes.
    fn row_icon(&mut self, row: usize, x: f32, y: f32, height: f32) -> f32 {
        let Some(texture) = self.image(&format!("item_{row}/icon")) else {
            return 0.0;
        };
        let box_side = (height - 4.0).max(0.0);
        let natural = Vec2::new(texture.width() as f32, texture.height() as f32);
        let mut pieces = stretched(natural, Vec2::new(box_side, box_side), 5);
        for p in &mut pieces {
            p.to[0] += x;
            p.to[1] += y + 2.0;
        }
        self.pieces(&texture, pieces);
        box_side + 4.0
    }

    /// The image named by `key`, spread as `stretch_mode` says.
    fn image_in(&mut self, key: &str, default_mode: i64) {
        let Some(texture) = self.image(key) else {
            return;
        };
        let natural = Vec2::new(texture.width() as f32, texture.height() as f32);
        let mode = self.int("stretch_mode", default_mode);
        let mut pieces = stretched(natural, self.at.size, mode);
        flipped(
            &mut pieces,
            self.at.size,
            self.on("flip_h"),
            self.on("flip_v"),
        );
        self.pieces(&texture, pieces);
    }

    fn image_button(&mut self) {
        let has = |key: &str| self.image(key).is_some();
        let key = if self.on("disabled") && has("texture_disabled") {
            "texture_disabled"
        } else if self.on("button_pressed") && has("texture_pressed") {
            "texture_pressed"
        } else if self.on("hovered") && !self.on("disabled") && has("texture_hover") {
            "texture_hover"
        } else {
            "texture_normal"
        };
        self.image_in(key, 2);
        if self.on("focused") {
            self.image_in("texture_focused", 2);
        }
    }

    fn nine_patch(&mut self) {
        let Some(texture) = self.image("texture") else {
            return;
        };
        let full = Vec2::new(texture.width() as f32, texture.height() as f32);
        // `region_rect` cuts the picture out of a larger one; empty means all of it.
        let [x, y, w, h] = self
            .tree
            .property(self.at.node, "region_rect")
            .and_then(Variant::as_rect)
            .filter(|r| r[2] > 0.0 && r[3] > 0.0)
            .unwrap_or([0.0, 0.0, full.x, full.y]);
        let margins = ["left", "top", "right", "bottom"]
            .map(|side| self.int(&format!("patch_margin_{side}"), 0) as f32);
        let modes = ["horizontal", "vertical"].map(|a| self.int(&format!("axis_stretch_{a}"), 0));
        let centre = !self.off("draw_center");
        let mut pieces = nine(Vec2::new(w, h), self.at.size, margins, centre, modes);
        for p in &mut pieces {
            let [u0, v0, u1, v1] = p.uv;
            p.uv = [
                (x + u0 * w) / full.x,
                (y + v0 * h) / full.y,
                (x + u1 * w) / full.x,
                (y + v1 * h) / full.y,
            ];
        }
        self.pieces(&texture, pieces);
    }

    fn separator(&mut self, vertical: bool) {
        let size = self.at.size;
        let c = color(self.tree, self.at.node, "color").unwrap_or(TRACK);
        if vertical {
            self.rect(((size.x - 1.0) / 2.0).floor(), 0.0, 1.0, size.y, c);
        } else {
            self.rect(0.0, ((size.y - 1.0) / 2.0).floor(), size.x, 1.0, c);
        }
    }

    /// The grip of a split: a short bar in the middle of its gap.
    fn grip(&mut self) {
        let Some(s) = self.layout.split(self.at.node) else {
            return;
        };
        if self.int("dragger_visibility", 0) != 0 || s.gap <= 0.0 {
            return;
        }
        let size = self.at.size;
        let c = if self.on("grip_hovered") { HINT } else { EDGE };
        let thick = s.gap.min(4.0);
        let middle = s.at + (s.gap - thick) / 2.0;
        let across = if s.vertical { size.x } else { size.y };
        let long = across.min(32.0);
        let start = (across - long) / 2.0;
        if s.vertical {
            self.rect(start, middle, long, thick, c);
        } else {
            self.rect(middle, start, thick, long, c);
        }
    }

    /// A number: a field, and two arrows beside it.
    fn spin(&mut self) {
        let size = self.at.size;
        let focused = self.on("focused");
        // While it is edited, what is typed; otherwise the value with its units.
        let shown = if focused {
            self.string("text").to_string()
        } else {
            let value = Range::read(self.tree, self.at.node).text();
            format!("{}{value}{}", self.string("prefix"), self.string("suffix"))
        };
        let room = Vec2::new((size.x - ARROWS).max(0.0), size.y);
        let face = color(self.tree, self.at.node, "color").unwrap_or(FACE);
        let x = size.x - ARROWS;
        // With a theme it is one box, arrows and all.
        if self.style("normal").is_some() {
            self.whole("normal", size, face);
        } else {
            self.whole("normal", room, face);
            let edge = if focused { FILL } else { EDGE };
            self.framed([x - 1.0, 0.0, ARROWS + 1.0, size.y], edge, BUTTON);
        }
        self.typed_in(room, &shown);
        let ink = if self.off("editable") {
            self.ink("font_placeholder_color", HINT)
        } else {
            self.ink("font_color", WHITE)
        };
        self.arrow(x + ARROWS / 2.0, size.y * 0.28, true, ink);
        self.arrow(x + ARROWS / 2.0, size.y * 0.72, false, ink);
    }

    fn field(&mut self) {
        let text = self.string("text").to_string();
        let face = color(self.tree, self.at.node, "color").unwrap_or(FACE);
        self.whole("normal", self.at.size, face);
        let size = self.at.size;
        let cross = orbe_ui::clear_width(self.tree, self.at.node, size);
        self.typed_in(Vec2::new(size.x - cross, size.y), &text);
        if cross > 0.0 {
            let ink = self.ink("clear_button_color", HINT);
            let y = (size.y - cross) / 2.0;
            self.x_mark(size.x - cross - FIELD_PADDING / 2.0, y, cross, ink);
        }
    }

    /// Two strokes that cross in a square of `side`.
    fn x_mark(&mut self, x: f32, y: f32, side: f32, c: Color) {
        let p = |x: f32, y: f32| Vec2::new(x * side, y * side);
        let (low, high, wide) = (0.28, 0.72, 0.045);
        // Whole from corner to corner, and the other way in two halves, so they never overlap.
        let whole = [
            p(low - wide, low + wide),
            p(low + wide, low - wide),
            p(high + wide, high - wide),
            p(high - wide, high + wide),
        ];
        let first = [
            p(high - wide, low - wide),
            p(high + wide, low + wide),
            p(0.5 + wide * 2.0, 0.5),
            p(0.5, 0.5 - wide * 2.0),
        ];
        let second = [
            p(0.5 - wide * 2.0, 0.5),
            p(0.5, 0.5 + wide * 2.0),
            p(low + wide, high + wide),
            p(low - wide, high - wide),
        ];
        for stroke in [whole, first, second] {
            self.shape(x, y, Shape::Polygon(stroke.to_vec()), c);
        }
    }

    /// What a text field holds, with its caret and what is marked in it.
    fn typed_in(&mut self, size: Vec2, text: &str) {
        let focused = self.on("focused");
        let mut text: Vec<char> = text.chars().collect();
        let hint = text.is_empty();
        if hint {
            text = self.words("placeholder_text").chars().collect();
        } else if self.on("secret") {
            // The built-in letters have no bullet.
            let real = self.advances("*").1;
            let own = self.string("secret_character").chars().next();
            let mark = own.unwrap_or(if real { '•' } else { '*' });
            text.fill(mark);
        }
        let whole: String = text.iter().collect();
        let (advances, _) = self.advances(&whole);
        let (caret, picked) = if hint {
            (0, 0..0)
        } else {
            orbe_ui::field_caret(self.tree, self.at.node, advances.len())
        };
        let room = (size.x - FIELD_PADDING * 2.0).max(0.0);
        let first = orbe_ui::field_first(self.tree, self.at.node);
        let shown = orbe_ui::shown(&advances, first, caret, room);
        let up_to = |i: usize| -> f32 {
            let part = shown.start..i.clamp(shown.start, shown.end);
            advances.get(part).unwrap_or(&[]).iter().sum()
        };
        let before = up_to(caret);
        let (from, to) = (up_to(picked.start), up_to(picked.end));
        if focused && to > from {
            let h = self.font_size() * 1.25;
            let y = (size.y - h) / 2.0;
            let c = self.ink("selection_color", PICKED);
            self.rect(FIELD_PADDING + from, y, to - from, h, c);
        }
        let part: String = text.get(shown).unwrap_or(&[]).iter().collect();
        let ink = if hint {
            self.ink("font_placeholder_color", HINT)
        } else {
            self.ink("font_color", WHITE)
        };
        self.text(FIELD_PADDING, &part, ink);
        if focused && !self.off("editable") {
            let h = self.font_size() * 1.25;
            let y = (size.y - h) / 2.0;
            let x = FIELD_PADDING + before - CARET_WIDTH / 2.0;
            self.rect(x, y, CARET_WIDTH, h, self.ink("caret_color", WHITE));
        }
    }
}

/// Paints the hint of a control, which covers everything else.
pub(crate) fn draw_hint(
    tree: &SceneTree,
    layout: &Layout,
    textures: &Textures,
    (at, tip): (&Place, &orbe_ui::Tip),
    list: &mut DrawList,
    nodes: &mut Vec<Handle<Node>>,
) {
    // Where it goes is said in the scene, not in the control.
    let at = &Place {
        world: Transform2D::IDENTITY,
        ..*at
    };
    Painter {
        layout,
        tree,
        textures,
        at,
        list,
        nodes,
    }
    .hint(tip);
}

/// Paints the rows of an open drop-down, which cover everything else.
pub(crate) fn draw_popup(
    tree: &SceneTree,
    layout: &Layout,
    textures: &Textures,
    at: &Place,
    list: &mut DrawList,
    nodes: &mut Vec<Handle<Node>>,
) {
    Painter {
        layout,
        tree,
        textures,
        at,
        list,
        nodes,
    }
    .popup();
}

/// Paints one control.
pub(crate) fn draw(
    tree: &SceneTree,
    layout: &Layout,
    textures: &Textures,
    kind: &str,
    at: &Place,
    list: &mut DrawList,
    nodes: &mut Vec<Handle<Node>>,
) {
    let mut p = Painter {
        layout,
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
        "TextureProgressBar" => p.picture_progress(),
        "RichTextLabel" => p.rich(),
        "HScrollBar" => p.scroll_bar(false),
        "AcceptDialog" => p.dialog("AcceptDialog"),
        "ConfirmationDialog" => p.dialog("ConfirmationDialog"),
        "VScrollBar" => p.scroll_bar(true),
        "LineEdit" => p.field(),
        "ScrollContainer" => p.scrolled(),
        "TabContainer" | "TabBar" => p.tabs(),
        "LinkButton" => p.link(),
        "FoldableContainer" => p.foldable(),
        "ReferenceRect" => p.reference(),
        "ItemList" | "Tree" => p.rows(),
        "TextEdit" | "CodeEdit" => p.area(),
        "OptionButton" => p.option(),
        "MenuBar" => p.menu_bar(),
        "ColorPickerButton" => p.swatch(),
        "ColorPicker" => p.placed_picker(),
        "SpinBox" => p.spin(),
        "CheckBox" => p.check(false),
        "CheckButton" => p.check(true),
        "TextureRect" => p.image_in("texture", 0),
        "TextureButton" => p.image_button(),
        "NinePatchRect" => p.nine_patch(),
        "Panel" | "PanelContainer" | "PopupPanel" => p.panel(),
        "HSeparator" => p.separator(false),
        "VSeparator" => p.separator(true),
        kind if orbe_classes::is_a(kind, "SplitContainer") => p.grip(),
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

    #[test]
    fn a_flat_button_has_no_box_until_it_is_used() {
        let lit = |props: &[(&str, Variant)]| {
            let p = picture("Button", 80, 40, props);
            p.pixel(4, 20) != picture("Control", 80, 40, &[]).pixel(4, 20)
        };
        let flat = ("flat", Variant::Bool(true));
        assert!(lit(&[]) && !lit(std::slice::from_ref(&flat)));
        assert!(lit(&[flat.clone(), ("hovered", Variant::Bool(true))]));
        assert!(lit(&[flat, ("button_pressed", Variant::Bool(true))]));
    }

    #[test]
    fn a_button_draws_its_icon_where_it_is_told() {
        use crate::{build_draw_list_with, Texture, Textures};

        let mut t = SceneTree::new("Control", "Button").unwrap();
        let b = t.root();
        let size = Variant::Vec2(Vec2::new(80.0, 40.0));
        t.set_property(b, "size", size).unwrap();
        t.set_property(b, "icon", Variant::from("red.png")).unwrap();
        assert_eq!(crate::picture_paths(&t, b), ["red.png"]);
        let mut images = Textures::new();
        let red = [255, 0, 0, 255].repeat(64);
        images.insert("red.png", Texture::from_rgba8(8, 8, &red).unwrap());
        let reds = |t: &SceneTree, x| {
            let clear = Color::new(0.0, 0.0, 0.0, 1.0);
            let p = render(&build_draw_list_with(t, &images), 80, 40, clear).unwrap();
            p.pixel(x, 20).is_some_and(|c| c[0] > 200 && c[1] < 60)
        };
        // Alone, in the middle; beside text, at the left.
        assert!(reds(&t, 40) && !reds(&t, 10));
        t.set_property(b, "text", Variant::from("Go")).unwrap();
        assert!(reds(&t, 10) && !reds(&t, 68));
        t.set_property(b, "icon_alignment", Variant::Int(2))
            .unwrap();
        assert!(reds(&t, 68) && !reds(&t, 10));
        // As tall as the button leaves, once it may grow.
        t.set_property(b, "text", Variant::from("")).unwrap();
        assert!(!reds(&t, 30));
        t.set_property(b, "expand_icon", Variant::Bool(true))
            .unwrap();
        assert!(reds(&t, 30));
    }

    #[test]
    fn a_reference_rectangle_shows_in_the_game_only_when_asked() {
        let red = |p: &Image| {
            p.pixel(0, 10)
                .is_some_and(|c| c[0] > 200 && c[1] < 60 && c[2] < 60)
        };
        assert!(!red(&picture("ReferenceRect", 40, 30, &[])));
        let shown = [("editor_only", Variant::Bool(false))];
        let p = picture("ReferenceRect", 40, 30, &shown);
        assert!(red(&p));
        assert!(p.pixel(20, 15).is_some_and(|c| c[0] < 60), "hollow");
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
    fn a_row_of_a_list_shows_its_icon_before_its_text() {
        use crate::{build_draw_list_with, Shape, Texture, Textures};
        let mut t = SceneTree::new("List", "ItemList").unwrap();
        let r = t.root();
        t.set_property(r, "size", Variant::Vec2(Vec2::new(80.0, 30.0)))
            .unwrap();
        t.set_property(r, "item_count", Variant::Int(1)).unwrap();
        t.set_property(r, "item_0/icon", Variant::Str("red.png".into()))
            .unwrap();
        assert_eq!(crate::picture_paths(&t, r), ["red.png"]);
        let mut images = Textures::new();
        images.insert(
            "red.png",
            Texture::from_rgba8(1, 1, &[255, 0, 0, 255]).unwrap(),
        );
        let list = build_draw_list_with(&t, &images);
        assert!(list
            .items
            .iter()
            .any(|i| matches!(i.shape, Shape::Sprite { .. })));
    }

    #[test]
    fn a_slider_marks_its_ticks() {
        let marks = |borders| {
            let p = picture(
                "HSlider",
                116,
                28,
                &[
                    ("tick_count", int(3)),
                    ("ticks_on_borders", Variant::Bool(borders)),
                ],
            );
            // Past the grabber, which rests at the left, under the track.
            (20..p.width())
                .filter(|&x| p.pixel(x, 20).is_some_and(|c| c[0] > 60))
                .count()
        };
        assert_eq!(marks(false), 1);
        assert_eq!(marks(true), 2);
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
    fn a_picture_button_shows_the_picture_of_its_state() {
        use crate::{build_draw_list_with, Texture, Textures};
        let mut t = SceneTree::new("Control", "TextureButton").unwrap();
        let n = t.root();
        let set = |t: &mut SceneTree, k: &str, v: Variant| t.set_property(n, k, v).unwrap();
        set(&mut t, "size", Variant::Vec2(Vec2::new(8.0, 8.0)));
        set(&mut t, "stretch_mode", int(0));
        let mut images = Textures::new();
        for (key, colour) in [
            ("normal", [255, 0, 0, 255]),
            ("pressed", [0, 255, 0, 255]),
            ("hover", [0, 0, 255, 255]),
        ] {
            set(&mut t, &format!("texture_{key}"), Variant::from(key));
            images.insert(key, Texture::from_rgba8(1, 1, &colour).unwrap());
        }
        let shown = |t: &SceneTree| {
            let list = build_draw_list_with(t, &images);
            render(&list, 8, 8, Color::new(0.0, 0.0, 0.0, 1.0))
                .unwrap()
                .pixel(4, 4)
                .unwrap()
        };
        assert_eq!(shown(&t)[..3], [255, 0, 0]);
        set(&mut t, "hovered", Variant::Bool(true));
        assert_eq!(shown(&t)[..3], [0, 0, 255]);
        set(&mut t, "button_pressed", Variant::Bool(true));
        assert_eq!(shown(&t)[..3], [0, 255, 0]);
        set(&mut t, "button_pressed", Variant::Bool(false));
        set(&mut t, "disabled", Variant::Bool(true));
        assert_eq!(shown(&t)[..3], [255, 0, 0], "no picture of its own");
    }

    #[test]
    fn a_drop_down_covers_what_is_drawn_after_it() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        let root = t.root();
        let at = |x: f32, y: f32| Variant::Vec2(Vec2::new(x, y));
        // Inside a view that would cut it.
        let view = t.add_child(root, "View", "ScrollContainer").unwrap();
        t.set_property(view, "size", at(100.0, 36.0)).unwrap();
        let o = t.add_child(view, "O", "OptionButton").unwrap();
        for (k, v) in [
            ("item_count", int(2)),
            ("popup/item_0/text", Variant::from("A")),
            ("popup/item_1/text", Variant::from("B")),
            ("popup_open", Variant::Bool(true)),
            ("popup_row", int(1)),
        ] {
            t.set_property(o, k, v).unwrap();
        }
        let over = t.add_child(root, "Over", "ColorRect").unwrap();
        t.set_property(over, "position", at(0.0, 40.0)).unwrap();
        t.set_property(over, "size", at(100.0, 60.0)).unwrap();
        let shot = |t: &SceneTree| {
            let clear = Color::new(0.0, 0.0, 0.0, 1.0);
            render(&build_draw_list(t), 100, 100, clear).unwrap()
        };
        let open = shot(&t);
        assert!(open.pixel(30, 45).unwrap()[0] < 60, "the first row");
        assert_eq!(
            open.pixel(30, 75).unwrap()[..3],
            [0x1B, 0x2C, 0x5E],
            "marked"
        );
        t.set_property(o, "popup_open", Variant::Bool(false))
            .unwrap();
        assert!(shot(&t).pixel(30, 45).unwrap()[0] > 200);
    }

    #[test]
    fn a_submenu_a_mark_and_a_line_are_drawn() {
        let mut t = SceneTree::new("M", "MenuButton").unwrap();
        let r = t.root();
        let sub = t.add_child(r, "S", "PopupMenu").unwrap();
        for (h, k, v) in [
            (r, "size", Variant::Vec2(Vec2::new(60.0, 36.0))),
            (r, "item_count", int(3)),
            (r, "popup/item_0/checkable", int(1)),
            (r, "popup/item_1/separator", Variant::Bool(true)),
            (r, "popup/item_2/submenu", Variant::from("S")),
            (r, "popup_open", Variant::Bool(true)),
            (sub, "item_count", int(1)),
            (sub, "popup_row", int(0)),
        ] {
            t.set_property(h, k, v).unwrap();
        }
        // Rows are 26 high from 36, and 60 wide.
        let shot = |t: &SceneTree| {
            let clear = Color::new(0.0, 0.0, 0.0, 1.0);
            render(&build_draw_list(t), 120, 120, clear).unwrap()
        };
        let lit = |f: &crate::Image, x: std::ops::Range<u32>, y: std::ops::Range<u32>| {
            let on = |x, y| f.pixel(x, y).unwrap()[0] > 200;
            y.flat_map(|y| x.clone().map(move |x| (x, y)))
                .filter(|(x, y)| on(*x, *y))
                .count()
        };
        let closed = shot(&t);
        assert_eq!(
            lit(&closed, 0..60, 36..62),
            0,
            "it can have a mark, but has none"
        );
        assert_ne!(closed.pixel(30, 75), closed.pixel(30, 71), "the line");
        assert!(lit(&closed, 45..60, 88..114) > 10, "the arrow");
        assert_eq!(closed.pixel(70, 101).unwrap()[..3], [0, 0, 0]);
        t.set_property(r, "popup/item_0/checked", Variant::Bool(true))
            .unwrap();
        t.set_property(sub, "popup_open", Variant::Bool(true))
            .unwrap();
        let open = shot(&t);
        assert!(lit(&open, 0..30, 36..62) > 10, "the tick");
        assert_eq!(open.pixel(70, 101).unwrap()[..3], [0x1B, 0x2C, 0x5E]);
    }

    #[test]
    fn a_menu_bar_draws_its_titles_and_the_open_menu() {
        let mut t = SceneTree::new("B", "MenuBar").unwrap();
        let r = t.root();
        let menu = t.add_child(r, "File", "PopupMenu").unwrap();
        for (h, k, v) in [
            (r, "size", Variant::Vec2(Vec2::new(120.0, 32.0))),
            (menu, "item_count", int(1)),
            (menu, "item_0/text", Variant::from("New")),
        ] {
            t.set_property(h, k, v).unwrap();
        }
        let shot = |t: &SceneTree| {
            let clear = Color::new(0.0, 0.0, 0.0, 1.0);
            render(&build_draw_list(t), 120, 80, clear).unwrap()
        };
        let lit = |p: &Image, rows: std::ops::Range<u32>| {
            rows.flat_map(|y| (0..60).map(move |x| (x, y)))
                .filter(|(x, y)| p.pixel(*x, *y).unwrap()[0] > 150)
                .count()
        };
        let closed = shot(&t);
        assert!(lit(&closed, 0..32) > 10, "the title");
        assert_eq!(lit(&closed, 34..60), 0);
        for h in [r, menu] {
            t.set_property(h, "popup_open", Variant::Bool(true))
                .unwrap();
        }
        assert!(lit(&shot(&t), 34..60) > 10, "its row");
    }

    #[test]
    fn a_tree_indents_its_rows_and_marks_those_that_fold() {
        let rows = [
            ("item_count", int(3)),
            ("item_0/text", Variant::from("A")),
            ("item_1/text", Variant::from("B")),
            ("item_1/level", int(1)),
            ("item_2/text", Variant::from("C")),
        ];
        let open = picture("Tree", 100, 80, &rows);
        assert_eq!(white(&open, 0..20), 0);
        assert!(white(&open, 20..36) > 0 && white(&open, 36..52) > 0);
        let mut folded = rows.to_vec();
        folded.push(("item_0/collapsed", Variant::Bool(true)));
        let folded = picture("Tree", 100, 80, &folded);
        assert_eq!(white(&folded, 36..52), 0);
        let mark = |p: &Image| p.pixel(10, 13).unwrap()[0] > 60;
        assert!(mark(&open) && mark(&folded));
    }

    #[test]
    fn a_text_shows_its_lines_from_where_it_is_scrolled() {
        let text = |props: &[(&str, Variant)]| white(&picture("TextEdit", 100, 40, props), 0..88);
        let lines = ("text", Variant::from("\n\n\nHello"));
        assert_eq!(text(std::slice::from_ref(&lines)), 0);
        let down = text(&[lines, ("scroll_vertical", int(60))]);
        assert!(down > 20);
        let long = ("text", Variant::from("          Hello"));
        assert_eq!(text(std::slice::from_ref(&long)), 0);
        assert!(text(&[long, ("caret_column", int(15))]) > 20);
    }

    #[test]
    fn a_number_shows_its_units_until_it_is_edited() {
        let text = |props: &[(&str, Variant)]| white(&picture("SpinBox", 120, 40, props), 8..90);
        let value = ("value", float(7.0));
        let plain = text(std::slice::from_ref(&value));
        let units = text(&[value.clone(), ("suffix", Variant::from("cm"))]);
        assert!(plain > 0 && units > plain * 2);
        let on = ("focused", Variant::Bool(true));
        // Only the caret: nothing was typed.
        let empty = text(&[value, ("text", Variant::from("")), on]);
        assert!(empty > 0 && empty != plain);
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
    fn a_picture_bar_shows_as_much_of_its_picture_as_it_is_full() {
        use crate::{build_draw_list_with, Texture, Textures};
        let mut t = SceneTree::new("Control", "TextureProgressBar").unwrap();
        let n = t.root();
        let set = |t: &mut SceneTree, k: &str, v: Variant| t.set_property(n, k, v).unwrap();
        set(&mut t, "size", Variant::Vec2(Vec2::new(40.0, 40.0)));
        set(&mut t, "nine_patch_stretch", Variant::Bool(true));
        set(&mut t, "texture_progress", Variant::from("p"));
        set(&mut t, "value", float(25.0));
        let mut images = Textures::new();
        let red = [255, 0, 0, 255].repeat(40 * 40);
        images.insert("p", Texture::from_rgba8(40, 40, &red).unwrap());
        let lit = |t: &SceneTree, x, y| {
            let list = build_draw_list_with(t, &images);
            let p = render(&list, 40, 40, Color::new(0.0, 0.0, 0.0, 1.0)).unwrap();
            p.pixel(x, y).unwrap()[0] == 255
        };
        assert!(lit(&t, 5, 20) && !lit(&t, 30, 20), "left to right");
        set(&mut t, "fill_mode", int(3));
        assert!(lit(&t, 30, 35) && !lit(&t, 30, 5), "bottom to top");
        // A quarter of the circle: clockwise from the top is the top right.
        set(&mut t, "fill_mode", int(4));
        assert!(lit(&t, 30, 8) && !lit(&t, 8, 8) && !lit(&t, 30, 30));
        set(&mut t, "fill_mode", int(5));
        assert!(lit(&t, 8, 8) && !lit(&t, 30, 8));
        set(&mut t, "value", float(0.0));
        assert!(!lit(&t, 20, 5));
    }

    #[test]
    fn a_rich_label_colours_wraps_and_types_out_its_words() {
        let red = |p: &Image, rows: std::ops::Range<u32>| {
            rows.flat_map(|y| (0..p.width()).map(move |x| (x, y)))
                .filter(|(x, y)| p.pixel(*x, *y).is_some_and(|c| c[0] > 200 && c[1] < 80))
                .count()
        };
        let text = Variant::from("aaaa [color=red]bbbb[/color]");
        let on = ("bbcode_enabled", Variant::Bool(true));
        let wide = picture(
            "RichTextLabel",
            200,
            60,
            &[("text", text.clone()), on.clone()],
        );
        assert!(red(&wide, 0..20) > 20, "on one line");
        let narrow = picture(
            "RichTextLabel",
            50,
            60,
            &[("text", text.clone()), on.clone()],
        );
        assert!(
            red(&narrow, 0..18) == 0 && red(&narrow, 18..60) > 20,
            "wrapped"
        );
        let typed = ("visible_characters", int(4));
        let part = picture("RichTextLabel", 200, 60, &[("text", text), on, typed]);
        assert_eq!(red(&part, 0..60), 0);
    }

    #[test]
    fn a_rich_label_slants_italic_words() {
        let on = ("bbcode_enabled", Variant::Bool(true));
        let draw = |text: &str| {
            picture(
                "RichTextLabel",
                200,
                30,
                &[("text", Variant::from(text)), on.clone()],
            )
        };
        let (upright, slanted) = (draw("IIII"), draw("[i]IIII[/i]"));
        let differs = (0..upright.width())
            .any(|x| (0..upright.height()).any(|y| upright.pixel(x, y) != slanted.pixel(x, y)));
        assert!(differs);
    }

    #[test]
    fn a_confirmation_dialog_draws_two_buttons_and_an_accept_one() {
        let lit = |p: &Image, x| p.pixel(x, 80).unwrap()[0];
        let two = picture("ConfirmationDialog", 240, 100, &[]);
        let one = picture("AcceptDialog", 240, 100, &[]);
        // Where Cancel is, only the confirmation dialog has a button.
        assert!(lit(&two, 100) != lit(&one, 100));
        assert_eq!(lit(&two, 200), lit(&one, 200));
    }

    #[test]
    fn a_scroll_bar_draws_a_thumb_as_long_as_its_page() {
        let props = [("page", float(50.0)), ("value", float(50.0))];
        let p = picture("HScrollBar", 100, 12, &props);
        let lit = |x| p.pixel(x, 6).unwrap()[0];
        assert!(lit(75) > lit(25) + 20, "the thumb is in the second half");
        assert!(lit(55).abs_diff(lit(95)) < 5);
    }

    #[test]
    fn a_bar_without_an_end_moves_a_piece_and_says_no_number() {
        let bar = |mode: i64, at: f64| {
            let props = [
                ("indeterminate", Variant::Bool(true)),
                ("value", float(100.0)),
                ("fill_mode", int(mode)),
                ("busy_at", float(at)),
            ];
            picture("ProgressBar", 100, 40, &props)
        };
        for (mode, early, late) in [
            (0, (10, 20), (90, 20)),
            (1, (90, 20), (10, 20)),
            (2, (50, 5), (50, 35)),
            (3, (50, 35), (50, 5)),
        ] {
            for (at, on, off) in [(0.25, early, late), (0.8, late, early)] {
                let p = bar(mode, at);
                assert!(blue(p.pixel(on.0, on.1)), "mode {mode} at {at}");
                assert!(!blue(p.pixel(off.0, off.1)), "mode {mode} at {at}");
                assert_eq!(white(&p, 0..100), 0);
            }
        }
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
    fn what_a_scrolled_view_does_not_show_is_not_drawn() {
        let mut t = SceneTree::new("View", "ScrollContainer").unwrap();
        let r = t.root();
        let vec = |x: f32, y: f32| Variant::Vec2(Vec2::new(x, y));
        t.set_property(r, "size", vec(60.0, 40.0)).unwrap();
        t.set_property(r, "scroll_vertical", int(90)).unwrap();
        let c = t.add_child(r, "Tall", "ColorRect").unwrap();
        t.set_property(c, "custom_minimum_size", vec(50.0, 100.0))
            .unwrap();
        let clear = Color::new(0.0, 0.0, 0.0, 1.0);
        let shot = |t: &SceneTree| render(&build_draw_list(t), 100, 120, clear).unwrap();
        let p = shot(&t);
        // It stops at the end (60), so the view is full and nothing is above or below it.
        assert_eq!(white(&p, 0..100), 50 * 40);
        assert_eq!(
            crate::pick(
                &t,
                &crate::Textures::new(),
                Vec2::new(5.0, 50.0),
                Vec2::new(5.0, 50.0)
            ),
            None
        );
        // The thumb is at the bottom of its track.
        assert!(p.pixel(55, 38).unwrap()[0] > p.pixel(55, 2).unwrap()[0]);
    }

    #[test]
    fn a_list_shows_the_rows_in_view_and_tabs_their_page() {
        let mut list = vec![("item_count", int(3)), ("selected", int(1))];
        for (k, text) in [
            ("item_0/text", "aaa"),
            ("item_1/text", "b"),
            ("item_2/text", ""),
        ] {
            list.push((k, Variant::Str(text.into())));
        }
        let p = picture("ItemList", 80, 30, &list);
        let top = |p: &Image| {
            (0..10)
                .filter(|x| p.pixel(*x + 8, 13).unwrap()[0] > 200)
                .count()
        };
        assert!(top(&p) > 0);
        list.push(("scroll_vertical", int(26)));
        assert!(picture("ItemList", 80, 30, &list).pixels() != p.pixels());

        let mut t = SceneTree::new("Tabs", "TabContainer").unwrap();
        let r = t.root();
        let size = Variant::Vec2(Vec2::new(200.0, 80.0));
        t.set_property(r, "size", size).unwrap();
        for name in ["A", "B"] {
            let page = t.add_child(r, name, "ColorRect").unwrap();
            t.set_property(page, "visible", Variant::Bool(name == "A"))
                .unwrap();
        }
        let pages = |t: &SceneTree| {
            let full = crate::Shape::Rect(Vec2::new(200.0, 48.0));
            let (list, nodes) = crate::draw::build_with_nodes(t, &crate::Textures::new());
            let found = list
                .items
                .iter()
                .zip(nodes)
                .filter(|(i, n)| i.shape == full && *n != r);
            found
                .map(|(_, n)| t.node(n).unwrap().name().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(pages(&t), ["A"]);
        t.set_property(r, "current_tab", int(1)).unwrap();
        assert_eq!(pages(&t), ["B"]);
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
    fn what_is_selected_has_a_mark_behind_it() {
        // Which part of a row of the picture is marked.
        let marked = |kind: &str, props: &[(&str, Variant)], y: u32| {
            let on = ("focused", Variant::Bool(true));
            let image = picture(kind, 200, 90, &[props, &[on]].concat());
            let blue = |x: &u32| {
                let p = image.pixel(*x, y).unwrap_or_default();
                p[2].abs_diff(150) < 4 && p[0].abs_diff(50) < 4
            };
            let first = (0..200).find(&blue).unwrap_or(0);
            first..(0..200).rev().find(&blue).map_or(0, |x| x + 1)
        };
        let text = ("text", Variant::from("hello"));
        let at = |k, v| (k, int(v));
        let none = [
            text.clone(),
            at("caret_column", 1),
            at("selection_column", -1),
        ];
        assert_eq!(marked("LineEdit", &none, 36), 0..0);
        // From the second letter to the fifth, 12 wide each and 8 in; the caret is over its start.
        let some = [text, at("caret_column", 1), at("selection_column", 4)];
        assert_eq!(marked("LineEdit", &some, 36), 21..56);
        let lines = [
            ("text", Variant::from("ab\n\ncd")),
            at("caret_line", 2),
            at("caret_column", 1),
            at("selection_line", 0),
            at("selection_column", 1),
        ];
        // An empty line shows the break it ends with.
        assert_eq!(marked("TextEdit", &lines, 7), 20..36);
        assert_eq!(marked("TextEdit", &lines, 27), 8..12);
        assert_eq!(marked("TextEdit", &lines, 47), 8..19);
        assert_eq!(marked("TextEdit", &lines, 67), 0..0);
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

    fn dict(entries: &[(&str, Variant)]) -> Variant {
        let entries = entries.iter().map(|(k, v)| (k.to_string(), v.clone()));
        Variant::Dict(entries.collect())
    }

    const RED: Color = Color::new(1.0, 0.0, 0.0, 1.0);
    const GREEN: Color = Color::new(0.0, 1.0, 0.0, 1.0);
    const BLUE: Color = Color::new(0.0, 0.0, 1.0, 1.0);

    fn flat(c: Color, radius: i64) -> Variant {
        dict(&[
            ("bg_color", Variant::Color(c)),
            ("corner_radius", Variant::Int(radius)),
        ])
    }

    fn rgb(p: &Image, x: u32, y: u32) -> [u8; 3] {
        let c = p.pixel(x, y).unwrap();
        [c[0], c[1], c[2]]
    }

    #[test]
    fn a_box_has_a_shadow_a_corner_of_its_own_and_a_picture() {
        use crate::{build_draw_list_with, Texture, Textures};
        let list = |v: [i64; 4]| Variant::Array(v.map(Variant::Int).to_vec());
        let card = dict(&[
            ("bg_color", Variant::Color(RED)),
            ("corner_radius", list([12, 0, 0, 0])),
            ("shadow_color", Variant::Color(BLUE)),
            ("shadow_size", Variant::Int(8)),
            ("shadow_offset", Variant::Vec2(Vec2::new(0.0, 4.0))),
            ("picture", Variant::from("mark.png")),
            ("picture_margins", list([4, 4, 4, 4])),
        ]);
        let mut t = SceneTree::new("Root", "Control").unwrap();
        let root = t.root();
        let panel = t.add_child(root, "Panel", "Panel").unwrap();
        for (key, value) in [
            ("position", Variant::Vec2(Vec2::new(20.0, 20.0))),
            ("size", Variant::Vec2(Vec2::new(40.0, 40.0))),
            ("theme_override_styles/panel", card),
        ] {
            t.set_property(panel, key, value).unwrap();
        }
        assert!(crate::picture_paths(&t, panel).contains(&"mark.png"));
        // Green in its first four pixels, and nothing in the rest.
        let dots = (0..12 * 12).flat_map(|i| {
            let on = i % 12 < 4 && i / 12 < 4;
            [0, 255, 0, if on { 255 } else { 0 }]
        });
        let mut textures = Textures::default();
        textures.insert(
            "mark.png",
            Texture::from_rgba8(12, 12, &dots.collect::<Vec<u8>>()).unwrap(),
        );
        let clear = Color::new(0.0, 0.0, 0.0, 1.0);
        let p = render(&build_draw_list_with(&t, &textures), 80, 80, clear).unwrap();
        assert_eq!(rgb(&p, 40, 40), [255, 0, 0]);
        assert_eq!(rgb(&p, 21, 21), [0, 255, 0], "the corner of the picture");
        assert_eq!(rgb(&p, 58, 21), [255, 0, 0], "a sharp corner");
        // Lower down than the box, and fainter away from it.
        let blue = |y: u32| rgb(&p, 40, y)[2];
        assert!(blue(61) > 200 && blue(66) < blue(61), "{}", blue(66));
        assert!(blue(66) > blue(70) && blue(75) == 0);
        assert_eq!(blue(14), 0);
    }

    #[test]
    fn a_theme_paints_each_state_of_a_button() {
        let theme = dict(&[
            ("Button/styles/normal", flat(RED, 12)),
            ("Button/styles/pressed", flat(GREEN, 0)),
        ]);
        let yes = Variant::Bool(true);
        let p = picture("Button", 60, 40, &[("theme", theme.clone())]);
        assert_eq!(rgb(&p, 30, 20), [255, 0, 0]);
        // The corners are round.
        for (x, y) in [(0, 0), (59, 0), (0, 39), (59, 39)] {
            assert_eq!(rgb(&p, x, y), [0, 0, 0], "{x} {y}");
        }
        let down = [("theme", theme.clone()), ("button_pressed", yes.clone())];
        let p = picture("Button", 60, 40, &down);
        assert_eq!(rgb(&p, 0, 0), [0, 255, 0]);
        // A state the theme does not name looks like the usual one.
        let off = [("theme", theme.clone()), ("disabled", yes.clone())];
        assert_eq!(rgb(&picture("Button", 60, 40, &off), 30, 20), [255, 0, 0]);
        // The keyboard is still seen, and the middle keeps its colour.
        let p = picture("Button", 60, 40, &[("theme", theme), ("focused", yes)]);
        assert_ne!(rgb(&p, 30, 0), [255, 0, 0]);
        assert_eq!(rgb(&p, 30, 20), [255, 0, 0]);
    }

    /// Lines and shadows of round boxes are for the graphics card, whatever their size, their place
    /// and how they are turned.
    #[test]
    fn every_ring_of_a_round_box_can_be_split() {
        let area = |p: &[Vec2]| {
            let next = p.iter().skip(1).chain(p.first());
            (p.iter().zip(next).map(|(a, b)| a.cross(*b)).sum::<f32>() / 2.0).abs()
        };
        let mut wrong = Vec::new();
        for (w, h) in [
            (40.0, 31.2),
            (163.7, 31.2),
            (31.2, 31.2),
            (200.0, 48.0),
            (16.0, 90.3),
        ] {
            for radius in [0.5, 4.0, 15.6, 16.0, 400.0] {
                for line in [0.3, 1.0, 2.0, 6.0] {
                    for turn in [0.0, 0.5, 1.2] {
                        let outer = super::rounded(w, h, [radius; 4]);
                        let (iw, ih) = (w - line * 2.0, h - line * 2.0);
                        let inner = super::rounded(iw, ih, [(radius - line).max(0.0); 4]);
                        let inner = inner.into_iter().map(|p| p + Vec2::new(line, line));
                        let inner: Vec<Vec2> = inner.collect();
                        let (sin, cos) = f32::sin_cos(turn);
                        let ring: Vec<Vec2> = super::ring(&outer, &inner)
                            .iter()
                            .map(|p| {
                                Vec2::new(
                                    p.x * cos - p.y * sin + 391.27,
                                    p.x * sin + p.y * cos + 183.61,
                                )
                            })
                            .collect();
                        let cut = crate::triangulate(&ring).unwrap_or_default();
                        let sum: f32 = cut.iter().map(|t| area(&t.map(|i| ring[i]))).sum();
                        let whole = area(&outer) - area(&inner);
                        if (sum - whole).abs() > whole * 0.02 {
                            wrong.push((w, h, radius, line, turn, sum, whole));
                        }
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{} {wrong:?}", wrong.len());
    }

    #[test]
    fn a_number_wears_the_look_of_text_fields_arrows_and_all() {
        let mut look = vec![
            ("LineEdit/styles/normal", flat(RED, 0)),
            ("LineEdit/colors/font_color", Variant::Color(BLUE)),
        ];
        let p = picture("SpinBox", 100, 30, &[("theme", dict(&look))]);
        assert_eq!(rgb(&p, 50, 15), [255, 0, 0]);
        assert_eq!(rgb(&p, 98, 15), [255, 0, 0], "under the arrows");
        let blue = |xs: std::ops::Range<u32>| {
            xs.flat_map(|x| (0..30).map(move |y| (x, y)))
                .filter(|(x, y)| rgb(&p, *x, *y)[2] > 200)
                .count()
        };
        assert!(blue(0..40) > 5 && blue(75..100) > 5, "{}", blue(75..100));
        // One said for it alone goes first.
        look.push(("SpinBox/styles/normal", flat(GREEN, 0)));
        let p = picture("SpinBox", 100, 30, &[("theme", dict(&look))]);
        assert_eq!(rgb(&p, 50, 15), [0, 255, 0]);
    }

    #[test]
    fn a_colour_of_its_own_beats_a_theme_and_an_override_beats_both() {
        let theme = dict(&[("Panel/styles/panel", flat(RED, 0))]);
        let mut props = vec![("theme", theme)];
        assert_eq!(rgb(&picture("Panel", 8, 8, &props), 4, 4), [255, 0, 0]);
        props.push(("color", Variant::Color(GREEN)));
        assert_eq!(rgb(&picture("Panel", 8, 8, &props), 4, 4), [0, 255, 0]);
        props.push(("theme_override_styles/panel", flat(BLUE, 0)));
        assert_eq!(rgb(&picture("Panel", 8, 8, &props), 4, 4), [0, 0, 255]);
    }

    #[test]
    fn a_line_with_nothing_inside_shows_what_is_behind() {
        for radius in [0, 6] {
            let line = dict(&[
                ("border_color", Variant::Color(RED)),
                ("border_width", Variant::Int(3)),
                ("corner_radius", Variant::Int(radius)),
            ]);
            let p = picture("Panel", 30, 30, &[("theme_override_styles/panel", line)]);
            assert_eq!(rgb(&p, 15, 1), [255, 0, 0]);
            assert_eq!(rgb(&p, 1, 15), [255, 0, 0]);
            assert_eq!(rgb(&p, 15, 15), [0, 0, 0]);
        }
    }

    #[test]
    fn boxes_that_make_no_sense_are_still_drawn_or_left_out() {
        for (width, radius) in [(1.0e30, 1.0e30), (f64::NAN, f64::INFINITY), (-4.0, 500.0)] {
            let s = dict(&[
                ("bg_color", Variant::Color(RED)),
                ("border_width", Variant::Float(width)),
                ("corner_radius", Variant::Float(radius)),
            ]);
            for kind in ["Panel", "ProgressBar", "Button", "LineEdit", "ItemList"] {
                let theme = dict(&[
                    ("Control/styles/panel", s.clone()),
                    ("Control/styles/normal", s.clone()),
                    ("Control/styles/fill", s.clone()),
                ]);
                picture(kind, 1, 1, &[("theme", theme.clone())]);
                picture(kind, 20, 9, &[("theme", theme)]);
            }
        }
    }
}
