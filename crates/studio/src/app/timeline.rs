// SPDX-License-Identifier: MIT
//! The timeline under the view: the animations of an `AnimationPlayer`, their rows of keys, a
//! playhead that shows the scene at any moment, and buttons that key what the scene has now.

use super::Action;
use super::Studio;
use crate::glyph;
use crate::i18n::tr;
use crate::inspector::{self, pick_one, toggle, Field};
use egui::{pos2, vec2, Id, Rect, RichText, Sense, Stroke, Ui};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::color;
use orbe_anim::{Clip, Happening, Lane, MIN_LENGTH};
use orbe_core::{Handle, Variant};
use orbe_editor::Editor;
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;

/// The property a player keeps its animations in.
pub(crate) const ANIMATIONS_KEY: &str = "animations";

const PLAYER: &str = "AnimationPlayer";
pub(super) const NAMES_WIDTH: f32 = 220.0;
pub(super) const ROW: f32 = 24.0;
const RULER: f32 = 20.0;

type Clips = BTreeMap<String, Variant>;

/// What the timeline is showing.
#[derive(Default)]
pub(crate) struct Timeline {
    player: Option<Handle<Node>>,
    /// The player whose timeline was closed while it stays selected.
    dismissed: Option<Handle<Node>>,
    pub(crate) animation: String,
    /// The playhead, in seconds.
    pub(crate) time: f32,
    /// Whether the view shows the scene as the animation leaves it at the playhead.
    pub(crate) preview: bool,
    pub(super) running: bool,
    /// The chosen key: its row and its place in the row.
    pub(super) chosen: Option<(usize, usize)>,
    /// The curves of one row, in place of the keys of all.
    pub(crate) graph: super::motion::Graph,
    /// The name being typed for the animation.
    renaming: Option<String>,
    /// The function or sound being typed for the chosen key.
    typing: Option<String>,
}

/// The animations of the player, as stored.
pub(crate) fn clips(tree: &SceneTree, player: Handle<Node>) -> Clips {
    match tree.property(player, ANIMATIONS_KEY) {
        Some(Variant::Dict(clips)) => clips.clone(),
        _ => Clips::new(),
    }
}

/// The path of `node` as the tracks of `player` name it: from the player's parent. `None` for a
/// node outside it.
pub(crate) fn path_from(
    tree: &SceneTree,
    player: Handle<Node>,
    node: Handle<Node>,
) -> Option<String> {
    let root = tree.node(player).and_then(Node::parent).unwrap_or(player);
    let path = orbe_scene::relative_path(tree, root, node)?;
    (path != ".." && !path.starts_with("../")).then_some(path)
}

/// The properties of `node` an animation can move, with the value each has now.
pub(crate) fn keyable(
    tree: &SceneTree,
    node: Handle<Node>,
) -> Vec<(&'static str, String, Variant)> {
    let Some(kind) = tree.node(node).map(Node::kind) else {
        return Vec::new();
    };
    if kind == PLAYER {
        return Vec::new();
    }
    let mut out: Vec<(&'static str, String, Variant)> = Vec::new();
    for spec in inspector::sections(kind, node == tree.root())
        .into_iter()
        .flat_map(|s| s.specs)
    {
        let moves = matches!(
            spec.field,
            Field::Bool
                | Field::Int
                | Field::Float { .. }
                | Field::Angle
                | Field::Vec2
                | Field::Vec3
                | Field::Euler
                | Field::Color
        );
        if moves && !out.iter().any(|(k, _, _)| *k == spec.key) {
            let value = tree
                .property(node, spec.key)
                .unwrap_or(&spec.default)
                .clone();
            out.push((spec.key, tr(spec.label), value));
        }
    }
    out
}

/// A name no animation has.
fn free_name(clips: &Clips) -> String {
    let base = tr("animation");
    if !clips.contains_key(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|name| !clips.contains_key(name))
        .unwrap_or(base)
}

impl Timeline {
    /// The player whose animations are on show.
    pub(crate) fn player(&self) -> Option<Handle<Node>> {
        self.player
    }

    pub(crate) fn open(&mut self, player: Handle<Node>) {
        if self.player != Some(player) {
            *self = Timeline {
                player: Some(player),
                // Curves stay in place of rows from one player to the next.
                graph: self.graph.emptied(),
                ..Default::default()
            };
        }
        self.dismissed = None;
    }

    fn close(&mut self) {
        let dismissed = self.player;
        *self = Timeline {
            dismissed,
            ..Default::default()
        };
    }

    /// Opens with the selection when it is a player, and closes when the player is gone.
    pub(crate) fn follow(&mut self, editor: &Editor) {
        let tree = editor.tree();
        let is_player = |h: Handle<Node>| tree.node(h).is_some_and(|n| n.kind() == PLAYER);
        let selected = editor.selection();
        if selected != self.dismissed {
            self.dismissed = None;
        }
        if let Some(h) = selected.filter(|h| is_player(*h) && self.dismissed.is_none()) {
            self.open(h);
        }
        if self.player.is_some_and(|p| !is_player(p)) {
            *self = Timeline::default();
        }
    }

    /// Shows the scene itself again.
    pub(crate) fn leave_preview(&mut self) {
        self.preview = false;
        self.running = false;
    }

    /// A number that differs from moment to moment, for the view to know it must draw again.
    pub(crate) fn stamp(&self) -> u64 {
        (u64::from(self.time.to_bits()) << 24) ^ (1 << 62)
    }

    /// The scene at the playhead, while previewing. `shown` is what the view would draw.
    pub(crate) fn posed(
        &mut self,
        tree: &SceneTree,
        shown: Option<&SceneTree>,
        ctx: &egui::Context,
    ) -> Option<SceneTree> {
        if !self.preview {
            return None;
        }
        let player = self.player?;
        let clips = clips(tree, player);
        let clip = clips.get(&self.animation)?;
        let animation = orbe_runtime::decode_animation(&self.animation, clip)?;
        if self.running {
            self.time += ctx.input(|i| i.stable_dt).min(0.1);
            if self.time > animation.length() {
                if animation.looping() {
                    self.time %= animation.length();
                } else {
                    self.time = animation.length();
                    self.running = false;
                }
            }
            ctx.request_repaint();
        }
        let mut copy = shown.unwrap_or(tree).clone();
        let path = tree.path_of(player)?;
        let player = copy.find(copy.root(), &path)?;
        let root = copy.node(player).and_then(Node::parent).unwrap_or(player);
        // Short of the end, where a looping animation would show its start again.
        let at = self.time.min(animation.length() - 0.0001);
        animation.apply(&mut copy, root, at);
        Some(copy)
    }
}

impl Studio {
    /// The timeline panel. `actions` get the changes to the scene.
    pub(super) fn timeline_panel(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let Some(player) = self.timeline.player else {
            return;
        };
        let tree = self.editor.tree();
        let stored = clips(tree, player);
        if !stored.contains_key(&self.timeline.animation) {
            self.timeline.animation = stored.keys().next().cloned().unwrap_or_default();
            self.timeline.chosen = None;
            self.timeline.renaming = None;
            self.timeline.time = 0.0;
        }
        let name = self.timeline.animation.clone();
        let read = stored.get(&name).and_then(Clip::read);
        let p = &look.palette;
        let mut write: Option<(Clips, bool)> = None;
        let autoplay = match tree.property(player, "autoplay") {
            Some(Variant::Str(s)) => s.clone(),
            _ => String::new(),
        };
        // The first row: which animation, how long, and what it does.
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tr("Animation")).font(egui::FontId::new(13.5, look.strong.clone())),
            );
            if read.is_some() {
                let rows: Vec<(String, String)> =
                    stored.keys().map(|k| (k.clone(), k.clone())).collect();
                let (rect, _) = ui.allocate_exact_size(vec2(140.0, 28.0), Sense::hover());
                let id = Id::unique("timeline-animation");
                if let Some(other) = pick_one(ui, look, &rows, &name, rect, id) {
                    self.timeline.animation = other;
                    self.timeline.chosen = None;
                    self.timeline.renaming = None;
                    self.timeline.time = 0.0;
                }
                let mut typed = self.timeline.renaming.clone().unwrap_or(name.clone());
                let field = ui.add(
                    egui::TextEdit::singleline(&mut typed)
                        .align(egui::Align2::LEFT_CENTER)
                        .id_salt("timeline-name")
                        .desired_width(110.0),
                );
                if field.has_focus() || field.changed() {
                    self.timeline.renaming = Some(typed.clone());
                }
                if field.lost_focus() {
                    self.timeline.renaming = None;
                    let typed = typed.trim().to_string();
                    if !typed.is_empty() && !stored.contains_key(&typed) {
                        let mut next = stored.clone();
                        if let Some(clip) = next.remove(&name) {
                            next.insert(typed.clone(), clip);
                            write = Some((next, false));
                            if autoplay == name {
                                actions.push(Action::SetAutoplay(player, typed.clone()));
                            }
                            self.timeline.animation = typed;
                        }
                    }
                }
            }
            if glyph::button(ui, look, "plus", &tr("New"), "", true, false).clicked() {
                let mut next = stored.clone();
                let new = free_name(&next);
                next.insert(new.clone(), Clip::new(1.0).write());
                write = Some((next, false));
                self.timeline.animation = new;
                self.timeline.chosen = None;
                self.timeline.time = 0.0;
            }
            if read.is_some()
                && glyph::button(ui, look, "delete", "", &tr("Delete animation"), true, false)
                    .clicked()
            {
                let mut next = stored.clone();
                next.remove(&name);
                write = Some((next, false));
                if autoplay == name {
                    actions.push(Action::SetAutoplay(player, String::new()));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if glyph::button(ui, look, "close", "", &tr("Close"), true, false).clicked() {
                    self.timeline.close();
                }
            });
        });
        let Some(mut clip) = read else {
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(tr(
                        "Create an animation to move the nodes beside this player",
                    ))
                    .color(color(p.text_tertiary)),
                );
            });
            if let Some((next, dragging)) = write {
                actions.push(set(player, next, dragging));
            }
            return;
        };
        let before = clip.clone();
        let mut dragging = false;
        // The second row: playing it and keying into it. It wraps in a narrow window.
        ui.horizontal_wrapped(|ui| {
            let playing = self.timeline.running;
            let (icon, hint) = if playing {
                ("stop", tr("Stop"))
            } else {
                ("play", tr("Play"))
            };
            if glyph::button(ui, look, icon, "", &hint, true, false).clicked() {
                self.timeline.running = !playing;
                self.timeline.preview = true;
                if self.timeline.running && self.timeline.time >= clip.length() {
                    self.timeline.time = 0.0;
                }
            }
            ui.add_sized(
                vec2(64.0, 20.0),
                egui::Label::new(RichText::new(format!("{:.2} s", self.timeline.time)).monospace()),
            );
            let mut length = clip.length();
            let r = ui.add(
                egui::DragValue::new(&mut length)
                    .speed(0.02)
                    .range(MIN_LENGTH..=3600.0)
                    .max_decimals(2)
                    .suffix(" s"),
            );
            let r = r.on_hover_text(tr("Length"));
            if r.changed() {
                clip.set_length(length);
                dragging |= r.dragged();
            }
            ui.add_space(6.0);
            let mut looping = clip.looping();
            ui.label(RichText::new(tr("Loop")).color(color(p.text_secondary)));
            let (rect, _) = ui.allocate_exact_size(vec2(36.0, 20.0), Sense::hover());
            if toggle(ui, look, &mut looping, rect, Id::unique("timeline-loop")) {
                clip.set_looping(looping);
            }
            ui.add_space(6.0);
            let mut starts = autoplay == name;
            ui.label(RichText::new(tr("Play on start")).color(color(p.text_secondary)));
            let (rect, _) = ui.allocate_exact_size(vec2(36.0, 20.0), Sense::hover());
            if toggle(ui, look, &mut starts, rect, Id::unique("timeline-autoplay")) {
                let chosen = if starts { name.clone() } else { String::new() };
                actions.push(Action::SetAutoplay(player, chosen));
            }
            ui.add_space(10.0);
            self.add_key_menu(ui, look, player, &mut clip);
            // Always there, so choosing a key moves nothing.
            let chosen = self.timeline.chosen;
            let hint = tr("Delete key");
            if glyph::button(ui, look, "delete", "", &hint, chosen.is_some(), false).clicked() {
                if let Some((lane, key)) = chosen {
                    clip.remove_key(lane, key);
                    self.timeline.chosen = None;
                }
            }
            ui.add_space(10.0);
            let open = self.timeline.graph.open;
            if glyph::button(ui, look, "spline", &tr("Curves"), "", true, open).clicked() {
                self.timeline.graph.open = !open;
            }
        });
        ui.add_space(4.0);
        dragging |= self.tracks(ui, look, &mut clip);
        if clip != before {
            let mut next = stored.clone();
            next.insert(self.timeline.animation.clone(), clip.write());
            write = Some((next, dragging));
        }
        if let Some((next, dragging)) = write {
            actions.push(set(player, next, dragging));
        }
    }

    /// The button that keys a property of the selected node at the playhead.
    fn add_key_menu(&mut self, ui: &mut Ui, look: &Look, player: Handle<Node>, clip: &mut Clip) {
        let tree = self.editor.tree();
        let node = self.editor.selection().filter(|h| *h != player);
        let path = node.and_then(|h| path_from(tree, player, h));
        let properties = match (node, &path) {
            (Some(h), Some(_)) => keyable(tree, h),
            _ => Vec::new(),
        };
        // Calls and sounds go to the node beside the player, or else to the player's parent.
        let target = path.clone().unwrap_or_else(|| ".".to_string());
        let response = glyph::button(ui, look, "plus", &tr("Add key"), "", true, true);
        egui::Popup::menu(&response).show(|ui| {
            ui.set_min_width(190.0);
            egui::ScrollArea::vertical()
                .max_height(260.0)
                .show(ui, |ui| {
                    for (label, what) in [
                        ("Call a function", Happening::Call("on_key")),
                        ("Play a sound", Happening::Play("sound.wav")),
                    ] {
                        if ui.button(tr(label)).clicked() {
                            self.timeline.chosen =
                                clip.set_happening(&target, self.timeline.time, what);
                            self.timeline.typing = None;
                            ui.close();
                        }
                    }
                    if !properties.is_empty() {
                        ui.separator();
                    }
                    for (key, label, value) in &properties {
                        if ui.button(label).clicked() {
                            if let Some(path) = &path {
                                clip.set_key(path, key, self.timeline.time, value.clone());
                                self.timeline.preview = true;
                                self.timeline.running = false;
                            }
                            ui.close();
                        }
                    }
                });
        });
    }

    /// The ruler and the rows of keys. Returns whether a key is being dragged.
    fn tracks(&mut self, ui: &mut Ui, look: &Look, clip: &mut Clip) -> bool {
        let p = &look.palette;
        let width = (ui.available_width() - NAMES_WIDTH - 24.0).max(80.0);
        let length = clip.length();
        let mut dragging = false;
        let (ruler, _) =
            ui.allocate_exact_size(vec2(NAMES_WIDTH + width + 16.0, RULER), Sense::hover());
        let span = Rect::from_min_size(
            pos2(ruler.left() + NAMES_WIDTH + 8.0, ruler.top()),
            vec2(width, RULER),
        );
        // In the room over the names, so choosing a key moves nothing.
        let ease_at = Rect::from_min_size(ruler.min, vec2(160.0, RULER));
        ease_picker(ui, look, clip, self.timeline.chosen, ease_at);
        happening_field(
            ui,
            clip,
            self.timeline.chosen,
            &mut self.timeline.typing,
            ease_at,
        );
        let x_of = |t: f32| span.left() + span.width() * (t / length).clamp(0.0, 1.0);
        let time_at = |x: f32| ((x - span.left()) / span.width()).clamp(0.0, 1.0) * length;
        let scrub = ui.interact(
            span.expand2(vec2(6.0, 0.0)),
            Id::unique("timeline-ruler"),
            Sense::click_and_drag(),
        );
        if let Some(pos) = scrub
            .interact_pointer_pos()
            .filter(|_| scrub.clicked() || scrub.dragged())
        {
            self.timeline.time = (time_at(pos.x) * 100.0).round() / 100.0;
            self.timeline.preview = true;
            self.timeline.running = false;
        }
        // A mark each tenth, half or whole second, as room allows.
        let step = [0.1, 0.25, 0.5, 1.0, 5.0, 10.0, 60.0, 600.0]
            .into_iter()
            .find(|s| span.width() * s / length >= 46.0)
            .unwrap_or(600.0);
        let mut n = 0.0_f32;
        while n * step <= length + 0.001 {
            let x = x_of(n * step);
            ui.painter().line_segment(
                [pos2(x, ruler.bottom() - 5.0), pos2(x, ruler.bottom())],
                Stroke::new(1.0, color(p.text_tertiary)),
            );
            ui.painter().text(
                pos2(x + 3.0, ruler.top()),
                egui::Align2::LEFT_TOP,
                format!("{}", (n * step * 100.0).round() / 100.0),
                egui::FontId::new(10.5, look.medium.clone()),
                color(p.text_tertiary),
            );
            n += 1.0;
        }
        let top = ruler.bottom();
        let tree = self.editor.tree();
        let player = self.timeline.player;
        if self.timeline.graph.open {
            let top = top + 6.0;
            let bottom = ui.max_rect().bottom().max(top + 60.0);
            let area = Rect::from_min_max(pos2(ruler.left(), top), pos2(ruler.right(), bottom));
            ui.allocate_rect(area, Sense::hover());
            dragging = self
                .timeline
                .curves(ui, look, clip, tree, area, span.x_range());
        } else {
            egui::ScrollArea::vertical()
                .id_salt("timeline-rows")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if clip.lanes().is_empty() {
                        ui.label(
                            RichText::new(tr(
                                "Select a node, put the playhead on a moment and press Add key",
                            ))
                            .size(12.0)
                            .color(color(p.text_tertiary)),
                        );
                    }
                    let mut moved = None;
                    let mut dropped = None;
                    let mut shape = None;
                    for (index, lane) in clip.lanes().iter().enumerate() {
                        let (row, _) = ui.allocate_exact_size(
                            vec2(NAMES_WIDTH + width + 16.0, ROW),
                            Sense::hover(),
                        );
                        if index % 2 == 0 {
                            ui.painter().rect_filled(
                                row,
                                egui::CornerRadius::same(layout::CONTROL_RADIUS),
                                color(p.control_bg_hover).gamma_multiply(0.45),
                            );
                        }
                        let name = Rect::from_min_size(
                            row.min + vec2(8.0, 0.0),
                            vec2(NAMES_WIDTH - 56.0, ROW),
                        );
                        ui.painter().with_clip_rect(name).text(
                            pos2(name.left(), name.center().y),
                            egui::Align2::LEFT_CENTER,
                            row_name(tree, player, lane),
                            egui::FontId::new(12.0, look.medium.clone()),
                            color(p.text_primary),
                        );
                        // How it goes between keys, one click to the next way.
                        if lane.property().is_some() {
                            let chip = Rect::from_min_size(
                                pos2(row.left() + NAMES_WIDTH - 46.0, row.top() + 2.0),
                                vec2(48.0, ROW - 4.0),
                            );
                            let (label, next) = following(lane.interpolation());
                            let r =
                                ui.interact(chip, Id::unique(("lane-how", index)), Sense::click());
                            if r.hovered() {
                                ui.painter().rect_filled(
                                    chip,
                                    egui::CornerRadius::same(layout::CONTROL_RADIUS),
                                    color(p.control_bg_hover),
                                );
                            }
                            ui.painter().text(
                                chip.center(),
                                egui::Align2::CENTER_CENTER,
                                tr(label),
                                egui::FontId::new(11.0, look.medium.clone()),
                                color(p.text_secondary),
                            );
                            if r.clicked() {
                                shape = Some((index, next));
                            }
                        }
                        let span_x =
                            |t: f32| span.left() + span.width() * (t / length).clamp(0.0, 1.0);
                        for (key, time) in lane.times().enumerate() {
                            let at = pos2(span_x(time), row.center().y);
                            let hit = Rect::from_center_size(at, vec2(14.0, ROW));
                            let r = ui.interact(
                                hit,
                                Id::unique(("lane-key", index, key)),
                                Sense::click_and_drag(),
                            );
                            if r.clicked() || r.drag_started() {
                                self.timeline.typing = None;
                                self.timeline.chosen = Some((index, key));
                                self.timeline.time = time;
                                self.timeline.preview = true;
                                self.timeline.running = false;
                            }
                            if r.dragged() {
                                dragging = true;
                                if let Some(pos) = r.interact_pointer_pos() {
                                    let to = (time_at(pos.x) * 100.0).round() / 100.0;
                                    if (to - time).abs() > 0.001 {
                                        moved = Some((index, key, to));
                                    }
                                }
                            }
                            if r.secondary_clicked() {
                                dropped = Some((index, key));
                            }
                            let chosen = self.timeline.chosen == Some((index, key));
                            let ink = if chosen {
                                color(p.accent_default)
                            } else {
                                color(p.text_secondary)
                            };
                            let r_key = r;
                            let r = if chosen || r_key.hovered() { 6.0 } else { 5.0 };
                            let does = lane.happening(key).map(|what| match what {
                                Happening::Call(name) => {
                                    let call = written_call(name, lane.arguments(key));
                                    format!("{}: {call}", tr("Call a function"))
                                }
                                Happening::Play(file) => format!("{}: {file}", tr("Play a sound")),
                            });
                            ui.painter().add(egui::Shape::convex_polygon(
                                vec![
                                    at + vec2(0.0, -r),
                                    at + vec2(r, 0.0),
                                    at + vec2(0.0, r),
                                    at + vec2(-r, 0.0),
                                ],
                                ink,
                                Stroke::NONE,
                            ));
                            if let Some(does) = does {
                                r_key.on_hover_text(does);
                            }
                        }
                    }
                    if let Some((lane, key, to)) = moved {
                        if let Some(new) = clip.move_key(lane, key, to) {
                            self.timeline.chosen = Some((lane, new));
                            self.timeline.time = to.min(length);
                        }
                    }
                    if let Some((lane, key)) = dropped {
                        clip.remove_key(lane, key);
                        self.timeline.chosen = None;
                    }
                    if let Some((lane, how)) = shape {
                        clip.set_interpolation(lane, how);
                    }
                });
        }
        // The playhead, over the ruler and the rows.
        let x = x_of(self.timeline.time);
        let bottom = ui.min_rect().bottom();
        ui.painter().line_segment(
            [pos2(x, top - RULER), pos2(x, bottom)],
            Stroke::new(1.5, color(p.accent_default)),
        );
        dragging
    }
}

/// The easings the picker offers, with the number each stores.
const EASINGS: [(&str, f32, &str); 4] = [
    ("1", 1.0, "Even"),
    ("2", 2.0, "Starts slowly"),
    ("0.5", 0.5, "Ends slowly"),
    ("-2", -2.0, "Slow at both ends"),
];

/// How the chosen key eases into the next, where a chosen key can.
fn ease_picker(
    ui: &mut Ui,
    look: &Look,
    clip: &mut Clip,
    chosen: Option<(usize, usize)>,
    rect: Rect,
) {
    let Some((lane, key)) = chosen else {
        return;
    };
    let ease = clip.lanes().get(lane).and_then(|l| {
        let blends = matches!(l.interpolation(), "linear" | "cubic");
        (l.property().is_some() && blends && key < l.times().count()).then(|| l.ease(key))
    });
    let Some(ease) = ease else {
        return;
    };
    let rows: Vec<(String, String)> = EASINGS
        .iter()
        .map(|(id, _, name)| (id.to_string(), tr(name)))
        .collect();
    let current = EASINGS
        .iter()
        .find(|(_, value, _)| *value == ease)
        .map_or_else(|| tr("Custom"), |(id, _, _)| id.to_string());
    let id = Id::unique("timeline-ease");
    if let Some(next) = pick_one(ui, look, &rows, &current, rect, id) {
        if let Some((_, value, _)) = EASINGS.iter().find(|(id, _, _)| *id == next) {
            clip.set_ease(lane, key, *value);
        }
    }
}

/// The function or sound of the chosen key, typed in place.
fn happening_field(
    ui: &mut Ui,
    clip: &mut Clip,
    chosen: Option<(usize, usize)>,
    typing: &mut Option<String>,
    rect: Rect,
) {
    let Some((lane, key)) = chosen else {
        return;
    };
    let Some((play, was)) = clip.lanes().get(lane).and_then(|l| {
        Some(match l.happening(key)? {
            Happening::Call(name) => (false, written_call(name, l.arguments(key))),
            Happening::Play(file) => (true, file.to_string()),
        })
    }) else {
        return;
    };
    let mut typed = typing.clone().unwrap_or_else(|| was.clone());
    let hint = if play {
        tr("Sound file")
    } else {
        tr("Function name")
    };
    // No taller than the ruler it sits beside.
    let tall = ui.spacing().interact_size.y;
    ui.spacing_mut().interact_size.y = rect.height();
    let field = ui.place(
        rect,
        egui::TextEdit::singleline(&mut typed)
            .id_salt("timeline-happening")
            .margin(egui::Margin::symmetric(8, 1))
            .align(egui::Align2::LEFT_CENTER)
            .font(egui::FontId::proportional(12.0))
            .hint_text(hint),
    );
    ui.spacing_mut().interact_size.y = tall;
    if field.has_focus() || field.changed() {
        *typing = Some(typed.clone());
    }
    // Written when the field is left, so a word typed is one step to undo.
    if field.lost_focus() {
        *typing = None;
        let typed = typed.trim();
        if !typed.is_empty() && typed != was {
            if play {
                clip.change_happening(lane, key, Happening::Play(typed));
            } else if let Some((name, args)) = read_call(typed) {
                clip.change_happening(lane, key, Happening::Call(name));
                clip.set_arguments(lane, key, args);
            }
        }
    }
}

/// A call as it is typed: the function, and in brackets what it is passed.
fn written_call(name: &str, args: &[Variant]) -> String {
    if args.is_empty() {
        return name.to_string();
    }
    let args: Vec<String> = args.iter().map(Variant::to_text).collect();
    format!("{name}({})", args.join(", "))
}

/// The function and arguments of a typed call; `None` when it cannot be read.
fn read_call(typed: &str) -> Option<(&str, Vec<Variant>)> {
    let Some((name, rest)) = typed.split_once('(') else {
        return Some((typed, Vec::new()));
    };
    let inside = rest.trim_end().strip_suffix(')')?;
    let name = name.trim();
    match Variant::parse(&format!("[{inside}]")) {
        Ok(Variant::Array(args)) if !name.is_empty() => Some((name, args)),
        _ => None,
    }
}

/// The name shown for a way of going between keys, and the one a click changes it to.
fn following(how: &str) -> (&'static str, &'static str) {
    match how {
        "cubic" => ("Smooth", "step"),
        "step" => ("Steps", "linear"),
        "jump" => ("Jumps", "linear"),
        _ => ("Straight", "cubic"),
    }
}

/// The node a row moves and what of it.
pub(super) fn row_name(tree: &SceneTree, player: Option<Handle<Node>>, lane: &Lane) -> String {
    let what = lane.property().map_or_else(
        || tr("Calls and sounds"),
        |property| label_of(tree, player, lane.node(), property),
    );
    let node = match lane.node() {
        "." => tr("Parent"),
        other => other.to_string(),
    };
    format!("{node} · {what}")
}

/// The inspector's name for a property of the node a row moves, or the property itself.
fn label_of(tree: &SceneTree, player: Option<Handle<Node>>, path: &str, property: &str) -> String {
    let node = player.and_then(|p| {
        let root = tree.node(p).and_then(Node::parent).unwrap_or(p);
        tree.find(root, path)
    });
    node.and_then(|h| {
        keyable(tree, h)
            .into_iter()
            .find(|(key, _, _)| *key == property)
            .map(|(_, label, _)| label)
    })
    .unwrap_or_else(|| property.to_string())
}

fn set(player: Handle<Node>, clips: Clips, dragging: bool) -> Action {
    Action::SetAnimations(player, Variant::Dict(clips), dragging)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_are_read_as_they_are_written() {
        let args = vec![Variant::Int(5), Variant::Str("a, b)".into())];
        let written = written_call("hit", &args);
        assert_eq!(read_call(&written), Some(("hit", args)));
        assert_eq!(read_call("stop"), Some(("stop", Vec::new())));
        assert_eq!(read_call("stop()"), Some(("stop", Vec::new())));
        assert_eq!(read_call("hit(5"), None);
        assert_eq!(read_call("(5)"), None);
        assert_eq!(read_call("hit(nonsense)"), None);
    }

    #[test]
    fn tracks_name_nodes_from_the_players_parent() {
        let mut tree = SceneTree::new("Root", "Node2D").unwrap();
        let root = tree.root();
        let group = tree.add_child(root, "Group", "Node2D").unwrap();
        let player = tree.add_child(group, "Player", PLAYER).unwrap();
        let door = tree.add_child(group, "Door", "Sprite2D").unwrap();
        assert_eq!(path_from(&tree, player, door).as_deref(), Some("Door"));
        assert_eq!(path_from(&tree, player, group).as_deref(), Some("."));
        assert_eq!(path_from(&tree, player, root), None);
        let keys = keyable(&tree, door);
        assert!(keys.iter().any(|(k, _, _)| *k == "position"));
        assert!(keyable(&tree, player).is_empty());
    }

    #[test]
    fn a_new_animation_takes_a_free_name() {
        let mut clips = Clips::new();
        let first = free_name(&clips);
        clips.insert(first.clone(), Clip::new(1.0).write());
        assert_eq!(free_name(&clips), format!("{first} 2"));
    }
}
