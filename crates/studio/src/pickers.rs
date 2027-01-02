// SPDX-License-Identifier: MIT
//! Picking a file of the project for a property: an image, a sound, a font or a model. The field
//! says what is chosen, opens the project's files with a search, and takes a file let go on it.

use crate::app::files::{file_row, outline, Files, Kind};
use crate::glyph;
use crate::i18n::{tr, tr_with};
use egui::{pos2, vec2, CornerRadius, FontId, Id, Rect, Sense, Ui};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::{color, field_fill};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// How wide the menu of files is, and how tall its list.
const MENU_WIDTH: f32 = 280.0;
const MENU_HEIGHT: f32 = 300.0;

/// What a property that names a file wants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Image,
    Sound,
    Font,
    Model,
    Paint,
    Theme,
}

impl Sort {
    pub(crate) fn kind(self) -> Kind {
        match self {
            Sort::Image => Kind::Image,
            Sort::Sound => Kind::Sound,
            Sort::Font => Kind::Font,
            Sort::Model => Kind::Model,
            Sort::Paint => Kind::Paint,
            Sort::Theme => Kind::Theme,
        }
    }

    /// What the class table's property `key` wants, when that is a file the engine reads.
    pub(crate) fn of(key: &str) -> Option<Sort> {
        match key {
            "stream" => Some(Sort::Sound),
            "font" => Some(Sort::Font),
            "paint" => Some(Sort::Paint),
            "theme" => Some(Sort::Theme),
            _ if key.starts_with("texture")
                || key.ends_with("texture")
                || key.ends_with("icon") =>
            {
                Some(Sort::Image)
            }
            _ => None,
        }
    }
}

/// Where the files of a scene are, and what the editor has read of them.
pub struct Project<'a> {
    /// The folder `res://` means.
    pub root: &'a Path,
    /// The folder of the scene, where a plain path starts.
    pub folder: &'a Path,
    pub(crate) files: RefCell<&'a mut Files>,
}

impl Project<'_> {
    /// The file `value` names, unless it leaves the project.
    fn file(&self, value: &str) -> Option<PathBuf> {
        let extension = Path::new(value).extension()?.to_str()?.to_ascii_lowercase();
        crate::assets::locate_as(self.root, self.folder, value, &[&extension], "").ok()
    }
}

/// What a picker did this frame.
#[derive(Default)]
pub(crate) struct Did {
    /// The value chosen, if one was.
    pub(crate) chose: Option<String>,
    /// The sound is to be heard.
    pub(crate) listen: bool,
}

/// The name shown for `value`: the file's own, without its folders.
fn short(value: &str) -> &str {
    value.rsplit('/').next().unwrap_or(value)
}

/// Whether `name` has every word typed in `query`, whatever their case.
fn matches(name: &str, query: &str) -> bool {
    let name = name.to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|word| name.contains(word))
}

/// The value that the file let go on `at` gives a property wanting `sort`; the field is marked
/// while such a file is over it.
fn dropped(ui: &Ui, look: &Look, at: &egui::Response, sort: Sort, root: &Path) -> Option<String> {
    let file = at.dnd_hover_payload::<PathBuf>()?;
    if Kind::of(&file, false) != sort.kind() || file.is_dir() {
        return None;
    }
    outline(ui, look, at.rect);
    let file = at.dnd_release_payload::<PathBuf>()?;
    crate::models::bring(root, &file).ok()
}

/// The field of a property that names a file of `sort`. `fixed` are the choices that are no file,
/// each a value and its shown name, first in the menu.
pub(crate) fn field(
    ui: &mut Ui,
    look: &Look,
    (sort, fixed): (Sort, &[(String, String)]),
    current: &str,
    project: &Project<'_>,
    (rect, id): (Rect, Id),
) -> Did {
    let p = &look.palette;
    let mut did = Did::default();
    let file = project.file(current);
    let named = fixed.iter().find(|(key, _)| key == current);
    let lost =
        named.is_none() && !current.is_empty() && !file.as_ref().is_some_and(|f| f.is_file());
    let rounding = CornerRadius::same(layout::FIELD_RADIUS);
    let response = ui.interact(rect, id, Sense::click());
    let shown = match named {
        Some((_, name)) => name.clone(),
        None if current.is_empty() => tr("Nothing"),
        None => short(current).to_owned(),
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &shown));
    ui.painter()
        .rect_filled(rect, rounding, color(field_fill(p)));
    if response.hovered() {
        let over = color(p.control_bg_hover).gamma_multiply(0.35);
        ui.painter().rect_filled(rect, rounding, over);
    }

    // The picture itself, a button to hear a sound, or an icon of what the file is.
    let lead = Rect::from_center_size(
        pos2(rect.left() + 14.0, rect.center().y),
        egui::Vec2::splat(glyph::SIZE),
    );
    let picture = match (&file, sort) {
        (Some(file), Sort::Image) if !lost => project.files.borrow_mut().thumbnail(ui.ctx(), file),
        _ => None,
    };
    let quiet = color(p.text_secondary);
    match picture {
        Some(picture) => picture_in(ui, &picture, lead.expand(2.0)),
        None if sort == Sort::Sound && file.is_some() && !lost => {
            let ear = ui.interact(lead.expand(4.0), id.with("listen"), Sense::click());
            let ink = if ear.hovered() {
                color(p.text_primary)
            } else {
                quiet
            };
            glyph::paint(ui, lead, "play", ink);
            ear.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Listen")));
            did.listen = ear.on_hover_text(tr("Listen")).clicked();
        }
        None if named.is_none() || sort != Sort::Model => {
            glyph::paint(ui, lead, sort.kind().icon(), color(p.text_tertiary));
        }
        None => glyph::paint(ui, lead, "cube", quiet),
    }
    let arrow =
        Rect::from_center_size(pos2(rect.right() - 13.0, rect.center().y), vec2(12.0, 12.0));
    glyph::paint(ui, arrow, "chevron-down", color(p.text_tertiary));
    let left = lead.right() + 7.0;
    let ink = if lost {
        color(p.status_danger_fg)
    } else if current.is_empty() {
        color(p.text_tertiary)
    } else {
        color(p.text_primary)
    };
    let mut job = egui::text::LayoutJob::simple_singleline(
        shown,
        FontId::new(12.5, look.medium.clone()),
        ink,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width((arrow.left() - 4.0 - left).max(0.0));
    let galley = ui.painter().layout_job(job);
    let at = pos2(left, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, ink);

    did.chose = dropped(ui, look, &response, sort, project.root);
    let response = if lost {
        response.on_hover_text(tr_with("{} is not in the project", current))
    } else if named.is_none() && !current.is_empty() {
        response.on_hover_text(current)
    } else {
        response
    };
    let typed = id.with("search");
    let menu = egui::Popup::menu(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| menu(ui, look, (sort, fixed), current, project, typed));
    match menu {
        Some(menu) => did.chose = menu.inner.or(did.chose),
        // It opens with an empty search the next time.
        None => ui.data_mut(|d| d.remove::<String>(typed)),
    }
    did.chose = did.chose.filter(|value| value != current);
    did
}

/// `picture` as large as fits in `rect`, on a grey of its own.
fn picture_in(ui: &Ui, picture: &egui::TextureHandle, rect: Rect) {
    let size = picture.size_vec2();
    let size = size * (rect.width() / size.x.max(size.y).max(1.0));
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(5),
        egui::Color32::from_gray(128).gamma_multiply(0.45),
    );
    ui.painter().image(
        picture.id(),
        Rect::from_center_size(rect.center(), size),
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
}

/// The menu of a field: a search, what is no file, and the files. Returns the value picked.
fn menu(
    ui: &mut Ui,
    look: &Look,
    (sort, fixed): (Sort, &[(String, String)]),
    current: &str,
    project: &Project<'_>,
    typed: Id,
) -> Option<String> {
    ui.set_width(MENU_WIDTH);
    let before: Option<String> = ui.data(|d| d.get_temp(typed));
    let mut query = before.clone().unwrap_or_default();
    let search = ui.add(
        egui::TextEdit::singleline(&mut query)
            .hint_text(tr("Search"))
            .margin(egui::Margin::symmetric(10, 6))
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(f32::INFINITY),
    );
    if before.is_none() {
        search.request_focus();
    }
    let entered = search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    ui.data_mut(|d| d.insert_temp(typed, query.clone()));

    let files = project.files.borrow_mut().offer(project.root, sort.kind());
    let choices: Vec<(&str, &str)> = fixed
        .iter()
        .map(|(key, name)| (key.as_str(), name.as_str()))
        .chain(files.iter().map(|value| {
            let name = value.strip_prefix("res://").unwrap_or(value);
            (value.as_str(), name)
        }))
        .filter(|(_, name)| matches(name, &query))
        .collect();
    if entered {
        ui.close();
        // The first that fits, or else what was typed, for a file that is still to come.
        let query = query.trim();
        return match choices.first() {
            Some((value, _)) if !query.is_empty() => Some((*value).to_owned()),
            None => Some(query.to_owned()),
            _ => None,
        };
    }
    let mut picked = None;
    ui.add_space(4.0);
    ui.spacing_mut().item_spacing.y = 2.0;
    egui::ScrollArea::vertical()
        .max_height(MENU_HEIGHT)
        .show(ui, |ui| {
            for (value, name) in &choices {
                // Only rows that show ask for their picture.
                let next = ui.available_rect_before_wrap().top();
                let seen =
                    next < ui.clip_rect().bottom() && next + layout::NAV_ROW > ui.clip_rect().top();
                let picture = Some(sort)
                    .filter(|s| *s == Sort::Image && seen)
                    .and_then(|_| project.file(value))
                    .and_then(|file| project.files.borrow_mut().thumbnail(ui.ctx(), &file));
                let icon = if value.is_empty() {
                    "close"
                } else {
                    sort.kind().icon()
                };
                let row = file_row(ui, look, icon, name, true, picture);
                if *value == current {
                    let mark = pos2(row.rect.right() - 14.0, row.rect.center().y);
                    let mark = Rect::from_center_size(mark, vec2(14.0, 14.0));
                    glyph::paint(ui, mark, "check", color(look.palette.text_secondary));
                }
                if row.clicked() {
                    picked = Some((*value).to_owned());
                    ui.close();
                }
            }
            if files.is_empty() && query.is_empty() {
                let words = tr("The project has no files of this kind");
                ui.label(egui::RichText::new(words).color(color(look.palette.text_tertiary)));
            }
        });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_finds_every_word_in_any_order() {
        assert!(matches("art/Red Brick.png", "brick red"));
        assert!(matches("art/Red Brick.png", ""));
        assert!(!matches("art/Red Brick.png", "brick blue"));
        assert_eq!(short("res://art/a.png"), "a.png");
        assert_eq!(short("a.png"), "a.png");
    }

    #[test]
    fn properties_of_the_class_table_say_what_file_they_want() {
        assert_eq!(Sort::of("texture_normal"), Some(Sort::Image));
        assert_eq!(Sort::of("right_icon"), Some(Sort::Image));
        assert_eq!(Sort::of("stream"), Some(Sort::Sound));
        assert_eq!(Sort::of("material"), None);
    }

    /// A project with a picture, a sound and a folder, and what draws a field over it.
    struct Bench {
        ctx: egui::Context,
        root: PathBuf,
        files: Files,
    }

    const AT: egui::Pos2 = pos2(120.0, 30.0);

    impl Bench {
        fn new(name: &str) -> Bench {
            let root =
                std::env::temp_dir().join(format!("orbe-pick-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("art")).unwrap();
            for file in ["art/hero.png", "art/wall.png", "step.wav"] {
                std::fs::write(root.join(file), b"x").unwrap();
            }
            let ctx = egui::Context::default();
            Bench {
                ctx,
                root,
                files: Files::default(),
            }
        }

        fn frame(&mut self, sort: Sort, value: &str, events: Vec<egui::Event>) -> Did {
            let look =
                Look::new(nodalia_theme::Mode::Dark.palette_with(nodalia_theme::Accent::Orbe));
            let fixed = [(String::new(), "Nothing".to_string())];
            let mut did = Did::default();
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 500.0))),
                events,
                ..Default::default()
            };
            let (files, root) = (&mut self.files, &self.root);
            let mut out = self.ctx.run_ui(input, |ui| {
                let project = Project {
                    root,
                    folder: root,
                    files: RefCell::new(files),
                };
                let rect = Rect::from_min_size(pos2(20.0, 18.0), vec2(200.0, 24.0));
                let of = (sort, fixed.as_slice());
                let now = field(ui, &look, of, value, &project, (rect, Id::unique("pick")));
                did.listen |= now.listen;
                did.chose = now.chose.or(did.chose.take());
            });
            out.textures_delta.clear();
            did
        }

        fn click(&mut self, sort: Sort, value: &str, at: egui::Pos2) -> Did {
            let press = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(sort, value, vec![egui::Event::PointerMoved(at)]);
            self.frame(sort, value, vec![press(true)]);
            self.frame(sort, value, vec![press(false)])
        }

        fn enter(&mut self, sort: Sort, value: &str, text: &str) -> Did {
            let key = |pressed| egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(sort, value, Vec::new());
            self.frame(sort, value, vec![egui::Event::Text(text.into())]);
            self.frame(sort, value, vec![key(true), key(false)])
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn a_file_is_found_by_typing_part_of_its_name() {
        let mut b = Bench::new("type");
        b.click(Sort::Image, "", AT);
        let did = b.enter(Sort::Image, "", "wal");
        assert_eq!(did.chose.as_deref(), Some("res://art/wall.png"));
        // A path to a file that is still to come is taken as it was typed.
        b.click(Sort::Image, "", AT);
        let did = b.enter(Sort::Image, "", "res://later.png");
        assert_eq!(did.chose.as_deref(), Some("res://later.png"));
    }

    #[test]
    fn a_file_let_go_on_a_field_is_taken_only_when_it_is_of_its_kind() {
        let mut b = Bench::new("drop");
        for (file, sort, taken) in [
            ("art/hero.png", Sort::Image, Some("res://art/hero.png")),
            ("art/hero.png", Sort::Sound, None),
            ("step.wav", Sort::Sound, Some("res://step.wav")),
        ] {
            let press = |pressed| egui::Event::PointerButton {
                pos: AT,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let away = egui::Event::PointerMoved(pos2(400.0, 400.0));
            b.frame(sort, "", vec![away]);
            egui::DragAndDrop::set_payload(&b.ctx, b.root.join(file));
            b.frame(sort, "", vec![egui::Event::PointerMoved(AT)]);
            let did = b.frame(sort, "", vec![press(false)]);
            assert_eq!(did.chose.as_deref(), taken, "{file} on {sort:?}");
        }
    }

    #[test]
    fn a_sound_is_heard_from_its_field_when_the_file_is_there() {
        let mut b = Bench::new("listen");
        let ear = pos2(34.0, 30.0);
        assert!(b.click(Sort::Sound, "res://step.wav", ear).listen);
        assert!(!b.click(Sort::Sound, "res://gone.wav", ear).listen);
    }
}
