// SPDX-License-Identifier: MIT
//! Painting tiles in the flat view: with a tile layer selected, the brush paints along a drag,
//! the rectangle fills the box dragged over and the bucket fills a patch of one tile. The
//! secondary button erases with any of them, and the sheet below the view picks the tile.

use super::{Action, Studio};
use crate::glyph;
use crate::i18n::tr;
use egui::{pos2, Rect, TextureHandle, TextureOptions, Ui};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::color;
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::Node;
use orbe_tiles::rules::Rules;
use orbe_tiles::{Cells, MAX_ATLAS, MAX_CELLS};
use std::collections::{BTreeMap, BTreeSet};

/// Height of the line that replaces the sheet.
const HINT_HEIGHT: f32 = 22.0;
/// Room for the sheet's scroll bar.
const SHEET_MARGIN: f32 = 12.0;
/// Between the sheet and what the picked tile does.
const SIDE_GAP: f32 = 14.0;
/// Width a tile of the sheet is shown at, in points.
const SHEET_TILE: f32 = 32.0;
/// Most cells a single move of the pointer paints, and most grid lines drawn each way.
const MAX_LINE: i64 = 4096;
const MAX_GRID: i32 = 200;

/// What the pointer does to a selected tile layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TileTool {
    /// Drags move the layer.
    #[default]
    Move,
    /// Drags paint along their way.
    Brush,
    /// Drags fill the box between where they start and end.
    Rectangle,
    /// A click fills the patch of one tile it lands on.
    Bucket,
}

/// The paint tool's state.
#[derive(Default)]
pub(crate) struct TilePaint {
    /// The tool in the hand.
    pub(crate) tool: TileTool,
    /// Whether the drag under way erases.
    pub(crate) erasing: bool,
    /// The tile of the sheet that is painted, as (column, row).
    pub(crate) brush: (u16, u16),
    /// The last cell of the stroke being dragged, or where a rectangle started.
    pub(crate) stroke: Option<(i32, i32)>,
    /// Whether the picked tile is painted as it is, without looking for the edges of its land.
    pub(crate) exact: bool,
    /// The name being typed for the picked tile.
    pub(super) typing: Option<(egui::Id, String)>,
    /// The sheet as uploaded for display, with the path and asset generation it was made from.
    sheet: Option<(String, u64, TextureHandle)>,
}

/// The cells on the straight line from `a` to `b`, both included.
pub(super) fn line(a: (i32, i32), b: (i32, i32)) -> Vec<(i32, i32)> {
    let dx = i64::from(b.0) - i64::from(a.0);
    let dy = i64::from(b.1) - i64::from(a.1);
    let steps = dx.abs().max(dy.abs()).min(MAX_LINE);
    if steps == 0 {
        return vec![a];
    }
    (0..=steps)
        .map(|i| {
            let at = |from: i32, d: i64| {
                let v = f64::from(from) + d as f64 * i as f64 / steps as f64;
                v.round() as i32
            };
            (at(a.0, dx), at(a.1, dy))
        })
        .collect()
}

/// The cells of the box with `a` and `b` as opposite corners, or `None` when there are more than
/// a layer holds.
pub(super) fn rectangle(a: (i32, i32), b: (i32, i32)) -> Option<Vec<(i32, i32)>> {
    let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
    let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
    let width = i64::from(x1) - i64::from(x0) + 1;
    let height = i64::from(y1) - i64::from(y0) + 1;
    if width.saturating_mul(height) > MAX_CELLS as i64 {
        return None;
    }
    Some(
        (y0..=y1)
            .flat_map(|y| (x0..=x1).map(move |x| (x, y)))
            .collect(),
    )
}

/// The patch `start` is part of: cells holding the same tile that touch by a side. An empty patch
/// only counts inside the box around the painted tiles; `None` when it has no end there.
pub(super) fn patch<T: PartialEq>(
    map: &BTreeMap<(i32, i32), T>,
    start: (i32, i32),
) -> Option<Vec<(i32, i32)>> {
    let tile = map.get(&start);
    let inside = if tile.is_some() {
        None
    } else {
        let xs = || map.keys().map(|c| c.0);
        let ys = || map.keys().map(|c| c.1);
        let area = (xs().min()?..=xs().max()?, ys().min()?..=ys().max()?);
        if !area.0.contains(&start.0) || !area.1.contains(&start.1) {
            return None;
        }
        Some(area)
    };
    let mut seen = BTreeSet::from([start]);
    let mut found = vec![start];
    let mut next = 0;
    while let Some(&(x, y)) = found.get(next) {
        next += 1;
        let around = [
            (x.saturating_sub(1), y),
            (x.saturating_add(1), y),
            (x, y.saturating_sub(1)),
            (x, y.saturating_add(1)),
        ];
        for cell in around {
            let fits = inside
                .as_ref()
                .is_none_or(|(xs, ys)| xs.contains(&cell.0) && ys.contains(&cell.1));
            if fits && map.get(&cell) == tile && seen.insert(cell) {
                if found.len() >= MAX_CELLS {
                    return None;
                }
                found.push(cell);
            }
        }
    }
    Some(found)
}

fn srgb(linear: f32) -> u8 {
    let v = linear.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

impl Studio {
    /// The selected node when it is a tile layer of the scene being edited.
    pub(super) fn tile_layer(&self) -> Option<Handle<Node>> {
        if self.play.is_some() {
            return None;
        }
        let node = self.editor.selection()?;
        let kind = self.editor.tree().node(node)?.kind();
        orbe_tiles::is_layer(kind).then_some(node)
    }

    /// The layer a drag would paint.
    pub(crate) fn painting_layer(&self) -> Option<Handle<Node>> {
        self.tile_layer()
            .filter(|_| self.tiles.tool != TileTool::Move)
    }

    fn sheet_path(&self, node: Handle<Node>) -> Option<&str> {
        match self.editor.tree().property(node, "texture") {
            Some(Variant::Str(path)) if !path.is_empty() => Some(path),
            _ => None,
        }
    }

    /// Room to keep free under the view for the sheet.
    pub(crate) fn tile_strip_height(&self) -> f32 {
        if self.painting_grid().is_some() || self.terrain_here().is_some() {
            return super::pieces::STRIP;
        }
        match self.painting_layer() {
            None => 0.0,
            Some(node) => {
                let sheet = self
                    .sheet_path(node)
                    .and_then(|path| self.assets.textures().get(path));
                match sheet {
                    Some(_) => super::tile_rules::HEIGHT,
                    None => HINT_HEIGHT,
                }
            }
        }
    }

    /// Paints (or erases) the cells from `from` to `to` of the selected layer.
    pub(crate) fn paint_tiles(
        &mut self,
        from: (i32, i32),
        to: (i32, i32),
        erase: bool,
    ) -> Result<(), orbe_editor::EditError> {
        self.set_tiles(line(from, to), erase)
    }

    /// Paints (or erases) the box with `from` and `to` as corners.
    pub(crate) fn box_tiles(
        &mut self,
        from: (i32, i32),
        to: (i32, i32),
        erase: bool,
    ) -> Result<(), orbe_editor::EditError> {
        match rectangle(from, to) {
            Some(cells) => self.set_tiles(cells, erase),
            None => {
                self.status = Some((tr("The layer holds no more tiles"), true));
                Ok(())
            }
        }
    }

    /// Paints (or erases) the patch under `at`.
    pub(crate) fn fill_tiles(
        &mut self,
        at: (i32, i32),
        erase: bool,
    ) -> Result<(), orbe_editor::EditError> {
        let Some(node) = self.tile_layer() else {
            return Ok(());
        };
        match patch(&orbe_tiles::cells(self.editor.tree(), node), at) {
            Some(cells) => self.set_tiles(cells, erase),
            None => {
                self.status = Some((tr("Nothing closes this space in"), true));
                Ok(())
            }
        }
    }

    fn set_tiles(
        &mut self,
        cells: Vec<(i32, i32)>,
        erase: bool,
    ) -> Result<(), orbe_editor::EditError> {
        let Some(node) = self.tile_layer() else {
            return Ok(());
        };
        let before: Cells = orbe_tiles::cells(self.editor.tree(), node);
        let mut map = before.clone();
        let rules = Rules::of(self.editor.tree(), node);
        if let Some(land) = self.lays_land(&rules).filter(|_| !erase) {
            rules.lay(&mut map, land, &cells, MAX_CELLS);
            if cells.iter().any(|c| !map.contains_key(c)) {
                self.status = Some((tr("The layer holds no more tiles"), true));
            }
            if map == before {
                return Ok(());
            }
            return self
                .editor
                .set_property(node, orbe_tiles::CELLS, orbe_tiles::encode(&map));
        }
        for &cell in &cells {
            if erase {
                map.remove(&cell);
            } else if map.len() < MAX_CELLS || map.contains_key(&cell) {
                map.insert(cell, self.tiles.brush);
            } else {
                self.status = Some((tr("The layer holds no more tiles"), true));
                break;
            }
        }
        if erase && !self.tiles.exact {
            rules.settle(&mut map, &cells);
        }
        if map == before {
            return Ok(());
        }
        self.editor
            .set_property(node, orbe_tiles::CELLS, orbe_tiles::encode(&map))
    }

    /// V moves the layer, B paints, R draws rectangles and F fills, while the pointer is over
    /// the view.
    pub(crate) fn tile_keys(&self, ui: &Ui, view: &egui::Response, actions: &mut Vec<Action>) {
        if self.tile_layer().is_none() || !view.hovered() || ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let pressed = |k: egui::Key| ui.input(|i| i.key_pressed(k) && !i.modifiers.any());
        for (key, tool) in [
            (egui::Key::V, TileTool::Move),
            (egui::Key::B, TileTool::Brush),
            (egui::Key::R, TileTool::Rectangle),
            (egui::Key::F, TileTool::Bucket),
        ] {
            if pressed(key) && self.tiles.tool != tool {
                actions.push(Action::TileTool(tool));
            }
        }
    }

    /// The tool buttons in the corner of the view, while a tile layer is selected.
    pub(crate) fn tile_buttons(
        &self,
        ui: &mut Ui,
        look: &Look,
        view: Rect,
        actions: &mut Vec<Action>,
    ) {
        if self.tile_layer().is_none() {
            return;
        }
        let p = &look.palette;
        let side = 30.0;
        for (i, (tool, icon, hint)) in [
            (TileTool::Move, "move", "Move (V)"),
            (TileTool::Brush, "brush", "Paint (B)"),
            (TileTool::Rectangle, "rectangle", "Rectangle (R)"),
            (TileTool::Bucket, "fill", "Fill (F)"),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = Rect::from_min_size(
                view.min + egui::vec2(10.0 + i as f32 * (side + 4.0), 10.0),
                egui::vec2(side, side),
            );
            let response = ui.interact(
                rect,
                ui.make_persistent_id(("tile-tool", i)),
                egui::Sense::click(),
            );
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(hint)));
            let active = self.tiles.tool == tool;
            let fill = if active {
                color(p.accent_default)
            } else if response.hovered() {
                color(p.control_bg_hover)
            } else {
                color(p.surface_panel)
            };
            let ink = if active {
                color(p.surface_panel)
            } else {
                color(p.text_primary)
            };
            let rounding = egui::CornerRadius::same(layout::CONTROL_RADIUS);
            ui.painter().rect_filled(rect, rounding, fill);
            let at = Rect::from_center_size(rect.center(), egui::vec2(glyph::SIZE, glyph::SIZE));
            glyph::paint(ui, at, icon, ink);
            if response.on_hover_text(tr(hint)).clicked() {
                actions.push(Action::TileTool(tool));
            }
        }
    }

    /// The pointer and the drawing of the flat view while painting: grid, hovered cell, strokes.
    pub(crate) fn tile_view(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        view: &egui::Response,
        shown: &orbe_render::Shown,
        actions: &mut Vec<Action>,
    ) {
        let Some(layer) = self.painting_layer() else {
            return;
        };
        let size = orbe_tiles::tile_size(self.editor.tree(), layer);
        let world = orbe_render::world_transform(self.editor.tree(), layer);
        let Some(inverse) = world.inverse() else {
            return;
        };
        let cell_of = |pos: egui::Pos2| {
            let (_, at) = shown.under(Vec2::new(pos.x, pos.y));
            orbe_tiles::cell_at(inverse.apply(at), size)
        };

        let tool = self.tiles.tool;
        let erasing = ui.input(|i| i.pointer.secondary_down());
        let clicked = view.clicked() || view.secondary_clicked();
        let dragged = view.dragged_by(egui::PointerButton::Primary)
            || view.dragged_by(egui::PointerButton::Secondary);
        let under = view.interact_pointer_pos().and_then(cell_of);
        // A drag is only known to be one after it has moved: it starts where it was pressed.
        let pressed = view
            .drag_started()
            .then(|| ui.input(|i| i.pointer.press_origin()))
            .flatten()
            .and_then(cell_of);
        if dragged {
            self.tiles.erasing = view.dragged_by(egui::PointerButton::Secondary);
        } else if clicked {
            self.tiles.erasing = view.secondary_clicked();
        }
        let erase = self.tiles.erasing;
        match tool {
            TileTool::Move => {}
            TileTool::Brush => {
                if let Some(cell) = under.filter(|_| dragged || clicked) {
                    let from = self.tiles.stroke.or(pressed).unwrap_or(cell);
                    actions.push(Action::Paint {
                        from,
                        to: cell,
                        erase,
                    });
                    self.tiles.stroke = Some(cell);
                }
            }
            TileTool::Rectangle => {
                if view.drag_started() {
                    self.tiles.stroke = pressed;
                }
                if let Some(to) = under.filter(|_| view.drag_stopped() || clicked) {
                    let from = self.tiles.stroke.unwrap_or(to);
                    actions.push(Action::PaintBox { from, to, erase });
                }
            }
            TileTool::Bucket => {
                if let Some(at) = under.filter(|_| clicked) {
                    actions.push(Action::Fill { at, erase });
                }
            }
        }
        if view.drag_stopped() || clicked {
            actions.push(Action::EndDrag);
        }

        let to_screen = |local: Vec2| {
            let at = shown.on_screen(world.apply(local));
            egui::pos2(at.x, at.y)
        };
        self.tile_grid(ui, look, view.rect, size, &cell_of, &to_screen);
        let buttons = Rect::from_min_size(
            view.rect.min + egui::vec2(10.0, 10.0),
            egui::vec2(132.0, 30.0),
        );
        let hovered = view.hover_pos().filter(|p| !buttons.contains(*p));
        if let Some((x, y)) = hovered.and_then(cell_of) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            let p = &look.palette;
            let tint = color(if erasing {
                p.status_danger_fg
            } else {
                p.accent_default
            });
            // The box a rectangle would fill, or the one cell under the pointer.
            let start = self
                .tiles
                .stroke
                .filter(|_| tool == TileTool::Rectangle && dragged)
                .unwrap_or((x, y));
            let (x0, x1) = (start.0.min(x) as f32, start.0.max(x) as f32 + 1.0);
            let (y0, y1) = (start.1.min(y) as f32, start.1.max(y) as f32 + 1.0);
            let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                .map(|(x, y)| to_screen(Vec2::new(x * size.x, y * size.y)));
            ui.painter_at(view.rect)
                .add(egui::epaint::PathShape::closed_line(
                    corners.to_vec(),
                    egui::Stroke::new(2.0, tint),
                ));
        }
    }

    fn tile_grid(
        &self,
        ui: &Ui,
        look: &Look,
        view: Rect,
        size: Vec2,
        cell_of: &dyn Fn(egui::Pos2) -> Option<(i32, i32)>,
        to_screen: &dyn Fn(Vec2) -> egui::Pos2,
    ) {
        let corners = [
            view.left_top(),
            view.right_top(),
            view.left_bottom(),
            view.right_bottom(),
        ];
        let cells: Vec<(i32, i32)> = corners.into_iter().filter_map(cell_of).collect();
        let (Some(x0), Some(x1), Some(y0), Some(y1)) = (
            cells.iter().map(|c| c.0).min(),
            cells.iter().map(|c| c.0).max(),
            cells.iter().map(|c| c.1).min(),
            cells.iter().map(|c| c.1).max(),
        ) else {
            return;
        };
        // Zoomed far out the lines would only be noise.
        if x1.saturating_sub(x0) > MAX_GRID || y1.saturating_sub(y0) > MAX_GRID {
            return;
        }
        let painter = ui.painter_at(view);
        let stroke = egui::Stroke::new(1.0, color(look.palette.border_default).gamma_multiply(0.7));
        let at = |x: i32, y: i32| to_screen(Vec2::new(x as f32 * size.x, y as f32 * size.y));
        for x in x0..=x1.saturating_add(1) {
            painter.line_segment([at(x, y0), at(x, y1.saturating_add(1))], stroke);
        }
        for y in y0..=y1.saturating_add(1) {
            painter.line_segment([at(x0, y), at(x1.saturating_add(1), y)], stroke);
        }
    }

    /// The tile sheet under the view, where the tile to paint is picked.
    pub(crate) fn tile_strip(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let Some(layer) = self.painting_layer() else {
            return;
        };
        let p = &look.palette;
        let hint = |ui: &mut Ui, text: &str| {
            ui.label(egui::RichText::new(tr(text)).color(color(p.text_tertiary)));
        };
        let Some(path) = self.sheet_path(layer).map(str::to_string) else {
            if self.editor.tree().property(layer, "color").is_some() {
                hint(ui, "Painting with the layer's colour");
            } else {
                hint(ui, "Give the layer a texture or a colour in the inspector");
            }
            return;
        };
        let Some(sheet) = self.assets.textures().get(&path) else {
            hint(ui, "The tile sheet is not loaded");
            return;
        };
        let max = ui.input(|i| i.max_texture_side);
        let (tw, th) = (sheet.width() as usize, sheet.height() as usize);
        if tw == 0 || th == 0 || tw > max || th > max {
            hint(ui, "The tile sheet is too large to show");
            return;
        }
        let generation = self.assets.generation();
        let stale = !matches!(&self.tiles.sheet, Some((s, g, _)) if *s == path && *g == generation);
        if stale {
            let pixels = sheet
                .texels()
                .iter()
                .map(|t| {
                    let [r, g, b, a] = *t;
                    let a = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
                    egui::Color32::from_rgba_unmultiplied(srgb(r), srgb(g), srgb(b), a)
                })
                .collect();
            let image = egui::ColorImage::new([tw, th], pixels);
            let handle = ui
                .ctx()
                .load_texture("orbe-tile-sheet", image, TextureOptions::NEAREST);
            self.tiles.sheet = Some((path.clone(), generation, handle));
        }
        let Some((_, _, handle)) = self.tiles.sheet.clone() else {
            return;
        };
        let size = orbe_tiles::tile_size(self.editor.tree(), layer);
        let columns = (sheet.width() as f32 / size.x).floor();
        let rows = (sheet.height() as f32 / size.y).floor();
        if columns < 1.0 || rows < 1.0 {
            hint(ui, "The tile sheet is smaller than one tile");
            return;
        }
        // Points per pixel of the sheet.
        let k = SHEET_TILE / size.x;
        let tile = egui::vec2(size.x * k, size.y * k);
        let brush = self.tiles.brush;
        let (width, height) = (sheet.width() as f32, sheet.height() as f32);
        let rules = Rules::of(self.editor.tree(), layer);
        let room = Rect::from_min_size(
            ui.cursor().min,
            egui::vec2(ui.available_width(), super::tile_rules::HEIGHT),
        );
        ui.advance_cursor_after_rect(room);
        let beside = self.tile_side(room.width());
        let mut left = room;
        if beside > 0.0 {
            let side = Rect::from_min_max(pos2(room.right() - beside, room.top()), room.max);
            left.max.x = side.left() - SIDE_GAP;
            let from = egui::vec2(f32::from(brush.0) * size.x, f32::from(brush.1) * size.y);
            let uv = Rect::from_min_max(
                pos2(from.x / width, from.y / height),
                pos2((from.x + size.x) / width, (from.y + size.y) / height),
            );
            let mut side = ui.new_child(egui::UiBuilder::new().max_rect(side));
            self.tile_rule_side(&mut side, look, layer, (&handle, uv), actions);
        }
        let mut left = ui.new_child(egui::UiBuilder::new().max_rect(left));
        egui::ScrollArea::both()
            .id_salt("tile-sheet")
            .max_height(super::tile_rules::HEIGHT - SHEET_MARGIN)
            .show(&mut left, |ui| {
                let shown = egui::vec2(width * k, height * k);
                let response = ui.add(
                    egui::Image::new(&handle)
                        .fit_to_exact_size(shown)
                        .sense(egui::Sense::click()),
                );
                let origin = response.rect.min;
                if let Some(pos) = response.interact_pointer_pos() {
                    let x = ((pos.x - origin.x) / tile.x).floor();
                    let y = ((pos.y - origin.y) / tile.y).floor();
                    let last = MAX_ATLAS as f32;
                    if response.clicked()
                        && (0.0..columns).contains(&x)
                        && (0.0..rows).contains(&y)
                        && x <= last
                        && y <= last
                    {
                        actions.push(Action::Brush(x as u16, y as u16));
                    }
                }
                let at = |(x, y): (u16, u16)| {
                    let step = egui::vec2(f32::from(x) * tile.x, f32::from(y) * tile.y);
                    Rect::from_min_size(origin + step, tile)
                };
                self.tile_marks(ui, look, &rules, &at);
                ui.painter().rect_stroke(
                    at(brush),
                    egui::CornerRadius::ZERO,
                    egui::Stroke::new(2.0, color(p.accent_default)),
                    egui::StrokeKind::Inside,
                );
            });
    }
}

#[cfg(test)]
mod tests {
    use super::{line, patch, rectangle, Cells};

    #[test]
    fn a_box_covers_both_corners_and_is_bounded() {
        let cells = rectangle((2, 1), (0, 0)).unwrap();
        assert_eq!(cells.len(), 6);
        assert!(cells.contains(&(0, 0)) && cells.contains(&(2, 1)));
        assert_eq!(rectangle((-1_000_000, 0), (1_000_000, 100)), None);
    }

    #[test]
    fn a_patch_stops_at_other_tiles_and_at_the_painted_box() {
        // A ring of one tile around a hole, and a different tile beside it.
        let mut map = Cells::new();
        for cell in rectangle((0, 0), (2, 2)).unwrap() {
            map.insert(cell, (0, 0));
        }
        map.remove(&(1, 1));
        map.insert((3, 0), (1, 0));
        assert_eq!(patch(&map, (0, 0)).map(|p| p.len()), Some(8));
        assert_eq!(patch(&map, (3, 0)), Some(vec![(3, 0)]));
        assert_eq!(patch(&map, (1, 1)), Some(vec![(1, 1)]));
        assert_eq!(patch(&map, (9, 9)), None);
        assert_eq!(patch(&Cells::new(), (0, 0)), None);
    }

    #[test]
    fn a_hole_too_large_to_fill_is_refused() {
        let map = Cells::from([((0, 0), (0, 0)), ((100_000, 100_000), (0, 0))]);
        assert_eq!(patch(&map, (5, 5)), None);
    }

    #[test]
    fn a_fast_drag_leaves_no_gaps() {
        assert_eq!(line((0, 0), (3, 1)).len(), 4);
        assert_eq!(line((2, 2), (2, 2)), vec![(2, 2)]);
        let cells = line((5, -3), (-4, 9));
        assert_eq!(cells.first(), Some(&(5, -3)));
        assert_eq!(cells.last(), Some(&(-4, 9)));
        for pair in cells.windows(2) {
            let [a, b] = pair else { continue };
            assert!((a.0 - b.0).abs() <= 1 && (a.1 - b.1).abs() <= 1);
        }
    }

    #[test]
    fn a_huge_jump_is_bounded() {
        assert!(line((-1_000_000, 0), (1_000_000, 0)).len() <= 4097);
    }
}
