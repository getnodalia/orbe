// SPDX-License-Identifier: MIT
//! Interface controls answering the mouse and the keyboard: the `BaseButton` family (`Button`,
//! `CheckBox`, `CheckButton`, `LinkButton`...), sliders (`HSlider`, `VSlider`) and one-line text
//! fields (`LineEdit`).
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
//! | `hovered` | Whether the pointer is over it, written by the runtime |
//! | `focus_mode` | `0` keeps keyboard focus away from it; any other value (the default is `2`) lets it take focus |
//! | `focused` | Whether it has keyboard focus, written by the runtime |
//!
//! Keyboard: `Tab`, `ArrowDown` and `ArrowRight` move focus to the next focusable control in tree
//! order, `ArrowUp` and `ArrowLeft` to the previous one (both wrap round); `Enter` and `Space`
//! click the focused button. A focused slider keeps the arrows along its own axis to change its
//! value, and a focused field keeps left, right, `Home`, `End`, `Backspace` and `Delete` to edit;
//! held keys repeat. Clicking a control focuses it, and clicking elsewhere takes focus from a
//! field. A control that is hidden, disabled or removed loses focus.
//!
//! What happened is reported to the control's own script: `_pressed()`, `_toggled(on)`,
//! `_value_changed(value)`, `_text_changed(text)` and `_text_submitted(text)` (`Enter`). A value a
//! script sets itself is not reported. The place of a control is its laid-out one (see `orbe-ui`)
//! shifted by its ancestors, so it answers where it is drawn; an ancestor's rotation and scale are
//! not considered. Where a click puts the caret is worked out with the built-in letter width.

use orbe_core::{Handle, Variant};
use orbe_input::{Input, InputState};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};

/// The mouse button that clicks.
const CLICK: Input = Input::MouseButton(0);
/// Most characters a field takes, whatever its `max_length`.
const MAX_TEXT: usize = 10_000;
/// Seconds a key is held before it repeats, and between repeats.
const REPEAT: (f64, f64) = (0.4, 0.04);
/// Keys that act again while they are held.
const REPEATING: [&str; 6] = [
    "Backspace",
    "Delete",
    "ArrowLeft",
    "ArrowRight",
    "ArrowUp",
    "ArrowDown",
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

/// What the player did since the last update.
pub(crate) struct Frame<'a> {
    /// Keys and mouse buttons.
    pub input: &'a InputState,
    /// Where the pointer is in the scene.
    pub pointer: Vec2,
    /// What was typed.
    pub typed: &'a str,
    /// Seconds since the last update.
    pub dt: f64,
}

/// The controls of a running game.
#[derive(Default)]
pub(crate) struct Controls {
    /// The control a click or drag started on.
    pressing: Option<Handle<Node>>,
    /// The control with keyboard focus.
    focus: Option<Handle<Node>>,
    /// The key being held and the seconds until it acts again.
    repeat: Option<(&'static str, f64)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Button,
    Slider { vertical: bool },
    Field,
}

fn kind_of(tree: &SceneTree, h: Handle<Node>) -> Option<Kind> {
    let kind = tree.node(h)?.kind();
    match kind {
        "HSlider" => Some(Kind::Slider { vertical: false }),
        "VSlider" => Some(Kind::Slider { vertical: true }),
        "LineEdit" => Some(Kind::Field),
        _ => orbe_classes::is_a(kind, "BaseButton").then_some(Kind::Button),
    }
}

/// Whether the control answers at all.
fn enabled(tree: &SceneTree, h: Handle<Node>) -> bool {
    match kind_of(tree, h) {
        Some(Kind::Button) => !flag(tree, h, "disabled"),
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

fn text_of(tree: &SceneTree, h: Handle<Node>) -> Vec<char> {
    match tree.property(h, "text") {
        Some(Variant::Str(s)) => s.chars().collect(),
        _ => Vec::new(),
    }
}

fn caret_of(tree: &SceneTree, h: Handle<Node>, length: usize) -> usize {
    match tree.property(h, "caret_column") {
        Some(Variant::Int(i)) => usize::try_from(*i).unwrap_or(0).min(length),
        _ => 0,
    }
}

fn set_caret(tree: &mut SceneTree, h: Handle<Node>, caret: usize) {
    let caret = i64::try_from(caret).unwrap_or(0);
    let _ = tree.set_property(h, "caret_column", Variant::Int(caret));
}

/// The caret position nearest to `x`, measured from a field's left edge.
fn caret_at(tree: &SceneTree, h: Handle<Node>, width: f32, x: f32) -> usize {
    let length = text_of(tree, h).len();
    let letter = orbe_ui::font_size(tree, h) * 0.75;
    let room = (width - orbe_ui::FIELD_PADDING * 2.0).max(0.0);
    let start = orbe_ui::shown(&vec![letter; length], caret_of(tree, h, length), room).start;
    let steps = ((x - orbe_ui::FIELD_PADDING) / letter).round().max(0.0);
    start.saturating_add(steps as usize).min(length)
}

fn key(name: &str) -> Input {
    Input::Key(orbe_input::key_code(name).unwrap_or(u32::MAX))
}

fn focusable(tree: &SceneTree, h: Handle<Node>) -> bool {
    enabled(tree, h)
        && !hidden(tree, h)
        && !matches!(tree.property(h, "focus_mode"), Some(Variant::Int(0)))
}

fn flag(tree: &SceneTree, h: Handle<Node>, key: &str) -> bool {
    matches!(tree.property(h, key), Some(Variant::Bool(true)))
}

fn hidden(tree: &SceneTree, h: Handle<Node>) -> bool {
    let mut at = Some(h);
    let mut guard = 0;
    while let Some(n) = at {
        if matches!(tree.property(n, "visible"), Some(Variant::Bool(false))) {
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

/// Where `h` is in the scene's space: its own place, shifted by every ancestor's.
fn origin(tree: &SceneTree, layout: &orbe_ui::Layout, h: Handle<Node>) -> Vec2 {
    let mut at = Some(h);
    let mut sum = Vec2::ZERO;
    let mut guard = 0;
    while let Some(n) = at {
        let here = match layout.get(n) {
            Some(p) => p.position,
            None => match tree.property(n, "position") {
                Some(Variant::Vec2(v)) if v.is_finite() => *v,
                _ => Vec2::ZERO,
            },
        };
        sum = Vec2::new(sum.x + here.x, sum.y + here.y);
        guard += 1;
        if guard > 1024 {
            break;
        }
        at = tree.node(n).and_then(Node::parent);
    }
    sum
}

impl Controls {
    /// Handles this frame's mouse and keyboard and returns what the controls report.
    pub(crate) fn step(&mut self, tree: &mut SceneTree, frame: &Frame) -> Vec<Signal> {
        let controls: Vec<Handle<Node>> = tree
            .subtree(tree.root())
            .into_iter()
            .filter(|h| kind_of(tree, *h).is_some())
            .collect();
        if controls.is_empty() {
            *self = Controls::default();
            return Vec::new();
        }
        let mut out = Vec::new();
        self.mouse(tree, frame, &controls, &mut out);
        let keys = self.keys(frame);
        self.keyboard(tree, frame, &controls, &keys, &mut out);
        for h in &controls {
            let on = self.focus == Some(*h);
            let _ = tree.set_property(*h, "focused", Variant::Bool(on));
        }
        out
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
            let o = origin(tree, &layout, h);
            Some((
                Vec2::new(frame.pointer.x - o.x, frame.pointer.y - o.y),
                size,
            ))
        };
        let over = |tree: &SceneTree, h: Handle<Node>| -> bool {
            !hidden(tree, h)
                && local(tree, h).is_some_and(|(p, size)| {
                    p.x >= 0.0 && p.y >= 0.0 && p.x < size.x && p.y < size.y
                })
        };
        let mut topmost = None;
        for h in controls {
            let hovered = over(tree, *h);
            let _ = tree.set_property(*h, "hovered", Variant::Bool(hovered));
            if hovered && enabled(tree, *h) {
                topmost = Some(*h);
            }
        }
        if frame.input.went_down(CLICK) {
            self.pressing = topmost;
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
                                let caret = caret_at(tree, h, size.x, p.x);
                                set_caret(tree, h, caret);
                            }
                        }
                        _ => {}
                    }
                }
                None => {
                    if self.focus.and_then(|f| kind_of(tree, f)) == Some(Kind::Field) {
                        self.focus = None;
                    }
                }
            }
        }
        let Some(h) = self.pressing else { return };
        let released = !frame.input.held(CLICK) || frame.input.went_up(CLICK);
        if released {
            self.pressing = None;
        }
        match kind_of(tree, h) {
            Some(Kind::Slider { vertical }) if enabled(tree, h) => {
                if let Some((p, size)) = local(tree, h) {
                    let at = orbe_ui::grabbed_fraction(size, vertical, p);
                    let value = orbe_ui::Range::read(tree, h).at(at);
                    set_value(tree, h, value, out);
                }
            }
            Some(Kind::Button) if released => {
                if !toggles(tree, h) {
                    let _ = tree.set_property(h, "button_pressed", Variant::Bool(false));
                }
                if over(tree, h) && enabled(tree, h) {
                    click(tree, h, out);
                }
            }
            _ => {}
        }
    }

    /// The keys that act this frame: those that went down, and the held one when it repeats.
    fn keys(&mut self, frame: &Frame) -> Vec<&'static str> {
        let mut acting: Vec<&'static str> = ["Tab", "Enter", "Space", "Home", "End"]
            .into_iter()
            .chain(REPEATING)
            .filter(|k| frame.input.went_down(key(k)))
            .collect();
        if let Some(k) = REPEATING
            .into_iter()
            .find(|k| frame.input.went_down(key(k)))
        {
            self.repeat = Some((k, REPEAT.0));
        } else if let Some((k, left)) = self.repeat {
            if !frame.input.held(key(k)) {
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
        let kind = self.focus.and_then(|f| kind_of(tree, f));
        if let (Some(h), Some(Kind::Field)) = (self.focus, kind) {
            edit(tree, h, frame.typed, keys, out);
        }
        let mut target = self.focus;
        for k in keys.iter().copied() {
            let along = match kind {
                Some(Kind::Slider { vertical: false }) => ["ArrowLeft", "ArrowRight"].contains(&k),
                Some(Kind::Slider { vertical: true }) => ["ArrowUp", "ArrowDown"].contains(&k),
                Some(Kind::Field) => ["ArrowLeft", "ArrowRight"].contains(&k),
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
                continue;
            }
            let forward = match k {
                "Tab" | "ArrowDown" | "ArrowRight" => true,
                "ArrowUp" | "ArrowLeft" => false,
                "Enter" | "Space" => {
                    if let (Some(h), Some(Kind::Button)) = (self.focus, kind) {
                        click(tree, h, out);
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
            let i = match (at, forward) {
                (None, true) => 0,
                (None, false) => n - 1,
                (Some(i), true) => (i + 1) % n,
                (Some(i), false) => (i + n - 1) % n,
            };
            target = order.get(i).copied();
        }
        self.focus = target;
    }
}

/// Types into a field and applies its editing keys.
fn edit(
    tree: &mut SceneTree,
    h: Handle<Node>,
    typed: &str,
    keys: &[&'static str],
    out: &mut Vec<Signal>,
) {
    let mut text = text_of(tree, h);
    let mut caret = caret_of(tree, h, text.len());
    let most = match tree.property(h, "max_length") {
        Some(Variant::Int(i)) if *i > 0 => usize::try_from(*i).unwrap_or(MAX_TEXT).min(MAX_TEXT),
        _ => MAX_TEXT,
    };
    let mut changed = false;
    let mut submitted = false;
    for c in typed.chars().filter(|c| !c.is_control()) {
        if text.len() >= most {
            break;
        }
        text.insert(caret, c);
        caret += 1;
        changed = true;
    }
    for k in keys {
        match *k {
            "Backspace" if caret > 0 => {
                caret -= 1;
                text.remove(caret);
                changed = true;
            }
            "Delete" if caret < text.len() => {
                text.remove(caret);
                changed = true;
            }
            "ArrowLeft" => caret = caret.saturating_sub(1),
            "ArrowRight" => caret = (caret + 1).min(text.len()),
            "Home" => caret = 0,
            "End" => caret = text.len(),
            "Enter" => submitted = true,
            _ => {}
        }
    }
    set_caret(tree, h, caret);
    let text = Variant::Str(text.into_iter().collect());
    if changed {
        let _ = tree.set_property(h, "text", text.clone());
        out.push(Signal {
            node: h,
            name: "_text_changed",
            arg: Some(text.clone()),
        });
    }
    if submitted {
        out.push(Signal {
            node: h,
            name: "_text_submitted",
            arg: Some(text),
        });
    }
}
