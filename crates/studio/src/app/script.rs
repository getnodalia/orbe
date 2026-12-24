// SPDX-License-Identifier: MIT
//! The script editor: the selected node's script, in the middle of the window in place of the
//! game view. It colours the code, numbers its lines, points at the line that does not parse,
//! keeps the indentation on Enter and lists what a script can call.

use super::*;
use egui::text::{CCursor, CCursorRange, LayoutJob};
use egui::{Color32, FontId, TextFormat};
use orbe_script::{Script, ScriptError};

/// The property a node's script is kept in.
pub(crate) const SCRIPT_KEY: &str = "script";

/// What a new script starts with.
pub(crate) const NEW_SCRIPT: &str =
    "# Runs once, when the game starts.\nfn _ready() {\n}\n\n# Runs every frame.\nfn _process(delta) {\n}\n";

/// Above this many bytes the code is drawn in one colour, to keep typing quick.
const COLOURED_UP_TO: usize = 100_000;

/// The size of the code, in points.
const CODE_SIZE: f32 = 13.5;

/// Functions the engine calls on a script, with when it does.
pub(crate) const CALLBACKS: &[(&str, &str)] = &[
    ("_ready()", "When the node enters the game"),
    ("_process(delta)", "Every frame"),
    ("_physics_process(delta)", "Before every physics step"),
    ("_entered(path)", "A body or area comes into this area"),
    ("_exited(path)", "A body or area leaves this area"),
    ("_timeout()", "This timer runs out"),
    ("_pressed()", "This button is pressed"),
    ("_toggled(on)", "This button is switched"),
    ("_value_changed(value)", "This slider or bar changes"),
    ("_text_changed(text)", "The text of this field changes"),
    ("_text_submitted(text)", "Enter is pressed in this field"),
    ("_item_selected(index)", "An item of this list is chosen"),
    ("_tab_changed(index)", "Another tab is shown"),
    ("_target_reached()", "The navigation agent arrives"),
];

/// Functions a script can call, with what they do.
pub(crate) const FUNCTIONS: &[(&str, &str)] = &[
    ("get(path, property)", "Read a property of a node"),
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
    ("emit(signal, value)", "Tell whoever is connected"),
    (
        "connect(path, signal, function)",
        "Listen to a signal of a node",
    ),
    ("disconnect(path, signal, function)", "Stop listening to it"),
    ("set_cell(path, cell, tile)", "Put a tile in a layer"),
    ("erase_cell(path, cell)", "Empty a cell of a layer"),
    ("time()", "Seconds since the game began"),
    ("print(value)", "Write to the output"),
];

/// Names the language itself gives, coloured like the engine's.
const LANGUAGE: &[&str] = &[
    "len", "str", "int", "float", "type", "vec2", "vec3", "range", "append", "keys", "has", "abs",
    "min", "max", "floor", "ceil", "sqrt", "sin", "cos", "pow",
];

const KEYWORDS: &[&str] = &[
    "let", "fn", "if", "else", "while", "for", "in", "return", "break", "continue", "true",
    "false", "nil", "and", "or", "not",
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
            let engine = |name: &str| {
                FUNCTIONS
                    .iter()
                    .any(|(f, _)| f.split('(').next() == Some(name))
                    || LANGUAGE.contains(&name)
                    || ["strength", "floor_normal", "is_on_wall", "is_on_ceiling"].contains(&name)
                    || ["get_cell", "apply_torque_impulse"].contains(&name)
            };
            if KEYWORDS.contains(&word) {
                Part::Keyword
            } else if word.starts_with('_') && called {
                Part::Callback
            } else if called && engine(word) {
                Part::Builtin
            } else {
                Part::Plain
            }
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
    if let Some(c) = message.strip_prefix("unexpected character ") {
        return tr_with("Unexpected character {}", c);
    }
    tr(message)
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
                    actions.push(Action::SetScript(h, NEW_SCRIPT.to_string()));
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
            match &problem {
                Some(e) => {
                    let line = tr_with("Line {}", &e.line.to_string());
                    let mut message = format!("{line}: {}", describe(&e.message));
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
        self.code_box(ui, look, id, &mut text, problem.map(|e| e.line));
        if text != code {
            actions.push(Action::SetScript(h, text));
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
    ) {
        let p = &look.palette;
        let font = FontId::monospace(CODE_SIZE);
        let inks = [
            color(p.text_primary),
            color(p.text_tertiary),
            color(p.status_success_fg),
            color(p.status_warning_fg),
            color(p.accent_text),
            color(p.status_info_fg),
            color(p.accent_text),
        ];
        let lines = text.split('\n').count();
        let digits = lines.max(10).to_string().len();
        let digit = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
        let gutter = digit * digits as f32 + 18.0;
        let format = |ink: Color32| TextFormat::simple(font.clone(), ink);
        let mut layouter = |ui: &Ui, buffer: &dyn egui::TextBuffer, _wrap: f32| {
            let code = buffer.as_str();
            let mut job = LayoutJob::default();
            job.wrap.max_width = f32::INFINITY;
            if code.len() > COLOURED_UP_TO {
                job.append(code, 0.0, format(inks[0]));
            } else {
                for (range, part) in parts(code) {
                    let ink = inks.get(part as usize).copied().unwrap_or(inks[0]);
                    job.append(code.get(range).unwrap_or(""), 0.0, format(ink));
                }
            }
            ui.fonts_mut(|f| f.layout_job(job))
        };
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
                            let (margin, _) = ui.allocate_exact_size(
                                egui::vec2(gutter, room.y),
                                egui::Sense::hover(),
                            );
                            // Under the text, so filled in once the line is known.
                            let mark = ui.painter().add(egui::Shape::Noop);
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
                                let y = top + row.rect().center().y;
                                if wrong {
                                    let band = Rect::from_min_max(
                                        pos2(margin.left(), top + row.rect().top()),
                                        pos2(ui.clip_rect().right(), top + row.rect().bottom()),
                                    );
                                    let fill = color(p.status_danger_bg);
                                    ui.painter()
                                        .set(mark, egui::Shape::rect_filled(band, 4.0, fill));
                                }
                                ui.painter().text(
                                    pos2(margin.right() - 10.0, y),
                                    egui::Align2::RIGHT_CENTER,
                                    (i + 1).to_string(),
                                    font.clone(),
                                    color(if wrong {
                                        p.status_danger_fg
                                    } else {
                                        p.text_tertiary
                                    }),
                                );
                            }
                            let cursor = output.cursor_range.map(|r| r.primary.index.0);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::is_translated;

    fn kinds(code: &str) -> Vec<(&str, Part)> {
        parts(code)
            .into_iter()
            .filter(|(_, p)| *p != Part::Plain)
            .map(|(r, p)| (code.get(r).unwrap(), p))
            .collect()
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
    fn what_the_editor_offers_is_translated_and_parses() {
        for (signature, what) in CALLBACKS.iter().chain(FUNCTIONS) {
            assert!(is_translated(what), "{signature}: {what}");
        }
        assert!(Script::parse(NEW_SCRIPT).is_ok());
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
