// SPDX-License-Identifier: MIT
//! Painting the cells of a grid (`GridMap`) in the 3D view: with the grid or one of its pieces
//! selected, the brush paints along a drag on the floor chosen, the rectangle fills the box dragged
//! over and the bucket fills a patch of one piece. The pieces are shown under the view; the one
//! that is selected is painted.

use super::tiles::{line, patch, rectangle, TileTool};
use super::{Action, Studio};
use crate::glyph;
use crate::i18n::tr;
use egui::{Rect, TextureHandle, TextureOptions, Ui};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::color;
use orbe_collision::space::world_transform;
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Mat4, Quat, Vec3};
use orbe_render3d::{Camera3d, Light, Models, Orbit, Ray, Scene3d, View};
use orbe_scene::{Node, SceneTree};
use orbe_tiles::grid::{self, Cell, Grid, Placed};
use orbe_tiles::MAX_CELLS;
use std::collections::BTreeMap;

/// Height of the row of pieces under the view.
pub(super) const STRIP: f32 = 96.0;
/// Side of a piece's picture, in points and in pixels.
const PICTURE: f32 = 56.0;
const PIXELS: u32 = 112;
/// Side of the buttons over the view.
pub(super) const SIDE: f32 = 30.0;
/// Furthest a cell is painted from the camera, in cells, and how far the lines of the floor go
/// around the pointer.
const FAR: f32 = 400.0;
const AROUND: i32 = 10;
/// Most floors up or down.
const FLOORS: i32 = 10_000;
/// The colours new pieces come in, so they are told apart.
const COLOURS: [[f32; 3]; 6] = [
    [0.62, 0.30, 0.20],
    [0.25, 0.42, 0.24],
    [0.20, 0.36, 0.55],
    [0.72, 0.52, 0.18],
    [0.78, 0.74, 0.66],
    [0.42, 0.42, 0.46],
];

/// What the painting of a grid asks for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Act {
    /// Paint or erase along a line of cells of one floor.
    Line { from: Cell, to: Cell, erase: bool },
    /// Paint or erase the box between two cells of one floor.
    Box { from: Cell, to: Cell, erase: bool },
    /// Paint or erase the patch under a cell.
    Fill { at: Cell, erase: bool },
    /// Turn what is painted a quarter to the left.
    Turn,
    /// Erase instead of painting, or paint again.
    Eraser,
    /// Go this many floors up.
    Climb(i32),
    /// Add a piece to the grid and take it as the brush.
    Add,
}

/// What a piece's picture was made from.
#[derive(Clone, PartialEq)]
struct Look3 {
    settings: BTreeMap<String, Variant>,
    turns: u8,
    generation: u64,
}

/// The state of the painting.
#[derive(Default)]
pub(crate) struct PiecePaint {
    /// Quarter turns of what is painted.
    pub(crate) turns: u8,
    /// The floor painted on.
    pub(crate) floor: i32,
    /// Whether the tools erase.
    pub(crate) eraser: bool,
    /// The last cell of the stroke being dragged, or where a rectangle started, and whether the
    /// drag erases.
    stroke: Option<(Cell, bool)>,
    pictures: BTreeMap<String, (Look3, Option<TextureHandle>)>,
}

impl PiecePaint {
    /// Forgets the drag under way.
    pub(super) fn drop_stroke(&mut self) {
        self.stroke = None;
    }
}

/// The cell of `floor` that `ray` meets, for a grid at `world` with cells of `size`.
fn aimed(ray: &Ray, world: &Mat4, size: Vec3, floor: i32) -> Option<Cell> {
    let back = world.inverse()?;
    let from = back.transform_point(ray.origin);
    let along = back.transform_vector(ray.direction);
    let t = (floor as f32 * size.y - from.y) / along.y;
    let hit = from + along * t;
    let far = ((hit.x - from.x) / size.x).hypot((hit.z - from.z) / size.z);
    if !(t > 0.0 && hit.is_finite() && far <= FAR) {
        return None;
    }
    let (x, _, z) = grid::cell_at(hit, size)?;
    Some((x, floor, z))
}

/// The picture of `piece`, turned, on nothing.
fn portrait(
    tree: &SceneTree,
    piece: Handle<Node>,
    turns: u8,
    models: &Models,
) -> Option<egui::ColorImage> {
    let quarter = f32::from(turns) * std::f32::consts::FRAC_PI_2;
    let turn = Quat::from_axis_angle(Vec3::Y, quarter).map(Mat4::from_quat)?;
    let mut objects = orbe_render3d::piece_objects(tree, piece, models);
    for object in &mut objects {
        object.world = turn * object.world;
    }
    let mut light = Light::directional(
        Vec3::new(-0.5, -1.0, -0.7).normalized()?,
        Color::new(1.0, 1.0, 1.0, 1.0),
        3.0,
    );
    light.shadows = false;
    let mut scene = Scene3d {
        objects,
        lights: vec![light],
        ambient: Color::new(0.35, 0.35, 0.35, 1.0),
        ..Scene3d::default()
    };
    let mut orbit = Orbit::default();
    orbit.frame(&scene);
    scene.camera = Some(orbit.camera());
    let clear = Color::new(0.0, 0.0, 0.0, 0.0);
    let image = orbe_render3d::render3d(&scene, PIXELS, PIXELS, clear).ok()?;
    let side = PIXELS as usize;
    let whole = image.pixels().len() == side * side * 4;
    whole.then(|| egui::ColorImage::from_rgba_unmultiplied([side, side], image.pixels()))
}

impl Studio {
    /// The grid that is selected, or whose piece is, in the scene being edited.
    pub(crate) fn grid_here(&self) -> Option<Handle<Node>> {
        if self.play.is_some() {
            return None;
        }
        let tree = self.editor.tree();
        let node = self.editor.selection()?;
        if grid::is_piece(tree, node) {
            return tree.node(node)?.parent();
        }
        (tree.node(node)?.kind() == grid::KIND).then_some(node)
    }

    /// The grid a drag would paint.
    pub(crate) fn painting_grid(&self) -> Option<Handle<Node>> {
        self.grid_here()
            .filter(|_| self.tiles.tool != TileTool::Move)
    }

    /// What the tools put in a cell.
    fn brush(&self) -> Placed {
        let tree = self.editor.tree();
        let piece = self
            .editor
            .selection()
            .filter(|&h| grid::is_piece(tree, h))
            .and_then(|h| tree.node(h));
        Placed {
            piece: piece.map_or(String::new(), |n| n.name().to_string()),
            turns: self.pieces.turns,
        }
    }

    /// Carries out what the painting of a grid asks for.
    pub(crate) fn paint_grid(&mut self, act: Act) -> Result<(), orbe_editor::EditError> {
        let Some(h) = self.grid_here() else {
            return Ok(());
        };
        let on_floor =
            |y: i32, flat: Vec<(i32, i32)>| flat.into_iter().map(move |(x, z)| (x, y, z));
        match act {
            Act::Line { from, to, erase } => {
                let cells = line((from.0, from.2), (to.0, to.2));
                self.set_cells(h, on_floor(to.1, cells), erase)
            }
            Act::Box { from, to, erase } => match rectangle((from.0, from.2), (to.0, to.2)) {
                Some(cells) => self.set_cells(h, on_floor(to.1, cells), erase),
                None => {
                    self.status = Some((tr("The grid holds no more pieces"), true));
                    Ok(())
                }
            },
            Act::Fill { at, erase } => {
                let floor: BTreeMap<(i32, i32), Placed> = grid::cells(self.editor.tree(), h)
                    .into_iter()
                    .filter(|((_, y, _), _)| *y == at.1)
                    .map(|((x, _, z), placed)| ((x, z), placed))
                    .collect();
                match patch(&floor, (at.0, at.2)) {
                    Some(cells) => self.set_cells(h, on_floor(at.1, cells), erase),
                    None => {
                        self.status = Some((tr("Nothing closes this space in"), true));
                        Ok(())
                    }
                }
            }
            Act::Turn => {
                self.pieces.turns = (self.pieces.turns + 1) % 4;
                Ok(())
            }
            Act::Eraser => {
                self.pieces.eraser = !self.pieces.eraser;
                Ok(())
            }
            Act::Climb(by) => {
                let floor = self.pieces.floor.saturating_add(by);
                self.pieces.floor = floor.clamp(-FLOORS, FLOORS);
                Ok(())
            }
            Act::Add => self.add_piece(h),
        }
    }

    fn set_cells(
        &mut self,
        h: Handle<Node>,
        cells: impl Iterator<Item = Cell>,
        erase: bool,
    ) -> Result<(), orbe_editor::EditError> {
        let brush = self.brush();
        let tree = self.editor.tree();
        let before: Grid = grid::cells(tree, h);
        let mut after = before.clone();
        // What is left of pieces that were removed is not seen, and would come back.
        after.retain(|_, placed| {
            placed.piece.is_empty()
                || tree
                    .child_named(h, &placed.piece)
                    .is_some_and(|c| grid::is_piece(tree, c))
        });
        for cell in cells {
            if erase {
                after.remove(&cell);
            } else if after.len() < MAX_CELLS || after.contains_key(&cell) {
                after.insert(cell, brush.clone());
            } else {
                self.status = Some((tr("The grid holds no more pieces"), true));
                break;
            }
        }
        if after == before {
            return Ok(());
        }
        self.editor
            .set_property(h, orbe_tiles::CELLS, grid::encode(&after))
    }

    /// Adds a cube as large as a cell to the grid, in a colour of its own.
    fn add_piece(&mut self, h: Handle<Node>) -> Result<(), orbe_editor::EditError> {
        let size = grid::cell_size(self.editor.tree(), h);
        let count = grid::pieces(self.editor.tree(), h).len();
        let [r, g, b] = COLOURS
            .get(count % COLOURS.len())
            .copied()
            .unwrap_or([1.0; 3]);
        self.editor.batch(|e| {
            let piece = e.add_named(h, grid::PIECE_KIND, &tr("Piece"))?;
            e.set_property(piece, "mesh", Variant::Str("cube".into()))?;
            e.set_property(piece, "size", Variant::Vec3(size))?;
            e.set_property(piece, "albedo", Variant::Color(Color::new(r, g, b, 1.0)))
        })?;
        if self.tiles.tool == TileTool::Move {
            self.tiles.tool = TileTool::Brush;
        }
        self.pieces.eraser = false;
        Ok(())
    }

    /// B paints, R draws rectangles, F fills, X erases, T turns and Page Up and Page Down change
    /// floors, while the pointer is over the view; W and V go back to moving the grid.
    pub(super) fn grid_keys(&self, ui: &Ui, view: &egui::Response, actions: &mut Vec<Action>) {
        if self.grid_here().is_none() || !view.hovered() || ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        use egui::Key;
        let pressed = |k: Key| ui.input(|i| i.key_pressed(k) && !i.modifiers.any());
        let painting = self.painting_grid().is_some();
        for (key, tool, always) in [
            (Key::B, TileTool::Brush, true),
            (Key::F, TileTool::Bucket, true),
            // R stretches the grid while it is not being painted.
            (Key::R, TileTool::Rectangle, false),
            (Key::V, TileTool::Move, false),
            (Key::W, TileTool::Move, false),
        ] {
            if (always || painting) && pressed(key) && self.tiles.tool != tool {
                actions.push(Action::TileTool(tool));
            }
        }
        if !painting {
            return;
        }
        for (key, act) in [
            (Key::X, Act::Eraser),
            (Key::T, Act::Turn),
            (Key::PageUp, Act::Climb(1)),
            (Key::PageDown, Act::Climb(-1)),
        ] {
            if pressed(key) {
                actions.push(Action::Grid(act));
            }
        }
    }

    /// The pointer over the 3D view while a grid is painted, and what is drawn for it.
    pub(super) fn grid_view(
        &mut self,
        ui: &Ui,
        look: &Look,
        view: &egui::Response,
        camera: &Camera3d,
        actions: &mut Vec<Action>,
    ) {
        let Some(h) = self.painting_grid() else {
            return;
        };
        let tree = self.editor.tree();
        let (world, size) = (world_transform(tree, h), grid::cell_size(tree, h));
        let floor = self.pieces.floor;
        let rect = view.rect;
        let aspect = rect.width() / rect.height().max(1.0);
        let cell_of = |pos: egui::Pos2| {
            let at = (pos - rect.min) / rect.size().max(egui::vec2(1.0, 1.0));
            aimed(&camera.ray(at.x, at.y, aspect)?, &world, size, floor)
        };
        let ctrl = ui.input(|i| i.modifiers.command);
        let primary = egui::PointerButton::Primary;
        let under = view.interact_pointer_pos().and_then(cell_of);
        let press = ui.input(|i| i.pointer.press_origin()).and_then(cell_of);
        let (clicked, away) = (view.clicked(), view.secondary_clicked());
        let erases = self.pieces.eraser || ctrl || away;
        if view.drag_started_by(primary) {
            // A drag is only known to be one after it has moved: it starts where it was pressed.
            self.pieces.stroke = press.map(|cell| (cell, erases));
        }
        let stroke = self.pieces.stroke;
        let (tool, dragged) = (self.tiles.tool, view.dragged_by(primary));
        let released = view.drag_stopped_by(primary);
        match (tool, under) {
            (TileTool::Brush, Some(to)) if dragged || released || clicked || away => {
                let (from, erase) = stroke.unwrap_or((to, erases));
                actions.push(Action::Grid(Act::Line { from, to, erase }));
                self.pieces.stroke = Some((to, erase));
            }
            (TileTool::Rectangle, Some(to)) if released || clicked || away => {
                let (from, erase) = stroke.unwrap_or((to, erases));
                actions.push(Action::Grid(Act::Box { from, to, erase }));
            }
            (TileTool::Bucket, Some(at)) if clicked || away => {
                actions.push(Action::Grid(Act::Fill { at, erase: erases }));
            }
            _ => {}
        }
        if released || clicked || away {
            actions.push(Action::EndDrag);
        }

        let Some(lens) = camera.view(aspect) else {
            return;
        };
        let hovered = view.hover_pos().and_then(cell_of);
        let painter = ui.painter_at(rect);
        let draw = Marks {
            painter: &painter,
            rect,
            lens: &lens,
            world,
            size,
        };
        let middle = hovered.or_else(|| cell_of(rect.center()));
        if let Some(middle) = middle {
            draw.floor(middle, color(look.palette.text_tertiary));
        }
        if let Some(at) = hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            let erase = stroke.map_or(erases, |(_, erase)| erase);
            let p = &look.palette;
            let tint = color(if erase {
                p.status_danger_fg
            } else {
                p.accent_default
            });
            // The box a rectangle would fill, or the one cell under the pointer.
            let from = stroke
                .filter(|_| tool == TileTool::Rectangle && dragged)
                .map_or(at, |(from, _)| from);
            draw.block(from, at, egui::Stroke::new(2.0, tint));
        }
    }

    /// The buttons that paint a grid, after those that move it.
    pub(super) fn grid_buttons(
        &self,
        ui: &mut Ui,
        look: &Look,
        view: Rect,
        actions: &mut Vec<Action>,
    ) {
        if self.grid_here().is_none() {
            return;
        }
        let mut x = view.min.x + 10.0 + 3.0 * (SIDE + 4.0) + 10.0;
        let mut button = |ui: &mut Ui, icon: &str, hint: &str, on: bool, gap: f32| {
            let at = egui::pos2(x, view.min.y + 10.0);
            x += SIDE + gap;
            let rect = Rect::from_min_size(at, egui::vec2(SIDE, SIDE));
            tool_button(ui, look, rect, icon, hint, on)
        };
        for (tool, icon, hint, gap) in [
            (TileTool::Brush, "brush", "Paint (B)", 4.0),
            (TileTool::Rectangle, "rectangle", "Rectangle (R)", 4.0),
            (TileTool::Bucket, "fill", "Fill (F)", 14.0),
        ] {
            if button(ui, icon, hint, self.tiles.tool == tool, gap) {
                actions.push(Action::TileTool(tool));
            }
        }
        if self.painting_grid().is_none() {
            return;
        }
        if button(ui, "eraser", "Eraser (X)", self.pieces.eraser, 4.0) {
            actions.push(Action::Grid(Act::Eraser));
        }
        if button(ui, "refresh", "Turn the piece (T)", false, 14.0) {
            actions.push(Action::Grid(Act::Turn));
        }
        if button(ui, "arrow-down", "One floor down (Page Down)", false, 4.0) {
            actions.push(Action::Grid(Act::Climb(-1)));
        }
        if button(ui, "arrow-up", "One floor up (Page Up)", false, 8.0) {
            actions.push(Action::Grid(Act::Climb(1)));
        }
        let p = &look.palette;
        let said = crate::i18n::tr_with("Floor {}", &self.pieces.floor.to_string());
        let font = egui::FontId::new(13.0, look.strong.clone());
        let words = ui
            .painter()
            .layout_no_wrap(said, font, color(p.text_primary));
        let card = Rect::from_min_size(
            egui::pos2(x, view.min.y + 10.0),
            egui::vec2(words.size().x + 20.0, SIDE),
        );
        ui.painter().rect_filled(
            card,
            egui::CornerRadius::same(layout::CONTROL_RADIUS),
            color(p.surface_panel),
        );
        let at = card.center() - words.size() * 0.5;
        ui.painter().galley(at, words, color(p.text_primary));
    }

    /// The pieces of the grid in a row under the view: a press takes one as the brush.
    pub(super) fn piece_strip(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let Some(h) = self.painting_grid() else {
            return;
        };
        self.draw_pieces(ui, h);
        let tree = self.editor.tree();
        let chosen = self.editor.selection();
        let mut row = vec![h];
        row.extend(grid::pieces(tree, h));
        egui::ScrollArea::horizontal()
            .id_salt("pieces")
            .max_height(STRIP)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for piece in row {
                        let Some(node) = tree.node(piece) else {
                            continue;
                        };
                        let name = node.name();
                        let key = if piece == h { "" } else { name };
                        let picture = self.pieces.pictures.get(key).and_then(|(_, t)| t.as_ref());
                        if card(ui, look, name, picture, chosen == Some(piece)) {
                            actions.push(Action::Select(piece));
                        }
                    }
                    let add = glyph::button(ui, look, "plus", &tr("New piece"), "", true, false);
                    if add.clicked() {
                        actions.push(Action::Grid(Act::Add));
                    }
                });
            });
    }

    /// Makes the pictures of the pieces that have none or have changed, one in each frame.
    fn draw_pieces(&mut self, ui: &Ui, h: Handle<Node>) {
        let tree = self.editor.tree();
        let (turns, generation) = (self.pieces.turns, self.assets.generation());
        let mut names = vec![(String::new(), h)];
        names.extend(
            grid::pieces(tree, h)
                .into_iter()
                .filter_map(|c| Some((tree.node(c)?.name().to_string(), c))),
        );
        self.pieces
            .pictures
            .retain(|name, _| names.iter().any(|(n, _)| n == name));
        for (name, piece) in names {
            let Some(node) = tree.node(piece) else {
                continue;
            };
            let mut settings = node.properties().clone();
            settings.remove(orbe_tiles::CELLS);
            let now = Look3 {
                settings,
                turns,
                generation,
            };
            if self
                .pieces
                .pictures
                .get(&name)
                .is_some_and(|(of, _)| *of == now)
            {
                continue;
            }
            let picture = portrait(tree, piece, turns, self.assets.models());
            let texture = picture.map(|image| {
                ui.ctx()
                    .load_texture("orbe-piece", image, TextureOptions::LINEAR)
            });
            self.pieces.pictures.insert(name, (now, texture));
            ui.ctx().request_repaint();
            return;
        }
    }
}

/// Draws over the 3D view in the space of a grid.
struct Marks<'a> {
    painter: &'a egui::Painter,
    rect: Rect,
    lens: &'a View,
    world: Mat4,
    size: Vec3,
}

impl Marks<'_> {
    /// A line between two corners of cells.
    fn line(&self, a: [i32; 3], b: [i32; 3], stroke: egui::Stroke) {
        let at = |c: [i32; 3]| {
            let [x, y, z] = c.map(|v| v as f32);
            let local = Vec3::new(x * self.size.x, y * self.size.y, z * self.size.z);
            self.world.transform_point(local)
        };
        if let Some(ends) = self.lens.segment(at(a), at(b)) {
            let ends = ends.map(|(u, v)| self.rect.min + self.rect.size() * egui::vec2(u, v));
            self.painter.line_segment(ends, stroke);
        }
    }

    /// The lines of the floor around `middle`, fainter further away.
    fn floor(&self, middle: Cell, ink: egui::Color32) {
        let (cx, y, cz) = middle;
        for i in -AROUND..=AROUND + 1 {
            for j in -AROUND..=AROUND {
                let far = (i.abs().max(j.abs()) as f32 / (AROUND + 1) as f32).min(1.0);
                let stroke = egui::Stroke::new(1.0, ink.gamma_multiply(0.6 * (1.0 - far)));
                let (x, z) = (cx.saturating_add(i), cz.saturating_add(j));
                self.line([x, y, z], [x, y, z + 1], stroke);
                let (x, z) = (cx.saturating_add(j), cz.saturating_add(i));
                self.line([x, y, z], [x + 1, y, z], stroke);
            }
        }
    }

    /// The edges of the box that holds the cells from `a` to `b`.
    fn block(&self, a: Cell, b: Cell, stroke: egui::Stroke) {
        let low = [a.0.min(b.0), a.1.min(b.1), a.2.min(b.2)];
        let high = [a.0.max(b.0) + 1, a.1.max(b.1) + 1, a.2.max(b.2) + 1];
        let corner = |bits: usize| -> [i32; 3] {
            let side = |axis: usize| if bits & (1 << axis) == 0 { low } else { high };
            let ([x, ..], [_, y, _], [.., z]) = (side(0), side(1), side(2));
            [x, y, z]
        };
        for bits in 0..8 {
            for axis in 0..3 {
                if bits & (1 << axis) == 0 {
                    self.line(corner(bits), corner(bits | (1 << axis)), stroke);
                }
            }
        }
    }
}

/// A square button over the view; true when it is pressed.
pub(super) fn tool_button(
    ui: &mut Ui,
    look: &Look,
    rect: Rect,
    icon: &str,
    hint: &str,
    on: bool,
) -> bool {
    let p = &look.palette;
    let id = ui.make_persistent_id(("grid-tool", icon));
    let response = ui.interact(rect, id, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(hint)));
    let fill = if on {
        color(p.accent_default)
    } else if response.hovered() {
        color(p.control_bg_hover)
    } else {
        color(p.surface_panel)
    };
    let ink = color(if on { p.surface_panel } else { p.text_primary });
    let rounding = egui::CornerRadius::same(layout::CONTROL_RADIUS);
    ui.painter().rect_filled(rect, rounding, fill);
    let at = Rect::from_center_size(rect.center(), egui::vec2(glyph::SIZE, glyph::SIZE));
    glyph::paint(ui, at, icon, ink);
    response.on_hover_text(tr(hint)).clicked()
}

/// A piece in the row under the view: its picture and its name; true when it is pressed.
fn card(ui: &mut Ui, look: &Look, name: &str, picture: Option<&TextureHandle>, on: bool) -> bool {
    let p = &look.palette;
    let size = egui::vec2(PICTURE + 20.0, STRIP - 12.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    let fill = if on || response.hovered() {
        color(p.control_bg_hover)
    } else {
        color(p.surface_panel)
    };
    let rounding = egui::CornerRadius::same(layout::CONTROL_RADIUS);
    ui.painter().rect_filled(rect, rounding, fill);
    if on {
        let stroke = egui::Stroke::new(2.0, color(p.accent_default));
        ui.painter()
            .rect_stroke(rect, rounding, stroke, egui::StrokeKind::Inside);
    }
    let at = Rect::from_min_size(
        rect.min + egui::vec2(10.0, 4.0),
        egui::vec2(PICTURE, PICTURE),
    );
    match picture {
        Some(picture) => egui::Image::new(picture).paint_at(ui, at),
        None => {
            let icon = Rect::from_center_size(at.center(), egui::Vec2::splat(glyph::SIZE));
            glyph::paint(ui, icon, "cube", color(p.text_tertiary));
        }
    }
    let ink = color(if on { p.text_primary } else { p.text_secondary });
    let mut job = egui::text::LayoutJob::simple_singleline(
        name.to_string(),
        egui::FontId::proportional(12.0),
        ink,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 10.0);
    let words = ui.painter().layout_job(job);
    let left = rect.center().x - words.size().x / 2.0;
    let place = egui::pos2(left, rect.bottom() - 5.0 - words.size().y);
    ui.painter().galley(place, words, ink);
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ray_lands_on_the_floor_it_is_aimed_at() {
        let size = Vec3::new(2.0, 2.0, 2.0);
        let ray = |y: f32| Ray {
            origin: Vec3::new(3.0, 10.0, -1.0),
            direction: Vec3::new(0.0, y, 0.0),
        };
        let here = Mat4::IDENTITY;
        assert_eq!(aimed(&ray(-1.0), &here, size, 2), Some((1, 2, -1)));
        // The floor is behind, over the camera, or never met.
        assert_eq!(aimed(&ray(1.0), &here, size, 2), None);
        assert_eq!(aimed(&ray(-1.0), &here, size, 9), None);
        assert_eq!(aimed(&ray(0.0), &here, size, 0), None);
        let moved = Mat4::from_translation(Vec3::new(2.0, 0.0, 0.0));
        assert_eq!(aimed(&ray(-1.0), &moved, size, 0), Some((0, 0, -1)));
        let flat = Mat4::from_scale(Vec3::new(1.0, 0.0, 1.0));
        assert_eq!(aimed(&ray(-1.0), &flat, size, 0), None);
    }
}
