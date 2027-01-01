// SPDX-License-Identifier: MIT
//! The script editor: the selected node's script, in the middle of the window in place of the
//! game view. It colours the code, numbers its lines, points at the line that does not parse,
//! keeps the indentation on Enter and lists what a script can call.

use super::*;
use egui::text::{CCursor, CCursorRange, LayoutJob};
use egui::{Color32, FontId, TextFormat};
use orbe_scene::SceneTree;
use orbe_script::{Script, ScriptError};
use std::collections::BTreeMap;

/// The property a node's script is kept in.
pub(crate) const SCRIPT_KEY: &str = "script";

/// What a new script starts with.
pub(crate) const NEW_SCRIPT: &str =
    "# Runs once, when the game starts.\nfn _ready() {\n}\n\n# Runs every frame.\nfn _process(delta) {\n}\n";

/// What the first script of a node of `kind` starts with.
pub(crate) fn starter(kind: &str) -> &'static str {
    match kind {
        crate::vehicle::BODY => crate::vehicle::SCRIPT,
        _ => NEW_SCRIPT,
    }
}

/// Above this many bytes the code is drawn in one colour, to keep typing quick.
const COLOURED_UP_TO: usize = 100_000;

/// The size of the code, in points.
pub(crate) const CODE_SIZE: f32 = 13.5;

/// Functions the engine calls on a script, with when it does.
pub(crate) const CALLBACKS: &[(&str, &str)] = &[
    ("_ready()", "When the node enters the game"),
    ("_process(delta)", "Every frame"),
    ("_physics_process(delta)", "Before every physics step"),
    ("_entered(path)", "A body or area comes into this area"),
    ("_exited(path)", "A body or area leaves this area"),
    ("_timeout()", "This timer runs out"),
    ("_pressed()", "This button is pressed"),
    ("_mouse_entered()", "The pointer comes over this control"),
    ("_mouse_exited()", "The pointer leaves this control"),
    ("_focus_entered()", "This control takes the keyboard"),
    ("_focus_exited()", "This control loses the keyboard"),
    ("_toggled(on)", "This button is switched"),
    ("_value_changed(value)", "This slider or bar changes"),
    ("_text_changed(text)", "The text of this field changes"),
    ("_text_submitted(text)", "Enter is pressed in this field"),
    ("_item_selected(index)", "An item of this list is chosen"),
    (
        "_multi_selected(index)",
        "An item of a list of several is picked or left",
    ),
    ("_tab_changed(index)", "Another tab is shown"),
    ("_meta_clicked(meta)", "A link of this text is clicked"),
    ("_target_reached()", "The navigation agent arrives"),
    ("_peer_joined(id)", "Another player joins"),
    ("_peer_left(id)", "Another player leaves"),
    (
        "_net_message(from, data)",
        "A value arrives from another player",
    ),
    ("_net_connected(id)", "This game has joined the host"),
    ("_net_failed(reason)", "Joining the host did not work"),
    ("_net_disconnected()", "The host is gone"),
];

/// Functions a script can call, with what they do.
pub(crate) const FUNCTIONS: &[(&str, &str)] = &[
    ("get(path, property)", "Read a property of a node"),
    ("random(low, high)", "A number at random between two"),
    (
        "tween(path, property, to, seconds, ease)",
        "Take a property to a value over time",
    ),
    ("after(seconds, function)", "Call a function later"),
    ("set(path, property, value)", "Change a property of a node"),
    ("exists(path)", "Whether there is a node there"),
    ("pressed(action)", "Whether an action is held"),
    ("just_pressed(action)", "Whether an action was just pressed"),
    (
        "just_released(action)",
        "Whether an action was just released",
    ),
    ("axis(less, more)", "From -1 to 1 between two actions"),
    (
        "vector(left, right, up, down)",
        "A direction from four actions",
    ),
    ("mouse()", "Where the pointer is"),
    (
        "screen_ray(place)",
        "What the camera looks at through a place of the screen",
    ),
    (
        "on_screen(place)",
        "Where on the screen a place of the scene is seen",
    ),
    ("mouse_moved()", "How far the mouse has gone"),
    (
        "mouse_mode(mode)",
        "Show, hide, capture or confine the pointer",
    ),
    ("mouse_over()", "The control under the pointer"),
    ("set_cursor(shape)", "Change the shape of the pointer"),
    ("focus(path)", "Give the keyboard to a control"),
    ("focused()", "The control with the keyboard"),
    ("screen_size()", "How big the screen of the game is"),
    ("move_and_slide()", "Move a character, sliding along walls"),
    ("move_and_collide(by)", "Move until something is hit"),
    ("is_on_floor()", "Whether a character stands on the floor"),
    ("apply_impulse(path, impulse)", "Push a rigid body"),
    ("ray(from, to)", "The first thing between two points"),
    ("spawn(scene)", "Put a scene in the game"),
    ("destroy(path)", "Take a node out of the game"),
    ("change_scene(scene)", "Go to another scene"),
    ("send(path, function)", "Call a function of another script"),
    ("group(name)", "The nodes of a group"),
    ("children(path)", "The nodes inside a node"),
    ("emit(signal, values…)", "Tell whoever is connected"),
    (
        "connect(path, signal, function)",
        "Listen to a signal of a node",
    ),
    ("disconnect(path, signal, function)", "Stop listening to it"),
    ("set_cell(path, cell, tile)", "Put a tile in a layer"),
    ("erase_cell(path, cell)", "Empty a cell of a layer"),
    (
        "set_cell(path, vec3, piece, turns)",
        "Put a piece in a cell of a 3D grid",
    ),
    ("get_cell(path, cell)", "What is in a cell"),
    ("cell_name(path, cell)", "The name of the tile in a cell"),
    ("cell_at(path, place)", "The cell a place is in"),
    ("set_land(path, cell, terrain)", "Put a terrain in a cell"),
    ("path_length(path)", "How long a path is"),
    (
        "path_point(path, distance)",
        "The place that far along a path",
    ),
    (
        "path_nearest(path, place)",
        "How far along a path the nearest place is",
    ),
    (
        "ground_height(path, place)",
        "How high the ground of a terrain is there",
    ),
    (
        "ground_layer(path, place)",
        "The layer of a terrain there, from 1 to 4",
    ),
    ("water_height(place)", "How high the water is there"),
    (
        "shape_ground(path, place, radius, metres)",
        "Raise the ground of a terrain, or dig",
    ),
    (
        "paint_ground(path, place, radius, layer)",
        "Lay a layer over a terrain",
    ),
    (
        "open_ground(path, place, radius)",
        "Open a hole in a terrain",
    ),
    (
        "close_ground(path, place, radius)",
        "Close the holes of a terrain",
    ),
    ("time()", "Seconds since the game began"),
    ("play_sound(path, seconds)", "Start a sound, fading in"),
    ("stop_sound(path, seconds)", "Stop a sound, fading out"),
    ("sound_playing(path)", "Whether a sound is heard"),
    (
        "set_bus_volume(bus, volume)",
        "How loud the sounds of a bus are",
    ),
    ("bus_volume(bus)", "The volume of a bus"),
    (
        "set_paint(path, setting, value)",
        "Change a setting of the custom material of a node",
    ),
    ("tr(key)", "The words of a key in the game's language"),
    (
        "tr_n(key, count)",
        "The words of a key for a number of things",
    ),
    ("set_locale(code)", "Change the game's language"),
    ("locale()", "The game's language"),
    ("pause(on)", "Pause or resume the game"),
    ("paused()", "Whether the game is paused"),
    (
        "time_scale(speed)",
        "How fast the game goes, as in slow motion",
    ),
    ("fullscreen(on)", "Fill the screen with the game, or stop"),
    ("quit()", "Close the game"),
    (
        "request(path, url, body)",
        "Ask a web server from an HTTPRequest",
    ),
    (
        "set_bus_effect(bus, effect, value)",
        "An effect on a bus, and its numbers",
    ),
    ("set_bus_into(bus, into)", "The bus another one goes into"),
    ("bus_level(bus)", "How loud a bus is right now"),
    (
        "vibrate(strong, weak, seconds, pad)",
        "Shake the gamepads, or one of them",
    ),
    (
        "save(name, value)",
        "Keep a value for the next time the game runs",
    ),
    (
        "load(name, value)",
        "A kept value, or the second one while there is none",
    ),
    ("net_host(port)", "Host a game that others can join"),
    ("net_join(address, port)", "Join the game of a host"),
    ("net_leave()", "Leave the network game"),
    (
        "net_send(value, player)",
        "Send a value to the others, or to one",
    ),
    ("net_id()", "This player's number"),
    ("net_peers()", "The numbers of the other players"),
    ("print(value)", "Write to the output"),
];

/// Names the language itself gives, coloured like the engine's.
const LANGUAGE: &[&str] = &[
    "len",
    "str",
    "int",
    "float",
    "type",
    "vec2",
    "vec3",
    "range",
    "append",
    "keys",
    "has",
    "upper",
    "lower",
    "trim",
    "split",
    "join",
    "replace",
    "find",
    "starts_with",
    "ends_with",
    "slice",
    "insert",
    "remove",
    "sort",
    "reverse",
    "parse_json",
    "to_json",
    "abs",
    "min",
    "max",
    "floor",
    "ceil",
    "sqrt",
    "sin",
    "cos",
    "pow",
    "round",
    "tan",
    "sign",
    "atan2",
    "clamp",
    "lerp",
    "length",
    "normalized",
    "distance",
    "dot",
    "format",
    "pad_zeros",
    "repeat",
    "color",
    "hsv",
    "cross",
    "exp",
    "log",
    "asin",
    "acos",
    "atan",
    "deg_to_rad",
    "rad_to_deg",
    "pi",
    "move_toward",
    "snapped",
    "wrap",
    "smoothstep",
    "lerp_angle",
];

/// What the language's own names take.
const TAKES: &[&str] = &[
    "len(value)",
    "str(value)",
    "int(value)",
    "float(value)",
    "type(value)",
    "vec2(x, y)",
    "vec3(x, y, z)",
    "range(from, to, step)",
    "append(list, value)",
    "keys(dictionary)",
    "has(in, what)",
    "upper(text)",
    "lower(text)",
    "trim(text)",
    "split(text, by)",
    "join(list, by)",
    "replace(text, from, to)",
    "find(in, what)",
    "starts_with(text, what)",
    "ends_with(text, what)",
    "slice(in, from, to)",
    "insert(list, at, value)",
    "remove(from, at)",
    "sort(list)",
    "reverse(value)",
    "parse_json(text)",
    "to_json(value)",
    "abs(x)",
    "min(a, b)",
    "max(a, b)",
    "floor(x)",
    "ceil(x)",
    "sqrt(x)",
    "sin(radians)",
    "cos(radians)",
    "pow(x, y)",
    "round(x)",
    "tan(radians)",
    "sign(x)",
    "atan2(y, x)",
    "clamp(x, low, high)",
    "lerp(a, b, t)",
    "length(vector)",
    "normalized(vector)",
    "distance(a, b)",
    "dot(a, b)",
    "format(text, list)",
    "pad_zeros(number, digits)",
    "repeat(text, times)",
    "color(red, green, blue, alpha)",
    "hsv(hue, saturation, value)",
    "cross(a, b)",
    "exp(x)",
    "log(x)",
    "asin(x)",
    "acos(x)",
    "atan(x)",
    "deg_to_rad(degrees)",
    "rad_to_deg(radians)",
    "pi()",
    "move_toward(from, to, step)",
    "snapped(x, step)",
    "wrap(x, low, high)",
    "smoothstep(from, to, x)",
    "lerp_angle(a, b, t)",
];

/// The call the cursor is writing the arguments of: the function's name and which argument,
/// counted from zero. `cursor` counts characters.
pub(super) fn call_at(code: &str, cursor: usize) -> Option<(String, usize)> {
    let mut open: Vec<(char, String, usize)> = Vec::new();
    let mut word = String::new();
    let (mut string, mut comment, mut escaped) = (false, false, false);
    for c in code.chars().take(cursor) {
        if comment {
            comment = c != '\n';
        } else if string {
            string = escaped || c != '"';
            escaped = !escaped && c == '\\';
        } else if word_char(c) {
            word.push(c);
            continue;
        } else if c.is_whitespace() {
            // `name (` is still a call.
            continue;
        } else {
            match c {
                '"' => string = true,
                '#' => comment = true,
                '(' | '[' | '{' => open.push((c, std::mem::take(&mut word), 0)),
                ')' | ']' | '}' => {
                    open.pop();
                }
                ',' => {
                    if let Some(last) = open.last_mut() {
                        last.2 += 1;
                    }
                }
                _ => {}
            }
        }
        word.clear();
    }
    let calls = open.iter().rev();
    // Inside a list or a dictionary given to a function, it is still that function's argument.
    calls
        .filter(|(bracket, name, _)| *bracket == '(' && !name.is_empty())
        .map(|(_, name, at)| (name.clone(), *at))
        .next()
}

/// How `name` is called, and what it does when the engine says so. A function of the script
/// itself comes before one of the same name.
fn signature(code: &str, name: &str) -> Option<(String, Option<&'static str>)> {
    let head = format!("{name}(");
    let own = code.lines().find_map(|line| {
        let rest = line.trim_start().strip_prefix("fn ")?.trim_start();
        let rest = rest.strip_prefix(&head)?;
        let (params, _) = rest.split_once(')')?;
        Some(format!("{head}{params})"))
    });
    if let Some(own) = own {
        return Some((own, None));
    }
    let engine = FUNCTIONS.iter().find(|(s, _)| s.starts_with(&head));
    if let Some((s, what)) = engine {
        return Some((s.to_string(), Some(*what)));
    }
    let language = TAKES.iter().find(|s| s.starts_with(&head));
    language.map(|s| (s.to_string(), None))
}

/// The signature of the call being written, with the argument it is on picked out.
pub(super) fn hint(
    ctx: &egui::Context,
    look: &Look,
    at: egui::Pos2,
    shown: &str,
    what: Option<&str>,
    on: usize,
) {
    let p = &look.palette;
    let Some((name, rest)) = shown.split_once('(') else {
        return;
    };
    let params = rest.strip_suffix(')').unwrap_or(rest);
    egui::Area::new(egui::Id::unique("script-hint"))
        .order(egui::Order::Foreground)
        .fixed_pos(at + egui::vec2(0.0, 4.0))
        .interactable(false)
        .show(ctx, |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let ink = |picked: bool| {
                        color(if picked {
                            p.accent_text
                        } else {
                            p.text_secondary
                        })
                    };
                    let mut say = |text: String, picked: bool| {
                        let text = RichText::new(text).monospace().color(ink(picked));
                        ui.label(if picked { text.strong() } else { text });
                    };
                    say(format!("{name}("), false);
                    for (i, param) in params.split(',').enumerate() {
                        if i > 0 {
                            say(", ".to_string(), false);
                        }
                        say(param.trim().to_string(), i == on);
                    }
                    say(")".to_string(), false);
                });
                if let Some(what) = what {
                    ui.label(
                        RichText::new(tr(what))
                            .size(11.0)
                            .color(color(p.text_tertiary)),
                    );
                }
            });
        });
}

const KEYWORDS: &[&str] = &[
    "let", "fn", "class", "if", "else", "while", "match", "for", "in", "return", "break",
    "continue", "true", "false", "nil", "and", "or", "not",
];

/// The parse of a node's script as of an editor revision, and what was wrong with it.
type Checked = ((u64, Handle<Node>), Option<ScriptError>);

/// An error a script stopped with while the game ran.
pub(crate) struct RunError {
    node: Handle<Node>,
    /// The code that failed, so the mark goes away once it is edited.
    source: String,
    error: ScriptError,
}

/// The failures that belong to a script of `tree`; what a game spawned or loaded is not there.
pub(crate) fn run_errors(
    tree: &orbe_scene::SceneTree,
    failures: &[orbe_runtime::ScriptFailure],
) -> Vec<RunError> {
    failures
        .iter()
        .filter_map(|f| {
            let node = tree.find(tree.root(), &f.node)?;
            let Some(Variant::Str(source)) = tree.property(node, SCRIPT_KEY) else {
                return None;
            };
            Some(RunError {
                node,
                source: source.clone(),
                error: f.error.clone(),
            })
        })
        .collect()
}

/// What the editor remembers between frames.
#[derive(Default)]
pub(crate) struct ScriptEditor {
    /// Whether the middle of the window shows the script and not the game.
    pub(crate) open: bool,
    /// Whether the code has the keyboard, so undo is its own.
    pub(crate) focused: bool,
    /// The last parse, for the revision and node it was made of.
    checked: Option<Checked>,
    /// Where the text cursor was left, in characters.
    cursor: Option<usize>,
    /// The names offered in the last frame, and which is picked.
    offer: Option<(egui::Id, Offer)>,
    /// The nodes the script being edited can name.
    nodes: Vec<Named>,
    picked: usize,
    /// What is searched for, while the search field shows.
    search: Option<String>,
    /// The properties of the node whose script shows.
    properties: Vec<&'static str>,
    /// What the matches are replaced with.
    replacement: String,
    /// Characters to show as selected at the next frame.
    select: Option<(usize, usize)>,
    /// The characters of the last match, marked while the search field shows.
    found: Option<(usize, usize)>,
    /// The lines the game stops at when played, by the path of their node.
    pub(crate) breakpoints: orbe_runtime::Breakpoints,
}

/// What a stretch of code is, for its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Plain,
    Comment,
    Text,
    Number,
    Keyword,
    /// A function of the engine or of the language.
    Builtin,
    /// A function the engine calls, such as `_ready`.
    Callback,
}

/// The code cut in stretches that follow one another and cover all of it. It never fails: what
/// does not make sense stays plain.
pub(crate) fn parts(code: &str) -> Vec<(std::ops::Range<usize>, Part)> {
    parts_by(code, &|word, called| {
        let engine = || {
            FUNCTIONS
                .iter()
                .any(|(f, _)| f.split('(').next() == Some(word))
                || LANGUAGE.contains(&word)
                || ["strength", "floor_normal", "is_on_wall", "is_on_ceiling"].contains(&word)
                || ["get_cell", "apply_torque_impulse"].contains(&word)
        };
        if KEYWORDS.contains(&word) {
            Part::Keyword
        } else if word.starts_with('_') && called {
            Part::Callback
        } else if called && engine() {
            Part::Builtin
        } else {
            Part::Plain
        }
    })
}

/// The code cut as [`parts`] does, with each word being what `of` says of it and of whether it is
/// called.
pub(super) fn parts_by(
    code: &str,
    of: &dyn Fn(&str, bool) -> Part,
) -> Vec<(std::ops::Range<usize>, Part)> {
    let mut out: Vec<(std::ops::Range<usize>, Part)> = Vec::new();
    let mut chars = code.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let mut end = start + c.len_utf8();
        let eat = |chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
                   end: &mut usize,
                   keep: &dyn Fn(char) -> bool| {
            while let Some(&(i, c)) = chars.peek() {
                if !keep(c) {
                    break;
                }
                *end = i + c.len_utf8();
                chars.next();
            }
        };
        let part = if c == '#' {
            eat(&mut chars, &mut end, &|c| c != '\n');
            Part::Comment
        } else if c == '"' {
            let mut escaped = false;
            while let Some(&(i, c)) = chars.peek() {
                if c == '\n' {
                    break;
                }
                end = i + c.len_utf8();
                chars.next();
                if c == '"' && !escaped {
                    break;
                }
                escaped = c == '\\' && !escaped;
            }
            Part::Text
        } else if c.is_ascii_digit() {
            eat(&mut chars, &mut end, &|c| {
                c.is_ascii_alphanumeric() || c == '_' || c == '.'
            });
            Part::Number
        } else if c.is_alphabetic() || c == '_' {
            eat(&mut chars, &mut end, &|c| c.is_alphanumeric() || c == '_');
            let word = code.get(start..end).unwrap_or("");
            let called = code
                .get(end..)
                .is_some_and(|rest| rest.trim_start_matches(' ').starts_with('('));
            of(word, called)
        } else {
            Part::Plain
        };
        match out.last_mut() {
            Some((range, last)) if *last == part && part == Part::Plain => range.end = end,
            _ => out.push((start..end, part)),
        }
    }
    out
}

/// After Enter, the new line starts where the one above did, one step further after a `{`.
/// Returns the new text and where the cursor goes, or `None` when nothing is to be added.
pub(crate) fn indented(before: &str, after: &str, cursor: usize) -> Option<(String, usize)> {
    let grew = after.chars().count() == before.chars().count() + 1;
    let at = cursor.checked_sub(1)?;
    if !grew || after.chars().nth(at) != Some('\n') {
        return None;
    }
    let head: String = after.chars().take(at).collect();
    let line = head.rsplit('\n').next().unwrap_or("");
    let mut indent: String = line
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let code = line.split('#').next().unwrap_or("").trim_end();
    if code.ends_with('{') {
        indent.push_str("    ");
    }
    if indent.is_empty() {
        return None;
    }
    let mut text = head;
    text.push('\n');
    text.push_str(&indent);
    text.extend(after.chars().skip(cursor));
    Some((text, cursor + indent.len()))
}

/// Most names offered at once.
const OFFERED: usize = 8;

/// What can finish the word the cursor is at the end of.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Offer {
    /// Where the word starts, in characters.
    pub(crate) start: usize,
    /// Each name with what goes in the code for it.
    pub(crate) names: Vec<(String, String)>,
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The names `code` declares: after `let`, `for` and `fn`, and the parameters of a function.
fn declared(code: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in code.lines() {
        let line = line.split('#').next().unwrap_or("");
        let mut words = line
            .split(|c: char| !word_char(c))
            .filter(|w| !w.is_empty());
        while let Some(word) = words.next() {
            let names: Vec<&str> = match word {
                "let" | "for" => words.next().into_iter().collect(),
                "fn" => words.by_ref().collect(),
                _ => continue,
            };
            for name in names {
                if !out.iter().any(|n| n == name) {
                    out.push(name.to_string());
                }
            }
        }
    }
    out
}

/// Most nodes whose paths are offered.
const NODES: usize = 512;

/// The calls whose first argument is the path of a node.
const TAKE_PATHS: &[&str] = &[
    "apply_impulse",
    "cell_at",
    "cell_name",
    "close_ground",
    "connect",
    "destroy",
    "disconnect",
    "erase_cell",
    "exists",
    "get",
    "get_cell",
    "ground_height",
    "ground_layer",
    "open_ground",
    "paint_ground",
    "path_length",
    "path_nearest",
    "path_point",
    "send",
    "set",
    "set_cell",
    "set_land",
    "shape_ground",
    "tween",
];

/// A node a script can name: its path from the script's node, and its class. The script's own node
/// is `.`.
pub(crate) type Named = (String, String);

/// The nodes `h` can name, with `h` first: itself, what it holds, its siblings and its parent.
pub(crate) fn named(tree: &SceneTree, h: Handle<Node>) -> Vec<Named> {
    let mut out: Vec<Named> = Vec::new();
    let add = |out: &mut Vec<Named>, path: String, at: Handle<Node>| {
        if let Some(node) = tree.node(at) {
            out.push((path, node.kind().to_string()));
        }
    };
    add(&mut out, ".".to_string(), h);
    let mut held: Vec<(String, Handle<Node>)> = vec![(String::new(), h)];
    let mut next = 0;
    while let Some((path, at)) = held.get(next).cloned() {
        next += 1;
        let Some(node) = tree.node(at) else {
            continue;
        };
        for child in node.children() {
            if held.len() >= NODES {
                break;
            }
            let Some(name) = tree.node(*child).map(Node::name) else {
                continue;
            };
            let below = if path.is_empty() {
                name.to_string()
            } else {
                format!("{path}/{name}")
            };
            add(&mut out, below.clone(), *child);
            held.push((below, *child));
        }
    }
    if let Some(parent) = tree.node(h).and_then(Node::parent) {
        let beside = tree.node(parent).map(|p| p.children().to_vec());
        for other in beside.unwrap_or_default().into_iter().take(NODES) {
            if other != h {
                if let Some(name) = tree.node(other).map(Node::name) {
                    add(&mut out, format!("../{name}"), other);
                }
            }
        }
        add(&mut out, "..".to_string(), parent);
    }
    out
}

/// What the text being typed inside quotes stands for.
enum Asked<'a> {
    Path,
    Property(&'a str),
}

/// Reads the call that `head`, the code before an opening quote, is in the middle of.
fn asked(head: &str) -> Option<Asked<'_>> {
    let call = |text: &str| {
        let text = text.trim_end().strip_suffix('(')?.trim_end();
        let name = text.rsplit(|c: char| !word_char(c)).next()?;
        TAKE_PATHS.contains(&name).then_some(())
    };
    let head = head.trim_end();
    if call(head).is_some() {
        return Some(Asked::Path);
    }
    // The second argument: a property of the node the first one named.
    let first = head.strip_suffix(',')?.trim_end().strip_suffix('"')?;
    let (before, path) = first.rsplit_once('"')?;
    call(before)?;
    let name = before
        .trim_end()
        .strip_suffix('(')?
        .trim_end()
        .rsplit(|c: char| !word_char(c))
        .next()?;
    ["get", "set", "tween"]
        .contains(&name)
        .then_some(Asked::Property(path))
}

/// The paths or property names to offer when the cursor is inside the quotes of a call that asks
/// for them.
fn quoted(code: &str, byte: usize, cursor: usize, nodes: &[Named]) -> Option<Offer> {
    let (range, _) = parts(code)
        .into_iter()
        .find(|(r, p)| matches!(p, Part::Text) && r.start < byte && byte <= r.end)?;
    let text = code.get(range.clone())?;
    let closed = text.len() > 1 && text.ends_with('"');
    if closed && byte == range.end {
        return None;
    }
    let typed = code.get(range.start + 1..byte)?;
    let names: Vec<&str> = match asked(code.get(..range.start)?)? {
        Asked::Path => nodes
            .iter()
            .map(|(path, _)| path.as_str())
            .filter(|path| *path != ".")
            .collect(),
        Asked::Property(path) => {
            let path = if path.is_empty() { "." } else { path };
            let (_, kind) = nodes.iter().find(|(p, _)| p == path)?;
            orbe_classes::props(kind)
                .iter()
                .map(|(_, p)| p.name)
                .collect()
        }
    };
    let ending = if closed { "" } else { "\"" };
    let mut kept: Vec<(String, String)> = Vec::new();
    for name in names {
        if name != typed && name.starts_with(typed) && !kept.iter().any(|(n, _)| n == name) {
            kept.push((name.to_string(), format!("{name}{ending}")));
        }
    }
    kept.truncate(OFFERED);
    (!kept.is_empty()).then(|| Offer {
        start: cursor - typed.chars().count(),
        names: kept,
    })
}

/// The names to offer with the cursor after `cursor` characters of `code`, the node's `properties`
/// among them: none inside a comment
/// or a string, before two letters of a word, or in the middle of one. After a dot, the parts of a
/// vector or a colour are offered at once, and inside the quotes of a call that asks for one, the
/// path of one of `nodes` or a property of it.
pub(crate) fn offer(
    code: &str,
    cursor: usize,
    properties: &[&str],
    nodes: &[Named],
) -> Option<Offer> {
    if code.len() > COLOURED_UP_TO {
        return None;
    }
    let byte = code
        .char_indices()
        .nth(cursor)
        .map_or(code.len(), |(i, _)| i);
    let (before, after) = (code.get(..byte)?, code.get(byte..)?);
    if after.chars().next().is_some_and(word_char) {
        return None;
    }
    if let Some(inside) = quoted(code, byte, cursor, nodes) {
        return Some(inside);
    }
    let typed: String = {
        let mut back: Vec<char> = before.chars().rev().take_while(|c| word_char(*c)).collect();
        back.reverse();
        back.into_iter().collect()
    };
    let head = before.get(..before.len() - typed.len()).unwrap_or("");
    let members = head.strip_suffix('.').map(|owner| parts_after(code, owner));
    let short = members.is_none() && typed.chars().count() < 2;
    if short || typed.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let quiet = parts(code)
        .into_iter()
        .any(|(r, p)| matches!(p, Part::Comment | Part::Text) && r.start < byte && byte <= r.end);
    if quiet {
        return None;
    }
    let naming = head.trim_end().ends_with("fn") && head.ends_with(' ');
    let called = after.starts_with('(');
    let name_of = |signature: &str| signature.split('(').next().unwrap_or("").to_string();
    let call = |name: String| {
        let text = if called {
            name.clone()
        } else {
            format!("{name}(")
        };
        (name, text)
    };
    let mut names: Vec<(String, String)> = Vec::new();
    if let Some(members) = members {
        names.extend(members.iter().map(|n| ((*n).to_string(), (*n).to_string())));
    } else if naming {
        names.extend(
            CALLBACKS
                .iter()
                .map(|(s, _)| (name_of(s), (*s).to_string())),
        );
    } else {
        names.extend(declared(code).into_iter().map(|n| (n.clone(), n)));
        names.extend(
            properties
                .iter()
                .map(|n| ((*n).to_string(), (*n).to_string())),
        );
        names.extend(FUNCTIONS.iter().map(|(s, _)| call(name_of(s))));
        names.extend(LANGUAGE.iter().map(|n| call((*n).to_string())));
        names.extend(
            KEYWORDS
                .iter()
                .map(|n| ((*n).to_string(), (*n).to_string())),
        );
    }
    let mut kept: Vec<(String, String)> = Vec::new();
    for (name, text) in names {
        if name != typed && name.starts_with(&typed) && !kept.iter().any(|(n, _)| *n == name) {
            kept.push((name, text));
        }
    }
    kept.truncate(OFFERED);
    (!kept.is_empty()).then(|| Offer {
        start: cursor - typed.chars().count(),
        names: kept,
    })
}

/// The parts of what is written in `owner`, just before a dot: a vector's or a colour's when its
/// name or the value `code` gives it says which, and nothing otherwise.
fn parts_after(code: &str, owner: &str) -> &'static [&'static str] {
    const PLANE: &[&str] = &["x", "y"];
    const SPACE: &[&str] = &["x", "y", "z"];
    const COLOUR: &[&str] = &["r", "g", "b", "a"];
    let mut name: Vec<char> = owner.chars().rev().take_while(|c| word_char(*c)).collect();
    name.reverse();
    let name: String = name.into_iter().collect();
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
        return &[];
    }
    // What the script itself gives it says most.
    for line in code.lines() {
        let line = line.trim_start();
        let Some((left, right)) = line.split_once('=') else {
            continue;
        };
        if left.trim().trim_start_matches("let ").trim() != name {
            continue;
        }
        for (made, parts) in [("vec2(", PLANE), ("vec3(", SPACE), ("color(", COLOUR)] {
            if right.trim_start().starts_with(made) {
                return parts;
            }
        }
    }
    let ends = |endings: &[&str]| endings.iter().any(|e| name.ends_with(e));
    if ends(&["color", "modulate", "albedo"]) {
        COLOUR
    } else if name == "size" || ends(&["position", "scale", "velocity", "offset", "gravity"]) {
        SPACE
    } else {
        &[]
    }
}

/// `code` with the word from `start` to `cursor` replaced by `name`, and where the cursor goes.
pub(crate) fn completed(code: &str, start: usize, cursor: usize, name: &str) -> (String, usize) {
    let mut out: String = code.chars().take(start).collect();
    out.push_str(name);
    out.extend(code.chars().skip(cursor));
    (out, start + name.chars().count())
}

/// Where `what` is next, in characters, looking on from `from` and round to the start. Capitals
/// count only when `what` has one.
pub(crate) fn find_next(code: &str, what: &str, from: usize) -> Option<usize> {
    if what.is_empty() {
        return None;
    }
    let exact = what.chars().any(char::is_uppercase);
    let fold = |c: char| {
        if exact {
            c
        } else {
            c.to_lowercase().next().unwrap_or(c)
        }
    };
    let code: Vec<char> = code.chars().map(fold).collect();
    let what: Vec<char> = what.chars().map(fold).collect();
    let at = |i: &usize| code.get(*i..*i + what.len()) == Some(what.as_slice());
    (from..code.len()).find(at).or_else(|| (0..from).find(at))
}

/// `code` with every `what` replaced by `with`, and how many there were. Matches are the ones
/// [`find_next`] finds, taken from the start and never overlapping.
pub(crate) fn replace_all(code: &str, what: &str, with: &str) -> (String, usize) {
    let length = what.chars().count();
    let chars: Vec<char> = code.chars().collect();
    let (mut out, mut from, mut count) = (String::new(), 0, 0);
    while let Some(at) = find_next(code, what, from).filter(|at| *at >= from) {
        out.extend(chars.iter().take(at).skip(from));
        out.push_str(with);
        from = at + length;
        count += 1;
    }
    out.extend(chars.iter().skip(from));
    (out, count)
}

/// What went wrong, with its line, in the editor's language.
pub(crate) fn told(error: &ScriptError) -> String {
    let what = describe(&error.message);
    match error.line {
        0 => what,
        line => format!("{}: {what}", tr_with("Line {}", &line.to_string())),
    }
}

/// The parser's message in the editor's language.
pub(crate) fn describe(message: &str) -> String {
    if let Some(what) = message.strip_prefix("expected ") {
        if !what.starts_with("an ") && !what.starts_with("`,`") && !what.starts_with("the end") {
            return tr_with("Expected {}", &tr(what));
        }
    }
    if let Some(name) = message
        .strip_prefix("function `")
        .and_then(|rest| rest.strip_suffix("` is defined twice"))
    {
        return tr_with("The function {} is written twice", name);
    }
    if let Some(name) = message.strip_prefix("unknown function ") {
        return tr_with("There is no function {}", name);
    }
    let undefined = [" is not defined", " is not defined (use `let`)"];
    if let Some(name) = undefined.iter().find_map(|end| message.strip_suffix(end)) {
        return tr_with("{} is not defined", name);
    }
    if let Some(c) = message.strip_prefix("unexpected character ") {
        return tr_with("Unexpected character {}", c);
    }
    tr(message)
}

/// Where the lines to stop at are once `before` was written over with `after`: they follow their
/// text when lines come or go above them.
fn moved(lines: &BTreeMap<u32, String>, before: &str, after: &str) -> BTreeMap<u32, String> {
    let (old, new): (Vec<_>, Vec<_>) = (before.split('\n').collect(), after.split('\n').collect());
    if old.len() == new.len() {
        return lines.clone();
    }
    let same = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let room = old.len().min(new.len()) - same;
    let ends = old.iter().rev().zip(new.iter().rev());
    let end = ends.take(room).take_while(|(a, b)| a == b).count();
    let mut out = BTreeMap::new();
    for (line, when) in lines {
        let at = *line as usize;
        let to = if at <= same {
            at
        } else if at > old.len() - end {
            at + new.len() - old.len()
        } else {
            // Among what changed: at the same place while there is one.
            at.min(new.len() - end)
        };
        // One that was taken away with its line leaves the ones around it alone.
        if at <= same || to > same {
            out.insert(to as u32, when.clone());
        }
    }
    out
}

/// A piece of code and what it is.
pub(super) type Stretch = (std::ops::Range<usize>, Part);

/// The code coloured and laid out, without breaking its lines.
pub(super) fn laid_out(ui: &Ui, look: &Look, code: &str) -> std::sync::Arc<egui::Galley> {
    laid_out_by(ui, look, code, &parts)
}

/// The code laid out with the colours of the stretches `cut` makes of it.
pub(super) fn laid_out_by(
    ui: &Ui,
    look: &Look,
    code: &str,
    cut: &dyn Fn(&str) -> Vec<Stretch>,
) -> std::sync::Arc<egui::Galley> {
    let p = &look.palette;
    let inks = [
        color(p.text_primary),
        color(p.text_tertiary),
        color(p.status_success_fg),
        color(p.status_warning_fg),
        color(p.accent_text),
        color(p.status_info_fg),
        color(p.accent_text),
    ];
    let format = |ink: Color32| TextFormat::simple(FontId::monospace(CODE_SIZE), ink);
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    if code.len() > COLOURED_UP_TO {
        job.append(code, 0.0, format(inks[0]));
    } else {
        for (range, part) in cut(code) {
            let ink = inks.get(part as usize).copied().unwrap_or(inks[0]);
            job.append(code.get(range).unwrap_or(""), 0.0, format(ink));
        }
    }
    ui.fonts_mut(|f| f.layout_job(job))
}

/// The name at a character of the code with what it is a part of, such as `hero.life` for
/// `life`; none in comments, texts and the like.
pub(super) fn word_at(code: &str, at: usize) -> Option<String> {
    let byte = code.char_indices().nth(at)?.0;
    let part = parts(code).into_iter().find(|(r, _)| r.contains(&byte))?.1;
    if part != Part::Plain {
        return None;
    }
    let named = |c: char| c.is_alphanumeric() || c == '_';
    let (before, after) = (code.get(..byte)?, code.get(byte..)?);
    let end = after.find(|c| !named(c)).unwrap_or(after.len());
    let whole = |c: char| named(c) || c == '.';
    let start = before.trim_end_matches(whole).len();
    let word = code.get(start..byte + end)?;
    (after.starts_with(named) && !word.starts_with(|c: char| c == '.' || c.is_ascii_digit()))
        .then(|| word.to_string())
}

/// The numbers of the lines of `galley` down `margin`, and the marks of the lines the game stops
/// at in the script of a node. A click there sets or takes away one, and the secondary button
/// asks what has to hold for it.
pub(super) fn line_marks(
    ui: &mut Ui,
    look: &Look,
    response: &egui::Response,
    margin: Rect,
    galley: &egui::Galley,
    of: Option<(&str, &mut orbe_runtime::Breakpoints)>,
    strong: Option<u32>,
) {
    let p = &look.palette;
    let font = FontId::monospace(CODE_SIZE);
    for (i, row) in galley.rows.iter().enumerate() {
        let ink = if strong == Some(i as u32 + 1) {
            p.text_primary
        } else {
            p.text_tertiary
        };
        let at = pos2(margin.right() - 10.0, margin.top() + row.rect().center().y);
        let number = (i + 1).to_string();
        ui.painter().text(
            at,
            egui::Align2::RIGHT_CENTER,
            number,
            font.clone(),
            color(ink),
        );
    }
    let Some((node, breakpoints)) = of else {
        return;
    };
    let pressed = response.interact_pointer_pos().and_then(|pos| {
        let on = |r: &&egui::epaint::text::PlacedRow| {
            (r.rect().top()..r.rect().bottom()).contains(&(pos.y - margin.top()))
        };
        let row = galley.rows.iter().position(|r| on(&r))?;
        (pos.x <= margin.right()).then_some(row as u32 + 1)
    });
    let asked = response.id.with("breakpoint");
    if let Some(line) = pressed {
        let lines = breakpoints.entry(node.to_string()).or_default();
        if response.clicked() && lines.remove(&line).is_none() {
            lines.insert(line, String::new());
        }
        if response.secondary_clicked() {
            lines.entry(line).or_default();
            ui.data_mut(|d| d.insert_temp(asked, line));
        }
    }
    let Some(lines) = breakpoints.get_mut(node) else {
        return;
    };
    for (line, when) in lines.iter() {
        let Some(row) = galley.rows.get((*line as usize).saturating_sub(1)) else {
            continue;
        };
        let at = pos2(margin.left() + 5.0, margin.top() + row.rect().center().y);
        let ink = color(p.status_danger_fg);
        if when.trim().is_empty() {
            ui.painter().circle_filled(at, 4.0, ink);
        } else {
            // One that waits for something is a ring.
            ui.painter()
                .circle_stroke(at, 3.5, egui::Stroke::new(1.8, ink));
        }
    }
    let line: Option<u32> = ui.data(|d| d.get_temp(asked));
    let Some((line, when)) = line.and_then(|l| Some((l, lines.get_mut(&l)?))) else {
        return;
    };
    if response.secondary_clicked() && pressed.is_none() {
        return;
    }
    egui::Popup::context_menu(response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(260.0);
            ui.label(
                RichText::new(tr_with("Line {}", &line.to_string()))
                    .font(FontId::new(13.0, look.strong.clone())),
            );
            ui.add_space(4.0);
            ui.label(RichText::new(tr("Stop only when")).color(color(p.text_secondary)));
            let field = ui.add(
                TextEdit::singleline(when)
                    .hint_text("life < 10")
                    .margin(Margin::symmetric(10, 6))
                    .font(FontId::monospace(13.0))
                    .align(egui::Align2::LEFT_CENTER)
                    .desired_width(f32::INFINITY),
            );
            // It is there to be written in as soon as it opens.
            if response.secondary_clicked() {
                field.request_focus();
            }
            if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                ui.close();
            }
            let wrong = Script::check_expression(when);
            let (text, ink) = match &wrong {
                Some(e) => (describe(&e.message), p.status_danger_fg),
                None => (tr("Left empty, it always stops there"), p.text_tertiary),
            };
            ui.label(RichText::new(text).size(12.0).color(color(ink)));
        });
}

/// The id of the code box of a node: its own, so one node's typing history never reaches another.
pub(crate) fn code_id(node: Handle<Node>) -> egui::Id {
    egui::Id::unique((SCRIPT_KEY, node))
}

impl Studio {
    /// The script of the selected node, in the space of the game view.
    pub(super) fn script_view(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let p = &look.palette;
        let quiet = |ui: &mut Ui, text: String| {
            ui.label(RichText::new(text).color(color(p.text_tertiary)));
        };
        let Some(h) = self.editor.selection() else {
            self.script.focused = false;
            quiet(ui, tr("Select a node to write its script"));
            return;
        };
        let Some(node) = self.editor.tree().node(h) else {
            return;
        };
        let name = node.name().to_string();
        let code = match node.properties().get(SCRIPT_KEY) {
            Some(Variant::Str(code)) => Some(code.clone()),
            other => {
                self.script.focused = false;
                if other.is_some() {
                    quiet(
                        ui,
                        tr("This script comes from another engine and does not run here"),
                    );
                } else {
                    quiet(ui, tr_with("{} has no script yet", &name));
                }
                ui.add_space(6.0);
                if glyph::button(ui, look, "plus", &tr("New script"), "", true, true).clicked() {
                    actions.push(Action::SetScript(h, starter(node.kind()).to_string()));
                }
                return;
            }
        };
        let Some(code) = code else { return };
        let key = (self.editor.revision(), h);
        if self.script.checked.as_ref().map(|(k, _)| *k) != Some(key) {
            self.script.checked = Some((key, Script::parse(&code).err()));
        }
        let parse = self.script.checked.as_ref().and_then(|(_, e)| e.clone());
        // With nothing wrong to read, what went wrong when it last ran.
        let ran = self
            .run_errors
            .iter()
            .find(|e| parse.is_none() && e.node == h && e.source == code)
            .map(|e| e.error.clone());
        let played = ran.is_some();
        let problem = parse.or(ran);
        let id = code_id(h);
        let kind = self.editor.tree().node(h).map(|n| n.kind().to_string());
        self.script.properties = kind
            .map(|k| {
                orbe_classes::props(&k)
                    .iter()
                    .map(|(_, p)| p.name)
                    .collect()
            })
            .unwrap_or_default();
        self.script.nodes = named(self.editor.tree(), h);
        let mut text = code.clone();
        let mut insert: Option<(&str, bool)> = None;

        ui.horizontal(|ui| {
            ui.label(RichText::new(&name).color(color(p.text_secondary)));
            let list = glyph::button(ui, look, "list", &tr("Functions"), "", true, false);
            egui::Popup::menu(&list).show(|ui| {
                egui::ScrollArea::vertical()
                    .max_height(440.0)
                    .show(ui, |ui| {
                        for (title, entries, callback) in [
                            (tr("The engine calls"), CALLBACKS, true),
                            (tr("A script can call"), FUNCTIONS, false),
                        ] {
                            ui.label(
                                RichText::new(&title)
                                    .font(FontId::new(12.5, look.strong.clone()))
                                    .color(color(p.text_tertiary)),
                            );
                            egui::Grid::new(("script-functions", callback))
                                .spacing(egui::vec2(16.0, 2.0))
                                .show(ui, |ui| {
                                    for &(signature, what) in entries {
                                        let text = RichText::new(signature).monospace();
                                        if ui.add(egui::Button::new(text).frame(false)).clicked() {
                                            insert = Some((signature, callback));
                                            ui.close();
                                        }
                                        ui.label(
                                            RichText::new(tr(what))
                                                .size(12.0)
                                                .color(color(p.text_tertiary)),
                                        );
                                        ui.end_row();
                                    }
                                });
                            ui.add_space(8.0);
                        }
                    });
            });
            self.search_button(ui, look, id);
            match &problem {
                Some(e) => {
                    let mut message = told(e);
                    if played {
                        message = tr_with("While playing, {}", &message);
                    }
                    ui.add(
                        egui::Label::new(RichText::new(message).color(color(p.status_danger_fg)))
                            .truncate(),
                    );
                }
                None => quiet(ui, tr("No errors")),
            }
        });
        if self.script.search.is_some() {
            ui.add_space(6.0);
            ui.horizontal(|ui| self.search_row(ui, id, &mut text));
        }
        ui.add_space(6.0);

        if let Some((signature, callback)) = insert {
            if callback {
                while !text.is_empty() && !text.ends_with("\n\n") {
                    text.push('\n');
                }
                text.push_str(&format!("fn {signature} {{\n}}\n"));
            } else {
                let at = self.script.cursor.unwrap_or_else(|| text.chars().count());
                let byte = text.char_indices().nth(at).map_or(text.len(), |(i, _)| i);
                text.insert_str(byte, signature);
            }
        }
        let path = self.editor.tree().path_of(h);
        self.code_box(
            ui,
            look,
            id,
            &mut text,
            problem.map(|e| e.line),
            path.as_deref(),
        );
        if text != code {
            if let Some(lines) = path.and_then(|p| self.script.breakpoints.get_mut(&p)) {
                *lines = moved(lines, &code, &text);
            }
            actions.push(Action::SetScript(h, text));
        }
    }

    /// The button that shows and hides the search, which Ctrl+F opens too.
    fn search_button(&mut self, ui: &mut Ui, look: &Look, code: egui::Id) {
        let asked = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F));
        let button = glyph::button(ui, look, "search", "", &tr("Search (Ctrl+F)"), true, false);
        let field = code.with("search");
        if asked || (button.clicked() && self.script.search.is_none()) {
            self.script.search.get_or_insert_with(String::new);
            ui.ctx().memory_mut(|m| m.request_focus(field));
        } else if button.clicked() {
            self.script.search = None;
        }
    }

    /// The search field, where Enter goes to the next match, and what to replace the match, or all
    /// of them, with.
    fn search_row(&mut self, ui: &mut Ui, code: egui::Id, text: &mut String) {
        let field = code.with("search");
        let Some(what) = &mut self.script.search else {
            return;
        };
        let response = ui.add(
            TextEdit::singleline(what)
                .id(field)
                .hint_text(tr("Search"))
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(150.0),
        );
        let next = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if next || response.changed() {
            let from = self.script.cursor.unwrap_or(0);
            // A new letter looks again from where the match began.
            let from = if next {
                from
            } else {
                from.saturating_sub(what.chars().count())
            };
            let found = find_next(text, what, from).map(|at| (at, at + what.chars().count()));
            self.script.select = found;
            self.script.found = found;
        }
        if next {
            response.request_focus();
        }
        let escaped = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape));
        let what = what.clone();
        ui.add(
            TextEdit::singleline(&mut self.script.replacement)
                .id(code.with("replacement"))
                .hint_text(tr("Replace with"))
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(150.0),
        );
        let one = ui.button(tr("Replace")).clicked();
        let all = ui.button(tr("Replace all")).clicked();
        if one || all {
            // Its own undo step, not part of what was being typed.
            self.editor.end_gesture();
        }
        if all {
            *text = replace_all(text, &what, &self.script.replacement).0;
            self.script.found = None;
        } else if one {
            // The marked match is replaced, and the next one marked; with none marked, one is.
            let marked = self.script.found.filter(|(from, to)| {
                find_next(text, &what, *from) == Some(*from) && to - from == what.chars().count()
            });
            let from = match marked {
                Some((from, to)) => {
                    let (fixed, at) = completed(text, from, to, &self.script.replacement);
                    *text = fixed;
                    at
                }
                None => self.script.cursor.unwrap_or(0),
            };
            let found = find_next(text, &what, from).map(|at| (at, at + what.chars().count()));
            self.script.select = found;
            self.script.found = found;
        }
        if escaped {
            self.script.search = None;
        }
    }

    /// The code itself, with its line numbers.
    fn code_box(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        id: egui::Id,
        text: &mut String,
        problem_line: Option<u32>,
        node: Option<&str>,
    ) {
        let p = &look.palette;
        let font = FontId::monospace(CODE_SIZE);
        let lines = text.split('\n').count();
        let digits = lines.max(10).to_string().len();
        let digit = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
        let gutter = digit * digits as f32 + 24.0;
        let mut layouter = |ui: &Ui, buffer: &dyn egui::TextBuffer, _wrap: f32| {
            laid_out(ui, look, buffer.as_str())
        };
        // The keys that work the offered names, before the code box takes them.
        let mut accept = None;
        let offered = self
            .script
            .offer
            .take()
            .filter(|(of, _)| *of == id && self.script.focused);
        if let Some((_, offer)) = &offered {
            let count = offer.names.len();
            ui.input_mut(|i| {
                let none = egui::Modifiers::NONE;
                if i.consume_key(none, egui::Key::ArrowDown) {
                    self.script.picked = (self.script.picked + 1) % count;
                }
                if i.consume_key(none, egui::Key::ArrowUp) {
                    self.script.picked = (self.script.picked + count - 1) % count;
                }
                if i.consume_key(none, egui::Key::Tab) {
                    accept = offer.names.get(self.script.picked).map(|n| n.1.clone());
                }
            });
        }
        let dismissed = offered.is_some()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if let (Some(name), Some((_, offer)), Some(cursor)) =
            (&accept, &offered, self.script.cursor)
        {
            let (fixed, at) = completed(text, offer.start, cursor, name);
            *text = fixed;
            set_cursor(ui.ctx(), id, at, at);
            self.script.cursor = Some(at);
        }
        let jump = self.script.select.take();
        if let Some((from, to)) = jump {
            set_cursor(ui.ctx(), id, from, to);
        }
        if self.script.search.is_none() {
            self.script.found = None;
        }
        let before = text.clone();
        Frame::NONE
            .fill(color(p.surface_sunken))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                let room = ui.available_size();
                egui::ScrollArea::both()
                    .id_salt(id)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            let (margin, gutter_click) = ui.allocate_exact_size(
                                egui::vec2(gutter, room.y),
                                egui::Sense::click(),
                            );
                            // Under the text, so filled in once the line is known.
                            let mark = ui.painter().add(egui::Shape::Noop);
                            let match_mark = ui.painter().add(egui::Shape::Noop);
                            let output = TextEdit::multiline(text)
                                .id(id)
                                .code_editor()
                                .frame(Frame::NONE)
                                .desired_width(f32::INFINITY)
                                .min_size(egui::vec2(0.0, room.y))
                                .layouter(&mut layouter)
                                .show(ui);
                            self.script.focused = output.response.has_focus();
                            if let Some(range) = output.cursor_range {
                                self.script.cursor = Some(range.primary.index.0);
                            }
                            if output.response.lost_focus() {
                                self.editor.end_gesture();
                            }
                            let top = output.galley_pos.y;
                            for (i, row) in output.galley.rows.iter().enumerate() {
                                let wrong = problem_line.is_some_and(|l| l as usize == i + 1);
                                if wrong {
                                    let band = Rect::from_min_max(
                                        pos2(margin.left(), top + row.rect().top()),
                                        pos2(ui.clip_rect().right(), top + row.rect().bottom()),
                                    );
                                    let fill = color(p.status_danger_bg);
                                    ui.painter()
                                        .set(mark, egui::Shape::rect_filled(band, 4.0, fill));
                                }
                            }
                            let of = node.map(|n| (n, &mut self.script.breakpoints));
                            let margin = margin.with_min_y(top);
                            line_marks(
                                ui,
                                look,
                                &gutter_click,
                                margin,
                                &output.galley,
                                of,
                                problem_line,
                            );
                            if let Some((from, to)) = self.script.found {
                                let spot = |i| {
                                    let at = output.galley.pos_from_cursor(CCursor::new(i));
                                    at.translate(output.galley_pos.to_vec2())
                                };
                                let band = spot(from).union(spot(to));
                                let fill = color(p.status_warning_bg);
                                ui.painter()
                                    .set(match_mark, egui::Shape::rect_filled(band, 3.0, fill));
                                if jump.is_some() {
                                    ui.scroll_to_rect(band, None);
                                }
                            }
                            let cursor = output.cursor_range.map(|r| r.primary.index.0);
                            if let Some(range) = output.cursor_range {
                                let chosen = range.primary.index != range.secondary.index;
                                let at = output.galley.pos_from_cursor(range.primary);
                                let at = output.galley_pos + at.left_bottom().to_vec2();
                                // Offered while typing, not on a cursor that only moved there.
                                let typing = *text != before || offered.is_some();
                                let next = cursor
                                    .filter(|_| typing && !chosen && !dismissed && accept.is_none())
                                    .filter(|_| output.response.has_focus())
                                    .and_then(|c| {
                                        offer(text, c, &self.script.properties, &self.script.nodes)
                                    });
                                if let Some(next) = next {
                                    if self.script.picked >= next.names.len() || *text != before {
                                        self.script.picked = 0;
                                    }
                                    offered_list(ui.ctx(), look, at, &next, self.script.picked);
                                    self.script.offer = Some((id, next));
                                } else {
                                    self.script.picked = 0;
                                    let call = cursor
                                        .filter(|_| !chosen && output.response.has_focus())
                                        .filter(|_| text.len() <= COLOURED_UP_TO)
                                        .and_then(|c| call_at(text, c));
                                    if let Some((name, on)) = call {
                                        if let Some((shown, what)) = signature(text, &name) {
                                            hint(ui.ctx(), look, at, &shown, what, on);
                                        }
                                    }
                                }
                            }
                            if let Some((fixed, at)) =
                                cursor.and_then(|c| indented(&before, text, c))
                            {
                                *text = fixed;
                                let mut state = output.state;
                                state
                                    .cursor
                                    .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
                                state.store(ui.ctx(), id);
                            }
                        });
                    });
            });
    }
}

/// Selects the characters from `from` to `to` in the code box `id`.
pub(super) fn set_cursor(ctx: &egui::Context, id: egui::Id, from: usize, to: usize) {
    let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(from),
        CCursor::new(to),
    )));
    state.store(ctx, id);
}

/// The offered names, under the cursor.
pub(super) fn offered_list(
    ctx: &egui::Context,
    look: &Look,
    at: egui::Pos2,
    offer: &Offer,
    picked: usize,
) {
    let p = &look.palette;
    egui::Area::new(egui::Id::unique("script-offer"))
        .order(egui::Order::Foreground)
        .fixed_pos(at + egui::vec2(0.0, 4.0))
        .interactable(false)
        .show(ctx, |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(180.0);
                for (i, (name, _)) in offer.names.iter().enumerate() {
                    let ink = if i == picked {
                        p.accent_text
                    } else {
                        p.text_secondary
                    };
                    ui.label(RichText::new(name).monospace().color(color(ink)));
                }
                ui.label(
                    RichText::new(tr("Tab to write it"))
                        .size(11.0)
                        .color(color(p.text_tertiary)),
                );
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breakpoints_follow_their_lines() {
        let at = |lines: &[u32], before: &str, after: &str| -> Vec<u32> {
            let lines = lines.iter().map(|l| (*l, String::new())).collect();
            moved(&lines, before, after).into_keys().collect()
        };
        // A line written above, below and in between.
        assert_eq!(at(&[1, 3], "a\nb\nc", "a\nb\nx\nc"), [1, 4]);
        assert_eq!(at(&[1, 3], "a\nb\nc", "a\nb\nc\nx"), [1, 3]);
        assert_eq!(at(&[2], "a\nb\nc", "a\n\nb\nc"), [3]);
        // Lines taken away.
        assert_eq!(at(&[2, 4], "a\nb\nc\nd", "a\nc\nd"), [3]);
        assert_eq!(at(&[2], "a\nb", "a\nbb"), [2]);
        assert_eq!(at(&[1, 2, 3], "a\nb\nc", ""), [1]);
    }

    #[test]
    fn the_name_under_the_pointer_comes_with_what_it_is_part_of() {
        let code = "let a = hero.life + 2.5 # hero\nprint(\"hero\")";
        assert_eq!(word_at(code, 9).as_deref(), Some("hero"));
        assert_eq!(word_at(code, 14).as_deref(), Some("hero.life"));
        assert_eq!(word_at(code, 4).as_deref(), Some("a"));
        for at in [0, 7, 18, 20, 27, 40, 500] {
            assert_eq!(word_at(code, at), None, "{at}");
        }
    }
    use crate::i18n::is_translated;

    fn kinds(code: &str) -> Vec<(&str, Part)> {
        parts(code)
            .into_iter()
            .filter(|(_, p)| *p != Part::Plain)
            .map(|(r, p)| (code.get(r).unwrap(), p))
            .collect()
    }

    #[test]
    fn the_call_being_written_is_named_with_its_argument() {
        let at = |code: &str| call_at(code, code.chars().count());
        let call = |name: &str, on| Some((name.to_string(), on));
        assert_eq!(at("fn f() { lerp("), call("lerp", 0));
        assert_eq!(at("lerp(1, max(2, 3), "), call("lerp", 2));
        assert_eq!(at("lerp(1, max(2, "), call("max", 1));
        assert_eq!(at("join([1, 2"), call("join", 0));
        assert_eq!(at("print (\"a, b(\" , "), call("print", 1));
        assert_eq!(at("abs(1) # min("), None);
        assert_eq!(at("if (a, "), call("if", 1));
        assert_eq!(signature("", "if"), None);
        assert_eq!(
            signature("fn lerp(x, y) {}", "lerp"),
            Some(("lerp(x, y)".to_string(), None))
        );
        assert!(signature("", "tween").is_some_and(|(_, what)| what.is_some()));
        // Every name of the language says what it takes.
        for name in LANGUAGE {
            assert!(signature("", name).is_some(), "{name}");
        }
    }

    #[test]
    fn code_is_coloured_by_what_it_is() {
        let code = "fn _ready() { # hi \"no\"\n  let a = \"x\\\" # y\" + str(12.5) if_ }";
        assert_eq!(
            kinds(code),
            [
                ("fn", Part::Keyword),
                ("_ready", Part::Callback),
                ("# hi \"no\"", Part::Comment),
                ("let", Part::Keyword),
                ("\"x\\\" # y\"", Part::Text),
                ("str", Part::Builtin),
                ("12.5", Part::Number),
            ]
        );
    }

    #[test]
    fn the_colouring_covers_any_text() {
        for code in ["", "\"open", "\"a\\", "ñ = 1 # é\n\t€ 🙂 _", "set (\n"] {
            let mut at = 0;
            for (range, _) in parts(code) {
                assert_eq!(range.start, at, "{code:?}");
                assert!(code.get(range.clone()).is_some(), "{code:?}");
                at = range.end;
            }
            assert_eq!(at, code.len(), "{code:?}");
        }
    }

    #[test]
    fn enter_keeps_the_indentation_and_goes_in_after_a_brace() {
        let step = |before: &str, after: &str, cursor| indented(before, after, cursor);
        assert_eq!(
            step("fn a() {}", "fn a() {\n}", 9),
            Some(("fn a() {\n    }".to_string(), 13))
        );
        assert_eq!(
            step("    x = 1", "    x = 1\n", 10),
            Some(("    x = 1\n    ".to_string(), 14))
        );
        assert_eq!(step("x", "x\n", 2), None);
        // Not Enter: a letter, or a pasted block.
        assert_eq!(step("    ", "    a", 5), None);
        assert_eq!(step("    a", "    a\nb\n", 8), None);
    }

    #[test]
    fn names_are_offered_for_the_word_being_typed() {
        let names = |code: &str| {
            offer(code, code.chars().count(), &[], &[])
                .map(|o| o.names.into_iter().map(|n| n.1).collect::<Vec<_>>())
        };
        assert_eq!(names("    pre"), Some(vec!["pressed(".to_string()]));
        assert_eq!(
            names("let speed = 1\nfn f() { sp"),
            Some(vec![
                "speed".to_string(),
                "spawn(".to_string(),
                "split(".to_string()
            ])
        );
        assert_eq!(names("fn _re"), Some(vec!["_ready()".to_string()]));
        for quiet in ["", "p", "# pre", "\"pre", "12", "print", "ñ "] {
            assert_eq!(names(quiet), None, "{quiet:?}");
        }
        assert_eq!(offer("pre(", 3, &[], &[]).unwrap().names[0].1, "pressed");
        assert_eq!(offer("prex", 3, &[], &[]), None);
        assert_eq!(
            completed("a pre b", 2, 5, "pressed("),
            ("a pressed( b".to_string(), 10)
        );
    }

    #[test]
    fn the_parts_of_a_vector_or_a_colour_are_offered_after_a_dot() {
        let names = |code: &str| {
            offer(code, code.chars().count(), &[], &[])
                .map(|o| o.names.into_iter().map(|n| n.0).collect::<Vec<_>>())
                .unwrap_or_default()
        };
        assert_eq!(names("position."), ["x", "y", "z"]);
        assert_eq!(names("self_modulate."), ["r", "g", "b", "a"]);
        assert_eq!(names("let v = vec2(1, 2)\nv."), ["x", "y"]);
        assert_eq!(
            names("let tint = color(1, 1, 1, 1)\ntint."),
            ["r", "g", "b", "a"]
        );
        assert!(names("speed.").is_empty());
        assert!(names("1.").is_empty());
        assert!(names("\"position.").is_empty());
    }

    #[test]
    fn the_properties_of_the_node_are_offered() {
        let names = offer("pos", 3, &["position", "rotation"], &[]).map(|o| o.names);
        assert_eq!(names, Some(vec![("position".into(), "position".into())]));
    }

    #[test]
    fn paths_and_their_properties_are_offered_inside_quotes() {
        let mut tree = SceneTree::new("Nivel", "Node2D").unwrap();
        let root = tree.root();
        let hero = tree.add_child(root, "Hero", "Node2D").unwrap();
        tree.add_child(hero, "Sword", "Sprite2D").unwrap();
        tree.add_child(root, "Door", "Area2D").unwrap();
        let nodes = named(&tree, hero);
        let paths: Vec<&str> = nodes.iter().map(|n| n.0.as_str()).collect();
        assert_eq!(paths, [".", "Sword", "../Door", ".."]);
        let first = |code: &str| {
            offer(code, code.chars().count(), &[], &nodes)
                .map(|o| o.names.iter().map(|n| n.1.clone()).collect::<Vec<_>>())
        };
        assert_eq!(first("get(\"Sw"), Some(vec!["Sword\"".to_string()]));
        assert_eq!(
            first("destroy(\""),
            Some(vec![
                "Sword\"".to_string(),
                "../Door\"".to_string(),
                "..\"".to_string(),
            ])
        );
        assert_eq!(first("set(\"Sword\", \"flip_h"), None);
        assert!(first("set(\"Sword\", \"flip")
            .unwrap()
            .contains(&"flip_h\"".to_string()));
        assert!(first("x = get(\"\", \"posi")
            .unwrap()
            .contains(&"position\"".to_string()));
        assert_eq!(first("print(\"Sw"), None);
        assert_eq!(first("get(\"../Door\")"), None);
        // With the quote already closed, only the name goes in.
        let inside = offer("send(\"Sw\", \"f\")", 8, &[], &nodes).unwrap();
        assert_eq!(inside.names[0].1, "Sword");
    }

    #[test]
    fn the_search_goes_on_and_comes_round() {
        let code = "Speed = speed\nñ speed";
        assert_eq!(find_next(code, "speed", 0), Some(0));
        assert_eq!(find_next(code, "speed", 1), Some(8));
        assert_eq!(find_next(code, "speed", 17), Some(0));
        assert_eq!(find_next(code, "Speed", 1), Some(0));
        assert_eq!(find_next(code, "none", 0), None);
        assert_eq!(find_next(code, "", 0), None);
    }

    #[test]
    fn every_match_is_replaced_without_going_back_over_what_was_put() {
        assert_eq!(
            replace_all("speed = Speed + speed", "speed", "speed2"),
            ("speed2 = speed2 + speed2".to_string(), 3)
        );
        assert_eq!(replace_all("aaaa ñ", "aa", "a"), ("aa ñ".to_string(), 2));
        assert_eq!(
            replace_all("Speed speed", "Speed", "v"),
            ("v speed".to_string(), 1)
        );
        assert_eq!(replace_all("abc", "", "x"), ("abc".to_string(), 0));
    }

    #[test]
    fn what_the_editor_offers_is_translated_and_parses() {
        for (signature, what) in CALLBACKS.iter().chain(FUNCTIONS) {
            assert!(is_translated(what), "{signature}: {what}");
        }
        assert!(Script::parse(NEW_SCRIPT).is_ok());
        assert!(Script::parse(starter("VehicleBody3D")).is_ok());
        for (signature, _) in CALLBACKS {
            assert!(Script::parse(&format!("fn {signature} {{\n}}\n")).is_ok());
        }
    }

    #[test]
    fn the_parser_messages_are_translated() {
        for code in [
            "fn",
            "fn a(1)",
            "fn a() {",
            "let = 1",
            "x = (1",
            "x = ",
            "1 2",
            "1 = 2",
            "\"a",
            "x = $",
            "if 1 { fn b() {} }",
            "fn a() {}\nfn a() {}",
        ] {
            let error = Script::parse(code).err().unwrap();
            let m = error.message.as_str();
            let known = is_translated(m)
                || m.strip_prefix("expected ")
                    .is_some_and(|w| w.starts_with('`') || is_translated(w))
                || m.ends_with("is defined twice")
                || m.starts_with("unexpected character");
            assert!(known, "{code:?}: {m}");
        }
    }
}
