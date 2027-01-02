// SPDX-License-Identifier: MIT
//! Interface controls answering the mouse and the keyboard: the `BaseButton` family (`Button`,
//! `CheckBox`, `CheckButton`, `LinkButton`...), sliders (`HSlider`, `VSlider`), one-line text
//! fields (`LineEdit`), text of several lines (`TextEdit`), numbers (`SpinBox`), drop-downs (`OptionButton`, `MenuButton`), scrolled views (`ScrollContainer`), split views (`SplitContainer`), pages with tabs (`TabContainer`) and
//! lists (`ItemList`) and trees (`Tree`).
//!
//! The left mouse button acts on the topmost enabled, visible control under the pointer. Properties:
//!
//! | Property | Meaning |
//! |---|---|
//! | `disabled` | A button that ignores the mouse and keyboard, `false` by default |
//! | `editable` | `false` makes a slider or a field ignore them, `true` by default |
//! | `toggle_mode` | Whether a click flips the button between on and off; `true` by default for `CheckBox` and `CheckButton`, `false` for the rest |
//! | `button_pressed` | Whether it looks pressed: held down while a click is under way, or on in toggle mode; written by the runtime (a script or the scene may also set a toggle) |
//! | `value` | A slider's value, between `min_value` and `max_value` in steps of `step` |
//! | `text`, `caret_column`, `max_length` | A field's text, the character its caret is before, and the most characters it takes (0: no limit of its own) |
//! | `selection_column`, `selection_line` | Where the selection of a text started (it ends at the caret), -1 with none; written by the runtime. `selecting_enabled` turns it off, and with `select_all_on_focus` the keyboard selects all of a text it reaches |
//! | `scroll_column` | The first letter a field shows |
//! | `scroll_vertical`, `scroll_horizontal` | How far a scrolled view or a list is moved; the wheel and the bars write them |
//! | `split_offset`, `dragging_enabled` | How far a split's grip is from its place, written when it is dragged, and whether it can be |
//! | `follow_focus` | Whether a scrolled view moves to show the control the keyboard focuses, `false` by default |
//! | `current_tab` | The page of a `TabContainer` that shows |
//! | `popup/item_<n>/text`, `.../disabled`, `.../id`, `.../separator`, `.../checkable`, `.../checked` | The rows of a drop-down |
//! | `popup/item_<n>/submenu` | The name of the `PopupMenu` inside a `MenuButton` that the row opens; its rows are `item_<n>/…` and can open others the same way |
//! | `popup_open`, `popup_row`, `popup_scroll`, `popup_offset` | Whether a drop-down is open, the row marked, how far it is scrolled, and how far it is from its usual place to fit in what shows, written by the runtime |
//! | `item_count`, `item_<n>/text`, `selected` | A list's rows and the one picked (-1: none), written by the runtime |
//! | `item_<n>/level`, `item_<n>/collapsed` | How deep a row of a tree is, and whether what is inside it is hidden, written by the runtime |
//! | `caret_line` | The line a `TextEdit` has its caret in |
//! | `grip_hovered` | Whether the pointer is over a split's grip, written by the runtime |
//! | `hovered` | Whether the pointer is over it, written by the runtime |
//! | `focus_mode` | `0` keeps keyboard focus away from it; any other value (the default is `2`) lets it take focus |
//! | `focused` | Whether it has keyboard focus, written by the runtime |
//!
//! Keyboard: `Tab`, `ArrowDown` and `ArrowRight` move focus to the next focusable control in tree
//! order, `ArrowUp` and `ArrowLeft` to the previous one (both wrap round); `Enter` and `Space`
//! click the focused button. A focused slider keeps the arrows along its own axis to change its
//! value, and a focused field keeps left, right, `Home`, `End`, `Backspace` and `Delete` to edit;
//! held keys repeat. Focused tabs keep left and right to change page, and a focused list keeps up,
//! down, `Home` and `End` to move through its rows; a tree also left and right, which fold and unfold.
//! A `TextEdit` keeps every arrow and `Enter`, and `Tab` leaves it. The wheel moves the innermost view under the
//! pointer that can still go that way. Clicking a control focuses it, and clicking elsewhere takes focus from a
//! field. A control that is hidden, disabled or removed loses focus.
//!
//! `mouse_filter` says whether a control keeps the mouse from what is behind it (0), or lets it through
//! (2); a `Panel` and a `PanelContainer` keep it unless told otherwise. A control with a `tooltip_text`
//! shows it when the pointer rests on it. The arrows go to the nearest control on their side, or to the
//! one that `focus_neighbor_left`, `_top`, `_right` or `_bottom` names; `Tab` goes to `focus_next` and
//! back to `focus_previous`. The cross, the left stick and the two first buttons of a pad do as the
//! arrows, `Enter` and `Escape`; they take a first control only in a game that does not use the cross.
//!
//! What happened is reported to the control's own script: `_mouse_entered()`, `_mouse_exited()`,
//! `_focus_entered()`, `_focus_exited()`, `_pressed()`, `_toggled(on)`,
//! `_value_changed(value)`, `_text_changed(text)`, `_item_collapsed(row)` (folded or unfolded), `_text_submitted(text)` (`Enter`),
//! `_id_pressed(id)` (a `MenuButton`, or the `PopupMenu` of the submenu when it has a script), `_tab_changed(tab)`, `_dragged(offset)`, `_folding_changed(folded)`, `_item_selected(row)`, `_meta_clicked(meta)` (a `[url]` of a `RichTextLabel`) and `_item_activated(row)` (`Enter`). A value a
//! script sets itself is not reported. The place of a control is its laid-out one (see `orbe-ui`)
//! turned, sized and moved with its ancestors, so it answers where it is drawn. A text's caret, selection and history are in `fields` and `writing`.

use crate::dropdown::{close, Open};
use crate::fields::{self, Field, Measure};
use crate::picker::Picking;
use crate::reach::{self, Hint, Search, CURSORS};
use crate::rows;
use crate::writing::{History, Mods};
use orbe_core::{Handle, Variant};
use orbe_input::{Input, InputState};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};
use std::collections::HashSet;

/// The mouse button that clicks.
pub(crate) const CLICK: Input = Input::MouseButton(0);
/// How far one notch of a mouse wheel scrolls.
const NOTCH: f32 = 40.0;
/// Where the pointer is to a control that has no size on the screen.
pub(crate) const FAR: Vec2 = Vec2::new(-1.0e9, -1.0e9);
/// Seconds between the clicks of a double click, and how far apart they may be.
const AGAIN: (f64, f32) = (0.4, 4.0);
/// Seconds a key is held before it repeats, and between repeats.
const REPEAT: (f64, f64) = (0.4, 0.04);
/// Keys that act again while they are held.
const REPEATING: [&str; 10] = [
    "Backspace",
    "Delete",
    "ArrowLeft",
    "ArrowRight",
    "ArrowUp",
    "ArrowDown",
    "PageUp",
    "PageDown",
    "Z",
    "Y",
];

/// Something a control reports to its own script.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Signal {
    /// The control.
    pub node: Handle<Node>,
    /// The function to call.
    pub name: &'static str,
    /// Its argument, if it takes one.
    pub arg: Option<Variant>,
}

/// The keys that go with others.
pub(crate) const HELD: [&str; 4] = ["Shift", "Control", "Alt", "Super"];

/// Which of [`HELD`] are down.
pub(crate) fn held(input: &InputState) -> [bool; HELD.len()] {
    HELD.map(|k| input.held(key(k)))
}

/// What the player did since the last update.
pub(crate) struct Frame<'a> {
    /// Keys and mouse buttons.
    pub input: &'a InputState,
    /// Where the pointer is in the scene.
    pub pointer: Vec2,
    /// Where the pointer is on the screen, for the controls of a canvas layer.
    pub screen: Vec2,
    /// What was typed.
    pub typed: &'a str,
    /// How far the wheel turned: positive shows what is further down or right.
    pub wheel: Vec2,
    /// Seconds since the last update.
    pub dt: f64,
    /// Whether what is selected is to be taken away: it was cut.
    pub cut: bool,
    /// Which of [`HELD`] were down when a key or button went down since the last update. A quick
    /// press can come and go, with the keys that go with it, before the game sees it.
    pub chord: Option<[bool; HELD.len()]>,
    /// The part of the scene that shows.
    pub seen: Option<(Vec2, Vec2)>,
    /// The widths of the letters as they are drawn.
    pub measure: Measure<'a>,
    /// The nodes that do not move on, and so do not answer.
    pub still: &'a HashSet<Handle<Node>>,
    /// Whether the cross of a pad is free to take a first control: the game does not use it.
    pub cross: bool,
}

/// Clicks in a row at one place.
struct Clicks {
    node: Handle<Node>,
    at: Vec2,
    age: f64,
    count: u32,
}

/// The controls of a running game.
#[derive(Default)]
pub(crate) struct Controls {
    /// The control a click or drag started on.
    pressing: Option<Handle<Node>>,
    /// The scroll bar or grip being dragged: whether it moves up and down, and how far into it the
    /// pointer took it.
    bar: Option<(bool, f32)>,
    /// The drop-down that is open.
    open: Option<Open>,
    /// The colour panel that is open.
    picking: Option<Picking>,
    /// The number being typed into, until it is taken in.
    typing: Option<Handle<Node>>,
    /// The control with keyboard focus.
    focus: Option<Handle<Node>>,
    /// The key being held and the seconds until it acts again.
    repeat: Option<(&'static str, f64)>,
    /// The last clicks on a text.
    clicks: Option<Clicks>,
    /// Where the selection being dragged started.
    grab: Option<usize>,
    /// The link the click started on.
    link: Option<String>,
    /// What can be undone in the text written last.
    history: History,
    /// The control that was last told it has the keyboard.
    told_focus: Option<Handle<Node>>,
    /// The controls the pointer is over.
    over: HashSet<Handle<Node>>,
    /// The control that answers the pointer.
    top: Option<Handle<Node>>,
    /// Where the left stick of a pad is pushed, as an arrow.
    stick: Option<&'static str>,
    hint: Hint,
    /// Which of [`CURSORS`] the pointer looks like.
    cursor: usize,
}

/// What a pad does as a key does: its cross and its two first buttons.
const PAD_KEYS: [(&str, u8); 6] = [
    ("ArrowUp", 11),
    ("ArrowDown", 12),
    ("ArrowLeft", 13),
    ("ArrowRight", 14),
    ("Enter", 0),
    ("Escape", 1),
];

/// The arrow a stick at `(x, y)` stands for.
fn pushed(x: f32, y: f32) -> Option<&'static str> {
    match (x.abs() > y.abs(), x.abs().max(y.abs()) > 0.6) {
        (_, false) => None,
        (true, _) if x < 0.0 => Some("ArrowLeft"),
        (true, _) => Some("ArrowRight"),
        (false, _) if y < 0.0 => Some("ArrowUp"),
        (false, _) => Some("ArrowDown"),
    }
}

/// Whether the key, or the part of a pad that does as it does, is held or just went down.
fn down(input: &InputState, name: &str, now: bool) -> bool {
    let pad = PAD_KEYS.iter().find(|(k, _)| *k == name);
    let is = |i: Input| {
        if now {
            input.went_down(i)
        } else {
            input.held(i)
        }
    };
    is(key(name)) || pad.is_some_and(|(_, b)| is(Input::PadButton(*b)))
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Button,
    Slider {
        vertical: bool,
    },
    Bar {
        vertical: bool,
    },
    Field,
    Number,
    Scroll,
    Tabs,
    List {
        folds: bool,
    },
    Area,
    Split,
    Dialog,
    Fold,
    Picker,
    /// A text with links.
    Rich,
    /// It only keeps the mouse from what is behind it.
    Wall,
}

fn kind_of(tree: &SceneTree, h: Handle<Node>) -> Option<Kind> {
    let kind = tree.node(h)?.kind();
    match kind {
        "HSlider" => Some(Kind::Slider { vertical: false }),
        "VSlider" => Some(Kind::Slider { vertical: true }),
        "HScrollBar" => Some(Kind::Bar { vertical: false }),
        "VScrollBar" => Some(Kind::Bar { vertical: true }),
        "LineEdit" => Some(Kind::Field),
        "SpinBox" => Some(Kind::Number),
        "ScrollContainer" => Some(Kind::Scroll),
        "TabContainer" | "TabBar" => Some(Kind::Tabs),
        "ItemList" => Some(Kind::List { folds: false }),
        "Tree" => Some(Kind::List { folds: true }),
        "TextEdit" | "CodeEdit" => Some(Kind::Area),
        "AcceptDialog" | "ConfirmationDialog" | "Popup" | "PopupPanel" => Some(Kind::Dialog),
        "FoldableContainer" => Some(Kind::Fold),
        "ColorPicker" => Some(Kind::Picker),
        "RichTextLabel" => (!orbe_ui::Rich::read(tree, h).links.is_empty()).then_some(Kind::Rich),
        // Its titles press like buttons.
        "MenuBar" => Some(Kind::Button),
        _ if orbe_classes::is_a(kind, "SplitContainer") => Some(Kind::Split),
        _ if orbe_classes::is_a(kind, "BaseButton") => Some(Kind::Button),
        _ => reach::is_wall(tree, h).then_some(Kind::Wall),
    }
}

/// Whether the control answers at all.
fn enabled(tree: &SceneTree, h: Handle<Node>) -> bool {
    match kind_of(tree, h) {
        Some(Kind::Button) => !flag(tree, h, "disabled"),
        Some(
            Kind::Scroll
            | Kind::Tabs
            | Kind::List { .. }
            | Kind::Area
            | Kind::Bar { .. }
            | Kind::Dialog
            | Kind::Fold
            | Kind::Rich
            | Kind::Wall,
        ) => true,
        Some(Kind::Split) => {
            !flag(tree, h, "collapsed")
                && !matches!(
                    tree.property(h, "dragging_enabled"),
                    Some(Variant::Bool(false))
                )
        }
        Some(_) => !matches!(tree.property(h, "editable"), Some(Variant::Bool(false))),
        None => false,
    }
}

fn toggles(tree: &SceneTree, h: Handle<Node>) -> bool {
    match tree.property(h, "toggle_mode") {
        Some(Variant::Bool(b)) => *b,
        _ => matches!(
            tree.node(h).map(Node::kind),
            Some("CheckBox" | "CheckButton")
        ),
    }
}

fn click(tree: &mut SceneTree, h: Handle<Node>, out: &mut Vec<Signal>) {
    out.push(Signal {
        node: h,
        name: "_pressed",
        arg: None,
    });
    if toggles(tree, h) {
        let on = Variant::Bool(!flag(tree, h, "button_pressed"));
        let _ = tree.set_property(h, "button_pressed", on.clone());
        out.push(Signal {
            node: h,
            name: "_toggled",
            arg: Some(on),
        });
    }
}

/// Folds or unfolds a `FoldableContainer`.
fn fold(tree: &mut SceneTree, h: Handle<Node>, out: &mut Vec<Signal>) {
    let folded = Variant::Bool(!orbe_ui::is_folded(tree, h));
    let _ = tree.set_property(h, "folded", folded.clone());
    out.push(Signal {
        node: h,
        name: "_folding_changed",
        arg: Some(folded),
    });
}

/// Gives a slider a value and reports it when it is a new one.
fn set_value(tree: &mut SceneTree, h: Handle<Node>, value: f64, out: &mut Vec<Signal>) {
    if orbe_ui::Range::read(tree, h).value == value {
        return;
    }
    let value = Variant::Float(value);
    let _ = tree.set_property(h, "value", value.clone());
    out.push(Signal {
        node: h,
        name: "_value_changed",
        arg: Some(value),
    });
}

/// How much of its range a scroll bar shows at once, and moves by beside its thumb.
fn page_of(tree: &SceneTree, h: Handle<Node>) -> f64 {
    let r = orbe_ui::Range::read(tree, h);
    let page = match tree.property(h, "page") {
        Some(Variant::Float(f)) if f.is_finite() => *f,
        Some(Variant::Int(i)) => *i as f64,
        _ => 0.0,
    };
    page.clamp(0.0, r.max - r.min)
}

/// The button of the dialog `h` at `p` from its corner: 1 OK, 2 Cancel, 0 none.
fn dialog_button(tree: &SceneTree, h: Handle<Node>, size: Vec2, p: Vec2) -> i64 {
    let kind = tree.node(h).map_or("", Node::kind);
    let (ok, cancel) = orbe_ui::dialog_buttons(kind, size);
    let on = |[x, y, w, height]: [f32; 4]| p.x >= x && p.y >= y && p.x < x + w && p.y < y + height;
    match () {
        () if on(ok) => 1,
        () if cancel.is_some_and(on) => 2,
        () => 0,
    }
}

/// Whether the mouse was pressed this frame outside `h`.
fn pressed_outside(tree: &SceneTree, h: Handle<Node>, frame: &Frame) -> bool {
    if !frame.input.went_down(CLICK) {
        return false;
    }
    let layout = orbe_ui::layout(tree);
    layout.get(h).is_some() && !frame.over(tree, &layout, h)
}

/// Closes the dialog `h` and says how it was answered.
fn answer(tree: &mut SceneTree, h: Handle<Node>, accepted: bool, out: &mut Vec<Signal>) {
    let _ = tree.set_property(h, "visible", Variant::Bool(false));
    out.push(Signal {
        node: h,
        name: if accepted { "_confirmed" } else { "_canceled" },
        arg: None,
    });
}

/// The dialog that shows, if one does: it takes every answer until it is closed.
fn dialog(tree: &SceneTree, frame: &Frame) -> Option<Handle<Node>> {
    let all = tree.subtree(tree.root());
    all.into_iter().rev().find(|h| {
        kind_of(tree, *h) == Some(Kind::Dialog) && !frame.still.contains(h) && !hidden(tree, *h)
    })
}

fn key(name: &str) -> Input {
    Input::Key(orbe_input::key_code(name).unwrap_or(u32::MAX))
}

pub(crate) fn focusable(tree: &SceneTree, h: Handle<Node>) -> bool {
    enabled(tree, h)
        && !matches!(
            kind_of(tree, h),
            Some(Kind::Scroll | Kind::Split | Kind::Dialog | Kind::Rich | Kind::Wall)
        )
        && !hidden(tree, h)
        && !matches!(tree.property(h, "focus_mode"), Some(Variant::Int(0)))
}

fn flag(tree: &SceneTree, h: Handle<Node>, key: &str) -> bool {
    matches!(tree.property(h, key), Some(Variant::Bool(true)))
}

fn kind_name(tree: &SceneTree, h: Handle<Node>) -> &str {
    tree.node(h).map_or("", Node::kind)
}

/// Whether `h` takes no input: it or what holds it is hidden, or it is inside a `SubViewport`,
/// whose picture the pointer does not reach.
pub(crate) fn hidden(tree: &SceneTree, h: Handle<Node>) -> bool {
    let mut at = Some(h);
    let mut guard = 0;
    while let Some(n) = at {
        if !orbe_ui::is_shown(tree, n) || kind_name(tree, n) == "SubViewport" {
            return true;
        }
        guard += 1;
        if guard > 1024 {
            return true;
        }
        at = tree.node(n).and_then(Node::parent);
    }
    false
}

/// Whether everything around `h` that cuts what it holds shows the place the pointer is at.
pub(crate) fn in_view(
    tree: &SceneTree,
    layout: &orbe_ui::Layout,
    h: Handle<Node>,
    frame: &Frame,
) -> bool {
    let mut next = tree.node(h).and_then(Node::parent);
    let mut guard = 0;
    while let Some(n) = next {
        if kind_of(tree, n) == Some(Kind::Scroll) {
            let shown = orbe_ui::scroll(tree, layout, n, &fields::built_in).is_none_or(|s| {
                let p = frame.local(tree, layout, n);
                p.is_some_and(|p| p.x >= 0.0 && p.y >= 0.0 && p.x < s.view.x && p.y < s.view.y)
            });
            if !shown {
                return false;
            }
        }
        if flag(tree, n, "clip_contents") && layout.get(n).is_some() && !frame.over(tree, layout, n)
        {
            return false;
        }
        // What is over a canvas layer does not cut it.
        if orbe_ui::is_canvas_layer(kind_name(tree, n)) {
            return true;
        }
        guard += 1;
        if guard > 1024 {
            return false;
        }
        next = tree.node(n).and_then(Node::parent);
    }
    true
}

pub(crate) fn set_offset(tree: &mut SceneTree, h: Handle<Node>, vertical: bool, offset: f32) {
    let key = if vertical {
        "scroll_vertical"
    } else {
        "scroll_horizontal"
    };
    // Whole units, as scenes keep them.
    let _ = tree.set_property(h, key, Variant::Int(offset.round() as i64));
}

/// Opens a page and reports it when it is another one.
fn open_tab(tree: &mut SceneTree, h: Handle<Node>, tab: usize, out: &mut Vec<Signal>) {
    if tab == orbe_ui::current_tab(tree, h) {
        return;
    }
    let tab = Variant::Int(i64::try_from(tab).unwrap_or(0));
    let _ = tree.set_property(h, "current_tab", tab.clone());
    out.push(Signal {
        node: h,
        name: "_tab_changed",
        arg: Some(tab),
    });
}

/// The offset nearest to `offset` at which a view of `view` shows `length` from `start`.
pub(crate) fn into_view(offset: f32, view: f32, start: f32, length: f32) -> f32 {
    // When it does not fit, its start is what shows.
    offset.max((start + length - view).ceil()).min(start)
}

/// Moves the scrolled views round `h` that follow the focus so that it shows.
fn follow(tree: &mut SceneTree, h: Handle<Node>) {
    let mut next = tree.node(h).and_then(Node::parent);
    let mut guard = 0;
    while let Some(n) = next {
        if kind_of(tree, n) == Some(Kind::Scroll) && flag(tree, n, "follow_focus") {
            // Each move changes where the rest is.
            let layout = orbe_ui::layout(tree);
            let size = layout.get(h).map(|p| p.size).unwrap_or(Vec2::ZERO);
            let Some(back) = orbe_ui::world_transform(tree, &layout, n).inverse() else {
                return;
            };
            let inner = back.then(orbe_ui::world_transform(tree, &layout, h));
            let (start, end) = (inner.apply(Vec2::ZERO), inner.apply(size));
            let least = Vec2::new(start.x.min(end.x), start.y.min(end.y));
            let size = Vec2::new((end.x - start.x).abs(), (end.y - start.y).abs());
            if let Some(s) = orbe_ui::scroll(tree, &layout, n, &fields::built_in) {
                let (x, y) = (least.x + s.offset.x, least.y + s.offset.y);
                set_offset(tree, n, true, into_view(s.offset.y, s.view.y, y, size.y));
                set_offset(tree, n, false, into_view(s.offset.x, s.view.x, x, size.x));
            }
        }
        guard += 1;
        if guard > 1024 {
            return;
        }
        next = tree.node(n).and_then(Node::parent);
    }
}

/// The scroll bar of `s` at `p`, in the view's own space: whether it is the upright one.
pub(crate) fn bar_at(s: &orbe_ui::Scroll, p: Vec2) -> Option<bool> {
    if s.bars.1 && p.x >= s.view.x && p.y < s.view.y {
        Some(true)
    } else if s.bars.0 && p.y >= s.view.y && p.x < s.view.x {
        Some(false)
    } else {
        None
    }
}

impl Frame<'_> {
    /// The pointer where `h` is drawn: on the screen for what a canvas layer holds, or in the scene.
    pub(crate) fn at(&self, tree: &SceneTree, h: Handle<Node>) -> Vec2 {
        match orbe_ui::canvas_layer(tree, h) {
            Some(_) => self.screen,
            None => self.pointer,
        }
    }

    /// The pointer in the space of `h`. `None` when it has no size there.
    pub(crate) fn local(
        &self,
        tree: &SceneTree,
        layout: &orbe_ui::Layout,
        h: Handle<Node>,
    ) -> Option<Vec2> {
        let back = orbe_ui::world_transform(tree, layout, h).inverse()?;
        Some(back.apply(self.at(tree, h))).filter(|p| p.is_finite())
    }

    /// Whether the pointer is over the box of `h`.
    pub(crate) fn over(&self, tree: &SceneTree, layout: &orbe_ui::Layout, h: Handle<Node>) -> bool {
        let size = layout.get(h).map(|p| p.size);
        size.zip(self.local(tree, layout, h))
            .is_some_and(|(size, p)| p.x >= 0.0 && p.y >= 0.0 && p.x < size.x && p.y < size.y)
    }

    /// The least and greatest corners of what shows, where the pointer of `h` is.
    pub(crate) fn shows(&self, tree: &SceneTree, h: Handle<Node>) -> Option<(Vec2, Vec2)> {
        match orbe_ui::canvas_layer(tree, h) {
            Some(_) => Some((Vec2::ZERO, tree.screen())).filter(|(_, s)| s.x > 0.0 && s.y > 0.0),
            None => self.seen,
        }
    }

    /// The least and greatest corners of what shows, in the space of `h`.
    pub(crate) fn room(
        &self,
        tree: &SceneTree,
        layout: &orbe_ui::Layout,
        h: Handle<Node>,
    ) -> Option<(Vec2, Vec2)> {
        let (least, most) = self.shows(tree, h)?;
        let back = orbe_ui::world_transform(tree, layout, h).inverse()?;
        let corners = [
            least,
            most,
            Vec2::new(least.x, most.y),
            Vec2::new(most.x, least.y),
        ];
        let mut corners = corners.into_iter().map(|p| back.apply(p));
        let first = corners.next()?;
        Some(corners.fold((first, first), |(least, most), p| {
            (
                Vec2::new(least.x.min(p.x), least.y.min(p.y)),
                Vec2::new(most.x.max(p.x), most.y.max(p.y)),
            )
        }))
    }
}

/// The control as one that holds text, if it is, in a control of `size`.
fn text_field<'a>(
    tree: &SceneTree,
    h: Handle<Node>,
    size: Vec2,
    measure: Measure<'a>,
) -> Option<Field<'a>> {
    let kind = kind_of(tree, h)?;
    let arrows = match kind {
        Kind::Number => orbe_ui::ARROWS,
        Kind::Field | Kind::Area => 0.0,
        _ => return None,
    };
    Some(Field {
        node: h,
        lines: kind == Kind::Area,
        size: Vec2::new((size.x - arrows).max(0.0), size.y),
        measure,
    })
}

/// The other keys held in this frame.
fn mods(frame: &Frame) -> Mods {
    let [shift, control, alt, system] = frame.chord.unwrap_or_else(|| held(frame.input));
    Mods {
        shift,
        // Control on most desktops; Alt and Command on a Mac.
        word: control || alt,
        command: control || system,
        ends: system,
    }
}

impl Controls {
    /// What is selected in the focused text and may be copied.
    pub(crate) fn picked(&self, tree: &SceneTree) -> Option<String> {
        let h = self.focus?;
        let field = text_field(tree, h, Vec2::ZERO, &fields::built_in)?;
        fields::picked(tree, h, field.lines)
    }

    /// Counts a click on a text: how many there have been in a row at that place.
    fn count_click(&mut self, node: Handle<Node>, at: Vec2) -> u32 {
        let near = |c: &&Clicks| {
            c.node == node
                && c.age <= AGAIN.0
                && (c.at.x - at.x).abs() <= AGAIN.1
                && (c.at.y - at.y).abs() <= AGAIN.1
        };
        let before = self.clicks.as_ref().filter(near).map_or(0, |c| c.count);
        // A fourth click starts again.
        let count = before % 3 + 1;
        self.clicks = Some(Clicks {
            node,
            at,
            age: 0.0,
            count,
        });
        count
    }

    /// What the pointer looks like, as the web names it.
    pub(crate) fn cursor(&self) -> &'static str {
        CURSORS.get(self.cursor).copied().unwrap_or("default")
    }

    /// The control with the keyboard, and the one that answers the pointer.
    pub(crate) fn told(&self) -> (Option<Handle<Node>>, Option<Handle<Node>>) {
        (self.focus, self.top)
    }

    /// Gives the keyboard to `h`, or to none.
    pub(crate) fn give_focus(&mut self, tree: &mut SceneTree, h: Option<Handle<Node>>) -> bool {
        let h = match h {
            Some(h) if !focusable(tree, h) => return false,
            h => h,
        };
        if let Some(old) = self.focus.filter(|old| h != Some(*old)) {
            fields::unpick(tree, old);
            let _ = tree.set_property(old, "focused", Variant::Bool(false));
        }
        self.focus = h;
        if let Some(h) = h {
            let _ = tree.set_property(h, "focused", Variant::Bool(true));
            follow(tree, h);
        }
        true
    }

    /// Handles this frame's mouse and keyboard and returns what the controls report. `focus` is
    /// what has had the keyboard since the last frame.
    pub(crate) fn step(&mut self, tree: &mut SceneTree, frame: &Frame) -> Vec<Signal> {
        let before = std::mem::take(&mut self.over);
        let focus = self.told_focus;
        self.top = None;
        let mut out = self.act(tree, frame);
        let said = |node, name| Signal {
            node,
            name,
            arg: None,
        };
        // In the order of the tree, so that a game goes the same way every time.
        if before != self.over {
            for h in tree.subtree(tree.root()) {
                match (before.contains(&h), self.over.contains(&h)) {
                    (false, true) => out.push(said(h, "_mouse_entered")),
                    (true, false) => out.push(said(h, "_mouse_exited")),
                    _ => {}
                }
            }
        }
        if focus != self.focus {
            out.extend(focus.map(|h| said(h, "_focus_exited")));
            out.extend(self.focus.map(|h| said(h, "_focus_entered")));
            self.told_focus = self.focus;
        }
        self.dress(tree, frame);
        out
    }

    /// Shows the hint of what is under the pointer and gives the pointer its shape.
    fn dress(&mut self, tree: &mut SceneTree, frame: &Frame) {
        if self.open.is_some() || self.picking.is_some() {
            self.cursor = 0;
            self.hint.drop(tree);
            return;
        }
        let layout = orbe_ui::layout(tree);
        let search = Search {
            layout: &layout,
            frame,
            top: self.top,
            within: dialog(tree, frame),
        };
        let shape = |h: Handle<Node>| match tree.property(h, "mouse_default_cursor_shape") {
            Some(Variant::Int(i)) => usize::try_from(*i).ok().filter(|i| *i > 0),
            _ => None,
        };
        // What is held keeps its shape wherever it is dragged to.
        let on = self.pressing.or(self.top);
        let own = on.and_then(|h| match kind_of(tree, h)? {
            Kind::Field | Kind::Area if enabled(tree, h) => Some(1),
            Kind::Number => {
                let size = layout.get(h)?.size;
                let p = frame.local(tree, &layout, h)?;
                (p.x < size.x - orbe_ui::ARROWS).then_some(1)
            }
            Kind::Rich => Some(2),
            Kind::Button if kind_name(tree, h) == "LinkButton" => Some(2),
            Kind::Split => Some(if layout.split(h)?.vertical { 14 } else { 15 }),
            _ => None,
        });
        let asked = match self.pressing {
            Some(h) => shape(h),
            None => search.find(tree, &|h| shape(h).is_some()).and_then(shape),
        };
        self.cursor = asked.or(own).unwrap_or(0);
        let hinted = search.find(
            tree,
            &|h| matches!(tree.property(h, "tooltip_text"), Some(Variant::Str(s)) if !s.is_empty()),
        );
        if frame.input.held(CLICK) || frame.input.went_down(CLICK) {
            self.hint.drop(tree);
        } else {
            self.hint.rest(tree, frame, hinted);
        }
    }

    fn act(&mut self, tree: &mut SceneTree, frame: &Frame) -> Vec<Signal> {
        let mut controls: Vec<Handle<Node>> = tree
            .subtree(tree.root())
            .into_iter()
            .filter(|h| kind_of(tree, *h).is_some() && !frame.still.contains(h))
            .collect();
        let dialog = dialog(tree, frame);
        if let Some(d) = dialog {
            let inside = tree.subtree(d);
            controls.retain(|h| inside.contains(h));
        }
        if controls.is_empty() {
            *self = Controls {
                told_focus: self.told_focus,
                hint: std::mem::take(&mut self.hint),
                ..Controls::default()
            };
            return Vec::new();
        }
        let mut out = Vec::new();
        let pad = frame.cross
            || self.focus.is_some()
            || self.open.is_some()
            || self.picking.is_some()
            || dialog.is_some();
        let keys = self.keys(frame, pad);
        // Escape closes the dialog and Enter accepts it, unless something in it takes them.
        if let Some(d) = dialog.filter(|_| self.open.is_none() && self.picking.is_none()) {
            if tree.node(d).is_some_and(|n| orbe_ui::is_popup(n.kind())) {
                if keys.contains(&"Escape") || pressed_outside(tree, d, frame) {
                    let _ = tree.set_property(d, "visible", Variant::Bool(false));
                    out.push(Signal {
                        node: d,
                        name: "_popup_hide",
                        arg: None,
                    });
                    return out;
                }
            } else {
                let free = self.focus.is_none_or(|f| !controls.contains(&f));
                if keys.contains(&"Escape") || free && keys.contains(&"Enter") {
                    answer(tree, d, !keys.contains(&"Escape"), &mut out);
                    return out;
                }
            }
        }
        if let Some(c) = &mut self.clicks {
            c.age += frame.dt;
        }
        if !keys.is_empty() || !frame.typed.is_empty() {
            // Writing ends a selection being dragged and a run of clicks.
            (self.clicks, self.grab) = (None, None);
        }
        let before = self.focus;
        if !self.dropped(tree, frame, &controls, &keys, &mut out)
            && !self.coloured(tree, frame, &controls, &keys, &mut out)
        {
            self.mouse(tree, frame, &controls, &mut out);
            self.keyboard(tree, frame, &controls, &keys, &mut out);
        }
        self.numbers(tree, &controls, &mut out);
        if let Some(h) = before.filter(|h| self.focus != Some(*h)) {
            fields::unpick(tree, h);
        }
        let reached = self.focus.filter(|h| {
            before != Some(*h)
                && !frame.input.went_down(CLICK)
                && flag(tree, *h, "select_all_on_focus")
        });
        if let Some(h) = reached {
            let size = orbe_ui::layout(tree).get(h).map(|p| p.size);
            let size = size.unwrap_or(Vec2::ZERO);
            if let Some(field) = text_field(tree, h, size, frame.measure) {
                field.pick_all(tree);
            }
        }
        for h in controls
            .iter()
            .filter(|h| !reach::is_wall(tree, **h))
            .copied()
            .collect::<Vec<_>>()
        {
            let h = &h;
            let on = self.focus == Some(*h);
            let _ = tree.set_property(*h, "focused", Variant::Bool(on));
        }
        out
    }

    /// Gives the frame to the open drop-down, if there is one.
    fn dropped(
        &mut self,
        tree: &mut SceneTree,
        frame: &Frame,
        controls: &[Handle<Node>],
        keys: &[&'static str],
        out: &mut Vec<Signal>,
    ) -> bool {
        let Some(mut open) = self.open.take() else {
            return false;
        };
        let h = open.node;
        let layout = orbe_ui::layout(tree);
        let size = layout.get(h).map(|p| p.size);
        // The game may have taken it away, hidden it or turned it off meanwhile.
        let usable = controls.contains(&h) && enabled(tree, h) && !hidden(tree, h);
        let Some(size) = size.filter(|_| usable) else {
            close(tree, h);
            return false;
        };
        for c in controls {
            if flag(tree, *c, "hovered") {
                let _ = tree.set_property(*c, "hovered", Variant::Bool(false));
            }
        }
        if open.mouse(tree, frame, size, out) && open.keys(tree, keys, size, out) {
            self.open = Some(open);
        }
        true
    }

    /// Gives the frame to the open colour panel, if there is one.
    fn coloured(
        &mut self,
        tree: &mut SceneTree,
        frame: &Frame,
        controls: &[Handle<Node>],
        keys: &[&'static str],
        out: &mut Vec<Signal>,
    ) -> bool {
        let Some(mut picking) = self.picking.take() else {
            return false;
        };
        let h = picking.node;
        let layout = orbe_ui::layout(tree);
        let size = layout.get(h).map(|p| p.size);
        // The game may have taken it away, hidden it or turned it off meanwhile.
        let usable = controls.contains(&h) && enabled(tree, h) && !hidden(tree, h);
        let Some(size) = size.filter(|_| usable) else {
            if !picking.placed {
                crate::picker::close(tree, h, out);
            }
            return false;
        };
        for c in controls {
            if flag(tree, *c, "hovered") {
                let _ = tree.set_property(*c, "hovered", Variant::Bool(false));
            }
        }
        let local = frame.local(tree, &layout, h).unwrap_or(FAR);
        if picking.update(tree, frame, local, size, keys, out) {
            self.picking = Some(picking);
        }
        true
    }

    /// Clicks a button, and opens it when it is a drop-down.
    fn click(
        &mut self,
        tree: &mut SceneTree,
        h: Handle<Node>,
        frame: &Frame,
        out: &mut Vec<Signal>,
    ) {
        let bar = tree.node(h).map(Node::kind) == Some("MenuBar");
        if !bar {
            click(tree, h, out);
        }
        if tree.node(h).map(Node::kind) == Some("ColorPickerButton") {
            let layout = orbe_ui::layout(tree);
            let size = layout.get(h).map_or(Vec2::ZERO, |p| p.size);
            let room = frame.room(tree, &layout, h);
            self.picking = Some(Picking::new(tree, h, size, room));
        }
        if orbe_ui::is_dropdown(tree, h) {
            let layout = orbe_ui::layout(tree);
            let size = layout.get(h).map_or(Vec2::ZERO, |p| p.size);
            let room = frame.room(tree, &layout, h);
            let pointer = frame.at(tree, h);
            self.open = if bar {
                let local = frame.local(tree, &layout, h).unwrap_or(FAR);
                // From the keyboard, the pointer may be far: then the first menu.
                let over = local.y >= 0.0 && local.y < size.y;
                let local = if over { local } else { Vec2::new(-1.0, 0.0) };
                Open::bar(tree, h, size, local, pointer, room)
            } else {
                Open::new(tree, h, size, pointer, room)
            };
        }
    }

    /// Takes in a number once it is no longer focused, and keeps the text of the focused one as
    /// its value until something is typed.
    fn numbers(&mut self, tree: &mut SceneTree, controls: &[Handle<Node>], out: &mut Vec<Signal>) {
        if let Some(h) = self.typing.filter(|h| self.focus != Some(*h)) {
            self.typing = None;
            if controls.contains(&h) {
                take_in(tree, h, out);
            }
        }
        let focused = self
            .focus
            .filter(|h| kind_of(tree, *h) == Some(Kind::Number));
        if let Some(h) = focused.filter(|_| self.typing.is_none()) {
            let text = orbe_ui::Range::read(tree, h).text();
            if tree.property(h, "text") != Some(&Variant::from(text.as_str())) {
                let end = i64::try_from(text.chars().count()).unwrap_or(0);
                let _ = tree.set_property(h, "caret_column", Variant::Int(end));
                fields::unpick(tree, h);
                let _ = tree.set_property(h, "text", Variant::Str(text));
            }
        }
    }

    /// Moves a number one step, after taking in what was typed.
    fn nudge(&mut self, tree: &mut SceneTree, h: Handle<Node>, up: bool, out: &mut Vec<Signal>) {
        if self.typing.take() == Some(h) {
            take_in(tree, h, out);
        }
        let r = orbe_ui::Range::read(tree, h);
        let step = if r.step > 0.0 { r.step } else { 1.0 };
        let value = r.snap(if up { r.value + step } else { r.value - step });
        set_value(tree, h, value, out);
    }

    fn mouse(
        &mut self,
        tree: &mut SceneTree,
        frame: &Frame,
        controls: &[Handle<Node>],
        out: &mut Vec<Signal>,
    ) {
        let layout = orbe_ui::layout(tree);
        // The pointer in the control's own space, and the control's size.
        let local = |tree: &SceneTree, h: Handle<Node>| -> Option<(Vec2, Vec2)> {
            let size = layout.get(h)?.size;
            Some((frame.local(tree, &layout, h)?, size))
        };
        // How far into a split's grip the pointer is.
        let in_grip = |tree: &SceneTree, h: Handle<Node>| -> Option<(bool, f32)> {
            let s = layout.split(h)?;
            let p = local(tree, h)?.0;
            let into = if s.vertical { p.y } else { p.x } - s.at;
            (into >= 0.0 && into < s.gap).then_some((s.vertical, into))
        };
        let over = |tree: &SceneTree, h: Handle<Node>| -> bool {
            !hidden(tree, h)
                && !reach::lets_through(tree, h)
                && frame.over(tree, &layout, h)
                && in_view(tree, &layout, h, frame)
        };
        // The link under the pointer in a text with links.
        let link = |tree: &SceneTree, h: Handle<Node>| -> Option<String> {
            let (p, size) = local(tree, h)?;
            orbe_ui::link_at(tree, h, size, p, &|text| (frame.measure)(tree, h, text))
        };
        let mut topmost = None;
        let mut views = Vec::new();
        let mut under: Vec<Handle<Node>> = Vec::new();
        // As they are painted: what is over the others comes last.
        let mut painted = controls.to_vec();
        painted.sort_by_cached_key(|h| reach::height(tree, *h));
        for h in &painted {
            let hovered = over(tree, *h);
            let mut hit = hovered && enabled(tree, *h);
            if kind_of(tree, *h) == Some(Kind::Dialog) {
                let button = local(tree, *h)
                    .filter(|_| hovered)
                    .map_or(0, |(p, size)| dialog_button(tree, *h, size, p));
                let _ = tree.set_property(*h, "hovered_button", Variant::Int(button));
            }
            if kind_of(tree, *h) == Some(Kind::Split) {
                // Only its grip answers; what is beside it is its children's.
                hit = hit && in_grip(tree, *h).is_some();
                let lit = hit || self.pressing == Some(*h);
                if lit != flag(tree, *h, "grip_hovered") {
                    let _ = tree.set_property(*h, "grip_hovered", Variant::Bool(lit));
                }
            }
            if kind_of(tree, *h) == Some(Kind::Rich) {
                // Only its links answer.
                hit = hit && link(tree, *h).is_some();
            }
            // One that is off answers nothing and still covers what is behind it.
            let off = hovered && !hit && kind_of(tree, *h) == Some(Kind::Button);
            if hit || off {
                under.retain(|u| reach::holds(tree, *u, *h));
                views.retain(|v| reach::holds(tree, *v, *h));
            }
            if hovered {
                under.push(*h);
            }
            if off {
                topmost = None;
            }
            if hit {
                topmost = Some(*h);
                if matches!(
                    kind_of(tree, *h),
                    Some(Kind::Scroll | Kind::List { .. } | Kind::Area)
                ) {
                    views.push(*h);
                }
            }
        }
        self.top = topmost;
        let topmost = topmost.filter(|h| kind_of(tree, *h) != Some(Kind::Wall));
        for h in controls {
            if kind_of(tree, *h) != Some(Kind::Wall) {
                let _ = tree.set_property(*h, "hovered", Variant::Bool(under.contains(h)));
            }
        }
        self.over = under.into_iter().collect();
        if frame.input.went_down(CLICK) {
            self.pressing = topmost;
            self.bar = None;
            self.grab = None;
            self.link = topmost.and_then(|h| link(tree, h));
            let before = self.focus;
            match topmost {
                Some(h) => {
                    if focusable(tree, h) {
                        self.focus = Some(h);
                    }
                    match kind_of(tree, h) {
                        Some(Kind::Button) if !toggles(tree, h) => {
                            let _ = tree.set_property(h, "button_pressed", Variant::Bool(true));
                        }
                        Some(Kind::Field) => {
                            if let Some((p, size)) = local(tree, h) {
                                let field = text_field(tree, h, size, frame.measure);
                                match field.filter(|f| f.on_cross(tree, p)) {
                                    Some(field) => field.clear(tree, &mut self.history, out),
                                    None => self.write_at(tree, frame, h, size, p),
                                }
                            }
                        }
                        Some(Kind::Number) => {
                            if let Some((p, size)) = local(tree, h) {
                                if p.x >= size.x - orbe_ui::ARROWS {
                                    self.nudge(tree, h, p.y < size.y / 2.0, out);
                                } else if before == Some(h) {
                                    self.write_at(tree, frame, h, size, p);
                                }
                            }
                        }
                        Some(Kind::Tabs) => {
                            if let Some((p, size)) = local(tree, h) {
                                let top = orbe_ui::tab_tops(tree, h, size).0;
                                let in_strip =
                                    p.y >= top && p.y < top + orbe_ui::tab_height(tree, h);
                                let tab = orbe_ui::tabs(tree, h, size.x)
                                    .iter()
                                    .position(|t| p.x >= t.left && p.x < t.left + t.width);
                                if let Some(tab) = tab.filter(|_| in_strip) {
                                    open_tab(tree, h, tab, out);
                                }
                            }
                        }
                        Some(Kind::Fold) => {
                            if let Some((p, size)) = local(tree, h) {
                                let top = orbe_ui::fold_tops(tree, h, size).0;
                                if p.y >= top && p.y < top + orbe_ui::fold_height(tree, h) {
                                    fold(tree, h, out);
                                }
                            }
                        }
                        Some(Kind::Picker) => {
                            if let Some((p, size)) = local(tree, h) {
                                let mut picking = Picking::placed(h);
                                if picking.update(tree, frame, p, size, &[], out) {
                                    self.picking = Some(picking);
                                }
                            }
                        }
                        Some(Kind::Split) => self.bar = in_grip(tree, h),
                        Some(Kind::Bar { vertical }) => {
                            if let Some((p, size)) = local(tree, h) {
                                let (at, length) = if vertical {
                                    (p.y, size.y)
                                } else {
                                    (p.x, size.x)
                                };
                                let (start, long) = orbe_ui::bar_thumb(tree, h, length);
                                if at >= start && at < start + long {
                                    self.bar = Some((vertical, at - start));
                                } else {
                                    // Beside the thumb it moves a page towards the pointer.
                                    let r = orbe_ui::Range::read(tree, h);
                                    let toward = if at < start { -1.0 } else { 1.0 };
                                    let page = page_of(tree, h);
                                    let value = r.snap(r.value + toward * page);
                                    set_value(tree, h, value.min(r.max - page).max(r.min), out);
                                }
                            }
                        }
                        Some(Kind::Scroll | Kind::List { .. } | Kind::Area) => {
                            if let (Some((p, size)), Some(s)) = (
                                local(tree, h),
                                orbe_ui::scroll(tree, &layout, h, frame.measure),
                            ) {
                                if let Some(vertical) = bar_at(&s, p) {
                                    let at = if vertical { p.y } else { p.x };
                                    let (start, length) = s.thumb(vertical);
                                    // Beside the thumb, its middle comes to the pointer.
                                    let into = if at >= start && at < start + length {
                                        at - start
                                    } else {
                                        length / 2.0
                                    };
                                    self.bar = Some((vertical, into));
                                } else if kind_of(tree, h) == Some(Kind::Area) {
                                    self.write_at(tree, frame, h, size, p);
                                } else if kind_of(tree, h) != Some(Kind::Scroll) {
                                    let held = mods(frame);
                                    rows::point(tree, h, size, p, [held.shift, held.command], out);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                None => {
                    let kind = self.focus.and_then(|f| kind_of(tree, f));
                    if matches!(kind, Some(Kind::Field | Kind::Number | Kind::Area)) {
                        self.focus = None;
                    }
                }
            }
        }
        for (vertical, turned) in [(false, frame.wheel.x), (true, frame.wheel.y)] {
            if turned == 0.0 {
                continue;
            }
            // The innermost view comes last.
            for h in views.iter().rev() {
                let Some(s) = orbe_ui::scroll(tree, &layout, *h, frame.measure) else {
                    continue;
                };
                let (at, most) = if vertical {
                    (s.offset.y, s.most().y)
                } else {
                    (s.offset.x, s.most().x)
                };
                let to = (at + turned).clamp(0.0, most);
                if to != at {
                    set_offset(tree, *h, vertical, to);
                    break;
                }
            }
        }
        let Some(h) = self.pressing else { return };
        let released = !frame.input.held(CLICK) || frame.input.went_up(CLICK);
        if released {
            self.pressing = None;
        }
        if let (Some(anchor), Some((p, size))) = (self.grab, local(tree, h)) {
            if let Some(field) = text_field(tree, h, size, frame.measure) {
                field.drag(tree, p, anchor);
            }
        }
        match kind_of(tree, h) {
            Some(Kind::Slider { vertical }) if enabled(tree, h) => {
                if let Some((p, size)) = local(tree, h) {
                    let at = orbe_ui::grabbed_fraction(size, vertical, p);
                    let value = orbe_ui::Range::read(tree, h).at(at);
                    set_value(tree, h, value, out);
                }
            }
            Some(Kind::Bar { vertical }) => {
                if let (Some((_, into)), Some((p, size))) = (self.bar, local(tree, h)) {
                    let (at, length) = if vertical {
                        (p.y, size.y)
                    } else {
                        (p.x, size.x)
                    };
                    let value = orbe_ui::bar_value(tree, h, length, at - into);
                    let value = orbe_ui::Range::read(tree, h).snap(value);
                    set_value(tree, h, value, out);
                }
            }
            Some(Kind::Scroll | Kind::List { .. } | Kind::Area) => {
                if let (Some((vertical, into)), Some((p, _)), Some(s)) = (
                    self.bar,
                    local(tree, h),
                    orbe_ui::scroll(tree, &layout, h, frame.measure),
                ) {
                    let at = if vertical { p.y } else { p.x };
                    set_offset(tree, h, vertical, s.offset_for(vertical, at - into));
                }
            }
            Some(Kind::Split) => {
                if let (Some((vertical, into)), Some((p, _)), Some(s)) =
                    (self.bar, local(tree, h), layout.split(h))
                {
                    let at = if vertical { p.y } else { p.x };
                    let offset = s.offset_for(at - into).round();
                    // Said only when it moves.
                    if offset != s.offset_for(s.at).round() {
                        let offset = Variant::Int(offset as i64);
                        let _ = tree.set_property(h, "split_offset", offset.clone());
                        out.push(Signal {
                            node: h,
                            name: "_dragged",
                            arg: Some(offset),
                        });
                    }
                }
            }
            Some(Kind::Dialog) if released => {
                if let Some((p, size)) = local(tree, h) {
                    let pressed = dialog_button(tree, h, size, p);
                    if pressed != 0 {
                        answer(tree, h, pressed == 1, out);
                    }
                }
            }
            Some(Kind::Button) if released => {
                if !toggles(tree, h) {
                    let _ = tree.set_property(h, "button_pressed", Variant::Bool(false));
                }
                if over(tree, h) && enabled(tree, h) {
                    self.click(tree, h, frame, out);
                }
            }
            Some(Kind::Rich) if released => {
                // Let go on the same link it was pressed on.
                let pressed = self.link.take();
                if pressed.is_some() && over(tree, h) && link(tree, h) == pressed {
                    out.push(Signal {
                        node: h,
                        name: "_meta_clicked",
                        arg: pressed.map(Variant::Str),
                    });
                }
            }
            _ => {}
        }
    }

    /// Places the caret of a text, or selects a word or a line of it.
    fn write_at(
        &mut self,
        tree: &mut SceneTree,
        frame: &Frame,
        h: Handle<Node>,
        size: Vec2,
        p: Vec2,
    ) {
        let clicks = self.count_click(h, frame.at(tree, h));
        self.history.pause();
        if let Some(field) = text_field(tree, h, size, frame.measure) {
            self.grab = field.press(tree, p, clicks, mods(frame).shift);
        }
    }

    /// The keys that act this frame: those that went down, and the held one when it repeats. With
    /// `pad`, what a pad does counts as theirs.
    fn keys(&mut self, frame: &Frame, pad: bool) -> Vec<&'static str> {
        let pushed = pushed(frame.input.axis_at(0), frame.input.axis_at(1));
        let turned = pushed.filter(|_| pad && self.stick != pushed);
        self.stick = pushed;
        let went = |k: &str| {
            if pad {
                down(frame.input, k, true) || turned == Some(k)
            } else {
                frame.input.went_down(key(k))
            }
        };
        let once = ["Tab", "Enter", "Space", "Escape", "Home", "End", "A"];
        let mut acting: Vec<&'static str> = once
            .into_iter()
            .chain(REPEATING)
            .filter(|k| went(k))
            .collect();
        if let Some(k) = REPEATING.into_iter().find(|k| went(k)) {
            self.repeat = Some((k, REPEAT.0));
        } else if let Some((k, left)) = self.repeat {
            if !(down(frame.input, k, false) || pushed == Some(k)) {
                self.repeat = None;
            } else if left <= frame.dt {
                self.repeat = Some((k, REPEAT.1));
                acting.push(k);
            } else {
                self.repeat = Some((k, left - frame.dt));
            }
        }
        acting
    }

    /// Edits the focused control, moves focus and clicks the focused button.
    fn keyboard(
        &mut self,
        tree: &mut SceneTree,
        frame: &Frame,
        controls: &[Handle<Node>],
        keys: &[&'static str],
        out: &mut Vec<Signal>,
    ) {
        let order: Vec<Handle<Node>> = controls
            .iter()
            .copied()
            .filter(|h| focusable(tree, *h))
            .collect();
        if self.focus.is_some_and(|f| !order.contains(&f)) {
            self.focus = None;
        }
        let m = mods(frame);
        let kind = self.focus.and_then(|f| kind_of(tree, f));
        let field = self.focus.and_then(|h| {
            let size = orbe_ui::layout(tree).get(h).map(|p| p.size);
            text_field(tree, h, size.unwrap_or(Vec2::ZERO), frame.measure)
        });
        if let (Some(h), Some(field)) = (self.focus, field) {
            let mut acting = keys.to_vec();
            if frame.cut {
                acting.push("Cut");
            }
            if kind == Some(Kind::Number) {
                let typed: String = frame
                    .typed
                    .chars()
                    .map(|c| if c == ',' { '.' } else { c })
                    .filter(|c| c.is_ascii_digit() || matches!(c, '.' | '-'))
                    .collect();
                let mut said = Vec::new();
                field.edit(tree, &typed, &acting, m, &mut self.history, &mut said);
                if said.iter().any(|s| s.name == "_text_changed") {
                    self.typing = Some(h);
                }
                if keys.contains(&"Enter") && self.typing.take().is_some() {
                    take_in(tree, h, out);
                }
            } else {
                field.edit(tree, frame.typed, &acting, m, &mut self.history, out);
            }
        }
        let mut target = self.focus;
        for k in keys.iter().copied() {
            let along = match kind {
                Some(Kind::Slider { vertical: false }) => ["ArrowLeft", "ArrowRight"].contains(&k),
                Some(Kind::Slider { vertical: true }) => ["ArrowUp", "ArrowDown"].contains(&k),
                Some(Kind::Bar { vertical: false }) => ["ArrowLeft", "ArrowRight"].contains(&k),
                Some(Kind::Bar { vertical: true }) => ["ArrowUp", "ArrowDown"].contains(&k),
                Some(Kind::Field | Kind::Tabs) => ["ArrowLeft", "ArrowRight"].contains(&k),
                Some(Kind::Number | Kind::Area) => {
                    ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].contains(&k)
                }
                Some(Kind::List { folds }) => {
                    ["ArrowUp", "ArrowDown", "Home", "End", "Enter", "Space"].contains(&k)
                        || folds && ["ArrowLeft", "ArrowRight"].contains(&k)
                }
                _ => false,
            };
            if along {
                if let (Some(h), Some(Kind::Slider { .. })) = (self.focus, kind) {
                    let r = orbe_ui::Range::read(tree, h);
                    // A slider with no step moves by a hundredth of its length.
                    let step = if r.step > 0.0 {
                        r.step
                    } else {
                        (r.max - r.min) / 100.0
                    };
                    let up = k == "ArrowRight" || k == "ArrowUp";
                    let value = r.snap(if up { r.value + step } else { r.value - step });
                    set_value(tree, h, value, out);
                }
                if let (Some(h), Some(Kind::Bar { .. })) = (self.focus, kind) {
                    let r = orbe_ui::Range::read(tree, h);
                    let step = if r.step > 0.0 { r.step } else { 1.0 };
                    // Down the bar is up the value.
                    let on = k == "ArrowRight" || k == "ArrowDown";
                    let value = r.snap(if on { r.value + step } else { r.value - step });
                    let most = (r.max - page_of(tree, h)).max(r.min);
                    set_value(tree, h, value.min(most), out);
                }
                if let (Some(h), Some(Kind::Number)) = (self.focus, kind) {
                    if k == "ArrowUp" || k == "ArrowDown" {
                        self.nudge(tree, h, k == "ArrowUp", out);
                    }
                }
                if let (Some(h), Some(Kind::Tabs)) = (self.focus, kind) {
                    let n = orbe_ui::tab_count(tree, h);
                    let at = orbe_ui::current_tab(tree, h);
                    let to = if k == "ArrowRight" {
                        at.saturating_add(1)
                    } else {
                        at.saturating_sub(1)
                    };
                    if n > 0 {
                        open_tab(tree, h, to.min(n - 1), out);
                    }
                }
                if let (Some(h), Some(Kind::List { .. })) = (self.focus, kind) {
                    rows::key(tree, h, k, out);
                }
                continue;
            }
            // Tab writes in a code editor; Shift and Tab leave it.
            let writes = k == "Tab"
                && !m.shift
                && self
                    .focus
                    .is_some_and(|h| tree.node(h).is_some_and(|n| n.kind() == "CodeEdit"));
            if writes {
                continue;
            }
            let forward = match k {
                "Tab" | "ArrowDown" | "ArrowRight" => true,
                "ArrowUp" | "ArrowLeft" => false,
                "Enter" | "Space" => {
                    if let (Some(h), Some(Kind::Fold)) = (self.focus, kind) {
                        fold(tree, h, out);
                    }
                    if let (Some(h), Some(Kind::Button)) = (self.focus, kind) {
                        self.click(tree, h, frame, out);
                    }
                    continue;
                }
                _ => continue,
            };
            let n = order.len();
            if n == 0 {
                continue;
            }
            let at = target.and_then(|f| order.iter().position(|h| *h == f));
            let from = at.and_then(|i| order.get(i).copied());
            if let Some(from) = from.filter(|_| k != "Tab") {
                target = reach::beside(tree, &order, from, k).or(target);
                continue;
            }
            let forward = forward && !(k == "Tab" && m.shift);
            let key = if forward {
                "focus_next"
            } else {
                "focus_previous"
            };
            if let Some(to) = from.and_then(|h| reach::named(tree, &order, h, key)) {
                target = Some(to);
                continue;
            }
            let i = match (at, forward) {
                (None, true) => 0,
                (None, false) => n - 1,
                (Some(i), true) => (i + 1) % n,
                (Some(i), false) => (i + n - 1) % n,
            };
            target = order.get(i).copied();
        }
        if target != self.focus {
            if let Some(h) = target {
                follow(tree, h);
            }
        }
        self.focus = target;
    }
}

/// Gives a number the value typed into it, when it is one.
fn take_in(tree: &mut SceneTree, h: Handle<Node>, out: &mut Vec<Signal>) {
    let text: String = fields::read(tree, h, false).text.into_iter().collect();
    let r = orbe_ui::Range::read(tree, h);
    if let Some(value) = text.parse::<f64>().ok().filter(|v| v.is_finite()) {
        set_value(tree, h, r.snap(value), out);
    }
}

/// How far a wheel's turn moves a view, for [`crate::Game::turn_wheel`]: a mouse counts notches and
/// a touchpad points (`in_points`), both positive when the content comes down or right.
pub fn wheel_units(x: f32, y: f32, in_points: bool) -> Vec2 {
    let unit = if in_points { -1.0 } else { -NOTCH };
    Vec2::new(x * unit, y * unit)
}
