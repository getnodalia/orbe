// SPDX-License-Identifier: MIT
//! The inspector's signals: who listens to the selected node, and a short form to connect a new
//! listener. Connecting writes the function on the listening node's script when it has none.

use super::script::SCRIPT_KEY;
use super::Action;
use crate::glyph;
use crate::i18n::tr;
use crate::inspector::pick_one;
use egui::{Id, RichText, Ui};
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;
use orbe_core::{Handle, Variant};
use orbe_scene::{Connection, Node, SceneTree};
use orbe_script::Script;

/// The most nodes offered as listeners; a longer list would not be readable anyway.
const MAX_TARGETS: usize = 500;

/// A connection being made.
pub(super) struct Wiring {
    node: Handle<Node>,
    signal: String,
    /// Path from the emitting node to the listening one.
    target: String,
    function: String,
    /// Whether the function's name was typed, and so is left alone when the signal changes.
    named: bool,
}

/// What a signal hands to the function it calls: the names of its parameters.
fn parameters(signal: &str, emitter_code: &str) -> &'static str {
    match signal {
        "entered" | "exited" => "path",
        "value_changed" => "value",
        "toggled" => "on",
        "text_changed" | "text_submitted" => "text",
        "item_selected" | "multi_selected" | "tab_changed" => "index",
        "id_pressed" => "id",
        "meta_clicked" => "meta",
        "input_event" => "event",
        "ready" | "pressed" | "timeout" | "target_reached" | "animation_finished"
        | "sound_finished" | "layer_finished" | "state_changed" | "path_finished" | "confirmed"
        | "mouse_entered" | "mouse_exited" | "canceled" | "released" => "",
        custom => {
            // A script's own signal carries a value when it emits one.
            let with_value = format!("emit(\"{custom}\",");
            if emitter_code.replace(' ', "").contains(&with_value) {
                "value"
            } else {
                ""
            }
        }
    }
}

/// The signals a node gives: those of its kind, those its script emits, and `ready`.
fn signals_of(kind: &str, code: &str) -> Vec<String> {
    let own: &[&str] = match kind {
        "Button" | "TextureButton" | "LinkButton" => &["pressed"],
        "CheckBox" | "CheckButton" => &["pressed", "toggled"],
        "Popup" | "PopupPanel" => &["popup_hide"],
        "AcceptDialog" => &["confirmed"],
        "FoldableContainer" => &["folding_changed"],
        "HTTPRequest" => &["request_completed"],
        "ConfirmationDialog" => &["confirmed", "canceled"],
        "TouchScreenButton" => &["pressed", "released"],
        "OptionButton" => &["item_selected", "pressed"],
        "ColorPicker" => &["color_changed"],
        "ColorPickerButton" => &["color_changed", "popup_closed", "pressed"],
        "MenuButton" => &["id_pressed", "pressed"],
        "PopupMenu" => &["id_pressed"],
        "ItemList" => &["item_selected", "multi_selected"],
        "RichTextLabel" => &["meta_clicked"],
        "HSlider" | "VSlider" | "SpinBox" | "ProgressBar" | "HScrollBar" | "VScrollBar" => {
            &["value_changed"]
        }
        "LineEdit" => &["text_submitted", "text_changed"],
        "TextEdit" | "CodeEdit" => &["text_changed"],
        "TabContainer" | "TabBar" => &["tab_changed"],
        "Area2D" | "Area3D" | "Water3D" => &["entered", "exited"],
        "VisibleOnScreenNotifier2D"
        | "VisibleOnScreenNotifier3D"
        | "VisibleOnScreenEnabler2D"
        | "VisibleOnScreenEnabler3D" => &["screen_entered", "screen_exited"],
        "Timer" => &["timeout"],
        "AnimationPlayer" | "AnimatedSprite2D" => &["animation_finished"],
        "AudioStreamPlayer" | "AudioStreamPlayer2D" | "AudioStreamPlayer3D" => &["sound_finished"],
        "MeshInstance3D" => &["animation_finished", "layer_finished", "state_changed"],
        "PathFollow2D" | "PathFollow3D" => &["path_finished"],
        "NavigationAgent2D" | "NavigationAgent3D" => &["target_reached"],
        _ => &[],
    };
    let mut all: Vec<String> = own.iter().map(|s| s.to_string()).collect();
    let feels = |base| orbe_classes::is_a(kind, base);
    if feels("CollisionObject2D") || feels("CollisionObject3D") {
        all.extend(["mouse_entered", "mouse_exited", "input_event"].map(String::from));
    }
    // `emit("name"` written in the node's script.
    let squeezed = code.replace(' ', "");
    for rest in squeezed.split("emit(\"").skip(1) {
        if let Some((name, _)) = rest.split_once('"') {
            if identifier(name) && !all.iter().any(|s| s == name) {
                all.push(name.to_string());
            }
        }
    }
    all.push("ready".to_string());
    all
}

/// Whether `name` can name a script function.
fn identifier(name: &str) -> bool {
    Script::parse(&format!("fn {name}() {{\n}}\n")).is_ok_and(|s| s.function_names() == [name])
}

/// The name proposed for the function: `_on_Door_pressed`.
fn proposed(node: &str, signal: &str) -> String {
    let node: String = node
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("_on_{node}_{signal}")
}

/// `code` with an empty function `name` at its end; `None` when it already has one.
fn with_function(code: &str, name: &str, parameters: &str) -> Option<String> {
    let has = match Script::parse(code) {
        Ok(script) => script.function_names().contains(&name),
        // A script that does not parse is searched as text.
        Err(_) => code.contains(&format!("fn {name}(")),
    };
    if has {
        return None;
    }
    let mut out = code.to_string();
    if !out.is_empty() {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }
    out.push_str(&format!("fn {name}({parameters}) {{\n}}\n"));
    Some(out)
}

/// Who is offered as listener first: the nearest node above with a script, else the scene's
/// root, else the node itself.
fn default_listener(tree: &SceneTree, h: Handle<Node>) -> String {
    let mut above = tree.node(h).and_then(Node::parent);
    let mut listener = tree.root();
    while let Some(a) = above {
        if !code_of(tree, a).is_empty() {
            listener = a;
            break;
        }
        above = tree.node(a).and_then(Node::parent);
    }
    orbe_scene::relative_path(tree, h, listener).unwrap_or_else(|| ".".to_string())
}

fn code_of(tree: &SceneTree, h: Handle<Node>) -> &str {
    match tree.property(h, SCRIPT_KEY) {
        Some(Variant::Str(code)) => code,
        _ => "",
    }
}

/// The name shown for the node a connection reaches.
fn listener_name(tree: &SceneTree, from: Handle<Node>, target: &str) -> String {
    match tree.find(from, target) {
        Some(h) if h == from => tr("This node"),
        Some(h) => tree
            .node(h)
            .map(|n| n.name().to_string())
            .unwrap_or_default(),
        None => tr("a node that is gone"),
    }
}

/// The section of the inspector about the signals of `h`.
pub(super) fn show(
    ui: &mut Ui,
    look: &Look,
    tree: &SceneTree,
    h: Handle<Node>,
    wiring: &mut Option<Wiring>,
    editable: bool,
    actions: &mut Vec<Action>,
) {
    ui.scope(|ui| section(ui, look, tree, h, wiring, editable, actions));
}

fn section(
    ui: &mut Ui,
    look: &Look,
    tree: &SceneTree,
    h: Handle<Node>,
    wiring: &mut Option<Wiring>,
    editable: bool,
    actions: &mut Vec<Action>,
) {
    let Some(node) = tree.node(h) else { return };
    let p = &look.palette;
    if wiring.as_ref().is_some_and(|w| w.node != h) {
        *wiring = None;
    }
    // Clear of the scroll bar, so the fields are not cut at the right.
    ui.set_max_width(ui.available_width() - 10.0);
    ui.add_space(8.0);
    ui.label(RichText::new(tr("Signals")).font(egui::FontId::new(13.0, look.strong.clone())));
    ui.add_space(4.0);
    let list = orbe_scene::connections(tree, h);
    if list.is_empty() && wiring.is_none() {
        ui.label(
            RichText::new(tr("Nothing is connected to this node's signals"))
                .size(12.0)
                .color(color(p.text_tertiary)),
        );
    }
    for (index, c) in list.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if glyph::button(ui, look, "close", "", &tr("Remove"), editable, false).clicked() {
                    actions.push(Action::Disconnect(h, index));
                }
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add(egui::Label::new(c.signal.as_str()).truncate());
                    let to = format!("{} · {}()", listener_name(tree, h, &c.target), c.function);
                    ui.add(
                        egui::Label::new(
                            RichText::new(to).size(12.0).color(color(p.text_secondary)),
                        )
                        .truncate(),
                    );
                });
            });
        });
        ui.add_space(2.0);
    }
    ui.add_space(4.0);
    let code = code_of(tree, h);
    let Some(mut w) = wiring.take() else {
        if glyph::button(ui, look, "plus", &tr("Connect…"), "", editable, false).clicked() {
            let signal = signals_of(node.kind(), code).remove(0);
            *wiring = Some(Wiring {
                node: h,
                function: proposed(node.name(), &signal),
                signal,
                target: default_listener(tree, h),
                named: false,
            });
        }
        return;
    };
    let mut signals = signals_of(node.kind(), code);
    if !signals.contains(&w.signal) {
        signals.insert(0, w.signal.clone());
    }
    let signal_rows: Vec<(String, String)> = signals.into_iter().map(|s| (s.clone(), s)).collect();
    let targets: Vec<(String, String)> = tree
        .subtree(tree.root())
        .into_iter()
        .take(MAX_TARGETS)
        .filter_map(|t| {
            let path = orbe_scene::relative_path(tree, h, t)?;
            let name = listener_name(tree, h, &path);
            Some((path, name))
        })
        .collect();
    if let Some(signal) = row(ui, look, &tr("Signal"), &signal_rows, &w.signal, "signal") {
        w.signal = signal;
        if !w.named {
            w.function = proposed(node.name(), &w.signal);
        }
    }
    if let Some(target) = row(ui, look, &tr("Node"), &targets, &w.target, "target") {
        w.target = target;
    }
    ui.label(
        RichText::new(tr("Function"))
            .size(12.5)
            .color(color(p.text_secondary)),
    );
    let field = ui.add(
        egui::TextEdit::singleline(&mut w.function)
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(f32::INFINITY),
    );
    if field.changed() {
        w.named = true;
    }
    let usable = editable && identifier(w.function.trim());
    if !usable {
        ui.label(
            RichText::new(tr("Give the signal and the function a name"))
                .size(12.0)
                .color(color(p.text_tertiary)),
        );
    }
    let mut keep = true;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if glyph::button(ui, look, "plus", &tr("Connect"), "", usable, true).clicked() {
            if let Some(listener) = tree.find(h, &w.target) {
                let function = w.function.trim().to_string();
                let script = with_function(
                    code_of(tree, listener),
                    &function,
                    parameters(&w.signal, code),
                )
                .map(|code| (listener, code));
                let connection = Connection {
                    once: false,
                    binds: Vec::new(),
                    signal: w.signal.clone(),
                    target: w.target.clone(),
                    function,
                };
                actions.push(Action::Connect(h, connection, script));
                keep = false;
            }
        }
        if glyph::button(ui, look, "close", &tr("Cancel"), "", true, false).clicked() {
            keep = false;
        }
    });
    if keep {
        *wiring = Some(w);
    }
}

/// A labelled field that picks one of `rows`.
fn row(
    ui: &mut Ui,
    look: &Look,
    label: &str,
    rows: &[(String, String)],
    current: &str,
    salt: &str,
) -> Option<String> {
    let p = &look.palette;
    ui.label(
        RichText::new(label)
            .size(12.5)
            .color(color(p.text_secondary)),
    );
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::hover());
    pick_one(ui, look, rows, current, rect, Id::unique(("wiring", salt)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_function_is_written_and_a_present_one_left() {
        assert_eq!(
            with_function("", "open", ""),
            Some("fn open() {\n}\n".to_string())
        );
        assert_eq!(
            with_function("x = 1", "hit", "path"),
            Some("x = 1\n\nfn hit(path) {\n}\n".to_string())
        );
        assert_eq!(with_function("fn hit(path) {\n}\n", "hit", "path"), None);
        // Even when something else does not parse.
        assert_eq!(with_function("fn hit() {\n}\n)", "hit", ""), None);
        assert!(!identifier("2"));
        assert!(!identifier("a b"));
        assert!(identifier("_on_Door_pressed"));
    }

    #[test]
    fn signals_come_from_the_kind_and_the_script() {
        let code = "fn a() { emit (\"opened\", 1) emit(\"shut\") }";
        assert_eq!(
            signals_of("Area2D", code),
            [
                "entered",
                "exited",
                "mouse_entered",
                "mouse_exited",
                "input_event",
                "opened",
                "shut",
                "ready"
            ]
        );
        assert_eq!(signals_of("RigidBody3D", "").len(), 4);
        assert_eq!(signals_of("Water3D", ""), ["entered", "exited", "ready"]);
        assert_eq!(parameters("input_event", code), "event");
        assert_eq!(parameters("opened", code), "value");
        assert_eq!(parameters("shut", code), "");
        assert_eq!(parameters("entered", code), "path");
        assert_eq!(proposed("Puerta 2", "pressed"), "_on_Puerta_2_pressed");
    }
}
