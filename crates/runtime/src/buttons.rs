// SPDX-License-Identifier: MIT
//! Buttons: nodes of the `BaseButton` family (`Button`, `CheckBox`, `CheckButton`, `LinkButton`,
//! `TextureButton`, `MenuButton`...) answering the mouse.
//!
//! The left mouse button is read straight from the input state. A press on an enabled, visible
//! button starts a click on the topmost one under the pointer; the click completes when the button
//! is released over the same button. Properties:
//!
//! | Property | Meaning |
//! |---|---|
//! | `disabled` | Whether the button ignores the mouse, `false` by default |
//! | `toggle_mode` | Whether a click flips the button between on and off, `false` by default |
//! | `button_pressed` | Whether it looks pressed: held down while a click is under way, or on in toggle mode; written by the runtime (a script or the scene may also set a toggle) |
//! | `hovered` | Whether the pointer is over it, written by the runtime |
//! | `focus_mode` | `0` keeps keyboard focus away from it; any other value (the default is `2`) lets it take focus |
//! | `focused` | Whether it has keyboard focus, written by the runtime |
//!
//! Keyboard: `Tab`, `ArrowDown` and `ArrowRight` move focus to the next focusable button in tree
//! order, `ArrowUp` and `ArrowLeft` to the previous one (both wrap round); `Enter` and `Space`
//! click the focused button. Clicking a button with the mouse focuses it. A button that is hidden,
//! disabled or removed loses focus.
//!
//! A completed click calls the button's own script's `_pressed()`, and in toggle mode also
//! `_toggled(on)`. The position of a button is its laid-out place (see `orbe-ui`) shifted by its
//! ancestors, so buttons in containers are clickable where they are drawn. A button inside a hidden
//! node cannot be clicked.

use orbe_core::{Handle, Variant};
use orbe_input::{Input, InputState};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};

/// The mouse button that clicks.
const CLICK: Input = Input::MouseButton(0);

/// What a click did to one button.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Click {
    /// The button.
    pub node: Handle<Node>,
    /// In toggle mode, whether it is now on.
    pub toggled: Option<bool>,
}

/// The buttons of a running game.
#[derive(Default)]
pub(crate) struct Buttons {
    /// The button a click started on.
    pressing: Option<Handle<Node>>,
    /// The button with keyboard focus.
    focus: Option<Handle<Node>>,
}

fn key(name: &str) -> Input {
    Input::Key(orbe_input::key_code(name).unwrap_or(u32::MAX))
}

fn focusable(tree: &SceneTree, h: Handle<Node>) -> bool {
    !flag(tree, h, "disabled")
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

impl Buttons {
    /// Handles this frame's mouse input and returns the clicks that completed.
    pub(crate) fn step(&mut self, tree: &mut SceneTree, input: &InputState) -> Vec<Click> {
        let buttons: Vec<Handle<Node>> = tree
            .subtree(tree.root())
            .into_iter()
            .filter(|h| {
                tree.node(*h)
                    .is_some_and(|n| orbe_classes::is_a(n.kind(), "BaseButton"))
            })
            .collect();
        if buttons.is_empty() {
            self.pressing = None;
            self.focus = None;
            return Vec::new();
        }
        let layout = orbe_ui::layout(tree);
        let mouse = input.mouse_position();
        let over = |tree: &SceneTree, h: Handle<Node>| -> bool {
            let Some(p) = layout.get(h) else { return false };
            let o = origin(tree, &layout, h);
            !hidden(tree, h)
                && mouse.x >= o.x
                && mouse.y >= o.y
                && mouse.x < o.x + p.size.x
                && mouse.y < o.y + p.size.y
        };
        let mut topmost = None;
        for h in &buttons {
            let hovered = over(tree, *h);
            let _ = tree.set_property(*h, "hovered", Variant::Bool(hovered));
            if hovered && !flag(tree, *h, "disabled") {
                topmost = Some(*h);
            }
        }
        let mut clicks = Vec::new();
        if input.went_down(CLICK) {
            self.pressing = topmost;
            if let Some(h) = topmost {
                if focusable(tree, h) {
                    self.focus = Some(h);
                }
                if !flag(tree, h, "toggle_mode") {
                    let _ = tree.set_property(h, "button_pressed", Variant::Bool(true));
                }
            }
        }
        if input.went_up(CLICK) || (!input.held(CLICK) && self.pressing.is_some()) {
            if let Some(h) = self.pressing.take() {
                if tree.node(h).is_some() {
                    let inside = over(tree, h) && !flag(tree, h, "disabled");
                    if flag(tree, h, "toggle_mode") {
                        let mut toggled = None;
                        if inside {
                            let on = !flag(tree, h, "button_pressed");
                            let _ = tree.set_property(h, "button_pressed", Variant::Bool(on));
                            toggled = Some(on);
                        }
                        if inside {
                            clicks.push(Click { node: h, toggled });
                        }
                    } else {
                        let _ = tree.set_property(h, "button_pressed", Variant::Bool(false));
                        if inside {
                            clicks.push(Click {
                                node: h,
                                toggled: None,
                            });
                        }
                    }
                }
            }
        }
        self.keyboard(tree, input, &buttons, &mut clicks);
        for h in &buttons {
            let on = self.focus == Some(*h);
            let _ = tree.set_property(*h, "focused", Variant::Bool(on));
        }
        clicks
    }

    /// Moves focus and clicks the focused button from the keyboard.
    fn keyboard(
        &mut self,
        tree: &mut SceneTree,
        input: &InputState,
        buttons: &[Handle<Node>],
        clicks: &mut Vec<Click>,
    ) {
        let order: Vec<Handle<Node>> = buttons
            .iter()
            .copied()
            .filter(|h| focusable(tree, *h))
            .collect();
        if self.focus.is_some_and(|f| !order.contains(&f)) {
            self.focus = None;
        }
        let next = ["Tab", "ArrowDown", "ArrowRight"]
            .iter()
            .any(|k| input.went_down(key(k)));
        let prev = ["ArrowUp", "ArrowLeft"]
            .iter()
            .any(|k| input.went_down(key(k)));
        if (next || prev) && !order.is_empty() {
            let at = self.focus.and_then(|f| order.iter().position(|h| *h == f));
            let n = order.len();
            let i = match (at, next) {
                (None, true) => 0,
                (None, false) => n - 1,
                (Some(i), true) => (i + 1) % n,
                (Some(i), false) => (i + n - 1) % n,
            };
            self.focus = order.get(i).copied();
        }
        let activate = input.went_down(key("Enter")) || input.went_down(key("Space"));
        if let (true, Some(h)) = (activate, self.focus) {
            if flag(tree, h, "toggle_mode") {
                let on = !flag(tree, h, "button_pressed");
                let _ = tree.set_property(h, "button_pressed", Variant::Bool(on));
                clicks.push(Click {
                    node: h,
                    toggled: Some(on),
                });
            } else {
                clicks.push(Click {
                    node: h,
                    toggled: None,
                });
            }
        }
    }
}
