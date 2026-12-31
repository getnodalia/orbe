// SPDX-License-Identifier: MIT
//! The AI assistant in the editor: the suite's shared chat (`nodalia-assistant`, from
//! nodalia-design `packages/assistant`) with tools that build a game on the open scene. The same
//! tools answer the person's own agents over `orbe-studio --mcp` when they allowed it in
//! Preferences (off by default, loopback only, with a secret per run).
//!
//! The tools add and change nodes, write their scripts, wire signals, look at the scene and run
//! the game for a while to read what it printed. They never open, save or export a file, and a
//! running game keeps nothing on disk. Each change is one step of Undo.

use orbe_render3d::{Probes, When};
use std::sync::Arc;

use nodalia_assistant::{Assistant, Host, Image, Lang, ToolOutput, ToolSpec};
use nodalia_theme::creator::Look;
use orbe_classes::PropKind;
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Vec2};
use orbe_scene::{Connection, Node, SceneTree};
use serde_json::{json, Map, Value};

use crate::app::{script, Studio};
use crate::play::Play;
use crate::view3d;

const GUIDE: &str = "You build games in Orbe, a game engine whose scenes are trees of nodes. Work on the open \
scene: read it with scene_tree before changing it, learn a node type's properties with class_info, and call \
script_reference before writing a script (Orbe's own language, one script per node). A node's path is `.` for \
the root and `Parent/Child` below it. Without a camera the game view is 640 by 360 units, origin at the \
top left, x to the right and y down: place 2D content inside it. After building, look at the scene with scene_view and run it with \
game_run to check what it prints and whether scripts fail; fix what you find. You cannot open, save or export \
files: ask the person to save.";

/// How many nodes one reading of the tree lists.
const NODES_LISTED: usize = 500;
/// The longest game_run, in seconds.
const RUN_LIMIT: f64 = 10.0;
/// Below this window width, in points, the chat hides the inspector.
pub(crate) const NARROW: f32 = 1400.0;
/// The size of the pictures.
const PICTURE: (u32, u32) = (640, 360);

/// The window's assistant. It is made on the first frame after [`Studio::enable_assistant`]:
/// making one reads the person's saved choices and asks the keychain, which tests must not do.
#[derive(Default)]
pub struct Runtime {
    wanted: bool,
    pub(crate) assistant: Option<Assistant>,
}

/// `orbe-studio --mcp`: pipes the person's own agent to the open window over stdio. `None` when
/// the program was started for something else.
pub fn agent_pipe() -> Option<std::io::Result<()>> {
    nodalia_assistant::live::wanted().then(|| nodalia_assistant::live::stdio("orbe", "Orbe"))
}

fn text<'a>(input: &'a Value, key: &str) -> Result<&'a str, String> {
    input
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("`{key}` is missing"))
}

fn find(tree: &SceneTree, path: &str) -> Result<Handle<Node>, String> {
    tree.find(tree.root(), path)
        .ok_or_else(|| format!("there is no node at `{path}`; see scene_tree"))
}

/// The value a property takes from what the model sent: a JSON number or boolean, the name of a
/// choice, a text property's text as it is, or else a value in the scene file's syntax.
fn value_of(kind: &str, property: &str, value: &Value) -> Result<Variant, String> {
    let prop = orbe_classes::find_prop(kind, property);
    match value {
        Value::Bool(b) => Ok(Variant::Bool(*b)),
        Value::Number(n) => match (n.as_i64(), n.as_f64(), prop.map(|p| p.kind)) {
            (_, Some(f), Some(PropKind::Float)) => Ok(Variant::Float(f)),
            (Some(i), _, _) => Ok(Variant::Int(i)),
            (None, Some(f), _) => Ok(Variant::Float(f)),
            _ => Err(format!("`{property}` is not a number Orbe can hold")),
        },
        Value::String(s) => {
            if let Some(prop) = prop {
                if let Some((_, n)) = prop.choices().iter().find(|(name, _)| name == s) {
                    return Ok(Variant::Int(*n));
                }
                if prop.kind == PropKind::Str {
                    return Ok(Variant::Str(s.clone()));
                }
            }
            Variant::parse(s.trim()).map_err(|e| format!("`{property}`: {e}"))
        }
        _ => Err(format!(
            "`{property}` takes a number, a boolean or a value written as text"
        )),
    }
}

impl Studio {
    /// Turn on the assistant (the program does).
    pub fn enable_assistant(&mut self) {
        self.assistant_rt.wanted = true;
    }

    /// Use this assistant instead of one with the person's saved choices.
    #[cfg(test)]
    pub(crate) fn set_assistant(&mut self, assistant: Assistant) {
        self.assistant_rt.assistant = Some(assistant);
    }

    pub(crate) fn assistant_offered(&self) -> bool {
        self.assistant_rt
            .assistant
            .as_ref()
            .is_some_and(|a| a.settings.enabled)
    }

    /// Runs `f` with the assistant, taken out of the editor for as long as its tools borrow it.
    fn with_assistant<R>(&mut self, f: impl FnOnce(&mut Assistant, &mut Studio) -> R) -> Option<R> {
        let mut assistant = self.assistant_rt.assistant.take()?;
        assistant.lang = lang();
        let result = f(&mut assistant, self);
        self.assistant_rt.assistant = Some(assistant);
        Some(result)
    }

    /// Once a frame: makes the assistant when it is wanted, runs the model's pending tool calls
    /// and answers the person's own agents. It waits while a button is held or a window other
    /// than Preferences is open, so a call never lands in the middle of the person's own edit.
    pub(crate) fn tick_assistant(&mut self, ctx: &egui::Context) {
        if self.assistant_rt.wanted && self.assistant_rt.assistant.is_none() {
            let wake = {
                let ctx = ctx.clone();
                Arc::new(move || {
                    ctx.request_repaint();
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
                })
            };
            self.assistant_rt.assistant =
                Some(Assistant::for_app("orbe", wake).reachable_as("orbe", orbe_core::VERSION));
        }
        let busy = self.in_the_middle_of_something() || ctx.input(|i| i.pointer.any_down());
        if !busy
            && self
                .with_assistant(|a, studio| a.poll(studio))
                .unwrap_or(false)
        {
            ctx.request_repaint();
        }
    }

    /// The top bar's button, which opens and closes the chat.
    pub(crate) fn assistant_button(&mut self, ui: &mut egui::Ui, look: &Look) {
        let look = office(look);
        let label = name();
        if let Some(a) = self.assistant_rt.assistant.as_mut() {
            a.lang = lang();
            nodalia_assistant::ui::button_sized(ui, &look, a, 28.0).on_hover_text(label);
        }
    }

    /// Whether the chat panel is showing.
    pub(crate) fn assistant_is_open(&self) -> bool {
        self.assistant_offered() && self.assistant_rt.assistant.as_ref().is_some_and(|a| a.open)
    }

    /// The chat, docked at the window's right edge. Returns whether it asked for Preferences.
    pub(crate) fn assistant_panel(&mut self, ui: &mut egui::Ui, look: &Look) -> bool {
        if !self.assistant_is_open() {
            return false;
        }
        let behind = nodalia_theme::for_egui::color(look.palette.surface_window);
        let look = office(look);
        let width = nodalia_assistant::ui::PANEL_WIDTH.min((ui.available_width() * 0.4).max(280.0));
        let panel = egui::Panel::right("assistant-panel")
            .resizable(false)
            .exact_size(width)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(behind).inner_margin(egui::Margin {
                left: 0,
                right: 4,
                top: 4,
                bottom: 4,
            }));
        panel
            .show(ui, |ui| {
                self.with_assistant(|a, studio| nodalia_assistant::ui::panel(ui, &look, a, studio))
            })
            .inner
            .is_some_and(|o| o.open_preferences)
    }

    /// The assistant's part of Preferences. Its choices are the suite's, kept as they are made.
    pub(crate) fn assistant_preferences(&mut self, ui: &mut egui::Ui, look: &Look) {
        let look = office(look);
        if let Some(a) = self.assistant_rt.assistant.as_mut() {
            a.lang = lang();
            nodalia_assistant::ui::preferences_page(ui, &look, a, "Orbe");
        }
    }

    fn assistant_tree(&self) -> Value {
        let tree = self.editor.tree();
        let mut nodes = Vec::new();
        let mut stack = vec![tree.root()];
        while let Some(h) = stack.pop() {
            let Some(node) = tree.node(h) else { continue };
            if nodes.len() >= NODES_LISTED {
                break;
            }
            let mut row = Map::new();
            row.insert("path".into(), json!(tree.path_of(h)));
            row.insert("type".into(), json!(node.kind()));
            if node.properties().contains_key(script::SCRIPT_KEY) {
                row.insert("script".into(), json!(true));
            }
            let signals = orbe_scene::connections(tree, h);
            if !signals.is_empty() {
                row.insert(
                    "signals".into(),
                    signals
                        .iter()
                        .map(|c| format!("{} -> {}.{}", c.signal, c.target, c.function))
                        .collect(),
                );
            }
            nodes.push(Value::Object(row));
            stack.extend(node.children().iter().rev().copied());
        }
        json!({"nodes": nodes, "total": tree.len(), "game_running": self.play.is_some()})
    }

    fn assistant_class(&self, kind: &str) -> Result<Value, String> {
        orbe_classes::class(kind).ok_or_else(|| format!("there is no node type `{kind}`"))?;
        let props: Vec<Value> = orbe_classes::props(kind)
            .iter()
            .map(|(_, p)| {
                let mut row = Map::new();
                row.insert("name".into(), json!(p.name));
                row.insert("default".into(), json!(p.default));
                let choices = p.choices();
                if !choices.is_empty() {
                    row.insert(
                        "choices".into(),
                        choices.iter().map(|(name, _)| *name).collect(),
                    );
                }
                Value::Object(row)
            })
            .collect();
        Ok(json!({"type": kind, "properties": props}))
    }

    /// Writes `properties` and `script` on `node`; the answer lists what the person should know.
    fn assistant_write(
        editor: &mut orbe_editor::Editor,
        node: Handle<Node>,
        input: &Value,
    ) -> Result<Vec<String>, String> {
        let mut notes = Vec::new();
        let kind = editor
            .tree()
            .node(node)
            .map(|n| n.kind().to_string())
            .unwrap_or_default();
        if let Some(properties) = input.get("properties").and_then(Value::as_object) {
            for (key, value) in properties {
                let value = value_of(&kind, key, value)?;
                if orbe_classes::find_prop(&kind, key).is_none() {
                    notes.push(format!("`{key}` is not a property of {kind}"));
                }
                editor
                    .set_property(node, key, value)
                    .map_err(|e| e.to_string())?;
            }
        }
        if let Some(code) = input.get("script").and_then(Value::as_str) {
            if let Err(e) = orbe_script::Script::parse(code) {
                return Err(format!("the script does not parse: {e}"));
            }
            editor
                .set_property(node, script::SCRIPT_KEY, Variant::Str(code.to_string()))
                .map_err(|e| e.to_string())?;
        }
        Ok(notes)
    }

    /// One change to the scene, as one step of Undo.
    fn assistant_edit(&mut self, tool: &str, input: &Value) -> Result<Value, String> {
        if self.play.is_some() {
            return Err("the game is running; the person has to stop it first".into());
        }
        self.timeline.leave_preview();
        let out = self.editor.batch(|editor| -> Result<Value, String> {
            let tree_path = |editor: &orbe_editor::Editor, h| editor.tree().path_of(h);
            match tool {
                "node_add" => {
                    let kind = text(input, "type")?;
                    if !orbe_classes::class(kind).is_some_and(|c| c.instantiable) {
                        return Err(format!("`{kind}` is not a node type that can be added"));
                    }
                    let parent = input.get("parent").and_then(Value::as_str).unwrap_or(".");
                    let parent = find(editor.tree(), parent)?;
                    // A name already taken gets a number, as in the editor.
                    let node = match input.get("name").and_then(Value::as_str) {
                        Some(name) => editor.add_named(parent, kind, name),
                        None => editor.add_node(parent, kind),
                    }
                    .map_err(|e| e.to_string())?;
                    let notes = Self::assistant_write(editor, node, input)?;
                    Ok(json!({"added": tree_path(editor, node), "notes": notes}))
                }
                "node_set" => {
                    let node = find(editor.tree(), text(input, "path")?)?;
                    let notes = Self::assistant_write(editor, node, input)?;
                    Ok(json!({"changed": tree_path(editor, node), "notes": notes}))
                }
                "node_remove" => {
                    let node = find(editor.tree(), text(input, "path")?)?;
                    editor.remove_node(node).map_err(|e| e.to_string())?;
                    Ok(json!({"removed": true}))
                }
                "node_rename" => {
                    let node = find(editor.tree(), text(input, "path")?)?;
                    editor
                        .rename(node, text(input, "name")?)
                        .map_err(|e| e.to_string())?;
                    Ok(json!({"path": tree_path(editor, node)}))
                }
                "node_move" => {
                    let node = find(editor.tree(), text(input, "path")?)?;
                    let parent = find(editor.tree(), text(input, "parent")?)?;
                    let count = editor.tree().node(parent).map_or(0, |n| n.children().len());
                    let index = input
                        .get("index")
                        .and_then(Value::as_u64)
                        .map_or(count, |i| usize::try_from(i).unwrap_or(count))
                        .min(count);
                    editor
                        .move_node(node, parent, index, Vec::new())
                        .map_err(|e| e.to_string())?;
                    Ok(json!({"path": tree_path(editor, node)}))
                }
                "node_duplicate" => {
                    let node = find(editor.tree(), text(input, "path")?)?;
                    let copy = editor.duplicate(node).map_err(|e| e.to_string())?;
                    Ok(json!({"added": tree_path(editor, copy)}))
                }
                "signal_connect" => {
                    let from = find(editor.tree(), text(input, "from")?)?;
                    let to = find(editor.tree(), text(input, "to")?)?;
                    let tree = editor.tree();
                    let target = orbe_scene::relative_path(tree, from, to)
                        .ok_or("the two nodes are not in one tree")?;
                    let connection = Connection {
                        signal: text(input, "signal")?.to_string(),
                        target,
                        function: text(input, "function")?.to_string(),
                        once: input.get("once").and_then(Value::as_bool).unwrap_or(false),
                        binds: Vec::new(),
                    };
                    editor
                        .connect(from, connection, None)
                        .map_err(|e| e.to_string())?;
                    Ok(json!({"connected": true}))
                }
                "signal_disconnect" => {
                    let from = find(editor.tree(), text(input, "from")?)?;
                    let index = input
                        .get("index")
                        .and_then(Value::as_u64)
                        .and_then(|i| usize::try_from(i).ok())
                        .ok_or("`index` is missing")?;
                    editor.disconnect(from, index).map_err(|e| e.to_string())?;
                    Ok(json!({"disconnected": true}))
                }
                _ => Err(format!("there is no tool called `{tool}`")),
            }
        });
        // The inspector's name field shows the node as it now is.
        self.forget_name_field();
        out
    }

    /// The scene, or a running copy of it, drawn as the game would draw it.
    fn assistant_picture(&mut self, tree: &SceneTree) -> Result<Image, String> {
        let stamp = self.editor.revision() * 2;
        self.assets.refresh(tree, stamp);
        let (width, height) = PICTURE;
        let clear = Color::new(0.02, 0.02, 0.025, 1.0);
        let list = orbe_render::build_draw_list_with(tree, self.assets.textures());
        let image = if view3d::is_space(tree) {
            let mut scene = view3d::prepare_with(tree, self.assets.models(), &self.orbit, false);
            Probes::default().look(&mut scene, When::Now);
            let mut image =
                orbe_render3d::render3d(&scene, width, height, clear).map_err(|e| e.to_string())?;
            if list.sees_behind() {
                orbe_render::render_on(&list, &image).map_err(|e| e.to_string())?
            } else {
                let nothing = Color::new(0.0, 0.0, 0.0, 0.0);
                let menus = orbe_render::render(&list, width, height, nothing)
                    .map_err(|e| e.to_string())?;
                image.lay(&menus);
                image
            }
        } else {
            orbe_render::render(&list, width, height, clear).map_err(|e| e.to_string())?
        };
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, image.width(), image.height());
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .and_then(|mut w| w.write_image_data(image.pixels()))
            .map_err(|e| e.to_string())?;
        Ok(Image::png(&bytes))
    }

    /// Runs a copy of the game for a while, then says what happened and shows the last frame.
    fn assistant_run(&mut self, input: &Value) -> Result<ToolOutput, String> {
        let seconds = input
            .get("seconds")
            .and_then(Value::as_f64)
            .filter(|s| s.is_finite())
            .unwrap_or(2.0)
            .clamp(0.0, RUN_LIMIT);
        let held: Vec<&str> = input
            .get("hold")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let scenes = crate::instances::loader(self.scene_file().as_deref());
        // No save folder: what this run saves is not kept.
        let mut play = Play::start(
            self.editor.tree(),
            self.project.input.clone(),
            scenes,
            &self.project.autoload,
        );
        let mut unbound = Vec::new();
        for action in &held {
            match self.project.input.bindings(action).first() {
                Some(&input) => play.handle(orbe_input::Event::Button { input, down: true }),
                None => unbound.push(*action),
            }
        }
        let frames = (seconds * 60.0).round() as u32;
        let textures = self.assets.textures();
        for _ in 0..frames {
            play.step(1.0 / 60.0, &|tree, h, text| {
                orbe_render::letter_widths(tree, textures, h, text)
            });
        }
        let log: Vec<&String> = play.log().iter().rev().take(50).rev().collect();
        let errors: Vec<String> = play
            .failures()
            .iter()
            .take(20)
            .map(|f| format!("{}: {}", f.node, f.error))
            .collect();
        let value = json!({
            "seconds": play.time(),
            "output": log,
            "script_errors": errors,
            "physics_problems": play.physics_problems(),
            "actions_with_no_key": unbound,
        });
        let tree = play.tree().clone();
        let mut out = ToolOutput::from(value);
        if let Ok(picture) = self.assistant_picture(&tree) {
            out.images.push(picture);
        }
        Ok(out)
    }
}

fn reference() -> Value {
    let examples: Vec<String> = [
        Variant::Vec2(Vec2::new(10.0, 20.0)),
        Variant::Color(Color::new(1.0, 0.5, 0.0, 1.0)),
        Variant::Str("text".into()),
    ]
    .iter()
    .map(Variant::to_text)
    .collect();
    json!({
        "value_syntax": examples,
        "new_script": script::NEW_SCRIPT,
        "called_by_the_engine": script::CALLBACKS.iter().map(|(f, when)| format!("{f}: {when}")).collect::<Vec<_>>(),
        "functions": script::FUNCTIONS.iter().map(|(f, does)| format!("{f}: {does}")).collect::<Vec<_>>(),
    })
}

fn spec(
    name: &str,
    description: &str,
    properties: Value,
    required: &[&str],
    read_only: bool,
) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: description.into(),
        schema: json!({"type": "object", "properties": properties, "required": required}),
        read_only,
        visual: matches!(name, "scene_view" | "game_run"),
    }
}

fn specs() -> Vec<ToolSpec> {
    let path = json!({"type": "string", "description": "Path of a node: `.` is the root, then `Parent/Child`."});
    let properties = json!({"type": "object", "description": "Property values by name: numbers, booleans, or text in Orbe's value syntax."});
    let script =
        json!({"type": "string", "description": "The node's script, replacing the one it has."});
    vec![
        spec("scene_tree", "The open scene: every node's path, type, script and signals.", json!({}), &[], true),
        spec("class_list", "The node types that can be added, optionally those whose name has `filter`.", json!({"filter": {"type": "string"}}), &[], true),
        spec("class_info", "A node type's properties, their defaults and choices.", json!({"type": {"type": "string"}}), &["type"], true),
        spec("node_get", "The properties set on a node, its script included.", json!({"path": path}), &["path"], true),
        spec("script_reference", "Orbe's script language: what the engine calls, what a script can call, and how values are written.", json!({}), &[], true),
        spec("node_add", "Adds a node, optionally with a name, properties and a script.", json!({"type": {"type": "string"}, "parent": path, "name": {"type": "string"}, "properties": properties, "script": script}), &["type"], false),
        spec("node_set", "Changes properties or the script of a node.", json!({"path": path, "properties": properties, "script": script}), &["path"], false),
        spec("node_remove", "Removes a node and everything below it.", json!({"path": path}), &["path"], false),
        spec("node_rename", "Renames a node.", json!({"path": path, "name": {"type": "string"}}), &["path", "name"], false),
        spec("node_move", "Moves a node under another parent, or to another place among its siblings.", json!({"path": path, "parent": path, "index": {"type": "integer"}}), &["path", "parent"], false),
        spec("node_duplicate", "Copies a node with everything below it, beside it.", json!({"path": path}), &["path"], false),
        spec("signal_connect", "When `from` emits `signal`, call `function` of the script of `to`.", json!({"from": path, "signal": {"type": "string"}, "to": path, "function": {"type": "string"}, "once": {"type": "boolean"}}), &["from", "signal", "to", "function"], false),
        spec("signal_disconnect", "Takes away a node's connection, counted from 0 in scene_tree's order.", json!({"from": path, "index": {"type": "integer"}}), &["from", "index"], false),
        spec("scene_view", "A picture of the scene as the game draws it at the start.", json!({}), &[], true),
        spec("game_run", "Runs a copy of the game for some seconds (up to 10), optionally holding input actions, and returns what it printed, its errors and the last frame.", json!({"seconds": {"type": "number"}, "hold": {"type": "array", "items": {"type": "string"}}}), &[], true),
    ]
}

impl Host for Studio {
    fn app_name(&self) -> &str {
        "Orbe"
    }

    fn guide(&self) -> String {
        GUIDE.into()
    }

    fn context(&mut self) -> Result<Value, String> {
        Ok(json!({
            "scene": self.document_title(),
            "saved_to_a_file": self.scene_file().is_some(),
            "selected": self.editor.selection().and_then(|h| self.editor.tree().path_of(h)),
            "tree": self.assistant_tree(),
        }))
    }

    fn tools(&self) -> Vec<ToolSpec> {
        specs()
    }

    fn call(&mut self, tool: &str, input: &Value) -> Result<Value, String> {
        self.call_rich(tool, input).map(|o| o.value)
    }

    fn call_rich(&mut self, tool: &str, input: &Value) -> Result<ToolOutput, String> {
        let value = match tool {
            "scene_tree" => self.assistant_tree(),
            "class_list" => {
                let filter = input
                    .get("filter")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_lowercase();
                json!(orbe_classes::instantiable()
                    .map(|c| c.name)
                    .filter(|n| n.to_lowercase().contains(&filter))
                    .collect::<Vec<_>>())
            }
            "class_info" => self.assistant_class(text(input, "type")?)?,
            "node_get" => {
                let tree = self.editor.tree();
                let h = find(tree, text(input, "path")?)?;
                let node = tree.node(h).ok_or("that node is gone")?;
                let set: Map<String, Value> = node
                    .properties()
                    .iter()
                    .map(|(k, v)| {
                        let v = match v {
                            Variant::Str(s) => s.clone(),
                            other => other.to_text(),
                        };
                        (k.clone(), json!(v))
                    })
                    .collect();
                json!({"type": node.kind(), "properties": set})
            }
            "script_reference" => reference(),
            "scene_view" => {
                let tree = self
                    .filled()
                    .map_or_else(|| self.editor.tree().clone(), |t| (*t).clone());
                let mut out = ToolOutput::from(json!({"size": [PICTURE.0, PICTURE.1]}));
                out.images.push(self.assistant_picture(&tree)?);
                return Ok(out);
            }
            "game_run" => return self.assistant_run(input),
            _ => self.assistant_edit(tool, input)?,
        };
        Ok(ToolOutput::from(value))
    }

    fn describe(&self, tool: &str, input: &Value) -> Option<String> {
        let spanish = lang() == Lang::Spanish;
        let (en, es) = match tool {
            "scene_tree" | "node_get" => ("Read the scene", "Leer la escena"),
            "class_list" | "class_info" => ("Look up node types", "Consultar tipos de nodo"),
            "script_reference" => (
                "Read the script reference",
                "Consultar la referencia de guiones",
            ),
            "node_add" => ("Add a node", "Añadir un nodo"),
            "node_set" => ("Change a node", "Cambiar un nodo"),
            "node_remove" => ("Remove a node", "Quitar un nodo"),
            "node_rename" => ("Rename a node", "Cambiar el nombre de un nodo"),
            "node_move" => ("Move a node", "Mover un nodo"),
            "node_duplicate" => ("Duplicate a node", "Duplicar un nodo"),
            "signal_connect" | "signal_disconnect" => ("Wire signals", "Conectar señales"),
            "scene_view" => ("Look at the scene", "Mirar la escena"),
            "game_run" => ("Try the game", "Probar el juego"),
            _ => return None,
        };
        let at = input
            .get("path")
            .or_else(|| input.get("name"))
            .or_else(|| input.get("type"))
            .and_then(Value::as_str);
        let what = if spanish { es } else { en };
        Some(match at {
            Some(at) => format!("{what}: {at}"),
            None => what.to_string(),
        })
    }

    fn suggestions(&self, lang: Lang) -> Vec<String> {
        let all: [&str; 4] = match lang {
            Lang::Spanish => [
                "Crea un juego de plataformas sencillo",
                "Añade un personaje que se mueva con las flechas",
                "Haz que las monedas sumen puntos",
                "Prueba el juego y arregla los errores",
            ],
            Lang::English => [
                "Make a simple platform game",
                "Add a character that moves with the arrow keys",
                "Make the coins add points",
                "Try the game and fix the errors",
            ],
        };
        all.iter().map(ToString::to_string).collect()
    }

    fn undo_depth(&mut self) -> usize {
        self.editor.undo_depth()
    }

    fn undo(&mut self, steps: usize) -> Result<(), String> {
        for _ in 0..steps {
            if !self.editor.undo() {
                break;
            }
        }
        self.forget_name_field();
        Ok(())
    }
}

/// The interface language, as the assistant's own strings have it.
fn lang() -> Lang {
    Lang::from_code(crate::i18n::language())
}

/// "Assistant", in the interface language.
pub(crate) fn name() -> String {
    crate::i18n::tr("Assistant")
}

/// The editor's colours and faces, in the shape the suite's components take.
fn office(look: &Look) -> nodalia_theme::office::Look {
    nodalia_theme::office::Look::new(look.palette).with_bold(look.strong.clone())
}

#[cfg(test)]
#[path = "assistant_tests.rs"]
mod tests;
