// SPDX-License-Identifier: MIT
//! Painting tiles in the flat view: with a tile layer selected and the paint tool on, a drag
//! paints the picked tile, the secondary button erases, and the sheet below the view picks it.

use super::{Action, Studio};
use crate::glyph;
use crate::i18n::tr;
use egui::{pos2, Rect, TextureHandle, TextureOptions, Ui};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::color;
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_render::Camera;
use orbe_scene::Node;
use orbe_tiles::{Cells, MAX_ATLAS, MAX_CELLS};

/// Height of the tile sheet under the view, and of the line that replaces it.
const SHEET_HEIGHT: f32 = 120.0;
const HINT_HEIGHT: f32 = 22.0;
/// Room for the sheet's scroll bar.
const SHEET_MARGIN: f32 = 12.0;
/// Width a tile of the sheet is shown at, in points.
const SHEET_TILE: f32 = 32.0;
/// Most cells a single move of the pointer paints, and most grid lines drawn each way.
const MAX_LINE: i64 = 4096;
const MAX_GRID: i32 = 200;

/// The paint tool's state.
#[derive(Default)]
pub(crate) struct TilePaint {
    /// Whether a drag paints (rather than moving the layer).
    pub(crate) on: bool,
    /// The tile of the sheet that is painted, as (column, row).
    pub(crate) brush: (u16, u16),
    /// The last cell of the stroke being dragged.
    pub(crate) stroke: Option<(i32, i32)>,
    /// The sheet as uploaded for display, with the path and asset generation it was made from.
    sheet: Option<(String, u64, TextureHandle)>,
}

/// The cells on the straight line from `a` to `b`, both included.
fn line(a: (i32, i32), b: (i32, i32)) -> Vec<(i32, i32)> {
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
    fn tile_layer(&self) -> Option<Handle<Node>> {
        if self.play.is_some() {
            return None;
        }
        let node = self.editor.selection()?;
        let kind = self.editor.tree().node(node)?.kind();
        orbe_tiles::is_layer(kind).then_some(node)
    }

    /// The layer a drag would paint.
    pub(crate) fn painting_layer(&self) -> Option<Handle<Node>> {
        self.tile_layer().filter(|_| self.tiles.on)
    }

    fn sheet_path(&self, node: Handle<Node>) -> Option<&str> {
        match self.editor.tree().property(node, "texture") {
            Some(Variant::Str(path)) if !path.is_empty() => Some(path),
            _ => None,
        }
    }

    /// Room to keep free under the view for the sheet.
    pub(crate) fn tile_strip_height(&self) -> f32 {
        match self.painting_layer() {
            None => 0.0,
            Some(node) => {
                let size = orbe_tiles::tile_size(self.editor.tree(), node);
                let sheet = self
                    .sheet_path(node)
                    .and_then(|path| self.assets.textures().get(path));
                match sheet {
                    Some(sheet) => {
                        let rows = (sheet.height() as f32 / size.y).floor().max(1.0);
                        let shown = rows * SHEET_TILE * size.y / size.x + SHEET_MARGIN;
                        shown.min(SHEET_HEIGHT)
                    }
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
        let Some(node) = self.tile_layer() else {
            return Ok(());
        };
        let before: Cells = orbe_tiles::cells(self.editor.tree(), node);
        let mut map = before.clone();
        for cell in line(from, to) {
            if erase {
                map.remove(&cell);
            } else if map.len() < MAX_CELLS || map.contains_key(&cell) {
                map.insert(cell, self.tiles.brush);
            } else {
                self.status = Some((tr("The layer holds no more tiles"), true));
                break;
            }
        }
        if map == before {
            return Ok(());
        }
        self.editor
            .set_property(node, orbe_tiles::CELLS, orbe_tiles::encode(&map))
    }

    /// V moves the layer, B paints, while the pointer is over the view.
    pub(crate) fn tile_keys(&self, ui: &Ui, view: &egui::Response, actions: &mut Vec<Action>) {
        if self.tile_layer().is_none() || !view.hovered() || ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let pressed = |k: egui::Key| ui.input(|i| i.key_pressed(k) && !i.modifiers.any());
        for (key, on) in [(egui::Key::V, false), (egui::Key::B, true)] {
            if pressed(key) && self.tiles.on != on {
                actions.push(Action::TileTool(on));
            }
        }
    }

    /// The Move and Paint buttons in the corner of the view, while a tile layer is selected.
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
        for (i, (on, icon, hint)) in [(false, "move", "Move (V)"), (true, "brush", "Paint (B)")]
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
            let active = self.tiles.on == on;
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
            ui.painter().rect_stroke(
                rect,
                rounding,
                egui::Stroke::new(1.0, color(p.border_default)),
                egui::StrokeKind::Inside,
            );
            let at = Rect::from_center_size(rect.center(), egui::vec2(glyph::SIZE, glyph::SIZE));
            glyph::paint(ui, at, icon, ink);
            if response.on_hover_text(tr(hint)).clicked() {
                actions.push(Action::TileTool(on));
            }
        }
    }

    /// The pointer and the drawing of the flat view while painting: grid, hovered cell, strokes.
    pub(crate) fn tile_view(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        view: &egui::Response,
        camera: Option<Camera>,
        picture: (u32, u32),
        actions: &mut Vec<Action>,
    ) {
        let Some(layer) = self.painting_layer() else {
            return;
        };
        let (w, h) = picture;
        let size = orbe_tiles::tile_size(self.editor.tree(), layer);
        let world = orbe_render::world_transform(self.editor.tree(), layer);
        let Some(inverse) = world.inverse() else {
            return;
        };
        let scale = if view.rect.width() > 0.0 {
            w as f32 / view.rect.width()
        } else {
            1.0
        };
        let cell_of = |pos: egui::Pos2| {
            let rel = pos - view.rect.min;
            let at =
                orbe_render::image_to_world(camera, w, h, Vec2::new(rel.x * scale, rel.y * scale));
            orbe_tiles::cell_at(inverse.apply(at), size)
        };

        let erasing = ui.input(|i| i.pointer.secondary_down());
        let painting = view.dragged_by(egui::PointerButton::Primary)
            || view.dragged_by(egui::PointerButton::Secondary)
            || view.clicked()
            || view.secondary_clicked();
        if painting {
            let erase = view.dragged_by(egui::PointerButton::Secondary) || view.secondary_clicked();
            if let Some(cell) = view.interact_pointer_pos().and_then(cell_of) {
                // A drag is only known to be one after it has moved: start it where it was pressed.
                let pressed = view
                    .drag_started()
                    .then(|| ui.input(|i| i.pointer.press_origin()))
                    .flatten()
                    .and_then(cell_of);
                let from = self.tiles.stroke.or(pressed).unwrap_or(cell);
                actions.push(Action::Paint {
                    from,
                    to: cell,
                    erase,
                });
                self.tiles.stroke = Some(cell);
            }
        }
        if view.drag_stopped() || view.clicked() || view.secondary_clicked() {
            actions.push(Action::EndDrag);
        }

        let to_screen = |local: Vec2| {
            let img = orbe_render::world_to_image(camera, w, h, world.apply(local));
            view.rect.min + egui::vec2(img.x / scale, img.y / scale)
        };
        self.tile_grid(ui, look, view.rect, size, &cell_of, &to_screen);
        let buttons = Rect::from_min_size(
            view.rect.min + egui::vec2(10.0, 10.0),
            egui::vec2(64.0, 30.0),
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
            let (x, y) = (x as f32, y as f32);
            let corners = [(x, y), (x + 1.0, y), (x + 1.0, y + 1.0), (x, y + 1.0)]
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
        let Some((_, _, handle)) = &self.tiles.sheet else {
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
        egui::ScrollArea::both()
            .id_salt("tile-sheet")
            .max_height(SHEET_HEIGHT - SHEET_MARGIN)
            .show(ui, |ui| {
                let shown = egui::vec2(sheet.width() as f32 * k, sheet.height() as f32 * k);
                let response = ui.add(
                    egui::Image::new(handle)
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
                let at = pos2(
                    origin.x + f32::from(brush.0) * tile.x,
                    origin.y + f32::from(brush.1) * tile.y,
                );
                ui.painter().rect_stroke(
                    Rect::from_min_size(at, tile),
                    egui::CornerRadius::ZERO,
                    egui::Stroke::new(2.0, color(p.accent_default)),
                    egui::StrokeKind::Inside,
                );
            });
    }
}

#[cfg(test)]
mod tests {
    use super::line;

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
