// SPDX-License-Identifier: MIT
//! The mixing desk under the view: a strip for each sound bus with its fader and how loud it is
//! right now, and beside them what the picked one goes into and through. What is changed is heard
//! at once and kept in the project; muting and listening to a bus alone are only for listening.

use super::states::{number, row, typed};
use super::{assets, Action, Dock, Studio};
use crate::glyph;
use crate::i18n::tr;
use crate::inspector::{drag, pick_one, toggle};
use egui::{
    pos2, vec2, Align2, CornerRadius, FontId, Id, Key, Pos2, Rect, RichText, Sense, Stroke, Ui,
};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::{color, control_fills};
use orbe_core::Variant;
use orbe_project::MAX_BUSES;
use orbe_speaker::{from_db, meter, to_db, Bus, Effect, Param, Unit};
use orbe_speaker::{MASTER, MAX_EFFECTS, MAX_VOLUME};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The size a strip has, but for its height, and the room between two.
const STRIP: f32 = 88.0;
const GAP: f32 = 6.0;
const SIDE: f32 = 300.0;
/// The quietest a meter shows, in decibels.
const QUIET: f32 = -60.0;
/// Over this many decibels a meter warns.
const HOT: f32 = -6.0;
/// How much of its height a meter falls in a second.
const FALL: f32 = 0.9;
/// How long a meter remembers that it went over the top, in seconds.
const OVER: f64 = 1.5;
/// Below this a fader says the bus is silent, in decibels.
const SILENT: f32 = -80.0;
/// How many changes can be undone.
const MOST_PAST: usize = 64;
/// How long the sound output of a sound listened to in the editor is kept in silence, in seconds.
const LINGER: f64 = 2.0;

/// What a meter shows: how full it is, and when it last went over the top.
#[derive(Clone, Copy, Default)]
struct Needle {
    full: f32,
    over: Option<f64>,
}

/// What the mixer remembers.
#[derive(Default)]
pub(crate) struct Mixer {
    pub(crate) open: bool,
    /// The bus whose effects are shown; the master one when there is no such bus.
    pub(crate) picked: String,
    /// The buses listened to on their own, and those kept quiet.
    pub(crate) only: Vec<String>,
    pub(crate) muted: Vec<String>,
    needles: BTreeMap<String, [Needle; 2]>,
    /// The buses before each change, the last one at the end.
    past: Vec<Vec<Bus>>,
    /// The buses before the change that is being made.
    before: Option<Vec<Bus>>,
    typing: Option<(Id, String)>,
    /// The buses the sounds of the scene play on, and the scene they were looked up in.
    named: Vec<String>,
    named_at: Option<u64>,
    /// When something was last heard.
    heard: f64,
}

/// The buses of a project as the mixer shows them: the master one first, and those that sounds
/// play on without the project saying anything of them last.
pub(crate) fn desk(buses: &[Bus], named: &[String]) -> Vec<Bus> {
    let mut all: Vec<Bus> = buses.to_vec();
    let master = match all.iter().position(|b| b.name == MASTER) {
        Some(at) => all.remove(at),
        None => Bus::new(MASTER),
    };
    all.insert(0, master);
    for name in named {
        if Bus::is_name(name) && !all.iter().any(|b| b.name == *name) {
            all.push(Bus::new(name));
        }
    }
    all
}

/// The buses of `desk` a project keeps: those it had, and those that are no longer as they come.
fn kept(desk: Vec<Bus>, had: &[Bus]) -> Vec<Bus> {
    let mut kept: Vec<Bus> = desk
        .into_iter()
        .filter(|b| had.iter().any(|h| h.name == b.name) || *b != Bus::new(&b.name))
        .collect();
    kept.truncate(MAX_BUSES);
    kept
}

/// Whether what plays on `from` goes through `to`.
fn goes_through(desk: &[Bus], from: &str, to: &str) -> bool {
    let mut at = from;
    for _ in 0..=desk.len() {
        if at == to {
            return true;
        }
        match desk.iter().find(|b| b.name == at) {
            Some(bus) if !bus.into.is_empty() => at = &bus.into,
            _ => return to == MASTER,
        }
    }
    false
}

/// Calls the bus `was` by another name, in all the others too. Whether it could be.
fn rename(desk: &mut [Bus], was: &str, name: &str) -> bool {
    if was == MASTER || !Bus::is_name(name) || desk.iter().any(|b| b.name == name) {
        return false;
    }
    for bus in desk {
        let others = bus.effects.iter_mut().map(|unit| &mut unit.by);
        for called in others.chain([&mut bus.into, &mut bus.name]) {
            if called == was {
                *called = name.to_string();
            }
        }
    }
    true
}

/// Takes the bus `name` away: what went into it goes where it did.
fn remove(desk: &mut Vec<Bus>, name: &str) {
    let Some(at) = desk.iter().position(|b| b.name == name && name != MASTER) else {
        return;
    };
    let gone = desk.remove(at);
    for bus in desk {
        if bus.into == name {
            bus.into = gone.into.clone();
        }
        for unit in &mut bus.effects {
            if unit.by == name {
                unit.by.clear();
            }
        }
    }
}

/// A name no bus has: those that games use most come first.
fn free_name(desk: &[Bus]) -> String {
    ["Music", "Effects", "Voices"]
        .into_iter()
        .map(str::to_string)
        .chain((1..).map(|n| format!("Bus{n}")))
        .find(|name| !desk.iter().any(|b| b.name == *name))
        .unwrap_or_default()
}

/// How far up its way the fader of a volume is, and the volume it has there: the finer steps are
/// around where a bus is as loud as its sounds.
fn up(volume: f32) -> f32 {
    (volume.max(0.0) / MAX_VOLUME).cbrt().min(1.0)
}

fn volume_at(up: f32) -> f32 {
    MAX_VOLUME * up.clamp(0.0, 1.0).powi(3)
}

/// A volume in words.
fn loudness(volume: f32) -> String {
    let db = to_db(volume);
    if db <= SILENT {
        "−∞ dB".into()
    } else {
        // No minus before a zero.
        let db = if db.abs() < 0.05 { 0.0 } else { db };
        format!("{db:.1} dB").replace('-', "−")
    }
}

/// The name of an effect for a person.
fn effect_name(effect: Effect) -> String {
    tr(match effect {
        Effect::LowPass => "Low pass",
        Effect::HighPass => "High pass",
        Effect::Equalizer => "Equalizer",
        Effect::Compressor => "Compressor",
        Effect::Limiter => "Limiter",
        Effect::Distortion => "Distortion",
        Effect::Chorus => "Chorus",
        Effect::Echo => "Echo",
        Effect::Reverb => "Reverb",
    })
}

/// The name of a number of an effect for a person.
fn param_name(name: &str) -> String {
    tr(match name {
        "frequency" => "Frequency",
        "resonance" => "Resonance",
        "bass" => "Bass",
        "middle" => "Middle tones",
        "treble" => "Treble",
        "threshold" => "Threshold",
        "ratio" => "Ratio",
        "attack" => "Attack",
        "release" => "Release",
        "gain" => "Gain",
        "ceiling" => "Ceiling",
        "drive" => "Drive",
        "mix" => "Amount",
        "depth" => "Swing",
        "rate" => "Rate",
        "time" => "Time",
        "repeats" => "Repetitions",
        "size" => "Size",
        _ => "Muffling",
    })
}

/// How a number is shown: what it is multiplied by, what follows it and whether it is whole.
fn shown(param: &Param) -> (f64, &'static str, bool) {
    match param.unit {
        "Hz" if param.most > 100.0 => (1.0, " Hz", true),
        "Hz" => (1.0, " Hz", false),
        "dB" => (1.0, " dB", false),
        "ms" => (1.0, " ms", true),
        "s" => (1000.0, " ms", true),
        _ if param.most <= 1.0 => (100.0, " %", true),
        _ => (1.0, "", false),
    }
}

/// Where the names of the buses are left for the inspector to offer.
fn names_id() -> Id {
    Id::unique("orbe-bus-names")
}

/// The buses a sound can play on, besides the master one.
pub(crate) fn names(ctx: &egui::Context) -> Vec<String> {
    ctx.data(|d| d.get_temp(names_id())).unwrap_or_default()
}

/// A small square button that stays pressed. Whether it was pressed now.
fn stay(ui: &mut Ui, look: &Look, rect: Rect, icon: &str, hint: &str, on: Option<Tint>) -> bool {
    let p = &look.palette;
    let response = ui.interact(rect, ui.scope_id().with((icon, "stay")), Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on.is_some(), hint));
    let [rest, over, _] = control_fills(p);
    let (fill, ink) = match on {
        Some(Tint::Accent) => (p.accent_default, p.text_on_accent),
        Some(Tint::Danger) => (p.status_danger_bg, p.status_danger_fg),
        None if response.hovered() => (over, p.text_primary),
        None => (rest, p.text_secondary),
    };
    let rounding = CornerRadius::same(layout::CONTROL_RADIUS);
    ui.painter().rect_filled(rect, rounding, color(fill));
    let icon_rect = Rect::from_center_size(rect.center(), vec2(14.0, 14.0));
    glyph::paint(ui, icon_rect, icon, color(ink));
    response.on_hover_text(hint).clicked()
}

#[derive(Clone, Copy)]
enum Tint {
    Accent,
    Danger,
}

/// Draws a fader and moves it. Whether the volume changed.
fn fader(ui: &mut Ui, look: &Look, rect: Rect, name: &str, volume: &mut f32) -> bool {
    let p = &look.palette;
    let response = ui.interact(rect, ui.scope_id().with("fader"), Sense::click_and_drag());
    let was = *volume;
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::Slider, true, name);
        info.value = Some(f64::from(to_db(was)));
        info
    });
    let way = rect.shrink2(vec2(0.0, 8.0));
    let y = |volume: f32| egui::lerp(way.bottom()..=way.top(), up(volume));
    let knob = |volume: f32| Rect::from_center_size(pos2(rect.center().x, y(volume)), KNOB);
    if response.is_pointer_button_down_on() {
        if let Some(at) = response.interact_pointer_pos() {
            let held = ui.scope_id().with("held");
            // Taken by its knob it does not jump; taken anywhere else it comes to the pointer.
            let off = if ui.input(|i| i.pointer.primary_pressed()) {
                let knob = knob(*volume);
                let off = if knob.expand(3.0).contains(at) {
                    knob.center().y - at.y
                } else {
                    0.0
                };
                ui.data_mut(|d| d.insert_temp(held, off));
                off
            } else {
                ui.data(|d| d.get_temp(held)).unwrap_or(0.0)
            };
            let share = (way.bottom() - at.y - off) / way.height().max(1.0);
            let new = volume_at(share);
            // It stays a little where the bus is as loud as its sounds.
            *volume = if to_db(new).abs() < 0.4 { 1.0 } else { new };
        }
    }
    if response.double_clicked() {
        *volume = 1.0;
    }
    if response.has_focus() {
        let steps =
            ui.input(|i| i.num_presses(Key::ArrowUp) as f32 - i.num_presses(Key::ArrowDown) as f32);
        if steps != 0.0 {
            *volume = from_db(to_db(*volume).max(QUIET) + steps).min(MAX_VOLUME);
        }
    }
    let x = rect.center().x;
    let painter = ui.painter();
    for db in [12.0, 6.0, 0.0, -6.0, -12.0, -24.0] {
        let at = y(from_db(db));
        let long = if db == 0.0 { 9.0 } else { 5.0 };
        let ink = if db == 0.0 {
            p.text_tertiary
        } else {
            p.border_default
        };
        painter.hline(x - 5.0 - long..=x - 5.0, at, Stroke::new(1.0, color(ink)));
    }
    let slot = Rect::from_center_size(way.center(), vec2(4.0, way.height()));
    painter.rect_filled(slot, 2.0, color(p.control_track));
    let filled = Rect::from_min_max(pos2(slot.left(), y(*volume)), slot.max);
    painter.rect_filled(filled, 2.0, color(p.text_tertiary));
    let knob = knob(*volume);
    let ink = if response.hovered() || response.dragged() || response.has_focus() {
        p.text_primary
    } else {
        p.text_secondary
    };
    painter.rect_filled(knob, 4.0, color(ink));
    painter.hline(
        knob.x_range().shrink(5.0),
        knob.center().y,
        Stroke::new(1.5, color(p.surface_panel)),
    );
    *volume != was
}

const KNOB: egui::Vec2 = vec2(26.0, 12.0);

/// Draws how loud a side of a bus is.
fn draw_needle(ui: &Ui, look: &Look, rect: Rect, needle: Needle, now: f64) {
    let p = &look.palette;
    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, color(p.control_track).gamma_multiply(0.45));
    let y = |full: f32| egui::lerp(rect.bottom()..=rect.top(), full);
    let hot = meter(from_db(HOT), QUIET);
    if needle.full > 0.0 {
        let top = pos2(rect.left(), y(needle.full.min(hot)));
        painter.rect_filled(
            Rect::from_min_max(top, rect.max),
            2.0,
            color(p.accent_default),
        );
    }
    let over = needle.over.is_some_and(|at| now - at < OVER);
    let full = if over { 1.0 } else { needle.full };
    if full > hot {
        let part = Rect::from_min_max(pos2(rect.left(), y(full)), pos2(rect.right(), y(hot) - 1.0));
        painter.rect_filled(part, 2.0, color(p.status_danger_fg));
    }
}

impl Mixer {
    /// Takes in how loud the buses are `now`, `dt` seconds after the last time.
    fn hear(&mut self, levels: orbe_speaker::Levels, dt: f32, now: f64) {
        for sides in self.needles.values_mut() {
            for needle in sides {
                needle.full = (needle.full - FALL * dt).max(0.0);
            }
        }
        for (name, peaks) in levels {
            let sides = self.needles.entry(name).or_default();
            for (needle, peak) in sides.iter_mut().zip(peaks) {
                needle.full = needle.full.max(meter(peak, QUIET));
                if peak > 1.0 {
                    needle.over = Some(now);
                }
            }
        }
        let moves = |n: &Needle| n.full > 0.0 || n.over.is_some_and(|at| now - at < OVER);
        self.needles.retain(|_, sides| sides.iter().any(moves));
        if !self.needles.is_empty() {
            self.heard = now;
        }
    }

    /// Turns the listening to `name` on or off in one of the two lists.
    fn flip(list: &mut Vec<String>, name: &str) {
        match list.iter().position(|n| n == name) {
            Some(at) => {
                list.remove(at);
            }
            None => list.push(name.to_string()),
        }
    }
}

impl Studio {
    /// Tells the sound output which buses are to be heard.
    pub(super) fn hear_only(&self) {
        if let Some(speaker) = &self.speaker {
            speaker.listen(self.mixer.only.clone(), self.mixer.muted.clone());
        }
    }

    /// The buses as the mixer shows them.
    pub(crate) fn desk(&self) -> Vec<Bus> {
        desk(&self.project.buses, &self.mixer.named)
    }

    /// Looks up the buses the scene's sounds name, and leaves the names for the inspector.
    pub(super) fn note_buses(&mut self, ctx: &egui::Context) {
        let at = self.editor.revision();
        if self.mixer.named_at != Some(at) {
            self.mixer.named_at = Some(at);
            let tree = self.editor.tree();
            let mut named: Vec<String> = tree
                .subtree(tree.root())
                .into_iter()
                .filter_map(|h| match tree.property(h, "bus") {
                    Some(Variant::Str(name)) if !name.is_empty() => Some(name.clone()),
                    _ => None,
                })
                .collect();
            named.sort();
            named.dedup();
            self.mixer.named = named;
        }
        let names: Vec<String> = self.desk().into_iter().skip(1).map(|b| b.name).collect();
        ctx.data_mut(|d| d.insert_temp(names_id(), names));
    }

    /// Puts other buses in the project, heard at once.
    pub(crate) fn change_desk(&mut self, buses: Vec<Bus>) {
        let was = std::mem::take(&mut self.project.buses);
        let news = desk(&buses, &[]);
        let old = desk(&was, &[]);
        let gone = old
            .iter()
            .filter(|b| !news.iter().any(|n| n.name == b.name));
        let changed: Vec<Bus> = news
            .iter()
            .filter(|b| !old.contains(b))
            .cloned()
            .chain(gone.map(|b| Bus::new(&b.name)))
            .collect();
        match (&mut self.play, &self.speaker) {
            (Some(play), _) => play.set_buses(&changed),
            (None, Some(speaker)) => {
                for bus in changed {
                    speaker.set_bus(bus);
                }
            }
            _ => {}
        }
        self.project.buses = buses;
        if self.mixer.before.is_none() {
            self.mixer.before = Some(was);
        }
    }

    /// Ends the change being made: it can be undone, and the project's file has it.
    pub(crate) fn end_desk_change(&mut self) {
        let Some(before) = self.mixer.before.take() else {
            return;
        };
        if before == self.project.buses {
            return;
        }
        self.mixer.past.push(before);
        if self.mixer.past.len() > MOST_PAST {
            self.mixer.past.remove(0);
        }
        self.keep_desk();
    }

    /// Writes the project's file.
    fn keep_desk(&mut self) {
        let scene = PathBuf::from(self.path_text.trim());
        let root = assets::project_root(&scene).filter(|_| !scene.as_os_str().is_empty());
        let problem = match root {
            Some(root) => self.project.save(&root).err().map(|e| e.to_string()),
            None => Some(tr("Save the scene first, so the project has a folder")),
        };
        if let Some(problem) = problem {
            self.status = Some((problem, true));
        }
    }

    /// Takes the last change to the buses back.
    pub(crate) fn undo_desk(&mut self) {
        self.end_desk_change();
        if let Some(past) = self.mixer.past.pop() {
            self.change_desk(past);
            self.mixer.before = None;
            self.keep_desk();
        }
    }

    /// Hears how loud the buses are, and lets go of the sound output of a sound that was listened
    /// to in the editor once it is over.
    fn hear_desk(&mut self, ui: &Ui) {
        let (now, dt) = ui.input(|i| (i.time, i.stable_dt.min(0.1)));
        let levels = self.speaker.as_ref().map(|s| s.levels());
        self.mixer.hear(levels.unwrap_or_default(), dt, now);
        if self.speaker.is_some() && self.play.is_none() && now - self.mixer.heard > LINGER {
            self.speaker = None;
        }
        if self.speaker.is_some() || !self.mixer.needles.is_empty() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        }
    }

    /// Gives a sound that is about to be listened to the time to start.
    pub(super) fn expect_sound(&mut self) {
        self.mixer.heard = self.ctx.input(|i| i.time);
    }

    /// The mixer panel.
    pub(super) fn mixer_panel(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        self.hear_desk(ui);
        let mut desk = self.desk();
        let was = desk.clone();
        let had = self.project.buses.clone();
        if !desk.iter().any(|b| b.name == self.mixer.picked) {
            self.mixer.picked = MASTER.to_string();
        }
        let mut undo = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Mixer")).font(FontId::new(13.5, look.strong.clone())));
            let room = desk.len() < MAX_BUSES;
            if glyph::button(ui, look, "plus", &tr("Add bus"), "", room, false).clicked() {
                let name = free_name(&desk);
                desk.push(Bus::new(&name));
                self.mixer.picked = name;
            }
            let can = !self.mixer.past.is_empty();
            undo = glyph::button(ui, look, "undo", "", &tr("Undo"), can, false).clicked();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if glyph::button(ui, look, "close", "", &tr("Close"), true, false).clicked() {
                    actions.push(Action::Dock(Dock::Mixer));
                }
            });
        });
        ui.add_space(6.0);
        let room = ui.available_rect_before_wrap();
        let split = room.right() - SIDE;
        let strips = Rect::from_min_max(room.min, pos2(split - 14.0, room.bottom()));
        let side = Rect::from_min_max(pos2(split, room.top()), room.max);
        self.strips(ui, look, strips, &mut desk);
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("mixer-side").max_rect(side));
        ui.set_clip_rect(side.expand(2.0));
        egui::ScrollArea::vertical()
            .id_salt("mixer-side-rows")
            .auto_shrink([false, false])
            .show(&mut ui, |ui| {
                ui.set_width(SIDE - 12.0);
                ui.spacing_mut().item_spacing.y = 5.0;
                self.bus_side(ui, look, &mut desk, &had);
            });
        if desk != was {
            // One just added is kept even while it changes nothing.
            let mut had = had;
            for bus in &desk {
                if !was.iter().any(|b| b.name == bus.name) {
                    had.push(bus.clone());
                }
            }
            self.change_desk(kept(desk, &had));
        }
        if undo {
            self.undo_desk();
        } else if self.mixer.before.is_some() && !ui.input(|i| i.pointer.any_down()) {
            self.end_desk_change();
        }
    }

    /// The strips of all the buses, side by side in `rect`.
    fn strips(&mut self, ui: &mut Ui, look: &Look, rect: Rect, desk: &mut [Bus]) {
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("strips").max_rect(rect));
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        egui::ScrollArea::horizontal()
            .id_salt("mixer-strips")
            .auto_shrink([false, false])
            .show(&mut ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    let height = rect.height();
                    for bus in desk.iter_mut() {
                        let (at, _) = ui.allocate_exact_size(vec2(STRIP, height), Sense::hover());
                        let id = Id::unique(("mixer-strip", &bus.name));
                        let builder = egui::UiBuilder::new().scope_id(id).max_rect(at);
                        let mut ui = ui.new_child(builder);
                        self.strip(&mut ui, look, at, bus);
                    }
                });
            });
    }

    /// One bus: its name, where it goes, its fader, its meters, and whether it is heard.
    fn strip(&mut self, ui: &mut Ui, look: &Look, rect: Rect, bus: &mut Bus) {
        let p = &look.palette;
        let name = bus.name.clone();
        let picked = self.mixer.picked == name;
        let response = ui.interact(rect, ui.scope_id().with("strip"), Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Tab, true, picked, name.as_str())
        });
        if response.clicked() {
            self.mixer.picked = name.clone();
        }
        let [rest, over, _] = control_fills(p);
        let fill = if picked {
            color(p.control_bg_hover)
        } else if response.hovered() {
            color(over)
        } else {
            color(rest).gamma_multiply(0.6)
        };
        let rounding = CornerRadius::same(layout::CONTROL_RADIUS);
        ui.painter().rect_filled(rect, rounding, fill);
        let inner = rect.shrink2(vec2(10.0, 8.0));
        let line = |ui: &Ui, at: Pos2, words: String, size: f32, ink| {
            let font = FontId::new(size, look.medium.clone());
            let mut job = egui::text::LayoutJob::simple_singleline(words, font, ink);
            job.wrap = egui::text::TextWrapping::truncate_at_width(inner.width());
            let galley = ui.painter().layout_job(job);
            ui.painter().galley(at, galley, ink);
        };
        let quiet = self.mixer.muted.contains(&name);
        let ink = if quiet {
            p.text_tertiary
        } else {
            p.text_primary
        };
        line(ui, inner.min, name.clone(), 12.5, color(ink));
        let mut under = if name == MASTER {
            String::new()
        } else if bus.into.is_empty() {
            format!("→ {MASTER}")
        } else {
            format!("→ {}", bus.into)
        };
        let working = bus.effects.iter().filter(|unit| !unit.off).count();
        if working > 0 {
            under = format!("{working} fx {under}");
        }
        let at = inner.min + vec2(0.0, 17.0);
        line(ui, at, under, 11.0, color(p.text_tertiary));
        let buttons = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 24.0), inner.max);
        let reading = buttons.top() - 20.0;
        let way = Rect::from_min_max(inner.min + vec2(0.0, 36.0), pos2(inner.right(), reading));
        let slot = Rect::from_min_max(way.min, pos2(way.left() + 44.0, way.bottom()));
        fader(ui, look, slot, &name, &mut bus.volume);
        let now = ui.input(|i| i.time);
        let sides = self.mixer.needles.get(&name).copied().unwrap_or_default();
        for (i, needle) in sides.into_iter().enumerate() {
            let left = way.right() - 15.0 + i as f32 * 8.0;
            let min = pos2(left, way.top() + 8.0);
            let bar = Rect::from_min_max(min, pos2(left + 6.0, way.bottom() - 8.0));
            draw_needle(ui, look, bar, needle, now);
        }
        ui.painter().text(
            pos2(inner.center().x, reading + 8.0),
            Align2::CENTER_CENTER,
            loudness(bus.volume),
            FontId::new(11.5, look.medium.clone()),
            color(p.text_secondary),
        );
        let wide = (buttons.width() - 6.0) / 2.0;
        let mute = Rect::from_min_size(buttons.min, vec2(wide, 24.0));
        let mut listens = false;
        let on = quiet.then_some(Tint::Danger);
        if stay(ui, look, mute, "mute", &tr("Mute"), on) {
            Mixer::flip(&mut self.mixer.muted, &name);
            listens = true;
        }
        if name != MASTER {
            let alone = mute.translate(vec2(wide + 6.0, 0.0));
            let on = self.mixer.only.contains(&name).then_some(Tint::Accent);
            if stay(ui, look, alone, "headphones", &tr("Only this one"), on) {
                Mixer::flip(&mut self.mixer.only, &name);
                listens = true;
            }
        }
        if listens {
            self.hear_only();
        }
    }

    /// What the picked bus is called, goes into and goes through.
    fn bus_side(&mut self, ui: &mut Ui, look: &Look, desk: &mut Vec<Bus>, had: &[Bus]) {
        let name = self.mixer.picked.clone();
        let id = Id::unique(("mixer-side", &name));
        let master = name == MASTER;
        if !master {
            let at = row(ui, look, &tr("Name"));
            let typing = &mut self.mixer.typing;
            if let Some(new) = typed(ui, look, typing, id.with("name"), (&name, ""), at) {
                if rename(desk, &name, &new) {
                    for list in [&mut self.mixer.only, &mut self.mixer.muted] {
                        for listed in list.iter_mut().filter(|n| **n == name) {
                            *listed = new.clone();
                        }
                    }
                    self.mixer.picked = new;
                    self.hear_only();
                    return;
                }
            }
            let ways: Vec<(String, String)> = desk
                .iter()
                .filter(|b| b.name == MASTER || !goes_through(desk, &b.name, &name))
                .map(|b| (b.name.clone(), b.name.clone()))
                .collect();
            let others = desk.iter_mut().find(|b| b.name == name);
            if let Some(bus) = others {
                let at = row(ui, look, &tr("Goes into"));
                let now = if bus.into.is_empty() {
                    MASTER
                } else {
                    &bus.into
                };
                if let Some(into) = pick_one(ui, look, &ways, now, at, id.with("into")) {
                    bus.into = if into == MASTER { String::new() } else { into };
                }
            }
        }
        let mut by: Vec<(String, String)> = vec![(String::new(), tr("Itself"))];
        by.extend(
            desk.iter()
                .filter(|b| b.name != name && b.name != MASTER)
                .map(|b| (b.name.clone(), b.name.clone())),
        );
        let Some(bus) = desk.iter_mut().find(|b| b.name == name) else {
            return;
        };
        let at = row(ui, look, &tr("Volume"));
        let mut db = f64::from(to_db(bus.volume).max(SILENT));
        let range = (f64::from(SILENT), f64::from(to_db(MAX_VOLUME)));
        if drag(ui, look, &mut db, 0.1, range, at, None, true, " dB", false).0 {
            let db = db as f32;
            bus.volume = if db <= SILENT {
                0.0
            } else {
                from_db(db).min(MAX_VOLUME)
            };
        }
        effects(ui, look, id, &mut bus.effects, &by);
        ui.add_space(2.0);
        let mut gone = false;
        ui.horizontal_wrapped(|ui| {
            let can = bus.effects.len() < MAX_EFFECTS;
            let add = glyph::button(ui, look, "plus", &tr("Add effect"), "", can, false);
            egui::Popup::menu(&add).show(|ui| {
                ui.set_min_width(170.0);
                for effect in Effect::ALL {
                    if ui.button(effect_name(effect)).clicked() {
                        bus.effects.push(Unit::new(effect));
                        ui.close();
                    }
                }
            });
            if !master {
                // One that only the sounds name is there for as long as they do.
                let can = had.iter().any(|b| b.name == name);
                gone =
                    glyph::button(ui, look, "delete", "", &tr("Remove bus"), can, false).clicked();
            }
        });
        if gone {
            remove(desk, &name);
        }
    }
}

/// What is asked of an effect in its list.
enum Ask {
    Up,
    Down,
    Gone,
}

/// The effects of a bus, in the order its sound goes through them, each with its numbers.
fn effects(ui: &mut Ui, look: &Look, id: Id, units: &mut Vec<Unit>, by: &[(String, String)]) {
    let p = &look.palette;
    let last = units.len().saturating_sub(1);
    let mut asked = None;
    for (n, unit) in units.iter_mut().enumerate() {
        let id = id.with(("effect", n));
        ui.add_space(4.0);
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        let mut on = !unit.off;
        if toggle(ui, look, &mut on, head, id.with("on")) {
            unit.off = !on;
        }
        ui.painter().text(
            pos2(head.left() + 46.0, head.center().y),
            Align2::LEFT_CENTER,
            effect_name(unit.effect),
            FontId::new(13.0, look.strong.clone()),
            color(if on { p.text_primary } else { p.text_tertiary }),
        );
        let small = vec2(24.0, 24.0);
        let mut left = head.right() - small.x;
        for (icon, hint, can, ask) in [
            ("close", "Remove", true, Ask::Gone),
            ("arrow-down", "Move down", n < last, Ask::Down),
            ("arrow-up", "Move up", n > 0, Ask::Up),
        ] {
            let at = Rect::from_min_size(pos2(left, head.top() + 1.0), small);
            left -= small.x + 2.0;
            if can && plain(ui, look, at, id.with(icon), icon, &tr(hint)) {
                asked = Some((n, ask));
            }
        }
        if !on {
            continue;
        }
        for (value, param) in unit.values.iter_mut().zip(unit.effect.params()) {
            let at = row(ui, look, &param_name(param.name));
            let (times, suffix, whole) = shown(param);
            let mut v = f64::from(*value) * times;
            let range = (
                f64::from(param.least) * times,
                f64::from(param.most) * times,
            );
            // What goes from tens to thousands moves by its own size.
            let speed = if range.1 > 400.0 {
                (v.abs() * 0.01).max(0.2)
            } else {
                (range.1 - range.0) / 300.0
            };
            let moved = if suffix.is_empty() {
                number(ui, look, &mut v, at, (range, speed)).0
            } else {
                drag(
                    ui, look, &mut v, speed, range, at, None, true, suffix, whole,
                )
                .0
            };
            if moved {
                *value = ((v / times) as f32).clamp(param.least, param.most);
            }
        }
        if unit.effect == Effect::Compressor {
            let at = row(ui, look, &tr("Goes by"));
            if let Some(other) = pick_one(ui, look, by, &unit.by, at, id.with("by")) {
                unit.by = other;
            }
            if !unit.by.is_empty() {
                let words = tr("It goes quieter while that bus sounds.");
                ui.label(
                    RichText::new(words)
                        .size(12.0)
                        .color(color(p.text_tertiary)),
                );
            }
        }
    }
    match asked {
        Some((n, Ask::Gone)) if n < units.len() => {
            units.remove(n);
        }
        Some((n, Ask::Down)) if n < last => units.swap(n, n + 1),
        Some((n, Ask::Up)) if n > 0 && n < units.len() => units.swap(n, n - 1),
        _ => {}
    }
}

/// A button that is only its icon until the pointer is on it. Whether it was pressed.
fn plain(ui: &mut Ui, look: &Look, rect: Rect, id: Id, icon: &str, hint: &str) -> bool {
    let p = &look.palette;
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, hint));
    let on = response.hovered() || response.has_focus();
    if on {
        let rounding = CornerRadius::same(layout::CONTROL_RADIUS);
        ui.painter()
            .rect_filled(rect, rounding, color(p.control_bg_hover));
    }
    let ink = if on { p.text_primary } else { p.text_tertiary };
    let at = Rect::from_center_size(rect.center(), vec2(13.0, 13.0));
    glyph::paint(ui, at, icon, color(ink));
    response.on_hover_text(hint).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn into(name: &str, into: &str) -> Bus {
        Bus {
            into: into.into(),
            ..Bus::new(name)
        }
    }

    #[test]
    fn the_desk_has_the_master_first_and_every_bus_a_sound_names() {
        let music = into("Music", "");
        let named = ["Steps".to_string(), "Music".into(), "bad;name".into()];
        let all = desk(std::slice::from_ref(&music), &named);
        let names: Vec<&str> = all.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, [MASTER, "Music", "Steps"]);
        // The project keeps what it had and what was changed, and nothing of the rest.
        let had = std::slice::from_ref(&music);
        assert_eq!(kept(all.clone(), had), had);
        let mut all = all;
        all[2].volume = 0.5;
        assert_eq!(kept(all, had).len(), 2);
    }

    #[test]
    fn a_bus_is_renamed_and_removed_everywhere() {
        let mut desk = vec![
            Bus::new(MASTER),
            into("Game", "World"),
            into("World", ""),
            into("Steps", "Game"),
        ];
        let mut duck = Unit::new(Effect::Compressor);
        duck.by = "Game".into();
        desk[2].effects.push(duck);
        assert!(goes_through(&desk, "Steps", "World"));
        assert!(!goes_through(&desk, "World", "Steps"));
        assert!(!rename(&mut desk, "Game", "World"));
        assert!(!rename(&mut desk, MASTER, "Main"));
        assert!(rename(&mut desk, "Game", "Play"));
        assert_eq!(desk[3].into, "Play");
        assert_eq!(desk[2].effects[0].by, "Play");
        remove(&mut desk, "Play");
        assert_eq!(desk.len(), 3);
        assert_eq!(desk[2].into, "World");
        assert!(desk[1].effects[0].by.is_empty());
        remove(&mut desk, MASTER);
        assert_eq!(desk.len(), 3);
        assert_eq!(free_name(&desk), "Music");
    }

    #[test]
    fn a_fader_goes_from_silence_to_four_times_and_back() {
        for volume in [0.0, 0.1, 0.5, 1.0, 2.0, 4.0] {
            assert!((volume_at(up(volume)) - volume).abs() < 1e-3, "{volume}");
        }
        assert_eq!(loudness(1.0), "0.0 dB");
        assert_eq!(loudness(0.5), "−6.0 dB");
        assert_eq!(loudness(0.0), "−∞ dB");
    }

    #[test]
    fn a_meter_rises_at_once_falls_slowly_and_remembers_the_top() {
        let mut mixer = Mixer::default();
        mixer.hear(vec![("Music".into(), [2.0, 0.0])], 0.02, 1.0);
        let left = mixer.needles["Music"][0];
        assert_eq!(left.full, 1.0);
        assert_eq!(left.over, Some(1.0));
        mixer.hear(Vec::new(), 0.1, 1.1);
        let fallen = mixer.needles["Music"][0].full;
        assert!((0.85..0.95).contains(&fallen), "{fallen}");
        for n in 0..40 {
            mixer.hear(Vec::new(), 0.1, 1.2 + 0.1 * f64::from(n));
        }
        assert!(mixer.needles.is_empty());
    }
}
