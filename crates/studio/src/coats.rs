// SPDX-License-Identifier: MIT
//! What a node sets of the paint it wears: a row for each setting and picture of the paint, under
//! the field that names it, and the buttons that make a paint and open it.

use crate::app::Action;
use crate::glyph;
use crate::i18n::tr;
use crate::inspector::{
    drag, editor, labelled_axes, menu_line, number, spec, Field, Names, Says, FIELD_HEIGHT,
    LABEL_WIDTH, RESET_WIDTH, ROW_HEIGHT,
};
use crate::pickers::{self, Sort};
use egui::{pos2, vec2, FontId, Id, Rect, Sense, Ui};
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Vec2, Vec3};
use orbe_paint::{Param, ParamKind};
use orbe_render3d::{PAINT, PAINT_VALUES};
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;

/// What a node sets of its paint, by name.
type Set = BTreeMap<String, Variant>;

/// A setting's name as it is read: `foam_size` is “Foam size”.
fn title(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => words,
    }
}

/// What a scene keeps for `value` of a setting.
fn kept(kind: ParamKind, [x, y, z, w]: [f32; 4]) -> Variant {
    match kind {
        ParamKind::Color => Variant::Color(Color::new(x, y, z, 1.0)),
        ParamKind::Numbers(2) => Variant::Vec2(Vec2::new(x, y)),
        ParamKind::Numbers(3) => Variant::Vec3(Vec3::new(x, y, z)),
        ParamKind::Numbers(4) => {
            Variant::Array([x, y, z, w].map(|v| Variant::Float(f64::from(v))).to_vec())
        }
        // The shortest number that is the same one: 0.1 and not 0.10000000149.
        ParamKind::Numbers(_) => Variant::Float(x.to_string().parse().unwrap_or(f64::from(x))),
    }
}

/// How a setting is edited.
fn field_of(param: &Param) -> Field {
    match param.kind {
        ParamKind::Color => Field::Color,
        ParamKind::Numbers(2) => Field::Vec2,
        ParamKind::Numbers(3) => Field::Vec3,
        ParamKind::Numbers(_) => {
            let (min, max) = param.range.unwrap_or((-1.0e6, 1.0e6));
            let (min, max) = (f64::from(min), f64::from(max));
            let speed = param.range.map_or(0.02, |_| (max - min) / 200.0);
            Field::Float { min, max, speed }
        }
    }
}

/// What the node `h` sets of its paint.
pub(crate) fn set_of(tree: &SceneTree, h: Handle<Node>) -> Set {
    match tree.property(h, PAINT_VALUES) {
        Some(Variant::Dict(set)) => set.clone(),
        _ => Set::new(),
    }
}

/// What a node that sets `theirs` sets once another went from `old` to `new`: only what changed.
pub(crate) fn merged(old: &Set, new: &Set, theirs: &Set) -> Set {
    let mut out = theirs.clone();
    out.retain(|key, _| new.contains_key(key) || !old.contains_key(key));
    for (key, value) in new {
        if old.get(key) != Some(value) {
            out.insert(key.clone(), value.clone());
        }
    }
    out
}

/// A labelled row, with an arrow to take back what is set. Gives where its field goes and whether
/// the arrow was pressed.
fn row(ui: &mut Ui, look: &Look, name: &str, set: bool, id: Id) -> (Rect, bool) {
    let p = &look.palette;
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (row, _) = ui.allocate_exact_size(size, Sense::hover());
    let ink = color(if set {
        p.text_primary
    } else {
        p.text_secondary
    });
    let mut job = egui::text::LayoutJob::simple_singleline(
        name.to_owned(),
        FontId::new(12.5, look.medium.clone()),
        ink,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(LABEL_WIDTH - 10.0);
    let words = ui.painter().layout_job(job);
    if words.elided {
        let over = Rect::from_min_size(row.min, vec2(LABEL_WIDTH - 6.0, row.height()));
        ui.interact(over, id.with("name"), Sense::hover())
            .on_hover_text(name);
    }
    let at = pos2(row.left() + 4.0, row.center().y - words.size().y / 2.0);
    ui.painter().galley(at, words, ink);
    let mut back = false;
    if set {
        let at = pos2(row.right() - RESET_WIDTH / 2.0, row.center().y);
        let reset = Rect::from_center_size(at, vec2(RESET_WIDTH, ROW_HEIGHT));
        let response = ui.interact(reset, id.with("reset"), Sense::click());
        let ink = if response.hovered() {
            p.text_primary
        } else {
            p.text_tertiary
        };
        let mark = Rect::from_center_size(at, vec2(14.0, 14.0));
        glyph::paint(ui, mark, "undo", color(ink));
        back = response.on_hover_text(tr("Reset")).clicked();
    }
    let field = Rect::from_min_max(
        pos2(
            row.left() + LABEL_WIDTH,
            row.center().y - FIELD_HEIGHT / 2.0,
        ),
        pos2(
            row.right() - RESET_WIDTH - 4.0,
            row.center().y + FIELD_HEIGHT / 2.0,
        ),
    );
    (field, back)
}

/// How far along its range a number is, as a line under it.
fn gauge(ui: &Ui, look: &Look, rect: Rect, part: f32) {
    let line = Rect::from_min_max(
        pos2(rect.left() + 8.0, rect.bottom() - 4.0),
        pos2(rect.right() - 8.0, rect.bottom() - 2.0),
    );
    let p = &look.palette;
    ui.painter().rect_filled(line, 1.0, color(p.control_track));
    let done = line.with_max_x(line.left() + line.width() * part.clamp(0.0, 1.0));
    ui.painter().rect_filled(done, 1.0, color(p.accent_default));
}

/// The settings of the paint of `h`, and the buttons that make one and open it.
pub(crate) fn show(
    ui: &mut Ui,
    look: &Look,
    (own, tree): (&SceneTree, &SceneTree),
    h: Handle<Node>,
    names: &Names<'_>,
    salt: Id,
    actions: &mut Vec<Action>,
) {
    let file = match tree.property(h, PAINT) {
        Some(Variant::Str(file)) if !file.is_empty() => Some(file.as_str()),
        _ => None,
    };
    if let Some(paint) = names.paint.filter(|_| file.is_some()) {
        let was = set_of(tree, h);
        let mine = set_of(own, h);
        let mut now = was.clone();
        let mut ended = false;
        for param in paint.params() {
            let id = salt.with(("paint", &param.name));
            let set = mine.contains_key(&param.name);
            let (rect, back) = row(ui, look, &title(&param.name), set, id);
            let value = was.get(&param.name).and_then(orbe_render3d::paint_value);
            let value = value.unwrap_or(param.value);
            // On a surface of its own, so the row is not counted twice.
            let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect));
            let (edit, done) = setting(ui, look, param, value, set, rect, id);
            if let Some(edit) = edit {
                now.insert(param.name.clone(), edit);
            }
            if back {
                now.remove(&param.name);
            }
            ended |= done || back;
        }
        if let Some(project) = &names.project {
            for picture in paint.pictures() {
                let id = salt.with(("picture", &picture.name));
                let set = mine.contains_key(&picture.name);
                let (rect, back) = row(ui, look, &title(&picture.name), set, id);
                let current = match was.get(&picture.name) {
                    Some(Variant::Str(file)) => file.as_str(),
                    _ => "",
                };
                let usual = if picture.file.is_empty() {
                    tr("Nothing")
                } else {
                    tr("The material’s own")
                };
                let fixed = [(String::new(), usual)];
                let of = (Sort::Image, fixed.as_slice());
                let did = pickers::field(ui, look, of, current, project, (rect, id));
                match did.chose {
                    Some(file) if !file.is_empty() => {
                        now.insert(picture.name.clone(), Variant::Str(file));
                        ended = true;
                    }
                    Some(_) => {
                        now.remove(&picture.name);
                        ended = true;
                    }
                    None => {}
                }
                if back {
                    now.remove(&picture.name);
                    ended = true;
                }
            }
        }
        if now != was {
            actions.push(if now.is_empty() {
                Action::RemoveProperty(PAINT_VALUES.to_owned())
            } else {
                Action::SetValue(PAINT_VALUES.to_owned(), Variant::Dict(now))
            });
        }
        if ended {
            actions.push(Action::EndDrag);
        }
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(LABEL_WIDTH);
        let new = glyph::button(ui, look, "plus", &tr("Create"), "", true, false);
        egui::Popup::menu(&new).show(|ui| {
            ui.set_width(200.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, (name, _)) in orbe_paint::EXAMPLES.iter().enumerate() {
                if menu_line(ui, look, &tr(name), false).clicked() {
                    actions.push(Action::NewPaint(i));
                    ui.close();
                }
            }
        });
        let Some(file) = file else {
            return;
        };
        if glyph::button(ui, look, "code", &tr("Edit"), "", true, false).clicked() {
            actions.push(Action::EditPaint(file.to_owned()));
        }
    });
}

/// The field of one setting. Gives what it became, and whether the change is over.
fn setting(
    ui: &mut Ui,
    look: &Look,
    param: &Param,
    value: [f32; 4],
    set: bool,
    rect: Rect,
    id: Id,
) -> (Option<Variant>, bool) {
    let says = Says::from(set);
    ui.push_id(id, |ui| match (param.kind, field_of(param)) {
        (ParamKind::Numbers(4), _) => {
            let mut parts = value.map(f64::from);
            let letters = ["X", "Y", "Z", "W"];
            let (changed, ended) = labelled_axes(ui, look, &mut parts, letters, rect, says, false);
            let now = kept(param.kind, parts.map(|v| v as f32));
            (changed.then_some(now), ended)
        }
        (_, Field::Float { min, max, speed }) => {
            let mut n = number(&kept(param.kind, value)).unwrap_or(0.0);
            let limits = (min, max);
            let (changed, ended) =
                drag(ui, look, &mut n, speed, limits, rect, None, says, "", false);
            if param.range.is_some() {
                gauge(ui, look, rect, ((n - min) / (max - min)) as f32);
            }
            (changed.then_some(Variant::Float(n)), ended)
        }
        (kind, field) => {
            let now = kept(kind, value);
            let of = spec("", "", field, now.clone());
            editor(ui, look, &of, &now, says, rect, id)
        }
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_paint::Paint;

    fn set(of: &[(&str, f64)]) -> Set {
        let all = of.iter();
        all.map(|(k, v)| ((*k).to_owned(), Variant::Float(*v)))
            .collect()
    }

    #[test]
    fn a_setting_is_kept_as_it_is_read() {
        let paint = Paint::parse(
            "orbe_paint 1\nparam one = 0.1 from 0 to 2\nparam two = vec2(1, 2)\n\
             param three = vec3(1, 2, 3)\nparam four = vec4(1, 2, 3, 4)\n\
             param tint = color(\"#ff8000\")\ncolor = tint * one\n",
        )
        .unwrap();
        for param in paint.params() {
            let kept = kept(param.kind, param.value);
            let read = orbe_render3d::paint_value(&kept).unwrap();
            assert_eq!(read[..3], param.value[..3], "{}", param.name);
        }
        let one = &paint.params()[0];
        assert_eq!(kept(one.kind, one.value), Variant::Float(0.1));
        assert_eq!(
            field_of(one),
            Field::Float {
                min: 0.0,
                max: 2.0,
                speed: 0.01
            }
        );
    }

    #[test]
    fn names_are_read_as_words() {
        assert_eq!(title("foam_size"), "Foam size");
        assert_eq!(title("ángulo"), "Ángulo");
        assert_eq!(title(""), "");
    }

    #[test]
    fn the_others_get_only_what_changed() {
        let old = set(&[("a", 1.0), ("b", 2.0)]);
        let new = set(&[("a", 5.0)]);
        let theirs = set(&[("a", 3.0), ("b", 4.0), ("c", 6.0)]);
        assert_eq!(merged(&old, &new, &theirs), set(&[("a", 5.0), ("c", 6.0)]));
    }
}
