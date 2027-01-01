// SPDX-License-Identifier: MIT
//! Shaping a terrain (`Terrain3D`) in the 3D view: with one selected, the brushes raise, lower,
//! smooth, flatten and roughen the ground or lay a layer over it for as long as the button is held.
//! Under the view are the size and the strength of the brush, the four layers, and what makes a
//! whole landscape at once.

use super::pieces::{tool_button, SIDE, STRIP};
use super::{Action, Studio};
use crate::glyph;
use crate::i18n::tr;
use crate::inspector::{drag, pick_one, FIELD_HEIGHT};
use crate::picker::Browse;
use egui::{pos2, vec2, Rect, Sense, TextureHandle, Ui};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::color;
use orbe_collision::space::world_transform;
use orbe_core::{Handle, Variant};
use orbe_land::{Form, Land, Plant, Stroke, Tool, LAYERS};
use orbe_math::{Color, Mat4, Vec3};
use orbe_render3d::{Camera3d, Ray, View, GROUNDS};
use orbe_scene::Node;
use std::path::Path;

/// Most dabs between one picture and the next.
const DABS: usize = 12;
/// How large and how small a brush may be, in metres.
const SIZES: (f64, f64) = (0.25, 1000.0);
/// Drops of rain for each cell, each time it rains.
const DROPS: f32 = 0.3;
/// The sides of the circle of the brush.
const ROUND: usize = 64;

/// The names of the layers; the last is what steep ground turns into.
const LAYER_NAMES: [&str; LAYERS] = ["Layer 1", "Layer 2", "Layer 3", "Rock"];

/// The landscape that comes from a file.
const PICTURE: &str = "From a picture…";

/// What the brush does to the ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Brush {
    /// Raises it, or digs while Ctrl is held.
    Raise,
    Smooth,
    /// Takes it to the height where the stroke began.
    Flatten,
    Roughen,
    /// Lays the layer chosen, or the first while Ctrl is held.
    Paint,
    /// Opens holes, or closes them while Ctrl is held.
    Open,
}

impl Brush {
    const ALL: [Brush; 6] = [
        Brush::Raise,
        Brush::Smooth,
        Brush::Flatten,
        Brush::Roughen,
        Brush::Paint,
        Brush::Open,
    ];

    fn icon(self) -> &'static str {
        match self {
            Brush::Raise => "mountain",
            Brush::Smooth => "smooth",
            Brush::Flatten => "align-bottom",
            Brush::Roughen => "waveform",
            Brush::Paint => "brush",
            Brush::Open => "hole",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Brush::Raise => "Raise, or dig with Ctrl (B)",
            Brush::Smooth => "Smooth (M)",
            Brush::Flatten => "Flatten (F)",
            Brush::Roughen => "Roughen (N)",
            Brush::Paint => "Paint the layer (P)",
            Brush::Open => "Open holes, or close them with Ctrl (H)",
        }
    }

    fn key(self) -> egui::Key {
        match self {
            Brush::Raise => egui::Key::B,
            Brush::Smooth => egui::Key::M,
            Brush::Flatten => egui::Key::F,
            Brush::Roughen => egui::Key::N,
            Brush::Paint => egui::Key::P,
            Brush::Open => egui::Key::H,
        }
    }
}

/// What the shaping of a terrain asks for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Act {
    /// Take a brush, or none to move the terrain.
    Take(Option<Brush>),
    /// Show the plants instead of the brush.
    Plants,
    /// Take a layer and the brush that lays it.
    Layer(usize),
    /// Make the brush this many times as large.
    Grow(f64),
    /// Work the ground.
    Dab(Vec<Stroke>),
    /// Make a whole landscape in the place of what there is.
    Make,
    /// Let it rain on what there is.
    Rain,
    /// Sow a plant over it, or pick what sows it when something does.
    Sow(Plant),
}

/// A stroke under way, in the terrain's own space.
#[derive(Clone, Copy, Debug)]
struct Held {
    last: Vec3,
    /// How high the ground was where it began.
    level: f32,
}

/// The state of the shaping.
pub(crate) struct Ground {
    pub(crate) brush: Option<Brush>,
    /// The plants are at hand, when no brush is.
    pub(crate) plants: bool,
    /// How far the brush reaches, in metres.
    pub(crate) radius: f64,
    /// From 0 to 100.
    pub(crate) strength: f64,
    pub(crate) layer: usize,
    pub(crate) form: Form,
    pub(crate) tall: f64,
    pub(crate) large: f64,
    pub(crate) seed: u32,
    held: Option<Held>,
    /// What each plant looks like, once it was needed.
    pictures: Option<Vec<TextureHandle>>,
}

impl Default for Ground {
    fn default() -> Ground {
        Ground {
            brush: Some(Brush::Raise),
            plants: false,
            radius: 8.0,
            strength: 50.0,
            layer: 1,
            form: Form::Hills,
            tall: 12.0,
            large: 1.0,
            seed: 1,
            held: None,
            pictures: None,
        }
    }
}

impl Ground {
    /// Forgets the stroke under way.
    pub(super) fn drop_stroke(&mut self) {
        self.held = None;
    }

    /// The dabs that take a stroke from `from` to `to` in `seconds`.
    fn dabs(&self, brush: Brush, from: Held, to: Vec3, seconds: f32, other: bool) -> Vec<Stroke> {
        let radius = self.radius as f32;
        let might = (self.strength / 100.0) as f32;
        let apart = Vec3::new(to.x - from.last.x, 0.0, to.z - from.last.z).length();
        let many = (apart / (radius * 0.25)).ceil().clamp(1.0, DABS as f32);
        // Going fast spreads what the time gives over the way, but for paint, which has to cover.
        let share = might * seconds / many;
        let reach = |rate: f32| (share * rate).min(1.0);
        let tool = match brush {
            Brush::Raise if other => Tool::Raise(-share * radius),
            Brush::Raise => Tool::Raise(share * radius),
            Brush::Smooth => Tool::Smooth(reach(14.0)),
            Brush::Flatten => Tool::Flatten {
                to: from.level,
                by: reach(10.0),
            },
            Brush::Roughen => Tool::Roughen(share * radius * 0.35),
            Brush::Paint => Tool::Paint {
                layer: if other { 0 } else { self.layer },
                by: (might * (seconds * 12.0).max(0.25)).min(1.0),
            },
            Brush::Open if other => Tool::Close,
            Brush::Open => Tool::Open,
        };
        (1..=many as usize)
            .map(|i| Stroke {
                at: from.last + (to - from.last) * (i as f32 / many),
                radius,
                tool,
            })
            .collect()
    }
}

fn form_name(form: Form) -> &'static str {
    match form {
        Form::Hills => "Hills",
        Form::Mountains => "Mountains",
        Form::Island => "Island",
        Form::Dunes => "Dunes",
    }
}

/// How high each landscape usually goes, for each metre of its side.
fn usual_height(form: Form) -> f64 {
    match form {
        Form::Hills => 0.1,
        Form::Mountains => 0.3,
        Form::Island => 0.15,
        Form::Dunes => 0.06,
    }
}

/// Where `ray` meets the ground of a terrain at `world`, in the terrain's own space.
fn aimed(ray: &Ray, world: &Mat4, land: &Land, side: f32) -> Option<Vec3> {
    let back = world.inverse()?;
    let from = back.transform_point(ray.origin);
    land.hit(from, back.transform_vector(ray.direction), side)
}

impl Studio {
    /// The terrain that is selected in the scene being edited.
    pub(crate) fn terrain_here(&self) -> Option<Handle<Node>> {
        if self.play.is_some() {
            return None;
        }
        let node = self.editor.selection()?;
        let tree = self.editor.tree();
        let kind = tree.node(node)?.kind();
        // With what grows on it picked, the ground is still at hand.
        let over = orbe_land::sown_on(tree, node);
        over.or_else(|| (kind == orbe_land::KIND).then_some(node))
    }

    /// The terrain a drag would work, and with what.
    pub(crate) fn shaping(&self) -> Option<(Handle<Node>, Brush)> {
        self.terrain_here().zip(self.ground.brush)
    }

    /// Whether a drag over the 3D view works a grid or a terrain instead of turning the camera.
    pub(crate) fn works_in_space(&self) -> bool {
        self.painting_grid().is_some() || self.shaping().is_some()
    }

    /// Gives the terrain the heights of the picture at `path`, as high as «Height» says.
    pub(crate) fn read_heights(&mut self, path: &Path) {
        let Some(h) = self.terrain_here() else { return };
        // The largest that is read has 16 bits for each dot and as many dots as a picture may.
        let known = std::fs::metadata(path).is_ok_and(|m| m.len() <= 512 * 1024 * 1024);
        let file = known.then(|| std::fs::read(path).ok()).flatten();
        let picture = file.and_then(|bytes| orbe_image::decode_heights(&bytes).ok());
        let mut land = Land::clone(&orbe_land::of(self.editor.tree(), h));
        let tall = self.ground.tall as f32;
        let laid = picture.is_some_and(|p| land.lay(&p.values, p.width as usize, p.step, tall));
        if !laid {
            self.status = Some((tr("Orbe cannot read that picture"), true));
            return;
        }
        let kept = orbe_land::kept(land);
        self.status = match self.editor.set_property(h, orbe_land::LAND, kept) {
            Ok(()) => None,
            Err(e) => Some((e.to_string(), true)),
        };
    }

    /// Carries out what the shaping of a terrain asks for.
    pub(crate) fn shape_ground(&mut self, act: Act) -> Result<(), orbe_editor::EditError> {
        let Some(h) = self.terrain_here() else {
            return Ok(());
        };
        let tree = self.editor.tree();
        let side = orbe_land::side(tree, h);
        match act {
            Act::Take(brush) => {
                self.ground.brush = brush;
                self.ground.plants = false;
                self.ground.held = None;
                Ok(())
            }
            Act::Plants => {
                self.ground.brush = None;
                self.ground.plants = true;
                self.ground.held = None;
                Ok(())
            }
            Act::Layer(layer) => {
                self.ground.layer = layer.min(LAYERS - 1);
                self.ground.brush = Some(Brush::Paint);
                Ok(())
            }
            Act::Grow(by) => {
                let grown = self.ground.radius * by;
                if grown.is_finite() {
                    self.ground.radius = grown.clamp(SIZES.0, SIZES.1);
                }
                Ok(())
            }
            Act::Dab(strokes) => {
                let mut land = Land::clone(&orbe_land::of(tree, h));
                let mut changed = false;
                for stroke in &strokes {
                    changed |= land.brush(stroke, side);
                }
                if !changed {
                    return Ok(());
                }
                let kept = orbe_land::kept(land);
                self.editor.set_property(h, orbe_land::LAND, kept)
            }
            Act::Make => {
                let g = &self.ground;
                let cells = orbe_land::detail(tree, h);
                let (tall, large) = (g.tall as f32, g.large as f32);
                let land = Land::made(g.form, cells, side, tall, large, g.seed);
                // Sand lies on the far side of a dune, steep as it is, and is not rock.
                let rock = (g.form == Form::Dunes).then_some(Variant::Float(75.0));
                self.editor.batch(|e| {
                    e.set_property(h, orbe_land::LAND, orbe_land::kept(land))?;
                    match rock {
                        Some(rock) => e.set_property(h, "rock_angle", rock),
                        None => Ok(()),
                    }
                })
            }
            Act::Rain => {
                let mut land = Land::clone(&orbe_land::of(tree, h));
                let drops = (land.cells() * land.cells()) as f32 * DROPS;
                // Another rain each time, so its gullies are not always the same.
                let seed = self.editor.revision() as u32;
                land.wear(side, drops as usize, seed);
                let kept = orbe_land::kept(land);
                self.editor.set_property(h, orbe_land::LAND, kept)
            }
            Act::Sow(plant) => {
                if let Some(there) = crate::plants::sower(tree, h, plant) {
                    self.editor.select(Some(there));
                    return Ok(());
                }
                let set = crate::plants::branch(plant)?;
                self.editor.add_branches(h, &set)
            }
        }
    }

    /// B, M, F, N, P and H take the brushes, `[` and `]` change their size, and W, E, R and V go back
    /// to moving the terrain, while the pointer is over the view.
    pub(super) fn ground_keys(&self, ui: &Ui, view: &egui::Response, actions: &mut Vec<Action>) {
        if self.terrain_here().is_none() || !view.hovered() || ui.ctx().egui_wants_keyboard_input()
        {
            return;
        }
        use egui::Key;
        let pressed = |k: Key| ui.input(|i| i.key_pressed(k) && !i.modifiers.any());
        let shaping = self.ground.brush.is_some();
        for brush in Brush::ALL {
            // F looks at the terrain while it is not being shaped.
            if (shaping || brush != Brush::Flatten) && pressed(brush.key()) {
                actions.push(Action::Ground(Act::Take(Some(brush))));
            }
        }
        if !shaping {
            return;
        }
        use crate::gizmo3d::Tool as Move;
        for (key, tool) in [
            (Key::V, Move::Move),
            (Key::W, Move::Move),
            (Key::E, Move::Rotate),
            (Key::R, Move::Scale),
        ] {
            if pressed(key) {
                actions.push(Action::Tool3(tool));
            }
        }
        for (key, by) in [(Key::OpenBracket, 0.8), (Key::CloseBracket, 1.25)] {
            if pressed(key) {
                actions.push(Action::Ground(Act::Grow(by)));
            }
        }
    }

    /// The pointer over the 3D view while a terrain is shaped, and the circle of the brush.
    pub(super) fn ground_view(
        &mut self,
        ui: &Ui,
        look: &Look,
        view: &egui::Response,
        camera: &Camera3d,
        actions: &mut Vec<Action>,
    ) {
        let Some((h, brush)) = self.shaping() else {
            self.ground.held = None;
            return;
        };
        let tree = self.editor.tree();
        let (world, side) = (world_transform(tree, h), orbe_land::side(tree, h));
        let land = orbe_land::of(tree, h);
        let rect = view.rect;
        let aspect = rect.width() / rect.height().max(1.0);
        let under = |pos: egui::Pos2| {
            let at = (pos - rect.min) / rect.size().max(vec2(1.0, 1.0));
            aimed(&camera.ray(at.x, at.y, aspect)?, &world, &land, side)
        };
        let (pressed, other, seconds) = ui.input(|i| {
            let held = i.pointer.button_down(egui::PointerButton::Primary);
            (held, i.modifiers.command, i.stable_dt.clamp(0.0, 0.25))
        });
        if pressed && view.is_pointer_button_down_on() {
            if let Some(at) = view.interact_pointer_pos().and_then(under) {
                let from = self.ground.held.unwrap_or(Held {
                    last: at,
                    level: at.y,
                });
                let dabs = self.ground.dabs(brush, from, at, seconds, other);
                actions.push(Action::Ground(Act::Dab(dabs)));
                self.ground.held = Some(Held { last: at, ..from });
            }
            // It goes on for as long as the button is down, moved or not.
            ui.ctx().request_repaint();
        } else if self.ground.held.take().is_some() {
            actions.push(Action::EndDrag);
        }

        let Some(lens) = camera.view(aspect) else {
            return;
        };
        let Some(at) = view.hover_pos().and_then(under) else {
            return;
        };
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        let p = &look.palette;
        let digs = match brush {
            Brush::Raise => other,
            Brush::Open => !other,
            _ => false,
        };
        let tint = color(if digs {
            p.status_danger_fg
        } else {
            p.accent_default
        });
        let on = Circle {
            painter: &ui.painter_at(rect),
            rect,
            lens: &lens,
            world,
            land: &land,
            side,
        };
        let radius = self.ground.radius as f32;
        on.draw(at, radius, egui::Stroke::new(2.0, tint));
        if brush != Brush::Open {
            // Where it still does half of what it does in the middle.
            let soft = egui::Stroke::new(1.0, tint.gamma_multiply(0.5));
            on.draw(at, radius * 0.5, soft);
        }
    }

    /// The buttons of the brushes, after those that move the terrain.
    pub(super) fn ground_buttons(
        &self,
        ui: &mut Ui,
        look: &Look,
        view: Rect,
        actions: &mut Vec<Action>,
    ) {
        let Some(h) = self.terrain_here() else {
            return;
        };
        let mut x = view.min.x + 10.0 + 3.0 * (SIDE + 4.0) + 10.0;
        for brush in Brush::ALL {
            let rect = Rect::from_min_size(pos2(x, view.min.y + 10.0), vec2(SIDE, SIDE));
            x += SIDE + 4.0;
            let on = self.ground.brush == Some(brush);
            if tool_button(ui, look, rect, brush.icon(), brush.hint(), on) {
                actions.push(Action::Ground(Act::Take(Some(brush))));
            }
        }
        let rect = Rect::from_min_size(pos2(x + 6.0, view.min.y + 10.0), vec2(SIDE, SIDE));
        if tool_button(ui, look, rect, "sparkle", "Plants", self.plants_at_hand(h)) {
            actions.push(Action::Ground(Act::Plants));
        }
    }

    /// Whether the row under the view is that of the plants.
    pub(super) fn plants_at_hand(&self, ground: Handle<Node>) -> bool {
        let over = self.editor.selection() != Some(ground);
        self.ground.brush.is_none() && (self.ground.plants || over)
    }

    /// The row under the view: the plants, or the brush, the layers and what makes landscapes.
    pub(super) fn ground_strip(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let Some(h) = self.terrain_here() else {
            return;
        };
        let layers = self.ground_layers(ui, h);
        let tree = self.editor.tree();
        let side = f64::from(orbe_land::side(tree, h));
        let sown = Plant::ALL.map(|p| crate::plants::sower(tree, h, p).map(|_| p));
        let sown: Vec<Plant> = sown.into_iter().flatten().collect();
        let made = || crate::plants::pictures(ui.ctx());
        let pictures = self.ground.pictures.get_or_insert_with(made).clone();
        let plants = self.plants_at_hand(h);
        let g = &mut self.ground;
        let high = STRIP - 12.0;
        egui::ScrollArea::horizontal()
            .id_salt("ground")
            .max_height(STRIP)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if plants {
                        for (i, plant) in Plant::ALL.into_iter().enumerate() {
                            let name = crate::plants::name(plant);
                            let card = (name, Color::new(0.0, 0.0, 0.0, 0.0), pictures.get(i));
                            if card_button(ui, look, card, sown.contains(&plant)) {
                                actions.push(Action::Ground(Act::Sow(plant)));
                            }
                        }
                        return;
                    }
                    let block = panel(ui, look, 160.0, high);
                    let row = |i: usize| field(block, i, 0.0, 1.0);
                    let size = (&mut g.radius, 0.1, SIZES, " m");
                    number(ui, look, row(0), "Size", size);
                    let might = (&mut g.strength, 0.5, (1.0, 100.0), " %");
                    number(ui, look, row(1), "Strength", might);

                    for (i, (tint, picture)) in layers.iter().enumerate() {
                        let on = g.brush == Some(Brush::Paint) && g.layer == i;
                        let name = LAYER_NAMES.get(i).copied().unwrap_or_default();
                        if card_button(ui, look, (name, *tint, picture.as_ref()), on) {
                            actions.push(Action::Ground(Act::Layer(i)));
                        }
                    }

                    let block = panel(ui, look, 288.0, high);
                    let forms = Form::ALL.map(form_name).into_iter().chain([PICTURE]);
                    let rows: Vec<_> = forms.map(|n| (n.to_string(), tr(n))).collect();
                    let id = ui.make_persistent_id("ground-form");
                    let place = field(block, 0, 0.0, 0.5);
                    if let Some(chosen) = pick_one(ui, look, &rows, form_name(g.form), place, id) {
                        match Form::ALL.into_iter().find(|f| form_name(*f) == chosen) {
                            Some(form) => {
                                g.form = form;
                                g.tall = (side * usual_height(form)).round().max(1.0);
                            }
                            None => actions.push(Action::Browse(Browse::Heights)),
                        }
                    }
                    let place = field(block, 0, 0.5, 1.0);
                    let dice = Rect::from_min_size(
                        pos2(place.right() - FIELD_HEIGHT, place.top()),
                        vec2(FIELD_HEIGHT, FIELD_HEIGHT),
                    );
                    let place = place.with_max_x(dice.left() - 4.0);
                    let mut seed = f64::from(g.seed);
                    let set = (&mut seed, 1.0, (0.0, 999_999.0), "");
                    number(ui, look, place, "Seed", set);
                    g.seed = seed as u32;
                    if tool_button(ui, look, dice, "shuffle", "Another seed", false) {
                        // Steps through them all before one comes back.
                        g.seed = (g.seed.wrapping_mul(7_621) + 1) % 999_999;
                        actions.push(Action::Ground(Act::Make));
                    }
                    let tall = (&mut g.tall, 0.25, (0.0, 2000.0), " m");
                    number(ui, look, field(block, 1, 0.0, 0.5), "Height", tall);
                    let large = (&mut g.large, 0.01, (0.1, 10.0), "");
                    number(ui, look, field(block, 1, 0.5, 1.0), "Scale", large);

                    ui.vertical(|ui| {
                        ui.add_space(6.0);
                        ui.spacing_mut().item_spacing.y = 8.0;
                        let make = tr("Create landscape");
                        if glyph::button(ui, look, "sparkle", &make, "", true, true).clicked() {
                            actions.push(Action::Ground(Act::Make));
                        }
                        let rain = tr("Let it rain");
                        let hint = tr("The water opens gullies and fills the valleys");
                        if glyph::button(ui, look, "droplet", &rain, &hint, true, false).clicked() {
                            actions.push(Action::Ground(Act::Rain));
                        }
                    });
                });
            });
    }

    /// The colour and the picture of each layer of the terrain `h`.
    fn ground_layers(&mut self, ui: &Ui, h: Handle<Node>) -> Vec<(Color, Option<TextureHandle>)> {
        let tree = self.editor.tree();
        let (root, folder) = (self.assets.root(), self.assets.folder());
        let mut out = Vec::with_capacity(LAYERS);
        for (i, (usual, _)) in GROUNDS.iter().enumerate() {
            let tint = match tree.property(h, &format!("ground{}_color", i + 1)) {
                Some(Variant::Color(c)) => *c,
                _ => *usual,
            };
            let file = match tree.property(h, &format!("ground{}_texture", i + 1)) {
                Some(Variant::Str(s)) if !s.is_empty() => {
                    root.and_then(|root| crate::assets::locate(root, folder?, s).ok())
                }
                _ => None,
            };
            let picture = file.and_then(|file| self.files.thumbnail(ui.ctx(), &file));
            out.push((tint, picture));
        }
        out
    }
}

/// A group of fields in the row under the view.
fn panel(ui: &mut Ui, look: &Look, wide: f32, high: f32) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(wide, high), Sense::hover());
    let rounding = egui::CornerRadius::same(layout::CONTROL_RADIUS);
    ui.painter()
        .rect_filled(rect, rounding, color(look.palette.surface_panel));
    rect
}

/// The place of a field in a group: its row, and from where to where it goes across.
fn field(block: Rect, row: usize, from: f32, to: f32) -> Rect {
    let inside = block.shrink2(vec2(8.0, 0.0));
    let gap = (block.height() - 2.0 * FIELD_HEIGHT) / 3.0;
    let top = block.top() + gap + row as f32 * (FIELD_HEIGHT + gap);
    let at = |part: f32| inside.left() + inside.width() * part;
    let after = if from > 0.0 { 6.0 } else { 0.0 };
    Rect::from_min_max(
        pos2(at(from) + after, top),
        pos2(at(to), top + FIELD_HEIGHT),
    )
}

/// A number with its name before it.
fn number(
    ui: &mut Ui,
    look: &Look,
    rect: Rect,
    name: &str,
    (value, speed, range, unit): (&mut f64, f64, (f64, f64), &str),
) {
    let p = &look.palette;
    let font = egui::FontId::new(12.5, look.medium.clone());
    let words = ui
        .painter()
        .layout_no_wrap(tr(name), font, color(p.text_secondary));
    let wide = words.size().x.max(44.0) + 8.0;
    let at = pos2(rect.left(), rect.center().y - words.size().y * 0.5);
    ui.painter().galley(at, words, color(p.text_secondary));
    let place = rect.with_min_x((rect.left() + wide).min(rect.right() - 40.0));
    let whole = speed >= 1.0;
    drag(
        ui, look, value, speed, range, place, None, true, unit, whole,
    );
}

/// A layer or a plant in the row under the view, by its name, its colour and its picture; true
/// when it is pressed. A picture without a colour is shown as it is.
fn card_button(
    ui: &mut Ui,
    look: &Look,
    (name, tint, picture): (&str, Color, Option<&TextureHandle>),
    on: bool,
) -> bool {
    let p = &look.palette;
    let (rect, response) = ui.allocate_exact_size(vec2(56.0, STRIP - 12.0), Sense::click());
    let name = tr(name);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &name));
    let rounding = egui::CornerRadius::same(layout::CONTROL_RADIUS);
    let fill = if on || response.hovered() {
        p.control_bg_hover
    } else {
        p.surface_panel
    };
    ui.painter().rect_filled(rect, rounding, color(fill));
    let at = Rect::from_min_size(rect.min + vec2(6.0, 6.0), vec2(44.0, 44.0));
    let [r, g, b, _] = crate::colors::on_screen(tint);
    let byte = |v: f32| (v * 255.0).round() as u8;
    let shade = match tint.a > 0.0 {
        true => egui::Color32::from_rgb(byte(r), byte(g), byte(b)),
        false => egui::Color32::WHITE,
    };
    match picture {
        Some(picture) => egui::Image::new(picture)
            .tint(shade)
            .corner_radius(6.0)
            .paint_at(ui, at),
        None => {
            ui.painter().rect_filled(at, 6.0, shade);
        }
    }
    if on {
        let stroke = egui::Stroke::new(2.0, color(p.accent_default));
        let inside = egui::StrokeKind::Inside;
        ui.painter().rect_stroke(rect, rounding, stroke, inside);
    }
    let ink = color(if on { p.text_primary } else { p.text_secondary });
    let font = egui::FontId::proportional(12.0);
    let words = ui.painter().layout_no_wrap(name, font, ink);
    let left = rect.center().x - words.size().x * 0.5;
    let place = pos2(left, rect.bottom() - 6.0 - words.size().y);
    ui.painter().galley(place, words, ink);
    response.clicked()
}

/// Draws the circle of the brush on the ground.
struct Circle<'a> {
    painter: &'a egui::Painter,
    rect: Rect,
    lens: &'a View,
    world: Mat4,
    land: &'a Land,
    side: f32,
}

impl Circle<'_> {
    /// A circle around `at` that lies on the ground, without what is outside.
    fn draw(&self, at: Vec3, radius: f32, stroke: egui::Stroke) {
        let point = |i: usize| {
            let turn = i as f32 / ROUND as f32 * std::f32::consts::TAU;
            let p = at + Vec3::new(turn.cos(), 0.0, turn.sin()) * radius;
            let y = self.land.height(p, self.side)?;
            Some(self.world.transform_point(Vec3::new(p.x, y, p.z)))
        };
        for i in 0..ROUND {
            let (Some(a), Some(b)) = (point(i), point(i + 1)) else {
                continue;
            };
            if let Some(ends) = self.lens.segment(a, b) {
                let ends = ends.map(|(u, v)| self.rect.min + self.rect.size() * vec2(u, v));
                self.painter.line_segment(ends, stroke);
            }
        }
    }
}
