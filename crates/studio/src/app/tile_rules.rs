// SPDX-License-Identifier: MIT
//! What the picked tile of a sheet does, edited beside the sheet: the part of it that blocks,
//! drawn over the tile with corners to drag, its frames, what scripts call it and the land it is
//! part of. A change goes to every layer of the scene that uses the same sheet.

use super::states::{row, typed};
use super::{Action, Studio};
use crate::i18n::tr;
use crate::inspector::{drag, pick_one, toggle};
use egui::{pos2, vec2, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::color;
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::Node;
use orbe_tiles::rules::{Blocks, Rule, Rules, AROUND, LANDS, MAX_FRAMES, MAX_POINTS, RULES};

/// Height of the sheet and of what the picked tile does beside it.
pub(super) const HEIGHT: f32 = 190.0;
/// Width of what the picked tile does.
const WIDTH: f32 = 540.0;
/// Side of the picture of the picked tile.
const PICTURE: f32 = 132.0;
/// Room round it for the corners that are at its edges.
const EDGE: f32 = 8.0;
/// Side of one of the shapes to pick, and of one of a land's sides.
const SHAPE: f32 = 24.0;
/// Width of the column of a land's sides.
const SIDES: f32 = 84.0;

/// The rules of some tiles, as an action changes them.
pub type Changes = Vec<((u16, u16), Rule)>;

/// The shapes a click gives a tile, with what each is called.
fn shapes() -> [(&'static str, Blocks); 6] {
    let inside = |p: &[(f32, f32)]| Blocks::Inside(p.iter().map(|p| Vec2::new(p.0, p.1)).collect());
    [
        ("All of it blocks", Blocks::Whole),
        ("Nothing blocks", Blocks::Nothing),
        (
            "The lower half blocks",
            inside(&[(0.0, 0.5), (1.0, 0.5), (1.0, 1.0), (0.0, 1.0)]),
        ),
        (
            "The upper half blocks",
            inside(&[(0.0, 0.0), (1.0, 0.0), (1.0, 0.5), (0.0, 0.5)]),
        ),
        (
            "A slope that goes up",
            inside(&[(1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]),
        ),
        (
            "A slope that goes down",
            inside(&[(0.0, 0.0), (1.0, 1.0), (0.0, 1.0)]),
        ),
    ]
}

/// The corners of the part that blocks.
fn corners(blocks: &Blocks) -> Vec<Vec2> {
    match blocks {
        Blocks::Whole => [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
            .map(|(x, y)| Vec2::new(x, y))
            .to_vec(),
        Blocks::Nothing => Vec::new(),
        Blocks::Inside(points) => points.clone(),
    }
}

/// The part that blocks, filled and outlined over `on`, the tile. It may bend inwards.
pub(super) fn outline(painter: &egui::Painter, blocks: &Blocks, on: Rect, ink: egui::Color32) {
    let points = corners(blocks);
    if points.len() < 3 {
        return;
    }
    let round: Vec<Vec2> = points
        .iter()
        .map(|p| Vec2::new(on.left() + p.x * on.width(), on.top() + p.y * on.height()))
        .collect();
    let there = |points: &[Vec2]| points.iter().map(|p| pos2(p.x, p.y)).collect();
    let fill = ink.gamma_multiply(0.3);
    for hull in orbe_physics::hulls(&round) {
        let part: Vec<Pos2> = there(hull.corners());
        painter.add(egui::Shape::convex_polygon(part, fill, Stroke::NONE));
    }
    painter.add(egui::epaint::PathShape::closed_line(
        there(&round),
        Stroke::new(1.5, ink),
    ));
}

/// Where in the corners a new one goes to be nearest to `at`: before which, and where.
fn between(points: &[Vec2], at: Vec2) -> Option<(usize, Vec2)> {
    let next = points.iter().skip(1).chain(points.first());
    let near = points.iter().zip(next).enumerate().map(|(i, (a, b))| {
        let way = *b - *a;
        let t = ((at - *a).dot(way) / way.dot(way).max(1e-9)).clamp(0.0, 1.0);
        let on = *a + way * t;
        ((at - on).dot(at - on), i + 1, on)
    });
    near.min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, i, on)| (i, on))
}

/// What a press or a drag did to the picked tile.
#[derive(Default)]
struct Edit {
    changed: bool,
    /// Whether it is over, so that the next one is a step of its own.
    ended: bool,
}

impl Edit {
    fn press(&mut self) {
        self.changed = true;
        self.ended = true;
    }

    fn number(&mut self, (changed, ended): (bool, bool)) {
        self.changed |= changed;
        self.ended |= ended;
    }
}

/// The picked tile, large, with the part of it that blocks and its corners to drag.
fn picture(
    ui: &mut Ui,
    look: &Look,
    (sheet, uv): (&TextureHandle, Rect),
    (size, solid): (Vec2, bool),
    rule: &mut Rule,
    edit: &mut Edit,
    room: Rect,
) {
    let p = &look.palette;
    let k = (PICTURE - EDGE * 2.0) / size.x.max(size.y);
    let on = Rect::from_center_size(room.center(), vec2(size.x * k, size.y * k));
    ui.painter().rect_filled(
        room,
        CornerRadius::same(layout::CONTROL_RADIUS),
        color(p.surface_sunken),
    );
    egui::Image::new(sheet).uv(uv).paint_at(ui, on);
    let ink = color(p.accent_default);
    let ink = if solid { ink } else { ink.gamma_multiply(0.6) };
    outline(ui.painter(), &rule.blocks, on, ink);

    // Corners go from one pixel of the tile to another.
    let place = |pos: Pos2| {
        let snap = |v: f32, side: f32| (v.clamp(0.0, 1.0) * side).round() / side;
        let rel = pos - on.min;
        Vec2::new(
            snap(rel.x / on.width(), size.x),
            snap(rel.y / on.height(), size.y),
        )
    };
    let id = ui.scope_id().with("tile-corners");
    let under = ui.interact(room, id, Sense::click());
    let mut points = corners(&rule.blocks);
    if under.double_clicked() && points.len() < MAX_POINTS {
        let at = under.interact_pointer_pos().map(place);
        if let Some((i, on)) = at.and_then(|at| between(&points, at)) {
            points.insert(i, on);
            rule.blocks = Blocks::Inside(points.clone());
            edit.press();
        }
    }
    let mut gone = None;
    for (i, point) in points.iter_mut().enumerate() {
        let at = on.min + vec2(point.x * on.width(), point.y * on.height());
        let hold = Rect::from_center_size(at, vec2(16.0, 16.0));
        let corner = ui.interact(hold, id.with(i), Sense::click_and_drag());
        let held = corner.hovered() || corner.dragged();
        ui.painter().circle(
            at,
            if held { 5.5 } else { 4.0 },
            color(p.surface_panel),
            Stroke::new(2.0, ink),
        );
        if let Some(pos) = corner.interact_pointer_pos().filter(|_| corner.dragged()) {
            let to = place(pos);
            if to != *point {
                *point = to;
                edit.changed = true;
            }
        }
        edit.ended |= corner.drag_stopped();
        if corner.secondary_clicked() {
            gone = Some(i);
        }
        corner.on_hover_text(tr("Drag to move, right-click to remove"));
    }
    if let Some(i) = gone.filter(|_| points.len() > 3) {
        points.remove(i);
        edit.press();
    }
    if edit.changed && points.len() >= 3 {
        rule.blocks = Blocks::Inside(points);
    }
    under.on_hover_text(tr("Double-click an edge to add a corner"));
}

/// The sides on which a land goes on past the picked tile, round the tile itself.
fn sides(ui: &mut Ui, look: &Look, rule: &mut Rule, edit: &mut Edit, at: Pos2) {
    let p = &look.palette;
    let step = SHAPE + 3.0;
    let cell = |x: i32, y: i32| {
        Rect::from_min_size(
            at + vec2((x + 1) as f32 * step, (y + 1) as f32 * step),
            vec2(SHAPE, SHAPE),
        )
    };
    let round = CornerRadius::same(4);
    ui.painter()
        .rect_filled(cell(0, 0), round, color(p.accent_default));
    for (i, (x, y)) in AROUND.into_iter().enumerate() {
        let bit = 1u8.rotate_left(i as u32);
        let rect = cell(x, y);
        let side = ui.interact(rect, ui.scope_id().with(("tile-side", i)), Sense::click());
        let on = rule.joins & bit != 0;
        side.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, ""));
        let fill = match (on, side.hovered()) {
            (true, _) => color(p.accent_default).gamma_multiply(0.55),
            (false, true) => color(p.control_bg_hover),
            (false, false) => color(p.surface_sunken),
        };
        ui.painter().rect_filled(rect, round, fill);
        if side
            .on_hover_text(tr("Whether the terrain goes on there"))
            .clicked()
        {
            rule.joins ^= bit;
            edit.press();
        }
    }
}

/// A button with words filling `rect`; true when it is pressed.
fn words_button(ui: &mut Ui, look: &Look, words: &str, hint: &str, rect: Rect) -> bool {
    let p = &look.palette;
    let button = ui.interact(
        rect,
        ui.scope_id().with(("tile-words", words)),
        Sense::click(),
    );
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(words)));
    let fill = if button.hovered() {
        p.control_bg_hover
    } else {
        p.control_bg
    };
    let round = CornerRadius::same(layout::CONTROL_RADIUS);
    ui.painter().rect_filled(rect, round, color(fill));
    ui.painter().with_clip_rect(rect).text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        tr(words),
        egui::FontId::new(12.0, look.medium.clone()),
        color(p.text_primary),
    );
    button.on_hover_text(tr(hint)).clicked()
}

impl Studio {
    /// Whether the brush picks the tiles of the land it paints by itself.
    pub(super) fn lays_land(&self, rules: &Rules) -> Option<u8> {
        let land = rules.land(self.tiles.brush);
        (land > 0 && !self.tiles.exact).then_some(land)
    }

    /// The layers of the scene that use the sheet of `layer`, `layer` first.
    fn of_one_sheet(&self, layer: Handle<Node>) -> Vec<Handle<Node>> {
        let tree = self.editor.tree();
        let sheet = |h| (tree.property(h, "texture"), orbe_tiles::tile_size(tree, h));
        let of = sheet(layer);
        let mut all = vec![layer];
        if of.0.is_some() {
            let others = tree.subtree(tree.root()).into_iter().filter(|h| {
                *h != layer
                    && tree
                        .node(*h)
                        .is_some_and(|n| orbe_tiles::is_layer(n.kind()))
                    && sheet(*h) == of
            });
            all.extend(others);
        }
        all
    }

    /// Changes what some tiles of the selected layer's sheet do, in every layer that uses it.
    pub(super) fn change_tiles(&mut self, changes: Changes) -> Result<(), orbe_editor::EditError> {
        let Some(layer) = self.tile_layer() else {
            return Ok(());
        };
        let layers = self.of_one_sheet(layer);
        let mut values = Vec::new();
        let mut plain = Vec::new();
        for h in &layers {
            let mut rules = Rules::of(self.editor.tree(), *h);
            for (tile, rule) in &changes {
                rules.change(*tile, |r| r.clone_from(rule));
            }
            match rules.encode() {
                Some(value) => values.push((*h, RULES, value)),
                None => plain.push(*h),
            }
        }
        // A tile that is given a shape is meant to block with it.
        let before = Rules::of(self.editor.tree(), layer);
        let shaped = changes.iter().any(|(tile, rule)| {
            let was = before.get(*tile).map(|r| &r.blocks);
            matches!(rule.blocks, Blocks::Inside(_)) && was != Some(&rule.blocks)
        });
        if shaped && !orbe_tiles::is_solid(self.editor.tree(), layer) {
            values.push((layer, "solid", Variant::Bool(true)));
        }
        if plain.is_empty() {
            self.editor.set_each(values)
        } else {
            self.editor.set_and_clear(values, &plain, &[RULES])
        }
    }

    /// What the tiles of the sheet a layer is being given do in another layer that uses it.
    pub(super) fn known_tiles(
        &self,
        layer: Handle<Node>,
        given: &[(Handle<Node>, Variant)],
    ) -> Option<Variant> {
        let tree = self.editor.tree();
        let is_layer = |h| tree.node(h).is_some_and(|n| orbe_tiles::is_layer(n.kind()));
        if !is_layer(layer) || tree.property(layer, RULES).is_some() {
            return None;
        }
        let (_, sheet) = given.iter().find(|(h, _)| *h == layer)?;
        let others = tree
            .subtree(tree.root())
            .into_iter()
            .filter(|h| *h != layer && is_layer(*h) && tree.property(*h, "texture") == Some(sheet));
        let size = orbe_tiles::tile_size(tree, layer);
        others
            .filter(|h| orbe_tiles::tile_size(tree, *h) == size)
            .find_map(|h| tree.property(h, RULES).cloned())
    }

    /// Width of the side of the strip that says what the picked tile does; none when the view is
    /// too narrow for both.
    pub(super) fn tile_side(&self, room: f32) -> f32 {
        if room >= WIDTH + 160.0 {
            WIDTH
        } else {
            0.0
        }
    }

    /// What the picked tile does, beside the sheet. `uv` is where the tile is in it.
    pub(super) fn tile_rule_side(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        layer: Handle<Node>,
        (sheet, uv): (&TextureHandle, Rect),
        actions: &mut Vec<Action>,
    ) {
        let tree = self.editor.tree();
        let (size, solid) = (
            orbe_tiles::tile_size(tree, layer),
            orbe_tiles::is_solid(tree, layer),
        );
        let rules = Rules::of(tree, layer);
        let brush = self.tiles.brush;
        let before = rules.get(brush).cloned().unwrap_or_default();
        let mut rule = before.clone();
        let mut edit = Edit::default();
        let area = ui.available_rect_before_wrap();
        let room = Rect::from_min_size(area.min, vec2(PICTURE, PICTURE));
        picture(
            ui,
            look,
            (sheet, uv),
            (size, solid),
            &mut rule,
            &mut edit,
            room,
        );

        let left = room.right() + 14.0;
        let fields = Rect::from_min_max(
            pos2(left, area.top()),
            pos2(area.right() - SIDES - 14.0, area.bottom()),
        );
        let mut ui_in = ui.new_child(egui::UiBuilder::new().max_rect(fields));
        let inner = &mut ui_in;
        inner.spacing_mut().item_spacing.y = 5.0;
        let p = &look.palette;

        let rect = row(inner, look, &tr("Collision"));
        for (i, (hint, shape)) in shapes().into_iter().enumerate() {
            let at = pos2(
                rect.left() + i as f32 * (SHAPE + 4.0),
                rect.center().y - SHAPE / 2.0,
            );
            let button = Rect::from_min_size(at, vec2(SHAPE, SHAPE));
            let id = inner.scope_id().with(("tile-shape", i));
            let press = inner.interact(button, id, Sense::click());
            press.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(hint)));
            let on = rule.blocks == shape;
            let fill = if on || press.hovered() {
                p.control_bg_hover
            } else {
                p.control_bg
            };
            let round = CornerRadius::same(5);
            inner.painter().rect_filled(button, round, color(fill));
            let ink = color(if on {
                p.accent_default
            } else {
                p.text_secondary
            });
            let small = button.shrink(6.0);
            if shape == Blocks::Nothing {
                let stroke = Stroke::new(1.5, ink);
                inner
                    .painter()
                    .rect_stroke(small, CornerRadius::ZERO, stroke, StrokeKind::Inside);
            } else {
                outline(inner.painter(), &shape, small, ink);
            }
            if press.on_hover_text(tr(hint)).clicked() && !on {
                rule.blocks = shape;
                edit.press();
            }
        }

        let rect = row(inner, look, &tr("Only from above"));
        let id = inner.scope_id().with("tile-one-way");
        if toggle(inner, look, &mut rule.one_way, rect, id) {
            edit.press();
        }

        let rect = row(inner, look, &tr("Frames"));
        let half = Rect::from_min_size(rect.min, vec2(56.0, rect.height()));
        let mut frames = f64::from(rule.frames);
        let most = f64::from(MAX_FRAMES);
        let did = drag(
            inner,
            look,
            &mut frames,
            0.1,
            (1.0, most),
            half,
            None,
            true,
            "",
            true,
        );
        rule.frames = frames.clamp(1.0, most) as u16;
        edit.number(did);
        if rule.frames > 1 {
            let words = pos2(half.right() + 10.0, rect.center().y);
            let told = inner.painter().text(
                words,
                egui::Align2::LEFT_CENTER,
                tr("per second"),
                egui::FontId::new(12.5, look.medium.clone()),
                color(p.text_secondary),
            );
            let field = Rect::from_min_size(
                pos2(told.right() + 8.0, rect.top()),
                vec2(56.0, rect.height()),
            );
            let mut rate = f64::from(rule.rate);
            let range = (0.1, 240.0);
            let did = drag(
                inner, look, &mut rate, 0.1, range, field, None, true, "", false,
            );
            if did.0 {
                rule.rate = rate as f32;
            }
            edit.number(did);
        }

        let rect = row(inner, look, &tr("Name"));
        let id = inner.scope_id().with(("tile-name", brush));
        let mut typing = self.tiles.typing.take();
        let hint = tr("For scripts");
        let named = typed(
            inner,
            look,
            &mut typing,
            id,
            (&rule.name, hint.as_str()),
            rect,
        );
        self.tiles.typing = typing;
        if let Some(name) = named {
            rule.name = name;
            edit.press();
        }

        let rect = row(inner, look, &tr("Terrain"));
        let picks: Vec<(String, String)> = (0..=LANDS)
            .map(|n| match n {
                0 => (n.to_string(), tr("Nothing")),
                _ => (n.to_string(), format!("{} {n}", tr("Terrain"))),
            })
            .collect();
        let whole = 74.0;
        let menu = Rect::from_min_max(rect.min, pos2(rect.right() - whole - 6.0, rect.bottom()));
        let id = inner.scope_id().with("tile-land");
        let now = rule.land.to_string();
        if let Some(land) = pick_one(inner, look, &picks, &now, menu, id) {
            rule.land = land.parse().unwrap_or(0);
            if rule.land == 0 {
                rule.joins = 0;
            }
            edit.press();
        }
        let mut changes: Changes = Vec::new();
        let button = Rect::from_min_max(pos2(rect.right() - whole, rect.top()), rect.max);
        let hint = "Makes a terrain of three by three tiles from this one";
        if words_button(inner, look, "3 × 3", hint, button) {
            let mut all = rules.clone();
            all.block(brush, rule.land.max(1));
            for row in 0..3 {
                for column in 0..3 {
                    let tile = (brush.0.saturating_add(column), brush.1.saturating_add(row));
                    changes.extend(all.get(tile).map(|r| (tile, r.clone())));
                }
            }
        }
        if rule.land > 0 {
            let at = pos2(area.right() - SIDES, area.top());
            sides(ui, look, &mut rule, &mut edit, at);
            let rect = row(inner, look, &tr("Automatic edges"));
            let mut on = !self.tiles.exact;
            let id = inner.scope_id().with("tile-edges");
            if toggle(inner, look, &mut on, rect, id) {
                self.tiles.exact = !on;
            }
        }
        if changes.is_empty() && edit.changed && rule != before {
            changes.push((brush, rule));
        } else if !changes.is_empty() {
            edit.ended = true;
        }
        if !changes.is_empty() {
            actions.push(Action::TileRules(changes));
        }
        if edit.ended {
            actions.push(Action::EndDrag);
        }
    }

    /// Shows on the sheet what its tiles do: the parts that block and the picked tile's land.
    pub(super) fn tile_marks(
        &self,
        ui: &Ui,
        look: &Look,
        rules: &Rules,
        at: &dyn Fn((u16, u16)) -> Rect,
    ) {
        let p = &look.palette;
        let land = rules.land(self.tiles.brush);
        for (tile, rule) in rules.all() {
            let rect = at(tile);
            if !ui.clip_rect().intersects(rect) {
                continue;
            }
            if land > 0 && rule.land == land {
                let tint = color(p.accent_default).gamma_multiply(0.28);
                ui.painter().rect_filled(rect, CornerRadius::ZERO, tint);
            }
            if matches!(rule.blocks, Blocks::Inside(_)) {
                let ink = color(p.accent_default);
                outline(ui.painter(), &rule.blocks, rect, ink);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_corner_goes_on_the_nearest_edge() {
        let whole = corners(&Blocks::Whole);
        let (i, on) = between(&whole, Vec2::new(0.4, 0.1)).unwrap();
        assert_eq!((i, on), (1, Vec2::new(0.4, 0.0)));
        // The last edge goes from the last corner back to the first.
        let (i, on) = between(&whole, Vec2::new(0.1, 0.5)).unwrap();
        assert_eq!((i, on), (4, Vec2::new(0.0, 0.5)));
        assert_eq!(between(&[], Vec2::ZERO), None);
    }
}
