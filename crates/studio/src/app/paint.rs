// SPDX-License-Identifier: MIT
//! The desk where a paint is written, under the view: what is typed is seen on the scene at once,
//! with everything a paint can use listed beside it.

use super::script::{self, Offer, Part, CODE_SIZE};
use super::*;
use egui::text::{CCursor, CCursorRange};
use egui::FontId;
use orbe_paint::{Output, Paint, PaintError, EXAMPLES, FUNCTIONS, LINES, NAMES};
use std::time::SystemTime;

/// The words a paint is written with.
const WORDS: [&str; 11] = [
    "param",
    "picture",
    "let",
    "from",
    "to",
    "as",
    "numbers",
    "and",
    "or",
    "not",
    "orbe_paint",
];

/// How long after the last letter what is written goes to the file, in seconds.
const REST: f64 = 0.35;

/// How often the file is looked at for changes made elsewhere, in seconds.
const LOOK_EVERY: f64 = 1.0;

/// The folder of a project where new paints go.
const FOLDER: &str = "materials";

/// How wide the list of what a paint can use is.
const HELP: f32 = 300.0;

/// A paint being written.
pub(super) struct Open {
    file: PathBuf,
    text: String,
    /// What the file has.
    saved: String,
    stamp: Option<SystemTime>,
    /// When a letter was last typed.
    typed: Option<f64>,
    looked: f64,
    wrong: Option<PaintError>,
}

/// What the desk remembers.
#[derive(Default)]
pub(crate) struct Desk {
    pub(super) open: Option<Open>,
    /// Whether the code has the keyboard, so undo is its own.
    pub(super) focused: bool,
    cursor: Option<usize>,
    offer: Option<Offer>,
    picked: usize,
    /// What is looked for among what a paint can use.
    query: String,
    /// Goes in the code where the cursor is.
    insert: Option<String>,
    /// A line to go to.
    go: Option<u32>,
}

fn stamp_of(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).ok()?.modified().ok()
}

impl Open {
    fn new(file: PathBuf) -> Result<Open, String> {
        let said = |e: std::io::Error| format!("{}: {e}", file.display());
        let text = std::fs::read_to_string(&file).map_err(said)?;
        Ok(Open {
            stamp: stamp_of(&file),
            wrong: Paint::parse(&text).err(),
            saved: text.clone(),
            text,
            typed: None,
            looked: 0.0,
            file,
        })
    }

    /// Goes with its file when it, or a folder it is in, goes from `from` to `to`.
    pub(super) fn moved(&mut self, from: &Path, to: &Path) {
        if let Ok(rest) = self.file.strip_prefix(from) {
            self.file = if rest.as_os_str().is_empty() {
                to.to_path_buf()
            } else {
                to.join(rest)
            };
        }
    }

    /// Writes what is not in the file yet. True when there was something.
    fn keep(&mut self) -> Result<bool, String> {
        self.typed = None;
        if self.text == self.saved {
            return Ok(false);
        }
        crate::rename::write_whole(&self.file, &self.text)
            .map_err(|e| format!("{}: {e}", self.file.display()))?;
        self.saved.clone_from(&self.text);
        self.stamp = stamp_of(&self.file);
        Ok(true)
    }

    /// Takes what another program wrote, unless something typed here is still to be kept.
    fn follow(&mut self, now: f64) {
        if now - self.looked < LOOK_EVERY || self.text != self.saved {
            return;
        }
        self.looked = now;
        let stamp = stamp_of(&self.file);
        if stamp.is_none() || stamp == self.stamp {
            return;
        }
        if let Ok(text) = std::fs::read_to_string(&self.file) {
            self.stamp = stamp;
            self.wrong = Paint::parse(&text).err();
            self.saved.clone_from(&text);
            self.text = text;
        }
    }
}

/// The name of a function as a list of them writes it, without its arguments.
fn name_of(signature: &str) -> &str {
    signature.split('(').next().unwrap_or(signature)
}

fn is_output(word: &str) -> bool {
    Output::ALL.iter().any(|o| o.name() == word)
}

/// The code of a paint cut in stretches, for its colours.
fn parts(code: &str) -> Vec<(std::ops::Range<usize>, Part)> {
    script::parts_by(code, &|word, called| {
        if WORDS.contains(&word) {
            Part::Keyword
        } else if called && FUNCTIONS.iter().any(|(s, _)| name_of(s) == word) {
            Part::Builtin
        } else if is_output(word) || NAMES.iter().any(|(n, _)| *n == word) {
            Part::Callback
        } else {
            Part::Plain
        }
    })
}

/// What went wrong, in the editor's language.
pub(crate) fn told(error: &PaintError) -> String {
    let what = tr_with(error.message, &error.about);
    match error.line {
        0 => what,
        line => format!("{}: {what}", tr_with("Line {}", &line.to_string())),
    }
}

/// The names `code` gives to things.
fn declared(code: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in code.lines() {
        let mut words = line.split_whitespace();
        if !matches!(words.next(), Some("param" | "picture" | "let")) {
            continue;
        }
        let name = words.next().unwrap_or("").split('=').next().unwrap_or("");
        if !name.is_empty() && !out.iter().any(|n| n == name) {
            out.push(name.to_owned());
        }
    }
    out
}

/// What can finish the word that ends at the character `cursor` of `code`.
fn offer(code: &str, cursor: usize) -> Option<Offer> {
    let byte = code.char_indices().nth(cursor).map_or(code.len(), |c| c.0);
    let (before, after) = (code.get(..byte)?, code.get(byte..)?);
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let start = before.trim_end_matches(word).len();
    let typed = before.get(start..)?;
    let quiet = parts(code)
        .into_iter()
        .any(|(r, p)| matches!(p, Part::Comment | Part::Text) && r.start < byte && byte <= r.end);
    if typed.chars().count() < 2
        || typed.starts_with(|c: char| c.is_ascii_digit())
        || after.starts_with(word)
        || before.get(..start)?.ends_with('.')
        || quiet
    {
        return None;
    }
    let plain = |n: &str| (n.to_owned(), n.to_owned());
    let mut names: Vec<(String, String)> = declared(code).iter().map(|n| plain(n)).collect();
    names.extend(Output::ALL.map(|o| plain(o.name())));
    names.extend(NAMES.map(|(n, _)| plain(n)));
    names.extend(WORDS.map(plain));
    names.extend(FUNCTIONS.map(|(s, _)| {
        let name = name_of(s);
        let open = if after.starts_with('(') { "" } else { "(" };
        (name.to_owned(), format!("{name}{open}"))
    }));
    let mut kept: Vec<(String, String)> = Vec::new();
    for (name, text) in names {
        if name != typed && name.starts_with(typed) && !kept.iter().any(|(n, _)| *n == name) {
            kept.push((name, text));
        }
    }
    kept.truncate(8);
    (!kept.is_empty()).then(|| Offer {
        start: cursor - typed.chars().count(),
        names: kept,
    })
}

/// A file of `folder` that is not there yet, called after `name`, that ends in `extension`.
pub(super) fn free(folder: &Path, name: &str, extension: &str) -> PathBuf {
    let base: String = name
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-");
    let named = |tail: String| folder.join(format!("{base}{tail}.{extension}"));
    let first = named(String::new());
    if !first.exists() {
        return first;
    }
    (2..10_000)
        .map(|i| named(format!("-{i}")))
        .find(|f| !f.exists())
        .unwrap_or(first)
}

impl Studio {
    /// Writes what is still to be kept of the open paint, and shows it on the scene.
    pub(super) fn keep_paint(&mut self) {
        let Some(open) = &mut self.paint.open else {
            return;
        };
        match open.keep() {
            Ok(true) => self.assets.hurry(),
            Ok(false) => {}
            Err(e) => self.status = Some((e, true)),
        }
    }

    pub(super) fn close_paint(&mut self) {
        self.keep_paint();
        self.paint.open = None;
        self.paint.focused = false;
    }

    /// Opens the paint in `file` under the view.
    pub(super) fn open_paint(&mut self, file: PathBuf) {
        self.close_paint();
        match Open::new(file) {
            Ok(open) => {
                self.paint = Desk {
                    open: Some(open),
                    ..Desk::default()
                };
                self.mixer.open = false;
                self.close_theme();
            }
            Err(e) => self.status = Some((e, true)),
        }
    }

    /// Opens the paint a property names.
    pub(super) fn edit_paint(&mut self, value: &str) {
        let (Some(root), Some(folder)) = (self.assets.root(), self.assets.folder()) else {
            return;
        };
        match crate::assets::locate_model(root, folder, value) {
            Ok(file) => self.open_paint(file),
            Err(e) => self.status = Some((e, true)),
        }
    }

    /// Writes one of the examples as a new paint of the project, lays it on what is picked and
    /// opens it.
    pub(super) fn new_paint(&mut self, example: usize) {
        let Some(root) = self.assets.root().map(Path::to_path_buf) else {
            let first = tr("Save the scene to see its project's files");
            self.status = Some((first, true));
            return;
        };
        let Some((name, source)) = EXAMPLES.get(example) else {
            return;
        };
        let picked = self.editor.selection();
        let kind = picked.and_then(|h| Some(self.editor.tree().node(h)?.kind()));
        let space = kind.is_none_or(|k| k.ends_with("3D") || k == "GridMap");
        let source = if space {
            (*source).to_owned()
        } else {
            orbe_paint::in_pixels(source)
        };
        let folder = root.join(FOLDER);
        let file = free(&folder, name, orbe_paint::EXTENSION);
        let written = std::fs::create_dir_all(&folder)
            .and_then(|()| crate::rename::write_whole(&file, &source))
            .map_err(|e| format!("{}: {e}", file.display()))
            .map(|()| self.files.listed = None);
        match written {
            Ok(()) => {
                self.lay_paint(&file);
                self.open_paint(file);
            }
            Err(e) => self.status = Some((e, true)),
        }
    }

    /// Lays the paint in `file` on what is picked, when that can wear one.
    pub(super) fn lay_paint(&mut self, file: &Path) {
        let picked = self.editor.selection();
        let kind = picked.and_then(|h| Some(self.editor.tree().node(h)?.kind()));
        if !kind.is_some_and(crate::inspector::takes_paint) {
            let why = tr("A material goes on something that is drawn");
            self.status = Some((why, true));
            return;
        }
        let value = match self.assets.root() {
            Some(root) => crate::models::bring(root, file),
            None => Err(tr("Save the scene to see its project's files")),
        };
        match value {
            Ok(value) => {
                let key = orbe_render3d::PAINT.to_owned();
                self.apply(Action::SetValue(key, Variant::Str(value)));
                self.apply(Action::EndDrag);
            }
            Err(e) => self.status = Some((e, true)),
        }
    }

    pub(super) fn paint_panel(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let p = &look.palette;
        let now = ui.input(|i| i.time);
        let Some(open) = &mut self.paint.open else {
            return;
        };
        open.follow(now);
        ui.horizontal(|ui| {
            let (mark, _) = ui.allocate_exact_size(egui::vec2(16.0, 32.0), egui::Sense::hover());
            let mark = Rect::from_center_size(mark.center(), egui::Vec2::splat(16.0));
            glyph::paint(ui, mark, "palette", color(p.text_secondary));
            let name = open.file.file_name().unwrap_or_default().to_string_lossy();
            ui.label(RichText::new(name).font(FontId::new(13.5, look.strong.clone())));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if glyph::button(ui, look, "close", "", &tr("Close"), true, false).clicked() {
                    actions.push(Action::ClosePaint);
                }
                let (said, ink) = match &open.wrong {
                    Some(e) => (told(e), p.status_danger_fg),
                    None if open.text != open.saved => return,
                    None => (tr("Saved"), p.text_tertiary),
                };
                let said = RichText::new(said).size(12.5).color(color(ink));
                let label = egui::Label::new(said)
                    .truncate()
                    .sense(egui::Sense::click());
                let label = ui.add(label);
                if let Some(e) = open.wrong.as_ref().filter(|e| e.line > 0) {
                    if label
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.paint.go = Some(e.line);
                    }
                }
            });
        });
        ui.add_space(4.0);
        let room = ui.available_rect_before_wrap();
        // The list goes before the code gets narrow.
        let helped = room.width() > HELP * 2.2;
        let split = room.right() - if helped { HELP } else { 0.0 };
        let code = room.with_max_x(split - if helped { 14.0 } else { 0.0 });
        if helped {
            let side = room.with_min_x(split);
            let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("paint-help").max_rect(side));
            ui.set_clip_rect(side.expand(2.0));
            self.paint.help(&mut ui, look);
        }
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt("paint-code").max_rect(code));
        self.paint.code(&mut child, look, now);
        ui.advance_cursor_after_rect(room);
        let Some(open) = &self.paint.open else {
            return;
        };
        match open.typed {
            Some(at) if now - at >= REST => self.keep_paint(),
            Some(at) => {
                let left = std::time::Duration::from_secs_f64((REST - (now - at)).max(0.01));
                ui.ctx().request_repaint_after(left);
            }
            None => {}
        }
    }
}

impl Desk {
    /// Everything a paint can use, to read and to put in the code.
    fn help(&mut self, ui: &mut Ui, look: &Look) {
        let p = &look.palette;
        ui.add(
            TextEdit::singleline(&mut self.query)
                .hint_text(tr("Search"))
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(6.0);
        let words = self.query.to_lowercase();
        let outputs = Output::ALL.map(|o| (o.name(), o.about()));
        let groups: [(&str, &[(&str, &str)]); 4] = [
            ("Lines", &LINES),
            ("What it sets", &outputs),
            ("What it knows", &NAMES),
            ("Functions", &FUNCTIONS),
        ];
        egui::ScrollArea::vertical()
            .id_salt("paint-help-rows")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width() - 10.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                for (title, rows) in groups {
                    let mut titled = false;
                    for (name, about) in rows {
                        let about = tr(about);
                        let all = format!("{name} {about}").to_lowercase();
                        if !words.split_whitespace().all(|w| all.contains(w)) {
                            continue;
                        }
                        if !std::mem::replace(&mut titled, true) {
                            ui.add_space(4.0);
                            let font = FontId::new(12.5, look.strong.clone());
                            ui.label(RichText::new(tr(title)).font(font));
                        }
                        if entry(ui, look, name, &about) {
                            self.insert = Some(match title {
                                "What it sets" => format!("{name} = "),
                                "Functions" => format!("{}(", name_of(name)),
                                _ => (*name).to_owned(),
                            });
                        }
                    }
                }
                ui.add_space(8.0);
                let hint = RichText::new(tr("A click writes it in the code")).size(11.0);
                ui.label(hint.color(color(p.text_tertiary)));
            });
    }

    /// The code, with its line numbers.
    fn code(&mut self, ui: &mut Ui, look: &Look, now: f64) {
        let Some(open) = &mut self.open else {
            return;
        };
        let p = &look.palette;
        let text = &mut open.text;
        let id = egui::Id::unique(("paint-code", &open.file));
        let font = FontId::monospace(CODE_SIZE);
        let digits = text.split('\n').count().max(10).to_string().len();
        let digit = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
        let gutter = digit * digits as f32 + 24.0;
        let mut layouter = |ui: &Ui, buffer: &dyn egui::TextBuffer, _wrap: f32| {
            script::laid_out_by(ui, look, buffer.as_str(), &parts)
        };
        // The keys that work the offered names, before the code takes them.
        let mut accept = None;
        let offered = self.offer.take().filter(|_| self.focused);
        let mut dismissed = false;
        if let Some(offer) = &offered {
            let count = offer.names.len();
            ui.input_mut(|i| {
                let none = egui::Modifiers::NONE;
                if i.consume_key(none, egui::Key::ArrowDown) {
                    self.picked = (self.picked + 1) % count;
                }
                if i.consume_key(none, egui::Key::ArrowUp) {
                    self.picked = (self.picked + count - 1) % count;
                }
                if i.consume_key(none, egui::Key::Tab) {
                    accept = offer.names.get(self.picked).map(|n| n.1.clone());
                }
                dismissed = i.consume_key(none, egui::Key::Escape);
            });
        }
        let before = text.clone();
        if let (Some(name), Some(offer), Some(cursor)) = (&accept, &offered, self.cursor) {
            let (fixed, at) = script::completed(text, offer.start, cursor, name);
            *text = fixed;
            script::set_cursor(ui.ctx(), id, at, at);
            self.cursor = Some(at);
        }
        if let Some(new) = self.insert.take() {
            let at = self.cursor.unwrap_or_else(|| text.chars().count());
            let (fixed, at) = script::completed(text, at, at, &new);
            *text = fixed;
            script::set_cursor(ui.ctx(), id, at, at);
            self.cursor = Some(at);
            ui.memory_mut(|m| m.request_focus(id));
        }
        let go = self.go.take();
        if let Some(line) = go {
            let lines = text.split('\n').take(line.saturating_sub(1) as usize);
            let at = lines.map(|l| l.chars().count() + 1).sum();
            script::set_cursor(ui.ctx(), id, at, at);
            ui.memory_mut(|m| m.request_focus(id));
        }
        let wrong = open.wrong.as_ref().map(|e| e.line).filter(|l| *l > 0);
        Frame::NONE
            .fill(color(p.surface_sunken))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                let room = ui.available_size();
                let area = egui::ScrollArea::both()
                    .id_salt(id)
                    .auto_shrink([false, false]);
                area.show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let size = egui::vec2(gutter, room.y);
                        let (margin, numbers) = ui.allocate_exact_size(size, egui::Sense::hover());
                        // Under the text, so filled in once the line is known.
                        let mark = ui.painter().add(egui::Shape::Noop);
                        let output = TextEdit::multiline(text)
                            .id(id)
                            .code_editor()
                            .frame(Frame::NONE)
                            // Room for the bar that scrolls it sideways, under the last line.
                            .margin(Margin {
                                bottom: 14,
                                ..Margin::symmetric(4, 2)
                            })
                            .desired_width(f32::INFINITY)
                            .min_size(egui::vec2(0.0, room.y))
                            .layouter(&mut layouter)
                            .show(ui);
                        self.focused = output.response.has_focus();
                        let top = output.galley_pos.y;
                        let row = |line: u32| output.galley.rows.get(line as usize - 1);
                        let band = |line: u32| {
                            let row = row(line)?.rect();
                            Some(Rect::from_min_max(
                                pos2(margin.left(), top + row.top()),
                                pos2(ui.clip_rect().right(), top + row.bottom()),
                            ))
                        };
                        if let Some(band) = wrong.and_then(band) {
                            let fill = color(p.status_danger_bg);
                            let shape = egui::Shape::rect_filled(band, 4.0, fill);
                            ui.painter().set(mark, shape);
                        }
                        if let Some(band) = go.and_then(band) {
                            ui.scroll_to_rect(band, Some(egui::Align::Center));
                        }
                        let margin = margin.with_min_y(top);
                        script::line_marks(ui, look, &numbers, margin, &output.galley, None, wrong);
                        let Some(range) = output.cursor_range else {
                            return;
                        };
                        let cursor = range.primary.index.0;
                        self.cursor = Some(cursor);
                        let chosen = range.primary.index != range.secondary.index;
                        let at = output.galley.pos_from_cursor(range.primary);
                        let at = output.galley_pos + at.left_bottom().to_vec2();
                        let alone = !chosen && output.response.has_focus();
                        // Offered while typing, not on a cursor that only moved there.
                        let typing = *text != before || offered.is_some();
                        let next = (alone && typing && !dismissed && accept.is_none())
                            .then(|| offer(text, cursor))
                            .flatten();
                        if let Some(next) = next {
                            if self.picked >= next.names.len() || *text != before {
                                self.picked = 0;
                            }
                            script::offered_list(ui.ctx(), look, at, &next, self.picked);
                            self.offer = Some(next);
                        } else {
                            self.picked = 0;
                            let call = alone.then(|| script::call_at(text, cursor)).flatten();
                            if let Some((name, on)) = call {
                                let known = FUNCTIONS.iter().find(|(s, _)| name_of(s) == name);
                                if let Some((shown, what)) = known {
                                    script::hint(ui.ctx(), look, at, shown, Some(what), on);
                                }
                            }
                        }
                        if let Some((fixed, at)) = script::indented(&before, text, cursor) {
                            *text = fixed;
                            let mut state = output.state;
                            let one = CCursorRange::one(CCursor::new(at));
                            state.cursor.set_char_range(Some(one));
                            state.store(ui.ctx(), id);
                        }
                    });
                });
            });
        if *text != before {
            open.wrong = Paint::parse(text).err();
            open.typed = Some(now);
        }
    }
}

/// A row of the list: how it is written and what it is. True when it is to go in the code.
fn entry(ui: &mut Ui, look: &Look, name: &str, about: &str) -> bool {
    let p = &look.palette;
    let width = ui.available_width() - 16.0;
    let laid = |text: &str, font: FontId, ink: nodalia_theme::Rgba| {
        let text = text.to_owned();
        ui.painter().layout(text, font, color(ink), width)
    };
    let head = laid(name, FontId::monospace(12.0), p.text_primary);
    let body = laid(
        about,
        FontId::new(11.5, look.medium.clone()),
        p.text_secondary,
    );
    let height = head.size().y + body.size().y + 9.0;
    let size = egui::vec2(ui.available_width(), height);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    if response.hovered() || response.has_focus() {
        let over = color(p.control_bg_hover);
        ui.painter().rect_filled(rect, 6.0, over);
    }
    let at = rect.min + egui::vec2(8.0, 4.0);
    let below = at + egui::vec2(0.0, head.size().y + 1.0);
    ui.painter().galley(at, head, color(p.text_primary));
    ui.painter().galley(below, body, color(p.text_secondary));
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbe-paint-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn what_is_typed_is_kept_and_what_others_write_is_followed() {
        let dir = folder("keep");
        let file = dir.join("a.paint");
        std::fs::write(&file, "orbe_paint 1\ncolor = 1\n").unwrap();
        let mut open = Open::new(file.clone()).unwrap();
        assert!(open.wrong.is_none());
        assert_eq!(open.keep(), Ok(false));
        open.text.push_str("glow = 1\n");
        assert_eq!(open.keep(), Ok(true));
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .ends_with("glow = 1\n"));
        // Written elsewhere.
        open.stamp = None;
        std::fs::write(&file, "orbe_paint 1\ncolor =\n").unwrap();
        open.follow(10.0);
        assert_eq!(open.text, "orbe_paint 1\ncolor =\n");
        assert_eq!(open.wrong.as_ref().map(|e| e.line), Some(2));
        // What is still to be kept wins.
        open.text.push('#');
        open.stamp = None;
        open.follow(20.0);
        assert!(open.text.ends_with('#'));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_paint_never_takes_the_place_of_another() {
        let dir = folder("free");
        let first = free(&dir, "Leaves in the wind", "paint");
        assert_eq!(first, dir.join("leaves-in-the-wind.paint"));
        std::fs::write(&first, "x").unwrap();
        let second = free(&dir, "Leaves in the wind", "paint");
        assert_eq!(second, dir.join("leaves-in-the-wind-2.paint"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn names_are_offered_while_they_are_written() {
        let offered = |code: &str| {
            let offer = offer(code, code.chars().count());
            offer.map_or_else(Vec::new, |o| o.names.into_iter().map(|n| n.1).collect())
        };
        assert_eq!(offered("let shallow = 1\ncolor = sha"), ["shallow"]);
        assert_eq!(offered("color = noi"), ["noise("]);
        assert_eq!(offered("rou"), ["roughness", "round("]);
        assert!(offered("# noi").is_empty());
        assert!(offered("color = world.xy").is_empty());
        assert!(offered("n").is_empty());
    }

    #[test]
    fn a_paint_is_coloured_by_what_its_words_are() {
        let code = "param a = 1 # noise\ncolor = noise(uv)";
        let of = |word: &str| {
            let all = parts(code);
            let found = all
                .iter()
                .rev()
                .find(|(r, _)| code.get(r.clone()) == Some(word));
            found.map(|(_, p)| *p)
        };
        assert_eq!(of("param"), Some(Part::Keyword));
        assert_eq!(of("color"), Some(Part::Callback));
        assert_eq!(of("noise"), Some(Part::Builtin));
        assert_eq!(of("uv"), Some(Part::Callback));
        assert_eq!(of("# noise"), Some(Part::Comment));
    }

    #[test]
    fn all_that_is_said_of_paints_is_translated() {
        let translated = crate::i18n::is_translated;
        let outputs = Output::ALL.map(|o| o.about());
        let lists = [&LINES[..], &NAMES, &FUNCTIONS].concat();
        let all = lists.iter().map(|(_, about)| *about).chain(outputs);
        for text in all.chain(EXAMPLES.map(|(name, _)| name)) {
            assert!(translated(text), "{text}");
        }
        for text in orbe_paint::MESSAGES {
            assert!(translated(text), "{text}");
        }
    }
}
