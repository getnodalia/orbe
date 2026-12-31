// SPDX-License-Identifier: MIT
//! The desk where a theme is made, under the view: the controls it speaks of, what it says of the
//! one that is picked, and how that one looks with it.

use super::states::row;
use super::*;
use crate::inspector::{drag, editor, labelled_axes, menu_line, spec, Field, Says};
use crate::looks::{self, Class, Item, Thing, CLASSES, SAMPLE};
use crate::pickers::{self, Sort};
use egui::{pos2, vec2, FontId};
use orbe_scene::Theme;
use std::collections::BTreeMap;
use std::time::SystemTime;

/// How long after the last change it goes to the file, in seconds.
const REST: f64 = 0.35;
/// How often the file is looked at for changes made elsewhere, in seconds.
const LOOK_EVERY: f64 = 1.0;
/// Changes to one thing no further apart than this, in seconds, are undone together.
const TOGETHER: f64 = 0.8;
/// Most changes that can be undone.
const MOST_UNDONE: usize = 200;
/// The folder of a project where new themes go.
const FOLDER: &str = "themes";
/// How wide the list of controls is, and what a control looks like.
const LIST: f32 = 190.0;
/// Room for the button that takes away what a theme says.
const OFF: f32 = 36.0;

/// The box of a theme: what it says of its face, edge, corners and shadow.
type Style = BTreeMap<String, Variant>;

/// A theme being made.
struct Open {
    file: PathBuf,
    /// Its path in the project.
    path: String,
    theme: Theme,
    /// What the file says.
    saved: Theme,
    stamp: Option<SystemTime>,
    /// When it was last changed here, and what.
    changed: Option<(f64, String)>,
    /// Whether that is still to be written.
    unkept: bool,
    looked: f64,
    wrong: Option<String>,
    undo: Vec<Theme>,
    redo: Vec<Theme>,
    /// Another number whenever it says something else.
    version: u64,
}

/// What a picture of the preview shows.
type Shown = (u64, usize, u64, u32, String);

/// What the desk remembers.
#[derive(Default)]
pub(crate) struct Desk {
    open: Option<Open>,
    /// The class that is picked, in [`CLASSES`].
    class: usize,
    /// The box whose parts are listed.
    unfolded: Option<String>,
    preview: Option<(Shown, egui::TextureHandle)>,
    /// Whether the pointer is over the desk, so undo is its own.
    pub(super) over: bool,
}

fn stamp_of(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).ok()?.modified().ok()
}

impl Open {
    fn new(file: PathBuf, path: String) -> Open {
        let (theme, wrong) = match crate::themes::read(&file, &path) {
            Ok(theme) => (theme, None),
            Err(e) => (Theme::new(), Some(e)),
        };
        Open {
            stamp: stamp_of(&file),
            file,
            path,
            saved: theme.clone(),
            theme,
            changed: None,
            unkept: false,
            looked: 0.0,
            wrong,
            undo: Vec::new(),
            redo: Vec::new(),
            version: 0,
        }
    }

    /// Takes `theme` as what `what` was changed to at `now`.
    fn change(&mut self, theme: Theme, what: &str, now: f64) {
        let together = self
            .changed
            .as_ref()
            .is_some_and(|(at, of)| of == what && now - at < TOGETHER);
        let was = std::mem::replace(&mut self.theme, theme);
        if !together {
            self.undo.push(was);
            if self.undo.len() > MOST_UNDONE {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.touched(what, now);
    }

    fn touched(&mut self, what: &str, now: f64) {
        self.changed = Some((now, what.to_owned()));
        self.unkept = true;
        self.version += 1;
    }

    /// Goes back to how it was before the last change, or forward again.
    fn turn(&mut self, forward: bool, now: f64) {
        let (from, to) = if forward {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(theme) = from.pop() {
            to.push(std::mem::replace(&mut self.theme, theme));
            self.touched("", now);
        }
    }

    /// Writes what is not in the file yet.
    fn keep(&mut self) -> Result<(), String> {
        self.unkept = false;
        if self.theme == self.saved || self.wrong.is_some() {
            return Ok(());
        }
        let text = orbe_scene::write_theme(&self.theme);
        crate::rename::write_whole(&self.file, &text)
            .map_err(|e| format!("{}: {e}", self.file.display()))?;
        self.saved.clone_from(&self.theme);
        self.stamp = stamp_of(&self.file);
        Ok(())
    }

    /// Takes what another program wrote, unless something done here is still to be kept.
    fn follow(&mut self, now: f64) {
        if now - self.looked < LOOK_EVERY || self.unkept {
            return;
        }
        self.looked = now;
        let stamp = stamp_of(&self.file);
        if stamp.is_none() || stamp == self.stamp {
            return;
        }
        self.stamp = stamp;
        match crate::themes::read(&self.file, &self.path) {
            Ok(theme) => {
                self.wrong = None;
                if theme != self.theme {
                    self.change(theme.clone(), "file", now);
                    self.unkept = false;
                }
                self.saved = theme;
            }
            Err(e) => self.wrong = Some(e),
        }
    }
}

impl Studio {
    /// Whether a theme is open under the view.
    pub(super) fn theme_open(&self) -> bool {
        self.looks.open.is_some()
    }

    pub(super) fn keep_theme(&mut self) {
        if let Some(Err(e)) = self.looks.open.as_mut().map(Open::keep) {
            self.status = Some((e, true));
        }
    }

    pub(super) fn close_theme(&mut self) {
        self.keep_theme();
        self.looks.open = None;
        self.looks.over = false;
        self.looks.preview = None;
    }

    /// Opens the theme in `file` under the view.
    pub(super) fn open_theme(&mut self, file: PathBuf) {
        self.close_theme();
        let Some(path) = self
            .assets
            .root()
            .and_then(|root| crate::themes::path_of(root, &file))
        else {
            let first = tr("Save the scene to see its project's files");
            self.status = Some((first, true));
            return;
        };
        self.close_paint();
        self.mixer.open = false;
        self.looks.open = Some(Open::new(file, path));
    }

    /// Opens the theme a property names.
    pub(super) fn edit_theme(&mut self, value: &str) {
        let (Some(root), Some(folder)) = (self.assets.root(), self.assets.folder()) else {
            return;
        };
        match crate::assets::locate_model(root, folder, value) {
            Ok(file) => self.open_theme(file),
            Err(e) => self.status = Some((e, true)),
        }
    }

    /// Writes one of the ready-made themes as a new file of the project, gives it to the control
    /// that is picked and opens it.
    pub(super) fn new_theme(&mut self, name: &str) {
        let Some(root) = self.assets.root().map(Path::to_path_buf) else {
            let first = tr("Save the scene to see its project's files");
            self.status = Some((first, true));
            return;
        };
        let folder = root.join(FOLDER);
        let called = if name == "Empty" { "theme" } else { name };
        let file = paint::free(&folder, called, orbe_scene::THEME_EXTENSION);
        let text = orbe_scene::write_theme(&looks::start(name));
        let written = std::fs::create_dir_all(&folder)
            .and_then(|()| crate::rename::write_whole(&file, &text))
            .map_err(|e| format!("{}: {e}", file.display()));
        if let Err(e) = written {
            self.status = Some((e, true));
            return;
        }
        self.files.listed = None;
        self.themes.hurry();
        self.lay_theme(&file);
        self.open_theme(file);
    }

    /// Gives the theme in `file` to the control that is picked.
    pub(super) fn lay_theme(&mut self, file: &Path) {
        let picked = self.editor.selection();
        let tree = self.editor.tree();
        let takes = picked.is_some_and(|h| {
            let kind = tree.node(h).map_or("", |n| n.kind());
            ["Control", "Window"]
                .iter()
                .any(|base| orbe_classes::is_a(kind, base))
        });
        if !takes {
            let why = tr("A theme goes on a control");
            self.status = Some((why, true));
            return;
        }
        let root = self.assets.root();
        if let Some(path) = root.and_then(|root| crate::themes::path_of(root, file)) {
            self.apply(Action::SetValue("theme".to_owned(), Variant::Str(path)));
            self.apply(Action::EndDrag);
        }
    }

    /// Makes the theme at `path` that of every control of the game, or of none.
    pub(super) fn wear_theme(&mut self, path: &str) {
        let Some(root) = self.assets.root().map(Path::to_path_buf) else {
            return;
        };
        let mut project = self.project.clone();
        let kept = project
            .set_theme(path)
            .and_then(|()| project.save(&root).map(|_| ()));
        match kept {
            Ok(()) => self.project = project,
            Err(e) => self.status = Some((e.to_string(), true)),
        }
    }

    pub(super) fn turn_theme(&mut self, forward: bool) {
        let now = self.ctx.input(|i| i.time);
        if let Some(open) = &mut self.looks.open {
            open.turn(forward, now);
            self.themes.put(&open.path, &open.theme);
        }
    }

    /// Goes with its file when it, or a folder it is in, goes from `from` to `to`.
    pub(super) fn theme_moved(&mut self, from: &Path, to: &Path) {
        let Some(open) = &mut self.looks.open else {
            return;
        };
        let Ok(rest) = open.file.strip_prefix(from) else {
            return;
        };
        let file = if rest.as_os_str().is_empty() {
            to.to_path_buf()
        } else {
            to.join(rest)
        };
        let path = self.assets.root();
        if let Some(path) = path.and_then(|root| crate::themes::path_of(root, &file)) {
            open.file = file;
            open.path = path;
        }
    }

    pub(super) fn theme_panel(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let p = &look.palette;
        let now = ui.input(|i| i.time);
        self.looks.over = ui.rect_contains_pointer(ui.max_rect());
        let common = self.project.theme.as_deref();
        let Some(open) = &mut self.looks.open else {
            return;
        };
        open.follow(now);
        ui.horizontal(|ui| {
            let (mark, _) = ui.allocate_exact_size(vec2(16.0, 32.0), egui::Sense::hover());
            let mark = Rect::from_center_size(mark.center(), egui::Vec2::splat(16.0));
            glyph::paint(ui, mark, "brush", color(p.text_secondary));
            let name = open.file.file_name().unwrap_or_default().to_string_lossy();
            ui.label(RichText::new(name).font(FontId::new(13.5, look.strong.clone())));
            ui.add_space(8.0);
            let worn = common == Some(open.path.as_str());
            let all = tr("For the whole game");
            if glyph::button(ui, look, "check", &all, "", true, worn).clicked() {
                let path = if worn {
                    String::new()
                } else {
                    open.path.clone()
                };
                actions.push(Action::WearTheme(path));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if glyph::button(ui, look, "close", "", &tr("Close"), true, false).clicked() {
                    actions.push(Action::CloseTheme);
                }
                let (can, back) = (!open.redo.is_empty(), !open.undo.is_empty());
                if glyph::button(ui, look, "redo", "", &tr("Redo"), can, false).clicked() {
                    actions.push(Action::TurnTheme(true));
                }
                if glyph::button(ui, look, "undo", "", &tr("Undo"), back, false).clicked() {
                    actions.push(Action::TurnTheme(false));
                }
                let (said, ink) = match &open.wrong {
                    Some(e) => (e.clone(), p.status_danger_fg),
                    None if open.unkept => return,
                    None => (tr("Saved"), p.text_tertiary),
                };
                let said = RichText::new(said).size(12.5).color(color(ink));
                ui.add(egui::Label::new(said).truncate());
            });
        });
        ui.add_space(4.0);
        if open.wrong.is_some() {
            // What is not understood is not written over.
            return;
        }
        let room = ui.available_rect_before_wrap();
        // The picture goes before the fields get narrow.
        let wide = SAMPLE.0 * ((room.height() / SAMPLE.1).min(1.6));
        let seen = room.width() - LIST - 330.0;
        let seen = if seen > 180.0 { seen.min(wide) } else { 0.0 };
        let list = room.with_max_x(room.left() + LIST);
        let fields = Rect::from_min_max(
            pos2(list.right() + 14.0, room.top()),
            pos2(
                room.right() - if seen > 0.0 { seen + 14.0 } else { 0.0 },
                room.bottom(),
            ),
        );
        let part = |ui: &mut Ui, salt: &str, rect: Rect| {
            let mut ui = ui.new_child(egui::UiBuilder::new().id_salt(salt).max_rect(rect));
            ui.set_clip_rect(rect.expand(2.0).intersect(ui.clip_rect()));
            ui
        };
        let desk = &mut self.looks;
        classes(&mut part(ui, "theme-classes", list), look, desk);
        let changed = {
            let project = match (self.assets.root(), self.assets.folder()) {
                (Some(root), Some(folder)) => Some(pickers::Project {
                    root,
                    folder,
                    files: std::cell::RefCell::new(&mut self.files),
                }),
                _ => None,
            };
            let mut ui = part(ui, "theme-fields", fields);
            said(&mut ui, look, desk, project.as_ref())
        };
        if let (Some((theme, what)), Some(open)) = (changed, &mut desk.open) {
            open.change(theme, &what, now);
            self.themes.put(&open.path, &open.theme);
        }
        if seen > 0.0 {
            let place = room.with_min_x(room.right() - seen);
            self.theme_sample(&mut part(ui, "theme-sample", place), look, place);
        }
        ui.advance_cursor_after_rect(room);
        let Some(open) = &self.looks.open else {
            return;
        };
        if let Some((at, _)) = open.changed.as_ref().filter(|_| open.unkept) {
            if now - at >= REST {
                self.keep_theme();
            } else {
                let left = std::time::Duration::from_secs_f64((REST - (now - at)).max(0.01));
                ui.ctx().request_repaint_after(left);
            }
        }
    }

    /// The controls of the class that is picked, as the game draws them with the theme.
    fn theme_sample(&mut self, ui: &mut Ui, look: &Look, place: Rect) {
        let Some(open) = &self.looks.open else {
            return;
        };
        let Some(class) = CLASSES.get(self.looks.class) else {
            return;
        };
        let zoom = (place.width() / SAMPLE.0).min(place.height() / SAMPLE.1);
        let zoom = (zoom * ui.ctx().pixels_per_point()).clamp(0.5, 4.0);
        let back = color(look.palette.surface_sunken);
        let shown: Shown = (
            open.version,
            self.looks.class,
            self.assets.generation(),
            zoom.to_bits() ^ u32::from_be_bytes([0, back.r(), back.g(), back.b()]).rotate_left(3),
            format!("{} {}", open.path, crate::i18n::language()),
        );
        if self
            .looks
            .preview
            .as_ref()
            .is_none_or(|(of, _)| *of != shown)
        {
            let image = sampled(class, &open.theme, zoom, back, self.assets.textures());
            let Some(image) = image else {
                return;
            };
            let name = "theme-sample";
            let texture = ui
                .ctx()
                .load_texture(name, image, egui::TextureOptions::LINEAR);
            self.looks.preview = Some((shown, texture));
        }
        if let Some((_, texture)) = &self.looks.preview {
            let size = texture.size_vec2();
            let fit = (place.width() / size.x).min(place.height() / size.y);
            let at = Rect::from_min_size(place.min, size * fit);
            let at = at.translate(vec2(place.width() - at.width(), 0.0));
            egui::Image::new(texture)
                .corner_radius(layout::CONTROL_RADIUS)
                .paint_at(ui, at);
        }
    }
}

/// The picture of the controls of `class` with `theme`, `zoom` pixels for each unit.
fn sampled(
    class: &Class,
    theme: &Theme,
    zoom: f32,
    back: egui::Color32,
    textures: &orbe_render::Textures,
) -> Option<egui::ColorImage> {
    let mut tree = looks::sample(class.name)?;
    let root = tree.root();
    let big = Variant::Vec2(Vec2::new(zoom, zoom));
    tree.set_property(root, "scale", big).ok()?;
    let own = "res://sample.theme".to_string();
    let files = BTreeMap::from([(own.clone(), theme.clone())]);
    tree.set_letters(textures.letters());
    tree.set_themes(std::sync::Arc::new(orbe_scene::Themes::new(
        files,
        Some(own),
    )));
    let part = |v: u8| f32::from(v) / 255.0;
    let clear = Color::new(part(back.r()), part(back.g()), part(back.b()), 1.0).to_linear();
    let list = orbe_render::build_draw_list_with(&tree, textures);
    let (w, h) = ((SAMPLE.0 * zoom) as u32, (SAMPLE.1 * zoom) as u32);
    let image = orbe_render::render(&list, w, h, clear).ok()?;
    let size = [w as usize, h as usize];
    let whole = image.pixels().len() == size[0] * size[1] * 4;
    whole.then(|| egui::ColorImage::from_rgba_unmultiplied(size, image.pixels()))
}

/// The list of controls: a dot says which the theme speaks of.
fn classes(ui: &mut Ui, look: &Look, desk: &mut Desk) {
    let p = &look.palette;
    let Some(open) = &desk.open else {
        return;
    };
    let mut picked = desk.class;
    egui::ScrollArea::vertical()
        .id_salt("theme-classes")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, class) in CLASSES.iter().enumerate() {
                let size = vec2(ui.available_width() - 8.0, 28.0);
                let (rect, row) = ui.allocate_exact_size(size, egui::Sense::click());
                let on = i == desk.class;
                let name = if class.name.is_empty() {
                    tr("Every control")
                } else {
                    class.name.to_owned()
                };
                row.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &name));
                if on || row.hovered() || row.has_focus() {
                    let fill = if on { p.control_bg } else { p.control_bg_hover };
                    ui.painter()
                        .rect_filled(rect, layout::CONTROL_RADIUS, color(fill));
                }
                let icon = if class.name.is_empty() {
                    "layers"
                } else {
                    glyph::node_icon(class.name).0
                };
                let mark = pos2(rect.left() + 16.0, rect.center().y);
                let mark = Rect::from_center_size(mark, egui::Vec2::splat(16.0));
                glyph::paint(ui, mark, icon, color(p.text_secondary));
                let (font, ink) = if on {
                    (look.strong.clone(), p.text_primary)
                } else {
                    (look.medium.clone(), p.text_secondary)
                };
                ui.painter().text(
                    pos2(rect.left() + 32.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    name,
                    FontId::new(12.5, font),
                    color(ink),
                );
                if class.is_said(&open.theme) {
                    let dot = pos2(rect.right() - 10.0, rect.center().y);
                    ui.painter()
                        .circle_filled(dot, 3.0, color(p.accent_default));
                }
                if row.clicked() {
                    picked = i;
                }
            }
        });
    if picked != desk.class {
        desk.class = picked;
        desk.unfolded = None;
    }
}

/// The button at the end of a row that takes away what the theme says there.
fn take_away(ui: &mut Ui, look: &Look, rect: Rect, id: egui::Id) -> bool {
    let at = Rect::from_min_max(pos2(rect.right() - OFF + 4.0, rect.top()), rect.max);
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(at));
    glyph::button(&mut ui, look, "close", "", &tr("Remove"), true, false).clicked()
}

/// Where the field of a row goes: before its button, in the middle of its height.
fn place(rect: Rect) -> Rect {
    let h = crate::inspector::FIELD_HEIGHT.min(rect.height());
    let end = pos2(rect.right() - OFF, rect.center().y + h / 2.0);
    Rect::from_min_max(pos2(rect.left(), rect.center().y - h / 2.0), end)
}

/// A colour and how much of it is seen. `None` when nothing was done; what it became otherwise,
/// which is nothing when it was taken away.
fn color_row(
    ui: &mut Ui,
    look: &Look,
    label: &str,
    (now, usual): (Option<Color>, Color),
    id: egui::Id,
) -> Option<Option<Variant>> {
    let rect = row(ui, look, label);
    let mut c = now.unwrap_or(usual);
    let field = place(rect);
    let half = field.with_max_x(field.center().x - 3.0);
    let says = Says::from(now.is_some());
    let kind = spec("", "", Field::Color, Variant::Nil);
    let (edit, _) = editor(ui, look, &kind, &Variant::Color(c), says, half, id);
    if let Some(Variant::Color(picked)) = edit {
        return Some(Some(Variant::Color(picked)));
    }
    let mut seen = f64::from(c.a) * 100.0;
    let rest = field.with_min_x(field.center().x + 3.0);
    let range = (0.0, 100.0);
    let (changed, _) = ui
        .push_id(id, |ui| {
            drag(ui, look, &mut seen, 1.0, range, rest, None, says, "%", true)
        })
        .inner;
    if changed {
        c.a = (seen / 100.0) as f32;
        return Some(Some(Variant::Color(c)));
    }
    (now.is_some() && take_away(ui, look, rect, id)).then_some(None)
}

/// A whole number.
fn number_row(
    ui: &mut Ui,
    look: &Look,
    label: &str,
    (now, usual, range): (Option<f64>, f64, (f64, f64)),
    id: egui::Id,
) -> Option<Option<Variant>> {
    let rect = row(ui, look, label);
    let mut n = now.unwrap_or(usual);
    let says = Says::from(now.is_some());
    let field = place(rect);
    let (changed, _) = ui
        .push_id(id, |ui| {
            drag(ui, look, &mut n, 0.25, range, field, None, says, "", true)
        })
        .inner;
    if changed {
        return Some(Some(Variant::Int(n.round() as i64)));
    }
    (now.is_some() && take_away(ui, look, rect, id)).then_some(None)
}

/// Which parts of a box four numbers are for, and in which order.
#[derive(Clone, Copy, PartialEq)]
enum Four {
    /// Left, top, right, bottom.
    Sides,
    /// Top left, top right, bottom right, bottom left.
    Corners,
}

impl Four {
    /// A little box with its part `i` marked.
    fn mark(self, ui: &Ui, look: &Look, rect: Rect, i: usize) {
        let p = &look.palette;
        let faint = egui::Stroke::new(1.0, color(p.border_strong));
        let paint = ui.painter();
        paint.rect_stroke(rect, 2.0, faint, egui::StrokeKind::Inside);
        let strong = color(p.text_primary);
        if self == Four::Corners {
            let at = [
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
            ];
            if let Some(at) = at.get(i) {
                let dot = Rect::from_center_size(*at, egui::Vec2::splat(8.0));
                paint.rect_filled(dot.intersect(rect), 1.0, strong);
            }
            return;
        }
        let side = match i {
            0 => rect.with_max_x(rect.left() + 2.5),
            1 => rect.with_max_y(rect.top() + 2.5),
            2 => rect.with_min_x(rect.right() - 2.5),
            _ => rect.with_min_y(rect.bottom() - 2.5),
        };
        paint.rect_filled(side, 0.0, strong);
    }
}

/// One number for the four sides or corners, or one for each.
fn four_row(
    ui: &mut Ui,
    look: &Look,
    label: &str,
    (now, four): (Option<&Variant>, Four),
    id: egui::Id,
) -> Option<Option<Variant>> {
    let rect = row(ui, look, label);
    let field = place(rect);
    let field = field.with_max_x(field.right() - OFF);
    let says = Says::from(now.is_some());
    let one = |v: &Variant| crate::inspector::number(v).unwrap_or(0.0);
    let range = (0.0, 512.0);
    let whole = |n: f64| Variant::Int(n.clamp(0.0, 512.0).round() as i64);
    let mut out = None;
    let apart = match now {
        Some(Variant::Array(all)) => {
            let mut parts = [0.0; 4];
            for (part, v) in parts.iter_mut().zip(all) {
                *part = one(v);
            }
            Some(parts)
        }
        _ => None,
    };
    // What the button makes of it: one for all, or one for each.
    let other = match apart {
        Some(parts) => whole(parts.into_iter().fold(0.0, f64::max)),
        None => {
            let mut n = now.map_or(0.0, one);
            let (changed, _) = ui
                .push_id(id, |ui| {
                    drag(ui, look, &mut n, 0.25, range, field, None, says, "", true)
                })
                .inner;
            if changed {
                out = Some(Some(whole(n)));
            }
            Variant::Array(vec![whole(n); 4])
        }
    };
    let at = Rect::from_min_size(
        pos2(field.right() + 4.0, rect.top()),
        vec2(OFF - 4.0, rect.height()),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt((id, "each")).max_rect(at));
    let hint = tr("One for each side");
    let on = apart.is_some();
    if glyph::button(&mut child, look, "fit", "", &hint, true, on).clicked() {
        out = Some(Some(other));
    }
    if now.is_some() && take_away(ui, look, rect, id) {
        out = Some(None);
    }
    if let Some(mut parts) = apart {
        let size = vec2(ui.available_width(), 32.0);
        let (line, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let line = line.with_max_x(line.right() - OFF);
        let wide = line.width() / 4.0;
        let mut any = false;
        for (i, part) in parts.iter_mut().enumerate() {
            let left = line.left() + wide * i as f32;
            let mark = pos2(left + 7.0, line.center().y);
            four.mark(
                ui,
                look,
                Rect::from_center_size(mark, egui::Vec2::splat(12.0)),
                i,
            );
            let half = crate::inspector::FIELD_HEIGHT / 2.0;
            let field = Rect::from_min_max(
                pos2(left + 18.0, line.center().y - half),
                pos2(left + wide - 6.0, line.center().y + half),
            );
            let (changed, _) = ui
                .push_id((id, i), |ui| {
                    drag(ui, look, part, 0.25, range, field, None, says, "", true)
                })
                .inner;
            any |= changed;
        }
        if any {
            out = Some(Some(Variant::Array(parts.map(whole).to_vec())));
        }
    }
    out
}

/// A file of the project.
fn file_row(
    ui: &mut Ui,
    look: &Look,
    label: &str,
    (now, sort): (&str, Sort),
    project: Option<&pickers::Project<'_>>,
    id: egui::Id,
) -> Option<Option<Variant>> {
    let project = project?;
    let rect = row(ui, look, label);
    let did = pickers::field(ui, look, (sort, &[]), now, project, (place(rect), id));
    if let Some(chosen) = did.chose {
        return Some((!chosen.is_empty()).then_some(Variant::Str(chosen)));
    }
    (!now.is_empty() && take_away(ui, look, rect, id)).then_some(None)
}

fn title(ui: &mut Ui, look: &Look, text: &str) {
    ui.add_space(8.0);
    ui.label(
        RichText::new(text)
            .font(FontId::new(12.0, look.strong.clone()))
            .color(color(look.palette.text_tertiary)),
    );
    ui.add_space(2.0);
}

/// What the theme says of the class that is picked. Gives the theme it became and what changed.
fn said(
    ui: &mut Ui,
    look: &Look,
    desk: &mut Desk,
    project: Option<&pickers::Project<'_>>,
) -> Option<(Theme, String)> {
    let open = desk.open.as_ref()?;
    let class = CLASSES.get(desk.class)?;
    let theme = &open.theme;
    let mut unfolded = desk.unfolded.clone();
    let mut out: Option<(Theme, String)> = None;
    let mut set = |key: &str, what: &str, value: Option<Variant>| {
        let mut now = theme.clone();
        match value {
            Some(value) => now.insert(key.to_owned(), value),
            None => now.remove(key),
        };
        out = Some((now, format!("{key} {what}")));
    };
    egui::ScrollArea::vertical()
        .id_salt(("theme-fields", desk.class))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 10.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            let of =
                |thing: fn(&Thing) -> bool| class.items.iter().filter(move |i| thing(&i.thing));
            let salt = ui.scope_id().with(desk.class);
            if class.letters {
                let [font, size] = class.letter_keys();
                let named = match theme.get(&font) {
                    Some(Variant::Str(path)) => path.as_str(),
                    _ => "",
                };
                let at = (named, Sort::Font);
                if let Some(v) = file_row(ui, look, &tr("Font"), at, project, salt.with("font")) {
                    set(&font, "", v);
                }
                let n = theme.get(&size).and_then(crate::inspector::number);
                let n = (n, 16.0, (4.0, 200.0));
                if let Some(v) = number_row(ui, look, &tr("Letter size"), n, salt.with("size")) {
                    set(&size, "", v);
                }
            }
            for (i, item) in of(|t| matches!(t, Thing::Space(_))).enumerate() {
                let Thing::Space(usual) = item.thing else {
                    continue;
                };
                let key = class.key(item);
                let n = theme.get(&key).and_then(crate::inspector::number);
                let n = (n, usual as f64, (0.0, 512.0));
                let id = salt.with(("space", i));
                if let Some(v) = number_row(ui, look, &tr(item.label), n, id) {
                    set(&key, "", v);
                }
            }
            if of(|t| matches!(t, Thing::Box(_))).count() > 0 {
                title(ui, look, &tr("Boxes"));
            }
            for item in of(|t| matches!(t, Thing::Box(_))) {
                let key = class.key(item);
                let style = match theme.get(&key) {
                    Some(Variant::Dict(style)) => Some(style),
                    _ => None,
                };
                let on = unfolded.as_deref() == Some(item.name);
                match box_head(ui, look, item, style, on, salt.with(item.name)) {
                    Some(Head::Fold) => {
                        unfolded = (!on).then(|| item.name.to_owned());
                    }
                    Some(Head::Add(style)) => {
                        set(&key, "", Some(style));
                        unfolded = Some(item.name.to_owned());
                    }
                    Some(Head::Remove) => set(&key, "", None),
                    None => {}
                }
                let Some(style) = style.filter(|_| on) else {
                    continue;
                };
                let id = salt.with((item.name, "parts"));
                if let Some((part, value)) = box_parts(ui, look, style, project, id) {
                    let mut now = style.clone();
                    match value {
                        Some(value) => now.insert(part.to_owned(), value),
                        None => now.remove(part),
                    };
                    // With no colour there is no face.
                    if part == "bg_color" {
                        if now.contains_key(part) {
                            now.remove("draw_center");
                        } else {
                            now.insert("draw_center".to_owned(), Variant::Bool(false));
                        }
                    }
                    set(&key, part, Some(Variant::Dict(now)));
                }
                ui.add_space(6.0);
            }
            if of(|t| matches!(t, Thing::Color(_))).count() > 0 {
                title(ui, look, &tr("Colours"));
            }
            for item in of(|t| matches!(t, Thing::Color(_))) {
                let Thing::Color(usual) = item.thing else {
                    continue;
                };
                let key = class.key(item);
                let now = match theme.get(&key) {
                    Some(Variant::Color(c)) => Some(*c),
                    _ => None,
                };
                let id = salt.with((item.name, "ink"));
                let c = (now, looks::hex(usual));
                if let Some(v) = color_row(ui, look, &tr(item.label), c, id) {
                    set(&key, "", v);
                }
            }
        });
    desk.unfolded = unfolded;
    out
}

/// What was done to the line of a box.
enum Head {
    Fold,
    Add(Variant),
    Remove,
}

/// The line of a box: a little of it, its name, and a button to have it or not.
fn box_head(
    ui: &mut Ui,
    look: &Look,
    item: &Item,
    style: Option<&Style>,
    on: bool,
    id: egui::Id,
) -> Option<Head> {
    let p = &look.palette;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), egui::Sense::hover());
    let line = rect.with_max_x(rect.right() - OFF);
    let click = ui.interact(line, id, egui::Sense::click());
    let name = tr(item.label);
    click.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &name));
    if click.hovered() || click.has_focus() || on {
        let fill = if on { p.control_bg } else { p.control_bg_hover };
        ui.painter()
            .rect_filled(line, layout::CONTROL_RADIUS, color(fill));
    }
    let arrow = Rect::from_center_size(
        pos2(rect.left() + 14.0, rect.center().y),
        egui::Vec2::splat(12.0),
    );
    let chip = Rect::from_min_size(
        pos2(rect.left() + 28.0, rect.center().y - 9.0),
        vec2(28.0, 18.0),
    );
    let ink = match style {
        Some(style) => {
            let icon = if on { "chevron-down" } else { "chevron-right" };
            glyph::paint(ui, arrow, icon, color(p.text_secondary));
            let paint = |key: &str| match style.get(key) {
                Some(Variant::Color(c)) => Some(on_screen(*c)),
                _ => None,
            };
            let first = |key: &str| match style.get(key) {
                Some(Variant::Array(all)) => all.first().and_then(crate::inspector::number),
                Some(v) => crate::inspector::number(v),
                None => None,
            };
            let hollow = style.get("draw_center") == Some(&Variant::Bool(false));
            let fill = paint("bg_color").filter(|_| !hollow);
            let edge = paint("border_color").filter(|_| first("border_width") > Some(0.0));
            let edge = match (edge, fill) {
                (Some(edge), _) => egui::Stroke::new(1.5, edge),
                _ => egui::Stroke::new(1.0, color(p.border_subtle)),
            };
            let round = first("corner_radius").unwrap_or(0.0).clamp(0.0, 9.0) as f32;
            ui.painter().rect(
                chip,
                round,
                fill.unwrap_or(egui::Color32::TRANSPARENT),
                edge,
                egui::StrokeKind::Inside,
            );
            p.text_primary
        }
        None => {
            let faint = egui::Stroke::new(1.0, color(p.border_subtle));
            let kind = egui::StrokeKind::Inside;
            ui.painter().rect_stroke(chip, 3.0, faint, kind);
            p.text_tertiary
        }
    };
    ui.painter().with_clip_rect(line).text(
        pos2(chip.right() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        name,
        FontId::new(12.5, look.medium.clone()),
        color(ink),
    );
    let Thing::Box(face) = item.thing else {
        return None;
    };
    let fresh = || Head::Add(looks::new_box(item.name, face));
    match style {
        Some(_) if take_away(ui, look, rect, id) => Some(Head::Remove),
        Some(_) => click.clicked().then_some(Head::Fold),
        None => {
            let at = rect.with_min_x(rect.right() - OFF + 4.0);
            let mut ui = ui.new_child(egui::UiBuilder::new().id_salt((id, "add")).max_rect(at));
            let add = glyph::button(&mut ui, look, "plus", "", &tr("Add"), true, false);
            (add.clicked() || click.clicked()).then(fresh)
        }
    }
}

fn on_screen(c: Color) -> egui::Color32 {
    let byte = orbe_render::srgb_byte;
    let a = (c.a.clamp(0.0, 1.0) * 255.0).round() as u8;
    egui::Color32::from_rgba_unmultiplied(byte(c.r), byte(c.g), byte(c.b), a)
}

/// Everything a box is made of. Gives the part that changed and what it became.
fn box_parts(
    ui: &mut Ui,
    look: &Look,
    style: &Style,
    project: Option<&pickers::Project<'_>>,
    id: egui::Id,
) -> Option<(&'static str, Option<Variant>)> {
    let mut out = None;
    let black = Color::new(0.0, 0.0, 0.0, 1.0);
    let paint = |key: &str| match style.get(key) {
        Some(Variant::Color(c)) => Some(*c),
        _ => None,
    };
    let count = |key: &str| style.get(key).and_then(crate::inspector::number);
    let mut keep = |key: &'static str, did: Option<Option<Variant>>| {
        if let Some(did) = did {
            out = Some((key, did));
        }
    };
    let hollow = style.get("draw_center") == Some(&Variant::Bool(false));
    let face = (paint("bg_color").filter(|_| !hollow), black);
    let salt = |key: &str| id.with(key.to_owned());
    let c = color_row(ui, look, &tr("Color"), face, salt("bg_color"));
    keep("bg_color", c);
    let picture = match style.get("picture") {
        Some(Variant::Str(path)) => path.as_str(),
        _ => "",
    };
    let of = (picture, Sort::Image);
    let label = tr("Image");
    keep(
        "picture",
        file_row(ui, look, &label, of, project, salt("picture")),
    );
    if !picture.is_empty() {
        let now = (style.get("picture_margins"), Four::Sides);
        let label = tr("Fixed edges");
        let did = four_row(ui, look, &label, now, salt("picture_margins"));
        keep("picture_margins", did);
        let white = Color::new(1.0, 1.0, 1.0, 1.0);
        let now = (paint("picture_color"), white);
        let did = color_row(ui, look, &tr("Tint"), now, salt("picture_color"));
        keep("picture_color", did);
    }
    let now = (style.get("corner_radius"), Four::Corners);
    let did = four_row(ui, look, &tr("Corners"), now, salt("corner_radius"));
    keep("corner_radius", did);
    let now = (count("border_width"), 0.0, (0.0, 64.0));
    let did = number_row(ui, look, &tr("Border"), now, salt("border_width"));
    keep("border_width", did);
    if count("border_width").is_some_and(|n| n > 0.0) {
        let now = (paint("border_color"), black);
        let did = color_row(ui, look, &tr("Border colour"), now, salt("border_color"));
        keep("border_color", did);
    }
    let now = (style.get("padding"), Four::Sides);
    let did = four_row(ui, look, &tr("Room inside"), now, salt("padding"));
    keep("padding", did);
    let now = (count("shadow_size"), 0.0, (0.0, 128.0));
    let did = number_row(ui, look, &tr("Shadow"), now, salt("shadow_size"));
    keep("shadow_size", did);
    if count("shadow_size").is_some_and(|n| n > 0.0) || paint("shadow_color").is_some() {
        let now = (paint("shadow_color"), Color::new(0.0, 0.0, 0.0, 0.6));
        let label = tr("Shadow colour");
        let did = color_row(ui, look, &label, now, salt("shadow_color"));
        keep("shadow_color", did);
        let rect = row(ui, look, &tr("Shadow moved"));
        let (mut to, set) = match style.get("shadow_offset") {
            Some(Variant::Vec2(v)) => ([f64::from(v.x), f64::from(v.y)], true),
            _ => ([0.0; 2], false),
        };
        let says = Says::from(set);
        let (changed, _) = ui
            .push_id(salt("shadow_offset"), |ui| {
                labelled_axes(ui, look, &mut to, ["X", "Y"], place(rect), says, false)
            })
            .inner;
        if changed {
            let to = Variant::Vec2(Vec2::new(to[0] as f32, to[1] as f32));
            keep("shadow_offset", Some(Some(to)));
        }
    }
    out
}

/// The buttons under the field of a control's theme: make one, or change the one it has.
pub(crate) fn buttons(ui: &mut Ui, look: &Look, file: Option<&str>, actions: &mut Vec<Action>) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(crate::inspector::LABEL_WIDTH);
        let new = glyph::button(ui, look, "plus", &tr("Create"), "", true, false);
        egui::Popup::menu(&new).show(|ui| {
            ui.set_width(200.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            for name in looks::starts() {
                if menu_line(ui, look, &tr(name), false).clicked() {
                    actions.push(Action::NewTheme(name));
                    ui.close();
                }
            }
        });
        let Some(file) = file else {
            return;
        };
        if glyph::button(ui, look, "brush", &tr("Edit"), "", true, false).clicked() {
            actions.push(Action::EditTheme(file.to_owned()));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(name: &str, text: &str) -> (PathBuf, Open) {
        let id = std::process::id();
        let dir = std::env::temp_dir().join(format!("orbe-theme-{name}-{id}"));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.theme");
        std::fs::write(&file, text).unwrap();
        (dir, Open::new(file, "res://a.theme".into()))
    }

    fn sized(n: i64) -> Theme {
        Theme::from([("default_font_size".to_string(), Variant::Int(n))])
    }

    #[test]
    fn a_drag_is_undone_at_once_and_what_was_done_goes_to_the_file() {
        let (dir, mut open) = opened("undo", "orbe_theme 1\ndefault_font_size = 10\n");
        assert_eq!(open.theme, sized(10));
        for (i, n) in [11, 12, 13].into_iter().enumerate() {
            open.change(sized(n), "size", i as f64 * 0.1);
        }
        open.change(sized(30), "size", 9.0);
        open.keep().unwrap();
        let again = crate::themes::read(&open.file, "res://a.theme").unwrap();
        assert_eq!(again, sized(30));
        open.turn(false, 10.0);
        assert_eq!(open.theme, sized(13));
        open.turn(false, 10.0);
        assert_eq!(open.theme, sized(10));
        open.turn(false, 10.0);
        open.turn(true, 10.0);
        assert_eq!(open.theme, sized(13));
        assert!(open.unkept);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_theme_that_is_not_understood_is_never_written_over() {
        let broken = "orbe_theme 1\nthis is not a theme";
        let (dir, mut open) = opened("broken", broken);
        assert!(open.wrong.is_some());
        open.change(sized(20), "size", 0.0);
        open.keep().unwrap();
        assert_eq!(std::fs::read_to_string(&open.file).unwrap(), broken);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
