// SPDX-License-Identifier: MIT
//! The states of a model's animations under the view: a box for each, arrows for the ways between
//! them, a frame around those of a group, and beside them what the picked one says. While the game runs, the box the model is in
//! lights up.

use super::mixpad::{lay_out, Pad};
use super::{Action, Studio};
use crate::glyph;
use crate::i18n::tr;
use crate::inspector::{drag, field_box, pick_one, toggle};
use egui::{pos2, vec2, Align2, CornerRadius, FontId, Id, Pos2, Rect, RichText, Sense, Stroke, Ui};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::{color, control_fills};
use orbe_core::{Handle, Variant};
use orbe_editor::Editor;
use orbe_runtime::{state_value, Ask, Change, Group, State, States, Test, GIVEN, STATE, STATES};
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;

const BOX: egui::Vec2 = vec2(138.0, 44.0);
/// A group with nothing in it.
const EMPTY: egui::Vec2 = vec2(190.0, 96.0);
/// The room a group leaves around what it holds, and for its name over it.
const MARGIN: f32 = 14.0;
const HEAD: f32 = 28.0;
const SIDE: f32 = 286.0;
const LABEL: f32 = 104.0;
const ROW: f32 = 26.0;
/// Most animations a first set of states is made of.
const MOST_FIRST: usize = 24;

/// What is picked in the graph.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Picked {
    #[default]
    Nothing,
    State(String),
    /// The change at this place of the list.
    Change(usize),
}

/// What the panel is showing.
#[derive(Default)]
pub(crate) struct Panel {
    model: Option<Handle<Node>>,
    /// The model whose panel was closed while it stays selected.
    dismissed: Option<Handle<Node>>,
    pub(crate) picked: Picked,
    /// How far the graph is moved.
    pan: egui::Vec2,
    /// The state an arrow is being drawn from, empty for any.
    drawing: Option<String>,
    /// A name being typed, for the state or for the value of a condition.
    typing: Option<(Id, String)>,
    /// The map of a state that mixes over two values, and the state it is of.
    pub(super) pad: Pad,
    pad_of: String,
    /// The group that what is dragged would go into.
    into: Option<String>,
    /// Whether what is picked has yet to be brought into view.
    reveal: bool,
}

/// Whether `h` is a mesh, which may show a model.
fn is_mesh(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h).is_some_and(|n| n.kind() == "MeshInstance3D")
}

impl Panel {
    /// The model whose states are on show.
    pub(crate) fn model(&self) -> Option<Handle<Node>> {
        self.model
    }

    pub(crate) fn open(&mut self, model: Handle<Node>) {
        if self.model != Some(model) {
            *self = Panel {
                model: Some(model),
                ..Default::default()
            };
        }
        self.dismissed = None;
    }

    fn close(&mut self) {
        let dismissed = self.model;
        *self = Panel {
            dismissed,
            ..Default::default()
        };
    }

    /// Opens with a selected model that has states, and closes when it is no longer the one.
    pub(crate) fn follow(&mut self, editor: &Editor) {
        let tree = editor.tree();
        let selected = editor.selection();
        if selected != self.dismissed {
            self.dismissed = None;
        }
        if let Some(h) = selected.filter(|_| self.dismissed.is_none()) {
            if is_mesh(tree, h) && States::of(tree, h).is_some() {
                self.open(h);
            }
        }
        // Another node may be picked while the graph is open, but not for one that is gone.
        let gone = self.model.is_some_and(|m| !is_mesh(tree, m));
        let left = selected.is_some() && selected != self.model;
        if gone || left {
            *self = Panel {
                dismissed: self.dismissed,
                ..Default::default()
            };
        }
    }

    /// The state the view shows the model in while the scene is edited.
    pub(crate) fn shown(&self) -> Option<&str> {
        match &self.picked {
            Picked::State(name) => Some(name),
            _ => None,
        }
    }

    /// The values the cross of the map of `model` has been put at, for the view to show it so.
    pub(crate) fn lean(&self, tree: &SceneTree) -> Vec<(String, f64)> {
        let space = self.shown().and_then(|name| {
            let states = States::of(tree, self.model?)?;
            states.states.get(name)?.space.clone()
        });
        let Some(space) = space else {
            return Vec::new();
        };
        let probe = self
            .pad
            .probe
            .filter(|_| Some(self.pad_of.as_str()) == self.shown());
        let at = probe.unwrap_or(space.home);
        vec![(space.across, f64::from(at.x)), (space.up, f64::from(at.y))]
    }
}

/// What an animation is for, by its name in English or Spanish.
pub(super) fn role(clip: &str) -> Option<&'static str> {
    let name = clip.to_lowercase();
    let is = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if is(&["idle", "stand", "reposo", "quiet", "parado"]) {
        Some("stand")
    } else if is(&["run", "sprint", "corr"]) {
        Some("run")
    } else if is(&["walk", "andar", "camin", "avanz"]) {
        Some("walk")
    } else if is(&["jump", "salt", "fall", "caer", "caida", "caída"]) {
        Some("air")
    } else {
        None
    }
}

fn asks(value: &str, is: Ask, than: f64) -> Vec<Test> {
    vec![Test {
        value: value.to_string(),
        is,
        than,
    }]
}

/// The first states of a model: one for each animation, and where their names say what they are
/// for, the ways between standing, walking, running and being in the air.
pub(crate) fn propose(clips: &[&str]) -> States {
    let mut out = States::default();
    let mut roles: Vec<(&str, &str)> = Vec::new();
    for (n, clip) in clips
        .iter()
        .filter(|c| !c.is_empty())
        .take(MOST_FIRST)
        .enumerate()
    {
        let role = role(clip).filter(|r| roles.iter().all(|(taken, _)| taken != r));
        roles.extend(role.map(|r| (r, *clip)));
        let at = orbe_math::Vec2::new((n % 3) as f32 * 182.0, (n / 3) as f32 * 84.0);
        let state = State {
            clip: clip.to_string(),
            repeats: role != Some("air"),
            at,
            ..State::default()
        };
        out.states.insert(clip.to_string(), state);
    }
    let of = |role: &str| roles.iter().find(|(r, _)| *r == role).map(|(_, c)| *c);
    out.start = of("stand")
        .or(clips.first().copied())
        .unwrap_or_default()
        .to_string();
    let mut way = |from: &str, to: &str, when: Vec<Test>, in_step: bool| {
        out.changes.push(Change {
            when,
            in_step,
            ..Change::new(from, to)
        });
    };
    // First, so that a character that leaves the ground does not start to run.
    if let (Some(air), Some(back)) = (of("air"), of("stand").or(of("walk"))) {
        way("", air, asks("on_floor", Ask::Off, 0.0), false);
        way(air, back, asks("on_floor", Ask::On, 0.0), false);
    }
    if let (Some(stand), Some(go)) = (of("stand"), of("walk").or(of("run"))) {
        way(stand, go, asks("ground_speed", Ask::Over, 0.2), false);
        way(go, stand, asks("ground_speed", Ask::Under, 0.2), false);
    }
    if let (Some(walk), Some(run)) = (of("walk"), of("run")) {
        way(walk, run, asks("ground_speed", Ask::Over, 3.5), true);
        way(run, walk, asks("ground_speed", Ask::Under, 3.0), true);
    }
    out
}

/// A name no state has, from `base`.
fn free_name(states: &States, base: String) -> String {
    if !states.states.contains_key(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|name| !states.states.contains_key(name))
        .unwrap_or(base)
}

/// Where each state and group is drawn from the corner of the graph: a group is as large as what it
/// holds asks for.
fn places(states: &States) -> BTreeMap<String, Rect> {
    let mut out = BTreeMap::new();
    let mut groups = Vec::new();
    for (name, state) in &states.states {
        let at = pos2(state.at.x, state.at.y);
        if state.group.is_some() {
            groups.push((states.around(name).len(), name, at));
        } else {
            out.insert(name.clone(), Rect::from_min_size(at, BOX));
        }
    }
    // From the inside out, as one group may hold another.
    groups.sort_by_key(|(deep, _, _)| std::cmp::Reverse(*deep));
    for (_, name, at) in groups {
        let held = states.inside(name).filter_map(|n| out.get(n).copied());
        let rect = held.reduce(Rect::union).map_or_else(
            || Rect::from_min_size(at, EMPTY),
            |held| {
                let min = held.min - vec2(MARGIN, MARGIN + HEAD - 8.0);
                Rect::from_min_max(min, held.max + vec2(MARGIN, MARGIN))
            },
        );
        out.insert(name.clone(), rect);
    }
    out
}

/// Where the lowest of all the boxes ends.
fn lowest(states: &States) -> f32 {
    let places = places(states);
    places.values().map(|r| r.bottom()).fold(0.0, f32::max)
}

/// `pan`, moved just as much as puts `rect` inside `canvas`.
fn within(rect: Rect, canvas: Rect, pan: egui::Vec2) -> egui::Vec2 {
    let at = rect.translate(pan);
    let one = |low: f32, high: f32, from: f32, to: f32| {
        // Its beginning, when it does not fit.
        (to - high).min(0.0).max(from - low)
    };
    pan + vec2(
        one(at.left(), at.right(), canvas.left(), canvas.right()),
        one(at.top(), at.bottom(), canvas.top(), canvas.bottom()),
    )
}

/// Moves a state, with all it holds when it is a group.
fn shift(states: &mut States, name: &str, by: egui::Vec2) {
    let names: Vec<String> = states.states.keys().cloned().collect();
    for own in names {
        if states.around(&own).contains(&name) {
            if let Some(state) = states.states.get_mut(&own) {
                state.at.x += by.x;
                state.at.y += by.y;
            }
        }
    }
}

/// The name of a value as the panel shows it.
pub(super) fn value_name(value: &str) -> String {
    match value {
        "ground_speed" => tr("Speed over the ground"),
        "forward_speed" => tr("Speed ahead"),
        "side_speed" => tr("Speed to the right"),
        "rise_speed" => tr("Speed upwards"),
        "on_floor" => tr("On the floor"),
        other => other.to_string(),
    }
}

fn ask_name(ask: Ask) -> String {
    match ask {
        Ask::Over => tr("over"),
        Ask::Under => tr("under"),
        Ask::On => tr("yes"),
        Ask::Off => tr("no"),
        Ask::Once => tr("yes, once"),
    }
}

/// Whether the model, or the group the state `name` is in, begins in it.
fn begins(states: &States, name: &str) -> bool {
    let home = states.around(name).get(1).copied();
    let home = home.and_then(|home| states.states.get(home));
    match home.and_then(|s| s.group.as_ref()) {
        Some(group) => group.starts == name,
        None => states.first() == Some(name),
    }
}

/// Where the arrow between two boxes begins and ends, a little to one side so that the one that
/// comes back does not cover it.
fn ends_of(from: Rect, to: Rect) -> Option<(Pos2, Pos2)> {
    let way = to.center() - from.center();
    if way.length() < 1.0 {
        return None;
    }
    let aside = way.normalized().rot90() * 7.0;
    let edge = |rect: Rect, toward: egui::Vec2| {
        let half = rect.size() / 2.0;
        let along = |d: f32, half: f32| {
            if d.abs() < 0.001 {
                f32::INFINITY
            } else {
                half / d.abs()
            }
        };
        let t = along(toward.x, half.x).min(along(toward.y, half.y));
        rect.center() + toward * t
    };
    let (a, b) = (edge(from, way), edge(to, -way));
    // Boxes over each other leave no room for an arrow.
    ((b - a).dot(way) > 0.0).then_some((a + aside, b + aside))
}

fn away(p: Pos2, (a, b): (Pos2, Pos2)) -> f32 {
    let way = b - a;
    let t = ((p - a).dot(way) / way.length_sq().max(0.001)).clamp(0.0, 1.0);
    p.distance(a + way * t)
}

fn arrow(ui: &Ui, (a, b): (Pos2, Pos2), ink: egui::Color32, width: f32) {
    ui.painter().line_segment([a, b], Stroke::new(width, ink));
    let way = (b - a).normalized();
    let tip = a + (b - a) * 0.5 + way * 6.0;
    let side = way.rot90() * 5.0;
    let back = tip - way * 10.0;
    ui.painter().add(egui::Shape::convex_polygon(
        vec![tip, back + side, back - side],
        ink,
        Stroke::NONE,
    ));
}

/// A row of the side: a label and room for its field.
pub(super) fn row(ui: &mut Ui, look: &Look, label: &str) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let words = Rect::from_min_size(rect.min, vec2(LABEL - 6.0, ROW));
    ui.painter().with_clip_rect(words).text(
        pos2(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::new(12.5, look.medium.clone()),
        color(look.palette.text_secondary),
    );
    Rect::from_min_max(pos2(rect.left() + LABEL, rect.top()), rect.max)
}

/// A number dragged or typed in `rect`. Says whether it changed, and whether that is over.
pub(super) fn number(
    ui: &mut Ui,
    look: &Look,
    value: &mut f64,
    rect: Rect,
    (range, speed): ((f64, f64), f64),
) -> (bool, bool) {
    drag(ui, look, value, speed, range, rect, None, true, "", false)
}

/// A name typed in `rect`; what it became when it is left.
pub(super) fn typed(
    ui: &mut Ui,
    look: &Look,
    typing: &mut Option<(Id, String)>,
    id: Id,
    (was, hint): (&str, &str),
    rect: Rect,
) -> Option<String> {
    let mut text = match &*typing {
        Some((of, text)) if *of == id => text.clone(),
        _ => was.to_string(),
    };
    let mut field = None;
    field_box(ui, look, rect, None, |ui| {
        field = Some(
            ui.add(
                egui::TextEdit::singleline(&mut text)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .desired_width(f32::INFINITY)
                    .align(Align2::LEFT_CENTER)
                    .hint_text(hint),
            ),
        );
    });
    let field = field?;
    if field.has_focus() || field.changed() {
        *typing = Some((id, text.clone()));
    }
    if !field.lost_focus() {
        return None;
    }
    *typing = None;
    let text = text.trim();
    (text != was && !text.is_empty()).then(|| text.to_string())
}

/// What the side did to the states.
#[derive(Default)]
pub(super) struct Did {
    pub(super) changed: bool,
    pub(super) dragging: bool,
    pub(super) ended: bool,
}

impl Did {
    pub(super) fn number(&mut self, (changed, ended): (bool, bool)) {
        self.changed |= changed;
        self.dragging |= changed;
        self.ended |= ended;
    }
}

impl Studio {
    /// The states panel. `actions` get the changes to the scene.
    pub(super) fn states_panel(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let Some(model) = self.states.model() else {
            return;
        };
        let playing = self.play.is_some();
        let tree = self.editor.tree();
        let p = &look.palette;
        let clips: Vec<String> = match tree.property(model, "mesh") {
            Some(Variant::Str(path)) => self.assets.models().get(path),
            _ => None,
        }
        .map(|m| m.rig.clips.iter().map(|c| c.name.clone()).collect())
        .unwrap_or_default();
        let before = States::of(tree, model);
        let mut states = before.clone().unwrap_or_default();
        // The state the running game has it in.
        let running = self.play.as_ref().and_then(|play| {
            let running = play.tree();
            Some((
                running,
                running.find(running.root(), &tree.path_of(model)?)?,
            ))
        });
        let live = self.states.shown().and_then(|name| {
            let (running, there) = running?;
            let space = states.states.get(name)?.space.as_ref()?;
            let of = |value: &str| state_value(running, there, value) as f32;
            Some(orbe_math::Vec2::new(of(&space.across), of(&space.up)))
        });
        let now = running.and_then(|(running, there)| match running.property(there, STATE) {
            Some(Variant::Str(name)) => Some(name.clone()),
            _ => None,
        });
        let name = tree
            .node(model)
            .map(|n| n.name().to_string())
            .unwrap_or_default();
        self.states.pad.live = live;
        let mut did = Did::default();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tr("Animation states")).font(FontId::new(13.5, look.strong.clone())),
            );
            ui.label(RichText::new(name).color(color(p.text_tertiary)));
            if before.is_some()
                && glyph::button(ui, look, "plus", &tr("State"), "", !playing, false).clicked()
            {
                let new = free_name(&states, tr("State"));
                let low = lowest(&states);
                let state = State {
                    clip: clips.first().cloned().unwrap_or_default(),
                    at: orbe_math::Vec2::new(0.0, low + 36.0),
                    ..State::default()
                };
                states.states.insert(new.clone(), state);
                self.states.picked = Picked::State(new);
                self.states.reveal = true;
                did.changed = true;
            }
            if before.is_some()
                && glyph::button(ui, look, "group", &tr("Group"), "", !playing, false).clicked()
            {
                self.new_group(&mut states);
                did.changed = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if glyph::button(ui, look, "close", "", &tr("Close"), true, false).clicked() {
                    self.states.close();
                }
            });
        });
        if before.is_none() && !did.changed {
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                let words =
                    tr("A character that stands, walks, runs and jumps by itself, by how it moves");
                ui.label(RichText::new(words).color(color(p.text_tertiary)));
                ui.add_space(8.0);
                let label = tr("Make states from its animations");
                let can = !clips.is_empty() && !playing;
                if glyph::button(ui, look, "plus", &label, "", can, true).clicked() {
                    let clips: Vec<&str> = clips.iter().map(String::as_str).collect();
                    actions.push(Action::SetStates(model, propose(&clips), false));
                }
            });
            return;
        }
        ui.add_space(4.0);
        let room = ui.available_rect_before_wrap();
        let split = room.right() - SIDE;
        let canvas = Rect::from_min_max(room.min, pos2(split - 12.0, room.bottom()));
        let side = Rect::from_min_max(pos2(split, room.top()), room.max);
        self.states_graph(ui, look, canvas, &mut states, now.as_deref(), &mut did);
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("states-side").max_rect(side));
        ui.set_clip_rect(side.expand(2.0));
        egui::ScrollArea::vertical()
            .id_salt("states-side-rows")
            .auto_shrink([false, false])
            .show(&mut ui, |ui| {
                ui.set_width(SIDE - 12.0);
                ui.spacing_mut().item_spacing.y = 5.0;
                if playing {
                    ui.disable();
                }
                match self.states.picked.clone() {
                    Picked::State(name) if states.states.contains_key(&name) => {
                        self.state_side(ui, look, &name, &mut states, &clips, &mut did);
                    }
                    Picked::Change(n) if n < states.changes.len() => {
                        self.change_side(ui, look, n, &mut states, &mut did);
                    }
                    _ => {
                        let words = tr("Pick a state or an arrow. Drag from the dot of a state to another to join them.");
                        ui.label(RichText::new(words).color(color(p.text_tertiary)));
                    }
                }
            });
        if did.changed && !playing {
            actions.push(Action::SetStates(model, states, did.dragging));
        }
        if did.ended {
            actions.push(Action::EndDrag);
        }
    }

    /// A group around the picked state, or an empty one under them all.
    fn new_group(&mut self, states: &mut States) {
        let new = free_name(states, tr("Group"));
        let low = lowest(states);
        let picked = match &self.states.picked {
            Picked::State(name) if states.states.contains_key(name) => Some(name.clone()),
            _ => None,
        };
        let home = picked.as_ref().and_then(|name| states.states.get(name));
        let group = State {
            group: Some(Group::default()),
            within: home.map(|s| s.within.clone()).unwrap_or_default(),
            at: home.map_or(orbe_math::Vec2::new(0.0, low + 36.0), |s| s.at),
            ..State::default()
        };
        let outer = group.within.clone();
        states.states.insert(new.clone(), group);
        if let Some(name) = picked {
            let begins = states.states.get(&outer).and_then(|s| s.group.as_ref());
            let begins = begins.is_some_and(|g| g.starts == name);
            states.put(&name, &new);
            let outer = states.states.get_mut(&outer).and_then(|s| s.group.as_mut());
            if let Some(outer) = outer.filter(|_| begins) {
                outer.starts.clone_from(&new);
            }
        }
        self.states.picked = Picked::State(new);
        self.states.reveal = true;
    }

    /// The boxes and the arrows.
    fn states_graph(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        canvas: Rect,
        states: &mut States,
        now: Option<&str>,
        did: &mut Did,
    ) {
        let p = &look.palette;
        let playing = self.play.is_some();
        let back = ui.interact(canvas, Id::unique("states-canvas"), Sense::click_and_drag());
        ui.painter().rect_filled(
            canvas,
            CornerRadius::same(layout::FIELD_RADIUS),
            color(p.surface_sunken),
        );
        let clip = ui.clip_rect();
        ui.set_clip_rect(canvas.intersect(clip));
        if back.dragged() {
            self.states.pan += back.drag_delta();
        }
        // What was just made is brought into view.
        if let (true, Picked::State(name)) = (self.states.reveal, &self.states.picked) {
            if let Some(rect) = places(states).get(name) {
                let rect = rect.translate(canvas.min.to_vec2() + vec2(24.0, 62.0));
                self.states.pan = within(rect, canvas.shrink(12.0), self.states.pan);
            }
        }
        self.states.reveal = false;
        let origin = canvas.min + vec2(24.0, 62.0) + self.states.pan;
        // The box that stands for all of them.
        let any_words = ui.painter().layout_no_wrap(
            tr("Any state"),
            FontId::new(12.0, look.medium.clone()),
            color(p.text_secondary),
        );
        let any_size = vec2(any_words.size().x + 30.0, 26.0);
        let any = Rect::from_min_size(origin - vec2(0.0, 44.0), any_size);
        let places = places(states);
        let place = |name: &str| {
            if name.is_empty() {
                return Some(any);
            }
            places.get(name).map(|r| r.translate(origin.to_vec2()))
        };
        let is_group = |name: &str, states: &States| {
            let state = states.states.get(name);
            state.is_some_and(|s| s.group.is_some())
        };
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let over = pointer.filter(|at| canvas.contains(*at));
        // The groups first, each after the one it is in, since what comes later is on top.
        let mut groups: Vec<String> = states.states.keys().cloned().collect();
        groups.retain(|name| is_group(name, states));
        groups.sort_by_key(|name| states.around(name).len());
        let boxes = states.states.keys().filter(|n| !groups.contains(n));
        let boxes = std::iter::once(String::new()).chain(boxes.cloned());
        let names: Vec<String> = groups.iter().cloned().chain(boxes).collect();
        let under = |at: Pos2| {
            names
                .iter()
                .rev()
                .find(|n| place(n).is_some_and(|r| r.expand(3.0).contains(at)))
                .cloned()
        };
        let mut moved = None;
        let mut dropped = None;
        // The group a state would go into if it were let go here.
        let home = |name: &str, at: Pos2, states: &States| {
            let around = states.around(name);
            let can =
                |g: &&String| !around.contains(&g.as_str()) && !states.around(g).contains(&name);
            let there = |g: &&String| place(g).is_some_and(|r| r.contains(at));
            groups.iter().rev().filter(can).find(there).cloned()
        };
        let mut clicked = None;
        for name in &groups {
            let Some(rect) = place(name) else { continue };
            let id = Id::unique(("states-box", name));
            let response = ui.interact(rect, id, Sense::click_and_drag());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            let picked = self.states.picked == Picked::State(name.clone());
            let lit = now.is_some_and(|n| states.around(n).contains(&name.as_str()));
            let into = self.states.into.as_ref() == Some(name);
            let round = CornerRadius::same(layout::CONTROL_RADIUS + 4);
            ui.painter()
                .rect_filled(rect, round, color(p.surface_raised).gamma_multiply(0.55));
            let edge = if picked || lit || into {
                Stroke::new(
                    if picked || into { 2.0 } else { 1.5 },
                    color(p.accent_default),
                )
            } else {
                Stroke::new(1.0, color(p.border_default))
            };
            ui.painter()
                .rect_stroke(rect, round, edge, egui::StrokeKind::Inside);
            let line = rect.top() + 17.0;
            let begins = begins(states, name);
            if begins {
                let mark = Rect::from_center_size(pos2(rect.left() + 17.0, line), vec2(11.0, 11.0));
                glyph::paint(ui, mark, "play", color(p.text_primary));
            }
            let words = ui
                .painter()
                .with_clip_rect(rect.shrink2(vec2(8.0, 0.0)).intersect(ui.clip_rect()));
            words.text(
                pos2(rect.left() + if begins { 28.0 } else { MARGIN }, line),
                Align2::LEFT_CENTER,
                name,
                FontId::new(13.0, look.strong.clone()),
                color(p.text_primary),
            );
            if states.inside(name).next().is_none() {
                words.text(
                    rect.center() + vec2(0.0, 10.0),
                    Align2::CENTER_CENTER,
                    tr("Drag states here"),
                    FontId::new(12.0, look.medium.clone()),
                    color(p.text_tertiary),
                );
            }
            if response.clicked() {
                clicked = Some(name.clone());
            }
            if !playing && response.dragged() {
                moved = Some((name.clone(), response.drag_delta()));
            }
            if response.drag_stopped() {
                dropped = Some(name.clone());
            }
            if !playing {
                self.dot(ui, look, rect, name);
            }
        }
        // The arrows, under the boxes.
        let mut nearest: Option<(usize, f32)> = None;
        let lines: Vec<Option<(Pos2, Pos2)>> = states
            .changes
            .iter()
            .map(|c| {
                // Between a group and what it holds there is no room for one.
                let holds = |a: &str, b: &str| states.around(a).contains(&b);
                let apart = !holds(&c.from, &c.to) && !holds(&c.to, &c.from);
                ends_of(place(&c.from)?, place(&c.to)?).filter(|_| apart)
            })
            .collect();
        let bare = |at: &Pos2| under(*at).is_none_or(|n| groups.contains(&n));
        if let Some(at) = over.filter(bare) {
            for (n, line) in lines.iter().enumerate() {
                let far = line.map_or(f32::MAX, |line| away(at, line));
                if far < 8.0 && nearest.is_none_or(|(_, best)| far < best) {
                    nearest = Some((n, far));
                }
            }
        }
        for (n, line) in lines.iter().enumerate() {
            let Some(line) = line else { continue };
            let picked = self.states.picked == Picked::Change(n);
            let ink = if picked {
                color(p.accent_default)
            } else if nearest.is_some_and(|(m, _)| m == n) {
                color(p.text_primary)
            } else {
                color(p.text_tertiary)
            };
            arrow(ui, *line, ink, if picked { 2.5 } else { 1.5 });
        }
        if back.clicked() {
            self.states.picked = nearest.map_or(Picked::Nothing, |(n, _)| Picked::Change(n));
        }
        if let Some(name) = clicked {
            self.states.typing = None;
            self.states.picked = nearest.map_or(Picked::State(name), |(n, _)| Picked::Change(n));
        }
        if nearest.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        // The arrow being drawn.
        if let (Some(from), Some(at)) = (&self.states.drawing, pointer) {
            if let Some(start) = place(from) {
                let line = (pos2(start.right(), start.center().y), at);
                if line.0.distance(line.1) > 8.0 {
                    arrow(ui, line, color(p.accent_default), 2.0);
                }
            }
        }
        for name in names.iter().filter(|n| !groups.contains(n)) {
            let Some(rect) = place(name) else {
                continue;
            };
            let id = Id::unique(("states-box", name));
            let response = ui.interact(rect, id, Sense::click_and_drag());
            let title = if name.is_empty() {
                tr("Any state")
            } else {
                name.clone()
            };
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &title));
            let picked = !name.is_empty() && self.states.picked == Picked::State(name.clone());
            let lit = now.is_some_and(|n| n == name);
            let [rest, over, _] = control_fills(p);
            // In light the fill of a control is that of the ground here, so a box is white instead.
            let fill = if response.hovered() {
                over
            } else if ui.visuals().dark_mode {
                rest
            } else {
                p.surface_panel
            };
            let round = CornerRadius::same(if name.is_empty() {
                13
            } else {
                layout::CONTROL_RADIUS
            });
            let fill = if lit { p.accent_default } else { fill };
            // Under it, since the fill of a control lets what is behind through.
            ui.painter()
                .rect_filled(rect, round, color(p.surface_panel));
            ui.painter().rect_filled(rect, round, color(fill));
            if picked {
                ui.painter().rect_stroke(
                    rect,
                    round,
                    Stroke::new(2.0, color(p.accent_default)),
                    egui::StrokeKind::Outside,
                );
            }
            let (strong, faint) = if lit {
                (color(p.text_on_accent), color(p.text_on_accent))
            } else {
                (color(p.text_primary), color(p.text_secondary))
            };
            let words = ui
                .painter()
                .with_clip_rect(rect.shrink2(vec2(8.0, 0.0)).intersect(ui.clip_rect()));
            if name.is_empty() {
                words.text(
                    pos2(rect.left() + 12.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    &title,
                    FontId::new(12.0, look.medium.clone()),
                    faint,
                );
            } else {
                let starts = begins(states, name);
                let left = rect.left() + if starts { 28.0 } else { 12.0 };
                let plays = states.states.get(name).map_or_else(String::new, |s| {
                    if let Some(n) = s.space.as_ref().map(|s| s.points.len() + 1) {
                        return tr("Mix of {n}").replace("{n}", &n.to_string());
                    }
                    match (s.clip.as_str(), s.mix.as_str()) {
                        ("", _) => tr("No animation"),
                        (clip, "") if clip == name => String::new(),
                        (clip, "") => clip.to_string(),
                        (clip, mix) => format!("{clip} + {mix}"),
                    }
                });
                // A state named after what it plays says it once.
                let line = if plays.is_empty() {
                    rect.center().y
                } else {
                    rect.top() + 15.0
                };
                if starts {
                    let mark =
                        Rect::from_center_size(pos2(rect.left() + 17.0, line), vec2(11.0, 11.0));
                    glyph::paint(ui, mark, "play", strong);
                }
                words.text(
                    pos2(left, line),
                    Align2::LEFT_CENTER,
                    &title,
                    FontId::new(13.0, look.strong.clone()),
                    strong,
                );
                words.text(
                    pos2(rect.left() + 12.0, rect.bottom() - 13.0),
                    Align2::LEFT_CENTER,
                    plays,
                    FontId::new(11.5, look.medium.clone()),
                    faint,
                );
            }
            if response.clicked() && !name.is_empty() {
                self.states.picked = Picked::State(name.clone());
                self.states.typing = None;
            }
            if !playing && !name.is_empty() && response.dragged() {
                moved = Some((name.clone(), response.drag_delta()));
            }
            if response.drag_stopped() && !name.is_empty() {
                dropped = Some(name.clone());
            }
            if !playing {
                self.dot(ui, look, rect, name);
            }
        }
        // An arrow let go over a state or a group joins it.
        if self.states.drawing.is_some() && !ui.input(|i| i.pointer.any_down()) {
            let from = self.states.drawing.take();
            let to = pointer.and_then(under).filter(|to| !to.is_empty());
            if let (Some(from), Some(to)) = (from, to) {
                self.join(states, &from, &to, did);
            }
        }
        self.states.into = None;
        if let Some((name, by)) = moved {
            self.states.into = pointer.and_then(|at| home(&name, at, states));
            shift(states, &name, by);
            did.changed |= by != egui::Vec2::ZERO;
            did.dragging = true;
        }
        if let Some(name) = dropped {
            did.ended = true;
            let into = pointer.and_then(|at| home(&name, at, states));
            if !playing && into.is_some_and(|group| states.put(&name, &group)) {
                did.changed = true;
                did.dragging = true;
            }
        }
        ui.set_clip_rect(clip);
    }

    /// The dot an arrow is drawn from, at the side of the box `name`.
    fn dot(&mut self, ui: &mut Ui, look: &Look, rect: Rect, name: &str) {
        let p = &look.palette;
        let dot = pos2(rect.right(), rect.center().y);
        let grab = Rect::from_center_size(dot, vec2(18.0, 18.0));
        let id = Id::unique(("states-box", name)).with("dot");
        let r = ui.interact(grab, id, Sense::click_and_drag());
        let r = r.on_hover_cursor(egui::CursorIcon::Crosshair);
        let ink = if r.hovered() || self.states.drawing.as_deref() == Some(name) {
            color(p.accent_default)
        } else {
            color(p.text_tertiary)
        };
        let size = if r.hovered() { 5.5 } else { 4.0 };
        ui.painter().circle_filled(dot, size, ink);
        if r.drag_started() {
            self.states.drawing = Some(name.to_string());
        }
    }

    /// Joins two states, or picks the way there is.
    fn join(&mut self, states: &mut States, from: &str, to: &str, did: &mut Did) {
        // A group is not joined to what it holds: that has nowhere else to come from.
        if states.around(from).contains(&to) || states.around(to).contains(&from) {
            return;
        }
        let there = |c: &Change| c.from == from && c.to == to;
        let at = states.changes.iter().position(there);
        let at = at.unwrap_or_else(|| {
            did.changed = true;
            let new = Change::new(from, to);
            // What holds in any state goes before the rest, as a jump does.
            if from.is_empty() {
                states.changes.insert(0, new);
                0
            } else {
                states.changes.push(new);
                states.changes.len() - 1
            }
        });
        self.states.picked = Picked::Change(at);
    }

    /// A name typed in `rect`; what it became when it is left.
    fn typed(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        id: Id,
        (was, hint): (&str, &str),
        rect: Rect,
    ) -> Option<String> {
        typed(ui, look, &mut self.states.typing, id, (was, hint), rect)
    }

    /// What the picked state plays.
    fn state_side(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        name: &str,
        states: &mut States,
        clips: &[String],
        did: &mut Did,
    ) {
        let id = Id::unique(("states-state", name));
        let at = row(ui, look, &tr("Name"));
        if let Some(new) = self.typed(ui, look, id.with("name"), (name, ""), at) {
            if states.rename(name, &new) {
                self.states.picked = Picked::State(new);
                did.changed = true;
                return;
            }
        }
        let is_first = begins(states, name);
        self.home_field(ui, look, id, name, states, did);
        let held: Vec<String> = states.inside(name).map(ToString::to_string).collect();
        let Some(state) = states.states.get_mut(name) else {
            return;
        };
        if let Some(group) = &mut state.group {
            let rows: Vec<(String, String)> = held.iter().map(|n| (n.clone(), n.clone())).collect();
            if !rows.is_empty() {
                let at = row(ui, look, &tr("Starts in"));
                if let Some(first) = pick_one(ui, look, &rows, &group.starts, at, id.with("starts"))
                {
                    group.starts = first;
                    did.changed = true;
                }
            }
            let at = row(ui, look, &tr("Remembers"));
            did.changed |= toggle(ui, look, &mut group.returns, at, id.with("returns"));
            ui.label(
                RichText::new(tr("Coming back, it goes on with the state it was last in."))
                    .size(12.0)
                    .color(color(look.palette.text_tertiary)),
            );
            self.state_buttons(ui, look, name, is_first, states, did);
            return;
        }
        let rows: Vec<(String, String)> = clips.iter().map(|c| (c.clone(), c.clone())).collect();
        // With a map, the animation is that of the dot that is picked.
        if state.space.is_none() {
            let at = row(ui, look, &tr("Animation"));
            if let Some(clip) = pick_one(ui, look, &rows, &state.clip, at, id.with("clip")) {
                state.clip = clip;
                did.changed = true;
            }
        }
        let at = row(ui, look, &tr("Repeats"));
        did.changed |= toggle(ui, look, &mut state.repeats, at, id.with("loop"));
        let at = row(ui, look, &tr("Speed"));
        did.number(number(
            ui,
            look,
            &mut state.speed,
            at,
            ((-100.0, 100.0), 0.01),
        ));
        let mut others = vec![(String::new(), tr("None"))];
        // No animation is called this.
        const SEVERAL: &str = "\n";
        others.push((SEVERAL.to_string(), tr("Several, over two values")));
        others.extend(rows);
        let at = row(ui, look, &tr("Mixed with"));
        let mix = if state.space.is_some() {
            SEVERAL
        } else {
            &state.mix
        };
        let mix = pick_one(ui, look, &others, mix, at, id.with("mix"));
        if mix.as_deref() == Some(SEVERAL) {
            if state.space.is_none() {
                state.space = Some(lay_out(&state.clip, clips));
                state.mix.clear();
                did.changed = true;
            }
        } else if let Some(mix) = mix {
            state.space = None;
            if state.mix_by.is_empty() {
                state.mix_by = "ground_speed".to_string();
                (state.mix_from, state.mix_to) = (1.5, 5.0);
            }
            state.mix = mix;
            did.changed = true;
        }
        if self.states.pad_of != name {
            self.states.pad = Pad {
                live: self.states.pad.live,
                ..Pad::default()
            };
            self.states.pad_of = name.to_string();
        }
        if let Some(space) = &mut state.space {
            let own = &mut state.clip;
            self.mix_side(ui, look, id.with("map"), (own, space), clips, did);
        }
        if !state.mix.is_empty() {
            let at = row(ui, look, &tr("By"));
            if let Some(by) = self.value_field(ui, look, id.with("by"), &state.mix_by, at) {
                state.mix_by = by;
                did.changed = true;
            }
            let at = row(ui, look, &tr("From, to"));
            let half = vec2((at.width() - 6.0) / 2.0, at.height());
            let one = Rect::from_min_size(at.min, half);
            let two = Rect::from_min_size(at.min + vec2(half.x + 6.0, 0.0), half);
            did.number(number(
                ui,
                look,
                &mut state.mix_from,
                one,
                ((-1.0e6, 1.0e6), 0.05),
            ));
            did.number(number(
                ui,
                look,
                &mut state.mix_to,
                two,
                ((-1.0e6, 1.0e6), 0.05),
            ));
        }
        self.state_buttons(ui, look, name, is_first, states, did);
    }

    /// Which group a state is in, when there is any it could be in.
    fn home_field(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        id: Id,
        name: &str,
        states: &mut States,
        did: &mut Did,
    ) {
        let groups = states.states.iter().filter(|(_, s)| s.group.is_some());
        let mut rows = vec![(String::new(), tr("Nothing"))];
        rows.extend(
            groups
                .filter(|(group, _)| !states.around(group).contains(&name))
                .map(|(group, _)| (group.clone(), group.clone())),
        );
        if rows.len() < 2 {
            return;
        }
        let was = states.states.get(name).map(|s| s.within.clone());
        let at = row(ui, look, &tr("Inside"));
        let was = was.unwrap_or_default();
        if let Some(group) = pick_one(ui, look, &rows, &was, at, id.with("within")) {
            // Out of a group it is put under it, where its frame no longer reaches.
            if group.is_empty() {
                if let Some(rect) = places(states).get(&was) {
                    let own = places(states).get(name).map_or(rect.min, |r| r.min);
                    shift(states, name, vec2(0.0, rect.bottom() + 24.0 - own.y));
                }
            }
            did.changed |= states.put(name, &group);
        }
    }

    /// What is done with a state or a group, and where it goes.
    fn state_buttons(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        name: &str,
        is_first: bool,
        states: &mut States,
        did: &mut Did,
    ) {
        let is_group = states.states.get(name).is_some_and(|s| s.group.is_some());
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let label = tr("Start here");
            if glyph::button(ui, look, "play", &label, "", !is_first, false).clicked() {
                let home = states.states.get(name).map(|s| s.within.clone());
                let home = home.and_then(|home| states.states.get_mut(&home));
                match home.and_then(|s| s.group.as_mut()) {
                    Some(group) => group.starts = name.to_string(),
                    None => states.start = name.to_string(),
                }
                did.changed = true;
            }
            let (icon, label, hint) = if is_group {
                ("ungroup", tr("Ungroup"), String::new())
            } else {
                ("delete", String::new(), tr("Delete state"))
            };
            if glyph::button(ui, look, icon, &label, &hint, true, false).clicked() {
                states.remove(name);
                self.states.picked = Picked::Nothing;
                did.changed = true;
            }
        });
        // The same as drawing an arrow, for who does not use the pointer.
        let others: Vec<String> = states
            .states
            .keys()
            .filter(|n| !states.around(name).contains(&n.as_str()))
            .filter(|n| !states.around(n).contains(&name))
            .cloned()
            .collect();
        let ways: Vec<(usize, String)> = states
            .changes
            .iter()
            .enumerate()
            .filter(|(_, c)| c.from == name)
            .map(|(n, c)| (n, format!("→  {}", c.to)))
            .collect();
        for (n, way) in ways {
            let label = RichText::new(way).font(FontId::new(12.5, look.medium.clone()));
            if ui.add(egui::Button::new(label).frame(false)).clicked() {
                self.states.picked = Picked::Change(n);
            }
        }
        let button = ui.horizontal(|ui| {
            let can = !others.is_empty() && states.states.contains_key(name);
            glyph::button(ui, look, "plus", &tr("Goes to…"), "", can, false)
        });
        let mut to = None;
        egui::Popup::menu(&button.inner).show(|ui| {
            ui.set_min_width(170.0);
            for other in &others {
                if ui.button(other).clicked() {
                    to = Some(other.clone());
                    ui.close();
                }
            }
        });
        if let Some(to) = to {
            self.join(states, name, &to, did);
        }
    }

    /// The value something goes by: one of those a character has, or the name of any other.
    pub(super) fn value_field(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        id: Id,
        was: &str,
        rect: Rect,
    ) -> Option<String> {
        let own = !GIVEN.contains(&was);
        let mut rows: Vec<(String, String)> = GIVEN
            .iter()
            .map(|v| (v.to_string(), value_name(v)))
            .collect();
        rows.push((String::from("\n"), tr("One of a script…")));
        if own {
            // The arrow of the list stays beside the name.
            let list = Rect::from_min_max(pos2(rect.right() - 26.0, rect.top()), rect.max);
            let field = Rect::from_min_max(rect.min, pos2(list.left() - 4.0, rect.bottom()));
            let hint = tr("Property name");
            let typed = self.typed(ui, look, id.with("name"), (was, &hint), field);
            let picked = pick_one(ui, look, &rows, "", list, id);
            return picked.filter(|p| p != "\n").or(typed);
        }
        let picked = pick_one(ui, look, &rows, was, rect, id)?;
        Some(if picked == "\n" { tr("value") } else { picked })
    }

    /// When and how the picked change happens.
    fn change_side(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        n: usize,
        states: &mut States,
        did: &mut Did,
    ) {
        let id = Id::unique(("states-change", n));
        let p = &look.palette;
        let Some(change) = states.changes.get_mut(n) else {
            return;
        };
        let from = if change.from.is_empty() {
            tr("Any state")
        } else {
            change.from.clone()
        };
        ui.label(
            RichText::new(format!("{from}  →  {}", change.to))
                .font(FontId::new(13.0, look.strong.clone())),
        );
        if change.when.is_empty() && !change.at_end {
            let words =
                tr("It never happens by itself: give it a condition or let it wait for the end.");
            ui.label(
                RichText::new(words)
                    .size(12.0)
                    .color(color(p.text_tertiary)),
            );
        }
        let mut gone = None;
        for (k, test) in change.when.iter_mut().enumerate() {
            let id = id.with(k);
            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
            let cross = Rect::from_min_max(pos2(line.right() - 22.0, line.top()), line.max);
            let value = Rect::from_min_max(line.min, pos2(cross.left() - 4.0, line.bottom()));
            if let Some(v) = self.value_field(ui, look, id.with("value"), &test.value, value) {
                // What a floor or a speed is asked is not the same.
                test.is = match v.as_str() {
                    "ground_speed" | "forward_speed" | "side_speed" | "rise_speed" => Ask::Over,
                    _ => Ask::On,
                };
                test.value = v;
                did.changed = true;
            }
            let r = ui.interact(cross, id.with("cross"), Sense::click());
            let ink = if r.hovered() {
                p.text_primary
            } else {
                p.text_tertiary
            };
            let mark = Rect::from_center_size(cross.center(), vec2(12.0, 12.0));
            glyph::paint(ui, mark, "close", color(ink));
            r.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Remove condition"))
            });
            if r.on_hover_text(tr("Remove condition")).clicked() {
                gone = Some(k);
            }
            let at = row(ui, look, "");
            let at = Rect::from_min_max(pos2(value.left() + 16.0, at.top()), at.max);
            let half = Rect::from_min_max(at.min, pos2(at.left() + 120.0, at.bottom()));
            let rows: Vec<(String, String)> = Ask::ALL
                .iter()
                .map(|a| (a.word().to_string(), ask_name(*a)))
                .collect();
            let picked = pick_one(ui, look, &rows, test.is.word(), half, id.with("ask"));
            if let Some(ask) = picked.and_then(|word| Ask::of(&word)) {
                test.is = ask;
                did.changed = true;
            }
            if test.is.compares() {
                let rest = Rect::from_min_max(
                    pos2(half.right() + 6.0, at.top()),
                    pos2(value.right(), at.bottom()),
                );
                did.number(number(
                    ui,
                    look,
                    &mut test.than,
                    rest,
                    ((-1.0e6, 1.0e6), 0.05),
                ));
            }
        }
        if let Some(k) = gone {
            change.when.remove(k);
            did.changed = true;
        }
        if glyph::button(ui, look, "plus", &tr("Condition"), "", true, false).clicked() {
            change.when.extend(asks("ground_speed", Ask::Over, 0.2));
            did.changed = true;
        }
        ui.add_space(2.0);
        let at = row(ui, look, &tr("At its end"));
        did.changed |= toggle(ui, look, &mut change.at_end, at, id.with("end"));
        let at = row(ui, look, &tr("Cross-fade (s)"));
        did.number(number(ui, look, &mut change.fade, at, ((0.0, 10.0), 0.01)));
        let at = row(ui, look, &tr("Keeps step"));
        did.changed |= toggle(ui, look, &mut change.in_step, at, id.with("step"));
        ui.add_space(4.0);
        if glyph::button(ui, look, "delete", &tr("Delete arrow"), "", true, false).clicked() {
            states.changes.remove(n);
            self.states.picked = Picked::Nothing;
            did.changed = true;
        }
    }
}

/// The properties of a model with `states`: its first one shows while the scene is edited.
pub(super) fn written(states: &States) -> Vec<(&'static str, Variant)> {
    let first = states.first();
    let first = first.and_then(|name| states.entered(name, &BTreeMap::new()));
    let first = first.and_then(|name| states.states.get(name));
    let clip = first.map(|s| s.clip.clone()).unwrap_or_default();
    vec![
        (STATES, states.write()),
        ("model_animation", Variant::Str(clip)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_gets_its_ways_from_the_names_of_its_animations() {
        let all = ["reposo", "andar", "correr", "Jump_Start", "saludar"];
        let states = propose(&all);
        assert_eq!(states.states.len(), 5);
        assert_eq!(states.first(), Some("reposo"));
        assert!(!states.states["Jump_Start"].repeats);
        let has = |from: &str, to: &str| {
            let is = |c: &&Change| c.from == from && c.to == to;
            states.changes.iter().filter(is).count() == 1
        };
        for (from, to) in [
            ("", "Jump_Start"),
            ("Jump_Start", "reposo"),
            ("reposo", "andar"),
            ("andar", "reposo"),
            ("andar", "correr"),
            ("correr", "andar"),
        ] {
            assert!(has(from, to), "{from} {to}");
        }
        assert_eq!(States::read(&states.write()), Some(states));
    }

    #[test]
    fn animations_with_other_names_get_a_state_each_and_no_ways() {
        let states = propose(&["", "spin", "open"]);
        assert_eq!(states.states.len(), 2);
        assert!(states.changes.is_empty());
        assert!(propose(&[]).first().is_none());
    }

    #[test]
    fn what_is_made_is_brought_into_view() {
        let rect = |x, y| Rect::from_min_size(pos2(x, y), BOX);
        let canvas = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 200.0));
        let pan = vec2(-300.0, 0.0);
        let there = |x, y| rect(x, y).translate(within(rect(x, y), canvas, pan));
        assert_eq!(there(350.0, 20.0), rect(50.0, 20.0));
        assert_eq!(there(0.0, 20.0), rect(0.0, 20.0));
        assert_eq!(there(0.0, 500.0).bottom(), 200.0);
    }

    #[test]
    fn a_group_is_as_large_as_what_it_holds_and_moves_it_along() {
        let mut states = propose(&["idle", "walk", "run"]);
        let group = |at| State {
            group: Some(Group::default()),
            at,
            ..State::default()
        };
        let far = orbe_math::Vec2::new(0.0, 400.0);
        states.states.insert("ground".into(), group(far));
        states.states.insert("all".into(), group(far));
        assert_eq!(places(&states)["ground"].size(), EMPTY);
        assert!(states.put("idle", "ground") && states.put("walk", "ground"));
        assert!(states.put("ground", "all"));
        let at = places(&states);
        assert!(at["ground"].contains_rect(at["idle"].union(at["walk"])));
        assert!(!at["ground"].intersects(at["run"].shrink(1.0)) || at["run"].left() > 300.0);
        assert!(at["all"].contains_rect(at["ground"]));
        assert_eq!(states.first(), Some("all"));
        assert!(begins(&states, "idle") && begins(&states, "all") && !begins(&states, "walk"));
        // It is shown at rest in the state it leads to.
        let clip = written(&states).pop().unwrap().1;
        assert_eq!(clip, Variant::Str("idle".into()));
        shift(&mut states, "all", vec2(10.0, -5.0));
        let then = places(&states);
        for name in ["idle", "walk", "ground", "all"] {
            assert_eq!(then[name], at[name].translate(vec2(10.0, -5.0)), "{name}");
        }
        assert_eq!(then["run"], at["run"]);
    }

    #[test]
    fn arrows_there_and_back_do_not_cover_each_other() {
        let a = Rect::from_min_size(pos2(0.0, 0.0), BOX);
        let b = Rect::from_min_size(pos2(300.0, 0.0), BOX);
        let (go, back) = (ends_of(a, b).unwrap(), ends_of(b, a).unwrap());
        assert!((go.0.y - back.0.y).abs() > 10.0);
        assert!((go.0.x - BOX.x).abs() < 0.01 && (go.1.x - 300.0).abs() < 0.01);
        assert!(ends_of(a, a).is_none());
        assert!(ends_of(a, a.translate(vec2(10.0, 0.0))).is_none());
        assert!(away(pos2(200.0, 40.0), go) < away(pos2(200.0, 60.0), go));
    }
}
