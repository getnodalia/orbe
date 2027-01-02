// SPDX-License-Identifier: MIT
//! Interface layout: given a scene, where each `Control` ends up.
//!
//! A `Control` outside any container keeps the `position` and `size` it has. Inside a container
//! (`BoxContainer` and its `VBoxContainer`/`HBoxContainer`, `MarginContainer`, `CenterContainer`,
//! `GridContainer`, `PanelContainer`, `ScrollContainer`, `TabContainer`, `FlowContainer`,
//! `SplitContainer`, `AspectRatioContainer`) the container decides both, from the children's minimum sizes
//! (`custom_minimum_size`, or what the text of a `Label` or `Button` needs) and their size flags
//! (`size_flags_horizontal`/`size_flags_vertical`: 1 fill, 2 expand, 4 centre, 8 end;
//! `size_flags_stretch_ratio` shares the room expanding children split).
//!
//! Spacing follows the scene format's names for theme constants, on the control or in a theme:
//! `theme_override_constants/separation`, `.../h_separation`, `.../v_separation` (default 4) and
//! `.../margin_left|top|right|bottom` (default 0). Everything read is hostile: non-finite or huge
//! numbers are clamped, nesting is bounded.

mod area;
mod arrange;
mod choices;
mod controls;
mod picker;
mod pictures;
mod rich;
mod text;
mod theme;
mod tip;
mod views;

/// The kind of a node whose descendants are drawn over the screen: the camera neither moves nor
/// magnifies them, and they start from the layer's `offset`, whatever holds the layer.
pub const CANVAS_LAYER: &str = "CanvasLayer";

/// Whether the kind draws over the screen rather than the world, as a `CanvasLayer` does.
pub fn is_canvas_layer(kind: &str) -> bool {
    matches!(kind, CANVAS_LAYER | "ParallaxBackground")
}

/// How a `CanvasLayer` places what it holds on the screen: turned and sized about its `offset`.
pub fn layer_transform(tree: &SceneTree, layer: Handle<Node>) -> Transform2D {
    let offset = vec2(tree, layer, "offset").unwrap_or(Vec2::ZERO);
    let scale = vec2(tree, layer, "scale").unwrap_or(Vec2::ONE);
    let rotation = num(tree.property(layer, "rotation")).unwrap_or(0.0);
    Transform2D::from_rotation_scale_origin(rotation, scale, offset)
}

/// A node's own transform: a control's place comes from `layout` when a container gave it, and it is
/// turned and sized about its `pivot_offset`, further along by `pivot_offset_ratio` of its size.
pub fn local_transform(tree: &SceneTree, layout: Option<&Layout>, h: Handle<Node>) -> Transform2D {
    if tree.node(h).is_some_and(|n| is_canvas_layer(n.kind())) {
        return layer_transform(tree, h);
    }
    let placed = layout.and_then(|l| l.get(h));
    let position = placed
        .map(|p| p.position)
        .or_else(|| vec2(tree, h, "position"))
        .unwrap_or(Vec2::ZERO);
    let scale = vec2(tree, h, "scale").unwrap_or(Vec2::ONE);
    let rotation = num(tree.property(h, "rotation")).unwrap_or(0.0);
    let skew = num(tree.property(h, "skew")).unwrap_or(0.0);
    let mut own = Transform2D::from_rotation_scale_skew_origin(rotation, scale, skew, position);
    if let Some(size) = placed.map(|p| p.size) {
        let fixed = vec2(tree, h, "pivot_offset").unwrap_or(Vec2::ZERO);
        let ratio = vec2(tree, h, "pivot_offset_ratio").unwrap_or(Vec2::ZERO);
        let pivot = Vec2::new(fixed.x + ratio.x * size.x, fixed.y + ratio.y * size.y);
        if pivot != Vec2::ZERO {
            own.origin = position + pivot - own.apply_vector(pivot);
        }
    }
    own
}

/// From the space of `h` to the scene's, or to the screen's for what a canvas layer holds.
pub fn world_transform(tree: &SceneTree, layout: &Layout, h: Handle<Node>) -> Transform2D {
    let mut world = Transform2D::IDENTITY;
    let mut at = Some(h);
    let mut guard = 0;
    while let Some(n) = at.filter(|_| guard < 4096) {
        world = local_transform(tree, Some(layout), n).then(world);
        if tree.node(n).is_none_or(|n| is_canvas_layer(n.kind())) {
            break;
        }
        at = tree.measured_from(n);
        guard += 1;
    }
    world
}

/// The nearest `CanvasLayer` that holds `h`, or `h` itself when it is one.
pub fn canvas_layer(
    tree: &orbe_scene::SceneTree,
    h: orbe_core::Handle<orbe_scene::Node>,
) -> Option<orbe_core::Handle<orbe_scene::Node>> {
    let mut at = Some(h);
    let mut guard = 0;
    while let Some(n) = at.filter(|_| guard < 4096) {
        let node = tree.node(n)?;
        if is_canvas_layer(node.kind()) {
            return Some(n);
        }
        at = node.parent();
        guard += 1;
    }
    None
}

pub use area::{
    area_row_of, area_rows, area_scroll, area_selection, area_shift, area_wraps, gutter,
    gutter_digits, line_height, text_caret, text_lines, Advances, Row, AREA_TOP,
};
pub use arrange::Split;
pub use choices::{
    bar_titles, choice_divides, choice_enabled, choice_id, choice_mark, choice_text, is_dropdown,
    menus, submenu, unfolded, BarTitle, Mark, Menu, POPUP_ROWS,
};
pub use controls::{
    bar_thumb, bar_value, clear_width, dialog_buttons, field_caret, field_first, grabbed_fraction,
    grabber, is_dialog, is_popup, shown, Range, ARROWS, CHECK_GAP, DIALOG_TITLE, FIELD_PADDING,
    GRABBER,
};
pub use picker::{from_hsv, picker, picker_color, picker_hsv, to_hsv, Picker};
pub use rich::{link_at, shown_characters, Line, Look, Rich};
pub use text::{shorten, wrap, Wrap, MAX_WRAP_CHARS};
pub use theme::{font, font_size, padding, theme_color, theme_style, Shadow, Style};
pub use tip::{tip, tip_size, Tip, TIP_AT};
pub use views::{
    current_tab, fold_height, fold_title, fold_tops, is_folded, is_shown, list_scroll, pages,
    picking, row_count, row_folds, row_height, row_indent, row_is_folded, row_is_picked, row_level,
    row_text, rows_shown, scroll, tab_count, tab_height, tab_tops, tabs, Picking, Scroll, Tab, BAR,
    FOLD_MARK, INDENT, MAX_ROWS, TAB_PADDING,
};

use orbe_core::{Handle, Variant};
use orbe_math::{Transform2D, Vec2};
use orbe_scene::{Node, SceneTree};
use std::collections::HashMap;
use theme::constant;

/// Largest size or position accepted, so arithmetic cannot overflow to infinity.
const LIMIT: f32 = 1.0e6;
/// Deepest container nesting laid out.
const MAX_DEPTH: usize = 64;
/// Most columns a grid takes.
const MAX_COLUMNS: usize = 1024;

const FILL: i64 = 1;
const EXPAND: i64 = 2;
const CENTER: i64 = 4;
const END: i64 = 8;

/// Where a `Control` sits in its parent's space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// Top-left corner.
    pub position: Vec2,
    /// Width and height.
    pub size: Vec2,
}

/// The result of laying a scene out.
#[derive(Debug, Default)]
pub struct Layout {
    placed: HashMap<Handle<Node>, Placed>,
    scrolls: HashMap<Handle<Node>, Scroll>,
    splits: HashMap<Handle<Node>, Split>,
}

impl Layout {
    /// Where `node` is, when it is a `Control` (placed by a container or by its own properties).
    pub fn get(&self, node: Handle<Node>) -> Option<Placed> {
        self.placed.get(&node).copied()
    }

    /// The grip of `node`, when it is a `SplitContainer` with two children to share its room.
    pub fn split(&self, node: Handle<Node>) -> Option<Split> {
        self.splits.get(&node).copied()
    }

    /// How many controls were placed.
    pub fn len(&self) -> usize {
        self.placed.len()
    }

    /// Whether the scene has no controls.
    pub fn is_empty(&self) -> bool {
        self.placed.is_empty()
    }
}

/// How long the first pass made the controls that break into lines (wrapping labels and flows),
/// used to find how many lines they take.
type Widths = HashMap<Handle<Node>, f32>;

/// Lays out every `Control` of `tree`.
pub fn layout(tree: &SceneTree) -> Layout {
    let mut widths = Widths::new();
    let out = pass(tree, &widths);
    for (&h, placed) in &out.placed {
        let flows = tree
            .node(h)
            .is_some_and(|n| orbe_classes::is_a(n.kind(), "FlowContainer"));
        let length = if flows && vertical(tree, h) {
            placed.size.y
        } else {
            placed.size.x
        };
        let length = pictures::across(tree, h).map_or(length, |tall| match tall {
            true => placed.size.y,
            false => placed.size.x,
        });
        let follows = flows || wraps(tree, h) || pictures::across(tree, h).is_some();
        if follows && length > 0.0 {
            widths.insert(h, length);
        }
    }
    // How many lines there are depends on the room given, so lay out again knowing it.
    if widths.is_empty() {
        out
    } else {
        pass(tree, &widths)
    }
}

fn pass(tree: &SceneTree, widths: &Widths) -> Layout {
    let mut out = Layout::default();
    for h in tree.subtree(tree.root()) {
        if out.placed.contains_key(&h) || !is_control(tree, h) {
            continue;
        }
        let min = min_of(tree, h, 0, widths);
        let own = anchored_rect(tree, h, screen_of(tree, h, &out), min);
        place(
            tree,
            h,
            own.position,
            max2(own.size, min),
            &mut out,
            0,
            widths,
        );
    }
    out
}

fn wraps(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h)
        .is_some_and(|n| orbe_classes::is_a(n.kind(), "Label"))
        && Wrap::from_value(tree.property(h, "autowrap_mode")) != Wrap::Off
}

/// Whether a container says where the control `h` goes, so its own place and anchors do not.
pub fn is_held(tree: &SceneTree, h: Handle<Node>) -> bool {
    let parent = tree.node(h).and_then(Node::parent);
    is_control(tree, h)
        && parent.and_then(|p| tree.node(p)).is_some_and(|n| {
            orbe_classes::is_a(n.kind(), "Container")
                && !matches!(n.kind(), "Container" | "SubViewportContainer")
                || n.kind() == "PopupPanel"
        })
}

fn is_control(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h).is_some_and(|n| {
        orbe_classes::is_a(n.kind(), "Control") || is_dialog(n.kind()) || is_popup(n.kind())
    })
}

fn num(v: Option<&Variant>) -> Option<f32> {
    let f = match v? {
        Variant::Float(f) => *f as f32,
        Variant::Int(i) => *i as f32,
        _ => return None,
    };
    f.is_finite().then_some(f.clamp(-LIMIT, LIMIT))
}

fn vec2(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<Vec2> {
    match tree.property(h, key)? {
        Variant::Vec2(v) if v.is_finite() => Some(Vec2::new(
            v.x.clamp(-LIMIT, LIMIT),
            v.y.clamp(-LIMIT, LIMIT),
        )),
        other => num(Some(other)).map(|n| Vec2::new(n, n)),
    }
}

fn flags(tree: &SceneTree, h: Handle<Node>, key: &str) -> i64 {
    match tree.property(h, key) {
        Some(Variant::Int(i)) => *i,
        _ => FILL,
    }
}

use max2 as vec_max;

fn max2(a: Vec2, b: Vec2) -> Vec2 {
    Vec2::new(a.x.max(b.x), a.y.max(b.y))
}

fn own_rect(tree: &SceneTree, h: Handle<Node>) -> Placed {
    Placed {
        position: vec2(tree, h, "position").unwrap_or(Vec2::ZERO),
        size: vec2(tree, h, "size")
            .map(|s| Vec2::new(s.x.max(0.0), s.y.max(0.0)))
            .unwrap_or(Vec2::ZERO),
    }
}

/// The smallest size a control accepts: what it needs for its own content, its children when it is
/// a container, and `custom_minimum_size`.
pub fn min_size(tree: &SceneTree, h: Handle<Node>, depth: usize) -> Vec2 {
    min_of(tree, h, depth, &Widths::new())
}

/// The room a `SubViewportContainer` that does not stretch needs: the picture of its viewport.
fn viewport_size(tree: &SceneTree, h: Handle<Node>) -> Vec2 {
    if matches!(tree.property(h, "stretch"), Some(Variant::Bool(true))) {
        return Vec2::ZERO;
    }
    tree.node(h)
        .into_iter()
        .flat_map(|n| n.children())
        .filter(|c| tree.node(**c).is_some_and(|n| n.kind() == "SubViewport"))
        .map(|c| vec2(tree, *c, "size").unwrap_or(Vec2::new(512.0, 512.0)))
        .fold(Vec2::ZERO, max2)
}

fn min_of(tree: &SceneTree, h: Handle<Node>, depth: usize, widths: &Widths) -> Vec2 {
    let Some(node) = tree.node(h) else {
        return Vec2::ZERO;
    };
    let custom = vec2(tree, h, "custom_minimum_size").unwrap_or(Vec2::ZERO);
    let custom = Vec2::new(custom.x.max(0.0), custom.y.max(0.0));
    if depth >= MAX_DEPTH {
        return custom;
    }
    let kind = node.kind();
    let content = if kind == "SubViewportContainer" {
        viewport_size(tree, h)
    } else if kind == "ColorPicker" {
        // A box of its own making: its panel.
        picker::picker_size(tree, h)
    } else if orbe_classes::is_a(kind, "BoxContainer") {
        let vertical = vertical(tree, h);
        let kids = managed_children(tree, h);
        let sep = constant(tree, h, "separation", 4.0).max(0.0);
        let mut main = 0.0f32;
        let mut cross = 0.0f32;
        for k in &kids {
            let m = min_of(tree, *k, depth + 1, widths);
            let (a, b) = if vertical { (m.y, m.x) } else { (m.x, m.y) };
            main += a;
            cross = cross.max(b);
        }
        main += sep * kids.len().saturating_sub(1) as f32;
        if vertical {
            Vec2::new(cross, main)
        } else {
            Vec2::new(main, cross)
        }
    } else if kind == "MarginContainer" {
        let (l, t, r, b) = margins(tree, h);
        let inner = managed_children(tree, h).iter().fold(Vec2::ZERO, |m, k| {
            max2(m, min_of(tree, *k, depth + 1, widths))
        });
        Vec2::new(inner.x + l + r, inner.y + t + b)
    } else if matches!(kind, "PanelContainer" | "PopupPanel" | "CenterContainer") {
        let inner = managed_children(tree, h).iter().fold(Vec2::ZERO, |m, k| {
            max2(m, min_of(tree, *k, depth + 1, widths))
        });
        let [l, t, r, b] = match kind {
            "CenterContainer" => [0.0; 4],
            _ => padding(tree, h, "panel").unwrap_or_default(),
        };
        Vec2::new(inner.x + l + r, inner.y + t + b)
    } else if kind == "AspectRatioContainer" {
        managed_children(tree, h).iter().fold(Vec2::ZERO, |m, k| {
            max2(m, min_of(tree, *k, depth + 1, widths))
        })
    } else if orbe_classes::is_a(kind, "FlowContainer") {
        let mins = child_mins(tree, h, depth, widths);
        arrange::flow_min(tree, h, &mins, widths.get(&h).copied())
    } else if orbe_classes::is_a(kind, "SplitContainer") {
        arrange::split_min(tree, h, &child_mins(tree, h, depth, widths))
    } else if orbe_classes::is_a(kind, "Separator") {
        let thick = constant(tree, h, "separation", 4.0).max(0.0);
        if vertical(tree, h) {
            Vec2::new(thick, 0.0)
        } else {
            Vec2::new(0.0, thick)
        }
    } else if kind == "ScrollContainer" {
        // It only needs room along the axes it does not scroll.
        let (sx, sy) = views::scrolls(tree, h);
        let inner = managed_children(tree, h)
            .first()
            .map(|k| min_of(tree, *k, depth + 1, widths))
            .unwrap_or(Vec2::ZERO);
        Vec2::new(
            if sx {
                0.0
            } else {
                inner.x + if sy { BAR } else { 0.0 }
            },
            if sy {
                0.0
            } else {
                inner.y + if sx { BAR } else { 0.0 }
            },
        )
    } else if kind == "TabContainer" {
        // As large as its largest page, so it keeps its size when the page changes.
        let inner = pages(tree, h).iter().fold(Vec2::ZERO, |m, k| {
            max2(m, min_of(tree, *k, depth + 1, widths))
        });
        Vec2::new(inner.x, inner.y + tab_height(tree, h))
    } else if kind == "TabBar" {
        let width = tabs(tree, h, LIMIT).iter().map(|t| t.width).sum();
        Vec2::new(width, tab_height(tree, h))
    } else if kind == "FoldableContainer" {
        // As wide as its title and what it holds, folded or not, so folding keeps the width.
        let inner = tree.node(h).map_or(Vec2::ZERO, |n| {
            n.children()
                .iter()
                .filter(|c| is_control(tree, **c))
                .fold(Vec2::ZERO, |m, c| {
                    max2(m, min_of(tree, *c, depth + 1, widths))
                })
        });
        let title = text_width(tree, h, fold_title(tree, h));
        let tall = if is_folded(tree, h) { 0.0 } else { inner.y };
        Vec2::new(
            inner.x.max(title + FOLD_MARK + FIELD_PADDING * 2.0),
            tall + fold_height(tree, h),
        )
    } else if kind == "ItemList" || kind == "Tree" || kind == "TextEdit" || kind == "CodeEdit" {
        Vec2::new(font_size(tree, h) * 3.0, row_height(tree, h) * 2.0)
    } else if kind == "GridContainer" {
        let (cols, rows) = grid_tracks(tree, h, depth, widths);
        let (hs, vs) = grid_gaps(tree, h);
        let w: f32 = cols.iter().sum::<f32>() + hs * cols.len().saturating_sub(1) as f32;
        let hgt: f32 = rows.iter().sum::<f32>() + vs * rows.len().saturating_sub(1) as f32;
        Vec2::new(w, hgt)
    } else if orbe_classes::is_a(kind, "Label") {
        if wraps(tree, h) {
            wrapped_size(tree, h, widths.get(&h).copied())
        } else {
            text_size(tree, h, 0.0, 0.0)
        }
    } else if kind == "CheckBox" || kind == "CheckButton" {
        // The box is as wide as the text is high, the switch twice that.
        let fs = font_size(tree, h);
        let mark = if kind == "CheckBox" { fs } else { fs * 2.0 };
        let text = text_size(tree, h, 0.0, 0.0);
        let gap = if text.x > 0.0 { CHECK_GAP } else { 0.0 };
        Vec2::new(mark + gap + text.x, fs * 1.25 + 8.0)
    } else if let Some(room) = pictures::min(tree, h, widths.get(&h).copied()) {
        room
    } else if orbe_classes::is_a(kind, "BaseButton") {
        // The room the usual box leaves, or what a theme says.
        let [l, t, r, b] = padding(tree, h, "normal").unwrap_or([16.0, 8.0, 16.0, 8.0]);
        choices::button_min(tree, h, text_size(tree, h, (l + r) / 2.0, (t + b) / 2.0))
    } else if kind == "LineEdit" || kind == "SpinBox" {
        let fs = font_size(tree, h);
        let arrows = if kind == "SpinBox" { ARROWS } else { 0.0 };
        Vec2::new(
            fs * 0.75 * 4.0 + FIELD_PADDING * 2.0 + arrows,
            fs * 1.25 + FIELD_PADDING * 2.0,
        )
    } else if is_dialog(kind) {
        Vec2::new(216.0, 100.0)
    } else if kind == "HScrollBar" {
        Vec2::new(GRABBER * 3.0, BAR)
    } else if kind == "VScrollBar" {
        Vec2::new(BAR, GRABBER * 3.0)
    } else if kind == "HSlider" {
        Vec2::new(GRABBER * 3.0, GRABBER)
    } else if kind == "VSlider" {
        Vec2::new(GRABBER, GRABBER * 3.0)
    } else if kind == "ProgressBar" {
        let fs = font_size(tree, h);
        Vec2::new(fs * 0.75 * 4.0, fs * 1.25 + 4.0)
    } else {
        Vec2::ZERO
    };
    max2(content, custom)
}

fn child_mins(tree: &SceneTree, h: Handle<Node>, depth: usize, widths: &Widths) -> Vec<Vec2> {
    managed_children(tree, h)
        .iter()
        .map(|k| min_of(tree, *k, depth + 1, widths))
        .collect()
}

/// How much of the spare room a child that expands takes, against the others.
fn stretch(tree: &SceneTree, h: Handle<Node>) -> f32 {
    num(tree.property(h, "size_flags_stretch_ratio"))
        .filter(|r| *r > 0.0)
        .unwrap_or(1.0)
}

/// The room a wrapping label needs: no width of its own, and a height for the lines its text
/// takes at `width` (one per newline while the width is unknown).
fn wrapped_size(tree: &SceneTree, h: Handle<Node>, width: Option<f32>) -> Vec2 {
    let text = match tree.property(h, "text") {
        Some(Variant::Str(s)) if !s.is_empty() => s.as_str(),
        _ => return Vec2::ZERO,
    };
    let fs = font_size(tree, h);
    let mode = Wrap::from_value(tree.property(h, "autowrap_mode"));
    let (widths, line) = match tree.measured(font(tree, h).unwrap_or_default(), text) {
        Some((all, line)) => (text.chars().zip(all).collect(), line),
        None => (HashMap::new(), 1.25),
    };
    let advance = |c: char| widths.get(&c).copied().unwrap_or(0.75) * fs;
    let lines = wrap(text, width.unwrap_or(0.0), mode, &advance).len();
    Vec2::new(0.0, lines as f32 * fs * line)
}

/// How wide the longest line of `text` is in the font of `h`, and how tall a line is for letters
/// of size 1. Where nobody knows the font, letters are three quarters as wide as they are tall.
fn text_room(tree: &SceneTree, h: Handle<Node>, text: &str) -> (f32, f32) {
    let fs = font_size(tree, h);
    let Some((widths, line)) = tree.measured(font(tree, h).unwrap_or_default(), text) else {
        let most = text.split('\n').map(|l| l.chars().count()).max();
        return (most.unwrap_or(0) as f32 * fs * 0.75, 1.25);
    };
    let (mut longest, mut wide) = (0.0f32, 0.0f32);
    for (c, w) in text.chars().zip(widths) {
        wide = if c == '\n' { 0.0 } else { wide + w };
        longest = longest.max(wide);
    }
    // Up to a whole unit, so that a text never lacks a hair of the room made for it.
    ((longest * fs - 0.001).ceil().max(0.0), line)
}

/// How wide `text` is in the font of `h`.
pub(crate) fn text_width(tree: &SceneTree, h: Handle<Node>, text: &str) -> f32 {
    text_room(tree, h, text).0
}

fn text_size(tree: &SceneTree, h: Handle<Node>, pad_x: f32, pad_y: f32) -> Vec2 {
    let text = match tree.property(h, "text") {
        Some(Variant::Str(s)) => s.as_str(),
        _ => "",
    };
    let fs = font_size(tree, h);
    let lines = text.split('\n').count().max(1) as f32;
    let (longest, line) = text_room(tree, h, text);
    let shown = if text.is_empty() { 0.0 } else { 1.0 };
    Vec2::new(
        longest * shown + pad_x * 2.0,
        lines * fs * line * shown + pad_y * 2.0,
    )
}

fn vertical(tree: &SceneTree, h: Handle<Node>) -> bool {
    match tree.node(h).map(Node::kind) {
        Some("VBoxContainer" | "VFlowContainer" | "VSplitContainer" | "VSeparator") => true,
        Some("HBoxContainer" | "HFlowContainer" | "HSplitContainer" | "HSeparator") => false,
        _ => matches!(tree.property(h, "vertical"), Some(Variant::Bool(true))),
    }
}

fn margins(tree: &SceneTree, h: Handle<Node>) -> (f32, f32, f32, f32) {
    let m = |n: &str| constant(tree, h, n, 0.0).max(0.0);
    (
        m("margin_left"),
        m("margin_top"),
        m("margin_right"),
        m("margin_bottom"),
    )
}

/// The visible `Control` children a container lays out.
fn managed_children(tree: &SceneTree, h: Handle<Node>) -> Vec<Handle<Node>> {
    tree.node(h)
        .map(|n| {
            n.children()
                .iter()
                .copied()
                .filter(|c| is_control(tree, *c) && is_shown(tree, *c))
                .filter(|c| !tree.is_top_level(*c))
                .collect()
        })
        .unwrap_or_default()
}

fn columns(tree: &SceneTree, h: Handle<Node>) -> usize {
    match tree.property(h, "columns") {
        Some(Variant::Int(i)) => (*i).clamp(1, MAX_COLUMNS as i64) as usize,
        _ => 1,
    }
}

fn grid_gaps(tree: &SceneTree, h: Handle<Node>) -> (f32, f32) {
    (
        constant(tree, h, "h_separation", 4.0).max(0.0),
        constant(tree, h, "v_separation", 4.0).max(0.0),
    )
}

/// Column widths and row heights from the children's minimum sizes.
fn grid_tracks(
    tree: &SceneTree,
    h: Handle<Node>,
    depth: usize,
    widths: &Widths,
) -> (Vec<f32>, Vec<f32>) {
    let cols = columns(tree, h);
    let kids = managed_children(tree, h);
    let rows = kids.len().div_ceil(cols);
    let mut w = vec![0.0f32; cols.min(kids.len())];
    let mut hh = vec![0.0f32; rows];
    for (i, k) in kids.iter().enumerate() {
        let m = min_of(tree, *k, depth + 1, widths);
        if let Some(c) = w.get_mut(i % cols) {
            *c = c.max(m.x);
        }
        if let Some(r) = hh.get_mut(i / cols) {
            *r = r.max(m.y);
        }
    }
    (w, hh)
}

fn place(
    tree: &SceneTree,
    h: Handle<Node>,
    position: Vec2,
    size: Vec2,
    out: &mut Layout,
    depth: usize,
    widths: &Widths,
) {
    out.placed.insert(h, Placed { position, size });
    if depth >= MAX_DEPTH {
        return;
    }
    let Some(node) = tree.node(h) else { return };
    let kind = node.kind();
    let kids = managed_children(tree, h);
    let mut put = |k: Handle<Node>, p: Vec2, s: Vec2, out: &mut Layout| {
        let s = max2(s, min_of(tree, k, depth + 1, widths));
        place(tree, k, p, s, out, depth + 1, widths);
    };
    if orbe_classes::is_a(kind, "BoxContainer") {
        box_layout(tree, h, &kids, size, out, depth, widths, &mut put);
    } else if kind == "MarginContainer" {
        let (l, t, r, b) = margins(tree, h);
        for k in kids {
            put(
                k,
                Vec2::new(l, t),
                Vec2::new((size.x - l - r).max(0.0), (size.y - t - b).max(0.0)),
                out,
            );
        }
    } else if kind == "PanelContainer" || kind == "PopupPanel" {
        let [l, t, r, b] = padding(tree, h, "panel").unwrap_or_default();
        let room = Vec2::new((size.x - l - r).max(0.0), (size.y - t - b).max(0.0));
        for k in kids {
            put(k, Vec2::new(l, t), room, out);
        }
    } else if kind == "AspectRatioContainer" {
        for k in kids {
            let p = arrange::aspect(tree, h, min_of(tree, k, depth + 1, widths), size);
            put(k, p.position, p.size, out);
        }
    } else if orbe_classes::is_a(kind, "FlowContainer") {
        let mins = child_mins(tree, h, depth, widths);
        let places = arrange::flow(tree, h, &kids, &mins, size);
        for (k, p) in kids.iter().zip(places) {
            put(*k, p.position, p.size, out);
        }
    } else if orbe_classes::is_a(kind, "SplitContainer") {
        match kids.as_slice() {
            [] => {}
            [k] => put(*k, Vec2::ZERO, size, out),
            // Only the first two share it.
            [a, b, ..] => {
                let mins = [*a, *b].map(|k| min_of(tree, k, depth + 1, widths));
                let (split, places) = arrange::split(tree, h, [*a, *b], mins, size);
                out.splits.insert(h, split);
                for (k, p) in [*a, *b].into_iter().zip(places) {
                    put(k, p.position, p.size, out);
                }
            }
        }
    } else if kind == "ScrollContainer" {
        if let Some(k) = kids.first().copied() {
            let min = min_of(tree, k, depth + 1, widths);
            let (scroll, content) = views::scroll_of(tree, h, k, size, min);
            out.scrolls.insert(h, scroll);
            let at = Vec2::new(-scroll.offset.x, -scroll.offset.y);
            put(k, at, content, out);
        }
    } else if kind == "TabContainer" {
        let top = tab_tops(tree, h, size).1;
        let room = Vec2::new(size.x, (size.y - tab_height(tree, h)).max(0.0));
        for k in kids {
            put(k, Vec2::new(0.0, top), room, out);
        }
    } else if kind == "FoldableContainer" {
        let top = fold_tops(tree, h, size).1;
        let room = Vec2::new(size.x, (size.y - fold_height(tree, h)).max(0.0));
        for k in kids {
            put(k, Vec2::new(0.0, top), room, out);
        }
    } else if kind == "CenterContainer" {
        for k in kids {
            let m = min_of(tree, k, depth + 1, widths);
            put(
                k,
                Vec2::new((size.x - m.x) / 2.0, (size.y - m.y) / 2.0),
                m,
                out,
            );
        }
    } else if kind == "GridContainer" {
        let cols = columns(tree, h);
        let (w, hh) = grid_tracks(tree, h, depth, widths);
        let (hs, vs) = grid_gaps(tree, h);
        for (i, k) in kids.iter().enumerate() {
            let (c, r) = (i % cols, i / cols);
            let x: f32 = w.iter().take(c).sum::<f32>() + hs * c as f32;
            let y: f32 = hh.iter().take(r).sum::<f32>() + vs * r as f32;
            let cell = Vec2::new(
                w.get(c).copied().unwrap_or(0.0),
                hh.get(r).copied().unwrap_or(0.0),
            );
            let m = min_of(tree, *k, depth + 1, widths);
            let fx = flags(tree, *k, "size_flags_horizontal");
            let fy = flags(tree, *k, "size_flags_vertical");
            let (px, sx) = across(fx, cell.x, m.x);
            let (py, sy) = across(fy, cell.y, m.y);
            put(*k, Vec2::new(x + px, y + py), Vec2::new(sx, sy), out);
        }
    } else {
        // Not a container: the children keep their own rectangles.
        for k in kids {
            let own = anchored_rect(tree, k, size, min_of(tree, k, depth + 1, widths));
            put(k, own.position, own.size, out);
        }
    }
}

/// What else says where a control on its anchors goes: all that `anchors_preset` starts over.
pub const PLACING: [&str; 9] = [
    "anchor_left",
    "anchor_top",
    "anchor_right",
    "anchor_bottom",
    "offset_left",
    "offset_top",
    "offset_right",
    "offset_bottom",
    "position",
];

/// The anchors a control has, across and down: where each edge is, from 0 to 1 of its room.
type Anchors = ([f32; 2], [f32; 2]);

/// The anchors of an `anchors_preset`, in the order the class lists them.
fn preset(which: i64) -> Option<Anchors> {
    let (near, middle, far, whole) = ([0.0, 0.0], [0.5, 0.5], [1.0, 1.0], [0.0, 1.0]);
    Some(match which {
        0 => (near, near),
        1 => (far, near),
        2 => (near, far),
        3 => (far, far),
        4 => (near, middle),
        5 => (middle, near),
        6 => (far, middle),
        7 => (middle, far),
        8 => (middle, middle),
        9 => (near, whole),
        10 => (whole, near),
        11 => (far, whole),
        12 => (whole, far),
        13 => (middle, whole),
        14 => (whole, middle),
        15 => (whole, whole),
        _ => return None,
    })
}

/// One axis of a control placed by its anchors.
struct Edges {
    anchors: [f32; 2],
    /// How far each edge is from its anchor, when either says.
    offsets: Option<[f32; 2]>,
    size: f32,
    min: f32,
    /// The side a control too small for what it holds grows to: 0 back, 2 both.
    grow: i64,
}

impl Edges {
    /// Where it starts and how long it is in `room`.
    fn within(&self, room: f32) -> (f32, f32) {
        let [near, far] = self.anchors;
        let (start, end) = match self.offsets {
            Some([before, after]) => (near * room + before, far * room + after),
            None if near == far => {
                // Held by one line: against it at the ends, around it in the middle.
                let length = self.size.max(self.min);
                return (near * room - length * near, length);
            }
            None => (near * room, far * room),
        };
        let length = (end - start).max(0.0);
        let short = (self.min - length).max(0.0);
        let back = match self.grow {
            0 => short,
            2 => short / 2.0,
            _ => 0.0,
        };
        (start - back, length + short)
    }
}

/// The rectangle of a control that no container places, inside a parent of `room` size, needing
/// `min`. One with an `anchors_preset`, or any `anchor_*` or `offset_*`, is placed from them: each
/// edge is its anchor times the room plus its offset. Without offsets, an edge both anchors share
/// holds the control by its own `size`. Its `position` moves it from there. Any other control is
/// at its `position`.
fn anchored_rect(tree: &SceneTree, h: Handle<Node>, room: Vec2, min: Vec2) -> Placed {
    let own = own_rect(tree, h);
    let get = |key: &str| tree.property(h, key);
    let picked = match get("anchors_preset") {
        Some(Variant::Int(i)) if *i != 0 => preset(*i),
        _ => None,
    };
    let edges = |anchors: [&str; 2], offsets: [&str; 2], from: [f32; 2], grow, size, min| {
        let [a, b] = anchors.map(get);
        let [before, after] = offsets.map(get);
        let set = [a, b, before, after].iter().any(Option::is_some);
        let or = |v, other| num(v).unwrap_or(other);
        let edges = Edges {
            anchors: [or(a, from[0]), or(b, from[1])],
            offsets: (before.is_some() || after.is_some())
                .then(|| [or(before, 0.0), or(after, 0.0)]),
            size,
            min,
            grow: match get(grow) {
                Some(Variant::Int(i)) => *i,
                _ => 1,
            },
        };
        (set, edges)
    };
    let from = picked.unwrap_or_default();
    let (across_set, across) = edges(
        ["anchor_left", "anchor_right"],
        ["offset_left", "offset_right"],
        from.0,
        "grow_horizontal",
        own.size.x,
        min.x,
    );
    let (down_set, down) = edges(
        ["anchor_top", "anchor_bottom"],
        ["offset_top", "offset_bottom"],
        from.1,
        "grow_vertical",
        own.size.y,
        min.y,
    );
    if picked.is_none() && !across_set && !down_set {
        return own;
    }
    let ((x, width), (y, height)) = (across.within(room.x), down.within(room.y));
    Placed {
        position: Vec2::new(x, y) + own.position,
        size: Vec2::new(width, height),
    }
}

/// The room a control has when no other holds it: the picture of the `SubViewport` it is in, or
/// the whole screen.
fn screen_of(tree: &SceneTree, h: Handle<Node>, out: &Layout) -> Vec2 {
    let mut at = tree.node(h).and_then(Node::parent);
    while let Some(n) = at {
        let Some(node) = tree.node(n) else { break };
        if node.kind() == "SubViewport" {
            return picture_size(tree, n, out);
        }
        at = node.parent();
    }
    tree.screen()
}

/// How big the picture of a `SubViewport` is.
fn picture_size(tree: &SceneTree, viewport: Handle<Node>, out: &Layout) -> Vec2 {
    let holder = tree.node(viewport).and_then(Node::parent);
    let stretched =
        holder.filter(|c| matches!(tree.property(*c, "stretch"), Some(Variant::Bool(true))));
    match stretched.and_then(|c| Some((c, out.get(c)?.size))) {
        Some((c, room)) => {
            let shrink = match tree.property(c, "stretch_shrink") {
                Some(Variant::Int(i)) => (*i).clamp(1, 32) as f32,
                _ => 1.0,
            };
            Vec2::new(room.x / shrink, room.y / shrink)
        }
        None => vec2(tree, viewport, "size").unwrap_or(Vec2::new(512.0, 512.0)),
    }
}

/// Offset and length across a track of `room`, for a child needing `min` with `flags`.
fn across(flags: i64, room: f32, min: f32) -> (f32, f32) {
    if flags & FILL != 0 {
        (0.0, room.max(min))
    } else if flags & CENTER != 0 {
        ((room - min) / 2.0, min)
    } else if flags & END != 0 {
        (room - min, min)
    } else {
        (0.0, min)
    }
}

/// Places one child at a position with a size.
type Put<'a> = dyn FnMut(Handle<Node>, Vec2, Vec2, &mut Layout) + 'a;

#[allow(clippy::too_many_arguments)]
fn box_layout(
    tree: &SceneTree,
    h: Handle<Node>,
    kids: &[Handle<Node>],
    size: Vec2,
    out: &mut Layout,
    depth: usize,
    widths: &Widths,
    put: &mut Put,
) {
    let vertical = vertical(tree, h);
    let sep = constant(tree, h, "separation", 4.0).max(0.0);
    let (main_room, cross_room) = if vertical {
        (size.y, size.x)
    } else {
        (size.x, size.y)
    };
    let (main_key, cross_key) = if vertical {
        ("size_flags_vertical", "size_flags_horizontal")
    } else {
        ("size_flags_horizontal", "size_flags_vertical")
    };
    let mins: Vec<Vec2> = kids
        .iter()
        .map(|k| min_of(tree, *k, depth + 1, widths))
        .collect();
    let main_of = |m: Vec2| if vertical { m.y } else { m.x };
    let cross_of = |m: Vec2| if vertical { m.x } else { m.y };
    let gaps = sep * kids.len().saturating_sub(1) as f32;
    let used: f32 = mins.iter().map(|m| main_of(*m)).sum::<f32>() + gaps;
    let spare = (main_room - used).max(0.0);
    let expanding: Vec<bool> = kids
        .iter()
        .map(|k| flags(tree, *k, main_key) & EXPAND != 0)
        .collect();
    let total: f32 = kids
        .iter()
        .zip(&expanding)
        .filter(|(_, e)| **e)
        .map(|(k, _)| stretch(tree, *k))
        .sum();
    let start = if total > 0.0 {
        0.0
    } else {
        match tree.property(h, "alignment") {
            Some(Variant::Int(1)) => spare / 2.0,
            Some(Variant::Int(2)) => spare,
            _ => 0.0,
        }
    };
    let mut cursor = start;
    for (i, k) in kids.iter().enumerate() {
        let min = mins.get(i).copied().unwrap_or(Vec2::ZERO);
        let mut main = main_of(min);
        if expanding.get(i).copied().unwrap_or(false) && total > 0.0 {
            main += spare * stretch(tree, *k) / total;
        }
        let (offset, cross) = across(flags(tree, *k, cross_key), cross_room, cross_of(min));
        let (p, s) = if vertical {
            (Vec2::new(offset, cursor), Vec2::new(cross, main))
        } else {
            (Vec2::new(cursor, offset), Vec2::new(main, cross))
        };
        put(*k, p, s, out);
        cursor += main + sep;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vec(x: f32, y: f32) -> Variant {
        Variant::Vec2(Vec2::new(x, y))
    }

    fn scene(kind: &str, size: (f32, f32)) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("Root", kind).unwrap();
        let r = t.root();
        t.set_property(r, "size", vec(size.0, size.1)).unwrap();
        (t, r)
    }

    fn child(t: &mut SceneTree, parent: Handle<Node>, name: &str, min: (f32, f32)) -> Handle<Node> {
        let c = t.add_child(parent, name, "Control").unwrap();
        t.set_property(c, "custom_minimum_size", vec(min.0, min.1))
            .unwrap();
        c
    }

    fn at(l: &Layout, h: Handle<Node>) -> (f32, f32, f32, f32) {
        let p = l.get(h).unwrap();
        (p.position.x, p.position.y, p.size.x, p.size.y)
    }

    #[test]
    fn a_control_turns_and_grows_about_its_pivot() {
        let (mut t, r) = scene("Control", (40.0, 20.0));
        t.set_property(r, "position", vec(100.0, 50.0)).unwrap();
        t.set_property(r, "scale", vec(2.0, 2.0)).unwrap();
        let corner = |t: &SceneTree| local_transform(t, Some(&layout(t)), r).origin;
        assert_eq!(corner(&t), Vec2::new(100.0, 50.0));
        t.set_property(r, "pivot_offset", vec(10.0, 0.0)).unwrap();
        assert_eq!(corner(&t), Vec2::new(90.0, 50.0));
        // Half its size further along.
        t.set_property(r, "pivot_offset_ratio", vec(0.5, 0.5))
            .unwrap();
        assert_eq!(corner(&t), Vec2::new(70.0, 40.0));
    }

    #[test]
    fn a_container_holds_its_controls_and_nothing_else_does() {
        let (mut t, r) = scene("VBoxContainer", (100.0, 100.0));
        let inside = t.add_child(r, "Panel", "Panel").unwrap();
        let deeper = t.add_child(inside, "Text", "Label").unwrap();
        let sprite = t.add_child(r, "Sprite", "Sprite2D").unwrap();
        assert!(is_held(&t, inside));
        assert!(!is_held(&t, r) && !is_held(&t, deeper) && !is_held(&t, sprite));
    }

    #[test]
    fn anchors_and_offsets_place_a_control_inside_its_parent() {
        let (mut t, r) = scene("Control", (200.0, 100.0));
        let c = t.add_child(r, "Full", "Control").unwrap();
        t.set_property(c, "anchor_right", Variant::Float(1.0))
            .unwrap();
        t.set_property(c, "anchor_bottom", Variant::Float(1.0))
            .unwrap();
        t.set_property(c, "offset_left", Variant::Float(10.0))
            .unwrap();
        t.set_property(c, "offset_top", Variant::Float(5.0))
            .unwrap();
        let corner = t.add_child(r, "Corner", "Control").unwrap();
        t.set_property(corner, "anchor_left", Variant::Float(1.0))
            .unwrap();
        t.set_property(corner, "anchor_right", Variant::Float(1.0))
            .unwrap();
        t.set_property(corner, "offset_left", Variant::Float(-40.0))
            .unwrap();
        t.set_property(corner, "offset_bottom", Variant::Float(20.0))
            .unwrap();
        let bad = t.add_child(r, "Bad", "Control").unwrap();
        t.set_property(bad, "offset_right", Variant::Float(f64::NAN))
            .unwrap();
        let l = layout(&t);
        assert_eq!(at(&l, c), (10.0, 5.0, 190.0, 95.0));
        assert_eq!(at(&l, corner), (160.0, 0.0, 40.0, 20.0));
        assert_eq!(at(&l, bad), (0.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn a_preset_holds_a_control_of_its_own_size_to_the_screen() {
        let mut t = SceneTree::new("Root", "Node2D").unwrap();
        t.set_screen(Vec2::new(800.0, 400.0));
        let r = t.root();
        let c = t.add_child(r, "C", "Button").unwrap();
        t.set_property(c, "size", vec(200.0, 100.0)).unwrap();
        for (which, wanted) in [
            (0, (0.0, 0.0, 200.0, 100.0)),
            (1, (600.0, 0.0, 200.0, 100.0)),
            (3, (600.0, 300.0, 200.0, 100.0)),
            (4, (0.0, 150.0, 200.0, 100.0)),
            (7, (300.0, 300.0, 200.0, 100.0)),
            (8, (300.0, 150.0, 200.0, 100.0)),
            (11, (600.0, 0.0, 200.0, 400.0)),
            (12, (0.0, 300.0, 800.0, 100.0)),
            (13, (300.0, 0.0, 200.0, 400.0)),
            (15, (0.0, 0.0, 800.0, 400.0)),
            (99, (0.0, 0.0, 200.0, 100.0)),
        ] {
            t.set_property(c, "anchors_preset", Variant::Int(which))
                .unwrap();
            assert_eq!(at(&layout(&t), c), wanted, "{which}");
        }
        // The position moves it from there, and a bigger screen takes it along.
        t.set_property(c, "anchors_preset", Variant::Int(3))
            .unwrap();
        t.set_property(c, "position", vec(-10.0, -20.0)).unwrap();
        t.set_screen(Vec2::new(1000.0, 500.0));
        assert_eq!(at(&layout(&t), c), (790.0, 380.0, 200.0, 100.0));
    }

    #[test]
    fn a_control_too_small_for_its_content_grows_the_way_it_says() {
        let mut t = SceneTree::new("Root", "CanvasLayer").unwrap();
        t.set_screen(Vec2::new(800.0, 400.0));
        let r = t.root();
        let c = child(&mut t, r, "C", (100.0, 40.0));
        for key in ["anchor_left", "anchor_right"] {
            t.set_property(c, key, Variant::Float(0.5)).unwrap();
        }
        t.set_property(c, "offset_left", Variant::Float(0.0))
            .unwrap();
        for (grow, x) in [(0, 300.0), (1, 400.0), (2, 350.0)] {
            t.set_property(c, "grow_horizontal", Variant::Int(grow))
                .unwrap();
            assert_eq!(at(&layout(&t), c), (x, 0.0, 100.0, 40.0));
        }
    }

    #[test]
    fn a_control_in_a_viewport_is_held_to_its_picture() {
        let (mut t, r) = scene("SubViewportContainer", (600.0, 300.0));
        let view = t.add_child(r, "View", "SubViewport").unwrap();
        let c = t.add_child(view, "C", "Control").unwrap();
        t.set_property(c, "anchors_preset", Variant::Int(15))
            .unwrap();
        assert_eq!(at(&layout(&t), c), (0.0, 0.0, 512.0, 512.0));
        t.set_property(r, "stretch", Variant::Bool(true)).unwrap();
        t.set_property(r, "stretch_shrink", Variant::Int(2))
            .unwrap();
        assert_eq!(at(&layout(&t), c), (0.0, 0.0, 300.0, 150.0));
    }

    #[test]
    fn a_control_outside_a_container_keeps_its_own_rectangle() {
        let (mut t, r) = scene("Control", (200.0, 100.0));
        t.set_property(r, "position", vec(5.0, 6.0)).unwrap();
        let l = layout(&t);
        assert_eq!(at(&l, r), (5.0, 6.0, 200.0, 100.0));
    }

    #[test]
    fn a_vertical_box_stacks_children_with_the_separation_and_fills_across() {
        let (mut t, r) = scene("VBoxContainer", (100.0, 200.0));
        let a = child(&mut t, r, "A", (10.0, 20.0));
        let b = child(&mut t, r, "B", (30.0, 40.0));
        let l = layout(&t);
        assert_eq!(at(&l, a), (0.0, 0.0, 100.0, 20.0));
        assert_eq!(at(&l, b), (0.0, 24.0, 100.0, 40.0));
        t.set_property(r, "theme_override_constants/separation", Variant::Int(10))
            .unwrap();
        assert_eq!(at(&layout(&t), b).1, 30.0);
    }

    #[test]
    fn expanding_children_share_the_spare_room_by_ratio() {
        let (mut t, r) = scene("HBoxContainer", (200.0, 50.0));
        let a = child(&mut t, r, "A", (20.0, 10.0));
        let b = child(&mut t, r, "B", (20.0, 10.0));
        let c = child(&mut t, r, "C", (20.0, 10.0));
        for k in [b, c] {
            t.set_property(k, "size_flags_horizontal", Variant::Int(FILL | EXPAND))
                .unwrap();
        }
        t.set_property(c, "size_flags_stretch_ratio", Variant::Float(3.0))
            .unwrap();
        let l = layout(&t);
        // 200 - 3*20 - 2*4 = 132 spare: B gets 33, C gets 99.
        assert_eq!(at(&l, a), (0.0, 0.0, 20.0, 50.0));
        assert_eq!(at(&l, b), (24.0, 0.0, 53.0, 50.0));
        assert_eq!(at(&l, c), (81.0, 0.0, 119.0, 50.0));
    }

    #[test]
    fn alignment_moves_a_box_that_does_not_expand() {
        let (mut t, r) = scene("HBoxContainer", (100.0, 20.0));
        let a = child(&mut t, r, "A", (20.0, 10.0));
        t.set_property(r, "alignment", Variant::Int(1)).unwrap();
        assert_eq!(at(&layout(&t), a).0, 40.0);
        t.set_property(r, "alignment", Variant::Int(2)).unwrap();
        assert_eq!(at(&layout(&t), a).0, 80.0);
    }

    #[test]
    fn size_flags_across_centre_or_end_a_child() {
        let (mut t, r) = scene("VBoxContainer", (100.0, 100.0));
        let a = child(&mut t, r, "A", (20.0, 10.0));
        t.set_property(a, "size_flags_horizontal", Variant::Int(CENTER))
            .unwrap();
        assert_eq!(at(&layout(&t), a), (40.0, 0.0, 20.0, 10.0));
        t.set_property(a, "size_flags_horizontal", Variant::Int(END))
            .unwrap();
        assert_eq!(at(&layout(&t), a), (80.0, 0.0, 20.0, 10.0));
    }

    #[test]
    fn margin_panel_and_centre_containers() {
        let (mut t, r) = scene("MarginContainer", (100.0, 100.0));
        for (k, v) in [
            ("margin_left", 10),
            ("margin_top", 20),
            ("margin_right", 30),
        ] {
            t.set_property(r, &format!("theme_override_constants/{k}"), Variant::Int(v))
                .unwrap();
        }
        let a = child(&mut t, r, "A", (1.0, 1.0));
        assert_eq!(at(&layout(&t), a), (10.0, 20.0, 60.0, 80.0));

        let (mut t, r) = scene("CenterContainer", (100.0, 50.0));
        let a = child(&mut t, r, "A", (20.0, 10.0));
        assert_eq!(at(&layout(&t), a), (40.0, 20.0, 20.0, 10.0));

        let (mut t, r) = scene("PanelContainer", (100.0, 50.0));
        let a = child(&mut t, r, "A", (1.0, 1.0));
        assert_eq!(at(&layout(&t), a), (0.0, 0.0, 100.0, 50.0));
    }

    #[test]
    fn a_grid_sizes_columns_and_rows_to_their_widest_and_tallest() {
        let (mut t, r) = scene("GridContainer", (200.0, 200.0));
        t.set_property(r, "columns", Variant::Int(2)).unwrap();
        let a = child(&mut t, r, "A", (10.0, 10.0));
        let b = child(&mut t, r, "B", (30.0, 20.0));
        let c = child(&mut t, r, "C", (20.0, 5.0));
        let l = layout(&t);
        assert_eq!(at(&l, a), (0.0, 0.0, 20.0, 20.0));
        assert_eq!(at(&l, b), (24.0, 0.0, 30.0, 20.0));
        assert_eq!(at(&l, c), (0.0, 24.0, 20.0, 5.0));
    }

    #[test]
    fn nested_containers_report_their_minimum_to_the_parent() {
        let (mut t, r) = scene("HBoxContainer", (300.0, 100.0));
        let inner = t.add_child(r, "Inner", "VBoxContainer").unwrap();
        child(&mut t, inner, "A", (50.0, 10.0));
        child(&mut t, inner, "B", (30.0, 10.0));
        let after = child(&mut t, r, "After", (5.0, 5.0));
        let l = layout(&t);
        assert_eq!(at(&l, inner), (0.0, 0.0, 50.0, 100.0));
        assert_eq!(at(&l, after).0, 54.0);
    }

    #[test]
    fn a_label_and_a_button_need_room_for_their_text() {
        let (mut t, r) = scene("VBoxContainer", (300.0, 300.0));
        let l1 = t.add_child(r, "L", "Label").unwrap();
        t.set_property(l1, "text", Variant::Str("Hola".into()))
            .unwrap();
        let b = t.add_child(r, "B", "Button").unwrap();
        t.set_property(b, "text", Variant::Str("Jugar".into()))
            .unwrap();
        let l = layout(&t);
        assert_eq!(l.get(l1).unwrap().size.y, 20.0);
        assert!(l.get(b).unwrap().size.y > 20.0);
        let empty = t.add_child(r, "E", "Label").unwrap();
        assert_eq!(layout(&t).get(empty).unwrap().size, Vec2::new(300.0, 0.0));
    }

    #[test]
    fn hidden_children_take_no_room_and_hostile_values_are_tamed() {
        let (mut t, r) = scene("VBoxContainer", (100.0, 100.0));
        let a = child(&mut t, r, "A", (10.0, 10.0));
        let b = child(&mut t, r, "B", (10.0, 10.0));
        t.set_property(a, "visible", Variant::Bool(false)).unwrap();
        assert_eq!(at(&layout(&t), b).1, 0.0);
        t.set_property(b, "custom_minimum_size", vec(f32::NAN, f32::INFINITY))
            .unwrap();
        t.set_property(r, "columns", Variant::Int(i64::MAX))
            .unwrap();
        t.set_property(
            r,
            "theme_override_constants/separation",
            Variant::Float(f64::NAN),
        )
        .unwrap();
        let l = layout(&t);
        assert!(l.get(b).unwrap().size.x.is_finite());
    }

    #[test]
    fn deep_nesting_stops() {
        let mut t = SceneTree::new("Root", "VBoxContainer").unwrap();
        let mut p = t.root();
        for i in 0..500 {
            match t.add_child(p, &format!("N{i}"), "VBoxContainer") {
                Ok(c) => p = c,
                Err(_) => break,
            }
        }
        assert!(layout(&t).len() > 10);
    }
}

#[cfg(test)]
mod wrapping_tests {
    use super::*;

    #[test]
    fn a_wrapping_label_is_as_tall_as_its_lines_and_pushes_the_next_control_down() {
        let mut t = SceneTree::new("Root", "VBoxContainer").unwrap();
        let root = t.root();
        t.set_property(root, "size", Variant::Vec2(Vec2::new(96.0, 400.0)))
            .unwrap();
        let label = t.add_child(root, "Text", "Label").unwrap();
        // Twelve characters fit across 96 units at 8 units each (0.75 of a 10.66 size).
        t.set_property(label, "font_size", Variant::Float(32.0 / 3.0))
            .unwrap();
        t.set_property(label, "autowrap_mode", Variant::Int(2))
            .unwrap();
        t.set_property(label, "text", Variant::Str("aaaa bbbb cccc dddd".into()))
            .unwrap();
        let after = t.add_child(root, "After", "Control").unwrap();
        let l = layout(&t);
        let label = l.get(label).unwrap();
        assert_eq!(label.size.x, 96.0);
        assert!(
            (label.size.y - 2.0 * 32.0 / 3.0 * 1.25).abs() < 0.01,
            "{label:?}"
        );
        assert!(l.get(after).unwrap().position.y >= label.size.y);
    }
}
