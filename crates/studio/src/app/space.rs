// SPDX-License-Identifier: MIT
//! What the pointer does in the 3D view while a scene is being edited: turn, slide and zoom the
//! camera, pick a mesh, and drag the handles that move, turn or scale the selection.

use super::{compass, placing, snap};
use super::{Action, Studio};
use crate::bends::Change;
use crate::gizmo3d::{self, Axis, Tool};
use crate::glyph;
use crate::grips3d::{self, Grip};
use crate::guides3d::{self, from_segment, Guide, Looks, SIGN};
use crate::together;
use crate::view3d::{self, Orbit};
use egui::{Ui, Vec2};
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;
use orbe_core::Variant;
use orbe_math::Vec3;
use orbe_render3d::{Ray, View};
use orbe_scene::SceneTree;

/// How close, in points, a press must be to an arrow's tip or shaft to take it.
const GRAB: f32 = 10.0;
/// Within this many points of the node's place the arrows are not grabbed, so the node itself
/// can still be clicked or dragged past with the camera.
const HUB: f32 = 14.0;

/// Paints one guide: quietly, or in the accent when its node is `chosen`.
fn paint_guide(
    ui: &Ui,
    look: &Look,
    guide: &Guide,
    chosen: bool,
    view: &View,
    to_screen: &dyn Fn((f32, f32)) -> egui::Pos2,
) {
    let p = &look.palette;
    let (ink, line) = if chosen {
        let ink = color(p.accent_default);
        (ink, egui::Stroke::new(2.0, ink))
    } else {
        let ink = color(p.text_secondary);
        (ink, egui::Stroke::new(1.0, ink.gamma_multiply(0.6)))
    };
    let painter = ui.painter();
    match &guide.look {
        Looks::Lines { lines, active } => {
            for (a, b) in lines {
                let Some(ends) = view.segment(*a, *b) else {
                    continue;
                };
                let ends = ends.map(to_screen);
                if *active {
                    painter.line_segment(ends, line);
                } else {
                    // What does not count is only hinted at.
                    painter.extend(egui::Shape::dashed_line(&ends, line, 4.0, 4.0));
                }
            }
        }
        Looks::Sign { at, kind, reach } => {
            if chosen {
                for [a, b] in reach.iter().filter_map(|(a, b)| view.segment(*a, *b)) {
                    painter.line_segment([to_screen(a), to_screen(b)], line);
                }
            }
            let Some(at) = view.point(*at) else { return };
            let chip = egui::Rect::from_center_size(to_screen(at), egui::Vec2::splat(SIGN * 2.0));
            painter.rect(
                chip,
                egui::CornerRadius::same(8),
                color(p.surface_window),
                line,
                egui::StrokeKind::Inside,
            );
            glyph::paint(ui, chip.shrink(5.0), glyph::node_icon(kind).0, ink);
        }
    }
}

/// Paints what a running game draws nothing for, over its picture in `rect`.
pub(super) fn paint_bare(
    ui: &mut Ui,
    look: &Look,
    rect: egui::Rect,
    tree: &SceneTree,
    orbit: &Orbit,
) {
    let bare = guides3d::bare(tree);
    if bare.is_empty() {
        return;
    }
    let camera = view3d::prepare(tree, orbit, false).camera;
    let aspect = rect.width() / rect.height().max(1.0);
    let Some(view) = camera.and_then(|c| c.view(aspect)) else {
        return;
    };
    let to_screen = |(u, v): (f32, f32)| rect.min + rect.size() * egui::vec2(u, v);
    let whole = ui.clip_rect();
    ui.set_clip_rect(whole.intersect(rect));
    for guide in &bare {
        paint_guide(ui, look, guide, false, &view, &to_screen);
    }
    ui.set_clip_rect(whole);
}

impl Studio {
    /// Reads the pointer over the 3D picture `response`, which is `size` large.
    pub(super) fn space_input(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        response: &egui::Response,
        size: Vec2,
        actions: &mut Vec<Action>,
    ) {
        let p = &look.palette;
        let (shift, command, wheel) = ui.input(|i| {
            let held = i.modifiers;
            (held.shift, held.command, i.smooth_scroll_delta.y)
        });
        let camera = self.orbit.camera();
        let aspect = size.x / size.y.max(1.0);
        let at = |pos: egui::Pos2| {
            let rel = pos - response.rect.min;
            (rel.x / size.x.max(1.0), rel.y / size.y.max(1.0))
        };
        let to_screen = |(u, v): (f32, f32)| response.rect.min + egui::vec2(u * size.x, v * size.y);
        let ray_at = |pos: egui::Pos2| -> Option<Ray> {
            let (u, v) = at(pos);
            camera.ray(u, v, aspect)
        };
        // The arrows of the selection, as screen points: its place and the three tips.
        let painting = self.works_in_space();
        // What grows on a terrain has no place of its own.
        let sowing = self.terrain_here().is_some_and(|h| self.plants_at_hand(h));
        let arrows = (!painting && !sowing)
            .then(|| together::held(&self.editor))
            .and_then(|held| {
                let copy = self.preview.tree();
                let tree = copy.as_deref().unwrap_or(self.editor.tree());
                let (origin, tips) = match held.as_slice() {
                    [one] => gizmo3d::arrows(tree, *one, &camera)?,
                    all => gizmo3d::arrows_at(together::middle(tree, all)?, &camera)?,
                };
                let screen = |w| camera.project(w, aspect).map(to_screen);
                Some((
                    screen(origin)?,
                    [screen(tips[0])?, screen(tips[1])?, screen(tips[2])?],
                ))
            });
        let held = together::held(&self.editor);
        // What of the shape of the one node picked can be held.
        let held_by: Vec<(grips3d::Place, egui::Pos2)> = match held[..] {
            [one] if !painting => {
                let copy = self.preview.tree();
                let tree = copy.as_deref().unwrap_or(self.editor.tree());
                let on_view = |place: grips3d::Place| {
                    let at = grips3d::in_scene(tree, one, &place)?;
                    Some((place, to_screen(camera.project(at, aspect)?)))
                };
                grips3d::grips(tree, one)
                    .into_iter()
                    .filter_map(on_view)
                    .collect()
            }
            _ => Vec::new(),
        };
        let grip_at = |pos: egui::Pos2| {
            let near = held_by.iter().map(|(p, at)| (*p, (*at - pos).length()));
            near.filter(|(_, d)| *d <= GRAB)
                .min_by(|a, b| {
                    let adds = |p: &grips3d::Place| matches!(p.grip, Grip::Insert(_));
                    adds(&a.0).cmp(&adds(&b.0)).then(a.1.total_cmp(&b.1))
                })
                .map(|(place, _)| place)
        };
        let grabbed = |pos: egui::Pos2| -> Option<Axis> {
            let (origin, tips) = arrows?;
            if (pos - origin).length() < HUB {
                return None;
            }
            Axis::ALL
                .into_iter()
                .zip(tips)
                .map(|(axis, tip)| (axis, from_segment(pos, origin, tip)))
                .filter(|(_, d)| *d <= GRAB)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(axis, _)| axis)
        };
        let holds = |pos| grip_at(pos).is_some() || grabbed(pos).is_some();
        if response.hover_pos().is_some_and(holds) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        let key = |k: egui::Key| ui.input(|i| i.key_pressed(k) && !i.modifiers.any());
        self.grid_keys(ui, response, actions);
        self.ground_keys(ui, response, actions);
        if response.hovered() && !painting && !ui.ctx().egui_wants_keyboard_input() {
            for (k, mode) in [
                (egui::Key::W, Tool::Move),
                (egui::Key::E, Tool::Rotate),
                (egui::Key::R, Tool::Scale),
            ] {
                if key(k) && self.tool3 != mode {
                    actions.push(Action::Tool3(mode));
                }
            }
            if key(egui::Key::F) {
                self.look_at_picked();
            }
            compass::keys(ui, &mut self.orbit);
        }
        let mut on_arrow = self.gizmo3.is_some();
        if response.drag_started() {
            let press = ui.input(|i| i.pointer.press_origin());
            let grip = press.and_then(|pos| Some((grip_at(pos)?, ray_at(pos)?)));
            if let (Some((place, ray)), Some(node)) = (grip, held.first().copied()) {
                let place = if ui.input(|i| i.modifiers.alt) {
                    place.apart(self.editor.tree(), node)
                } else {
                    place
                };
                actions.push(Action::Grip3Begin(node, place, ray));
                on_arrow = true;
            } else if let Some((axis, pos)) = press.and_then(|pos| Some((grabbed(pos)?, pos))) {
                if let Some(ray) = ray_at(pos) {
                    actions.push(Action::ArrowBegin(axis, ray));
                    on_arrow = true;
                }
            } else if command && !painting && response.dragged_by(egui::PointerButton::Primary) {
                self.boxing = press;
            }
        } else if response.clicked() && response.interact_pointer_pos().is_some_and(holds) {
            on_arrow = true;
        }
        if response.secondary_clicked() {
            let at = response.interact_pointer_pos().and_then(grip_at);
            match at.map(|p| p.grip) {
                Some(Grip::Point(i)) => actions.push(Action::RemovePoint(i)),
                Some(Grip::Handle(pole)) => actions.push(Action::Bend(Change::Clear(pole))),
                _ => {}
            }
        }
        if response.double_clicked() {
            let at = response.interact_pointer_pos().and_then(grip_at);
            if let Some(Grip::Point(i)) = at.map(|p| p.grip) {
                actions.push(Action::Bend(Change::Turn(i)));
            }
        }
        let boxed = self
            .boxing
            .zip(response.interact_pointer_pos())
            .map(|(from, to)| egui::Rect::from_two_pos(from, to));
        if response.dragged() && self.boxing.is_none() {
            if on_arrow {
                if let Some(ray) = response.interact_pointer_pos().and_then(ray_at) {
                    actions.push(Action::ArrowTo(ray));
                }
            } else if !(painting && response.dragged_by(egui::PointerButton::Primary)) {
                let d = response.drag_delta();
                // While a grid is painted the secondary button turns the camera.
                let slide = shift
                    || response.dragged_by(egui::PointerButton::Middle)
                    || !painting && response.dragged_by(egui::PointerButton::Secondary);
                if slide {
                    self.orbit.pan(d.x, d.y);
                } else {
                    self.orbit.orbit(d.x, d.y);
                }
            }
        }
        if response.drag_stopped() {
            actions.push(Action::EndDrag);
        }
        if response.hovered() && wheel != 0.0 {
            self.orbit.zoom(wheel / 40.0);
        }
        if let Some((_, objects, _)) = &mut self.space_scene {
            view3d::face_camera(objects, &camera);
        }
        if let Some((file, true)) = self.file_over_view(ui, look, response, true) {
            let ray = ui.input(|i| i.pointer.interact_pos()).and_then(ray_at);
            if let Some(ray) = ray {
                let scene = self.space_scene.as_ref().map(|(_, scene, _)| scene);
                let mut spot = placing::under(scene, &ray, self.orbit.distance());
                if let (true, placing::Spot::Space(at) | placing::Spot::Floor(at)) =
                    (command, &mut spot)
                {
                    if let Variant::Vec3(near) = snap::rounded("position", Variant::Vec3(*at)) {
                        *at = Vec3 { y: at.y, ..near };
                    }
                }
                if super::files::Kind::of(&file, false) == super::files::Kind::Paint {
                    let node = scene.and_then(|scene| {
                        view3d::node_under(self.editor.tree(), scene, &camera, &ray)
                    });
                    actions.extend(node.map(|node| Action::DropFile(file, node)));
                } else {
                    actions.push(Action::PlaceFile(file, spot));
                }
            }
        }
        let Some((_, objects, guides)) = &self.space_scene else {
            return;
        };
        if let (true, false, Some(pos)) = (
            response.clicked() && !painting,
            on_arrow,
            response.interact_pointer_pos(),
        ) {
            let adds = command;
            // A sign is in front of everything, a mesh hides the lines behind it.
            let (u, v) = at(pos);
            let near = (pos - response.rect.min).to_pos2();
            let guide = |lines| guides3d::taken(guides, &camera, size, near, lines);
            let shape = |g: &guides3d::Guide| {
                // The first click takes the body, the next one the shape it hit.
                let chosen = self.editor.selection();
                if !adds && (response.double_clicked() || chosen == Some(g.owner)) {
                    g.node
                } else {
                    g.owner
                }
            };
            let node = guide(false)
                .map(|g| g.node)
                .or_else(|| view3d::node_at(self.editor.tree(), objects, &camera, u, v, aspect))
                .or_else(|| guide(true).map(shape));
            match node {
                Some(node) if adds => actions.push(Action::Toggle(node)),
                None if adds => {}
                node => actions.push(node.map_or(Action::Deselect, Action::Select)),
            }
        }
        let painter = ui
            .painter()
            .with_clip_rect(ui.clip_rect().intersect(response.rect));
        let step = view3d::grid_step(self.orbit.distance());
        let ground = match painting {
            // The floor being painted has lines of its own.
            true => Vec::new(),
            false => view3d::ground_grid(
                objects,
                &camera,
                aspect,
                self.orbit.target(),
                step,
                self.orbit.side(),
            ),
        };
        let tints = [p.status_danger_fg, p.status_info_fg, p.status_success_fg];
        for line in ground {
            let (base, weight) = match line.axis {
                Some(view3d::GridAxis::X) => (color(tints[0]), 0.55),
                Some(view3d::GridAxis::Z) => (color(tints[1]), 0.55),
                Some(view3d::GridAxis::Y) => (color(tints[2]), 0.55),
                None => (color(p.text_tertiary), 0.30),
            };
            painter.line_segment(
                [to_screen(line.from), to_screen(line.to)],
                egui::Stroke::new(1.0, base.gamma_multiply(weight * line.strength)),
            );
        }
        if let Some(view) = camera.view(aspect) {
            let whole = ui.clip_rect();
            ui.set_clip_rect(whole.intersect(response.rect));
            for guide in guides {
                let picked = |h| self.editor.is_selected(h);
                let chosen = picked(guide.node) || picked(guide.owner);
                paint_guide(ui, look, guide, chosen, &view, &to_screen);
            }
            ui.set_clip_rect(whole);
        }
        if !painting {
            let mut picked = self.editor.also_picked();
            picked.extend(self.editor.selection());
            let stroke = egui::Stroke::new(2.0, color(p.accent_default));
            for node in picked {
                for [a, b] in view3d::outline(objects, &camera, node, aspect) {
                    painter.line_segment([to_screen(a), to_screen(b)], stroke);
                }
            }
        }
        if let Some(area) = boxed {
            super::boxing::paint(&painter, area, look);
            if response.drag_stopped() {
                let part = egui::Rect::from_min_max(at(area.min).into(), at(area.max).into());
                let mut found = view3d::inside(objects, &camera, part, aspect);
                found.extend(guides3d::inside(guides, &camera, part, aspect));
                // What a held scene brings is not this scene's to pick.
                let tree = self.editor.tree();
                found.retain(|h| *h != tree.root() && tree.node(*h).is_some());
                actions.push(Action::SelectMany(found));
            }
        }
        if !response.dragged() {
            self.boxing = None;
        }
        if let Some((origin, tips)) = arrows {
            let rim = egui::Stroke::new(2.0, color(p.surface_window));
            let tints = [p.status_danger_fg, p.status_success_fg, p.status_info_fg];
            for (tip, tint) in tips.into_iter().zip(tints) {
                // One that points at whoever looks is only a dot over the middle.
                if (tip - origin).length() < HUB {
                    continue;
                }
                let tint = color(tint);
                painter.line_segment([origin, tip], egui::Stroke::new(2.5, tint));
                match self.tool3 {
                    Tool::Rotate => {
                        painter.circle(tip, 6.5, tint, rim);
                    }
                    mode => {
                        let side = if mode == Tool::Scale { 14.0 } else { 11.0 };
                        let square = egui::Rect::from_center_size(tip, egui::vec2(side, side));
                        painter.rect_filled(square, egui::CornerRadius::same(2), tint);
                        painter.rect_stroke(
                            square,
                            egui::CornerRadius::same(2),
                            rim,
                            egui::StrokeKind::Inside,
                        );
                    }
                }
            }
            painter.circle(origin, 3.5, color(p.accent_default), rim);
        }
        let window = color(p.surface_window);
        let accent = color(p.accent_default);
        for (place, at) in &held_by {
            let Grip::Handle(pole) = place.grip else {
                continue;
            };
            let from = held_by
                .iter()
                .find(|(p, _)| p.grip == Grip::Point(pole.point));
            if let Some((_, from)) = from {
                painter.line_segment([*from, *at], egui::Stroke::new(1.5, accent));
            }
        }
        for (place, at) in &held_by {
            let rim = egui::Stroke::new(1.5, window);
            match place.grip {
                // Where there is no point yet: a small hollow dot.
                Grip::Insert(_) => {
                    painter.circle(*at, 3.5, window, egui::Stroke::new(1.5, accent));
                }
                // Points are square beside the round ends of their handles.
                Grip::Point(_) => super::knob(&painter, *at, 10.0, accent, rim),
                _ => {
                    painter.circle(*at, 5.0, accent, rim);
                }
            }
        }
        self.grid_view(ui, look, response, &camera, actions);
        self.ground_view(ui, look, response, &camera, actions);
        self.tool_buttons(ui, look, response.rect, actions);
        self.grid_buttons(ui, look, response.rect, actions);
        self.ground_buttons(ui, look, response.rect, actions);
    }

    /// Brings the picked nodes into the middle of the 3D view.
    fn look_at_picked(&mut self) {
        let copy = self.preview.tree();
        let tree = copy.as_deref().unwrap_or(self.editor.tree());
        let mut points = Vec::new();
        for node in together::held(&self.editor) {
            let all = tree.subtree(node);
            let boxes = self
                .space_scene
                .iter()
                .flat_map(|(_, scene, _)| &scene.objects);
            let before = points.len();
            points.extend(
                boxes
                    .filter(|o| o.source.is_some_and(|h| all.contains(&h)))
                    .flat_map(|o| o.box_corners()),
            );
            if points.len() == before {
                // A light or a camera has no size: a little room around its place.
                points.extend(together::middle(tree, &[node]).into_iter().flat_map(|at| {
                    let room = orbe_math::Vec3::ONE;
                    [at - room, at + room]
                }));
            }
        }
        self.orbit.look_over(points);
    }

    /// The three buttons in the corner of the 3D picture that choose what a handle does.
    fn tool_buttons(&self, ui: &mut Ui, look: &Look, view: egui::Rect, actions: &mut Vec<Action>) {
        let p = &look.palette;
        let side = 30.0;
        let sowing = self.terrain_here().is_some_and(|h| self.plants_at_hand(h));
        for (i, mode) in Tool::ALL.into_iter().enumerate() {
            let rect = egui::Rect::from_min_size(
                view.min + egui::vec2(10.0 + i as f32 * (side + 4.0), 10.0),
                egui::vec2(side, side),
            );
            let response = ui.interact(
                rect,
                ui.make_persistent_id(("tool3", i)),
                egui::Sense::click(),
            );
            let on = self.tool3 == mode && !sowing && !self.works_in_space();
            let fill = if on {
                color(p.accent_default)
            } else if response.hovered() {
                color(p.control_bg_hover)
            } else {
                color(p.surface_panel)
            };
            let ink = if on {
                color(p.surface_panel)
            } else {
                color(p.text_primary)
            };
            let rounding = egui::CornerRadius::same(nodalia_theme::creator::layout::CONTROL_RADIUS);
            ui.painter().rect_filled(rect, rounding, fill);
            let icon =
                egui::Rect::from_center_size(rect.center(), egui::vec2(glyph::SIZE, glyph::SIZE));
            glyph::paint(ui, icon, mode.icon(), ink);
            if response.clicked() {
                actions.push(Action::Tool3(mode));
            }
        }
    }
}
