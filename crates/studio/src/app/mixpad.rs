// SPDX-License-Identifier: MIT
//! The animations of a state laid out over two values: a map with a dot for each, moved with the
//! pointer, and a cross that says where the values are, which the view follows while the scene is
//! edited and which follows the game while it runs.

use super::states::{number, row, value_name, Did};
use super::Studio;
use crate::glyph;
use crate::i18n::tr;
use crate::inspector::pick_one;
use egui::{pos2, vec2, Align2, CornerRadius, FontId, Id, Pos2, Rect, Sense, Stroke, Ui};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::color;
use orbe_math::Vec2;
use orbe_runtime::MixSpace;

const HEIGHT: f32 = 208.0;
/// How far from a dot it is still taken.
const REACH: f32 = 11.0;
/// The speeds a walk and a run are taken to have.
const WALK: f32 = 1.5;
const RUN: f32 = 5.0;

/// What the map is showing.
#[derive(Default)]
pub(crate) struct Pad {
    /// The dot that is picked, the state's own animation being the first.
    pub(super) dot: usize,
    /// Where a person has put the cross.
    pub(super) probe: Option<Vec2>,
    /// Where the running game has it.
    pub(super) live: Option<Vec2>,
    /// The part of the plane on show, held while something is dragged over it.
    pub(super) held: Option<(Vec2, Vec2)>,
}

/// The words of the name of an animation: `WalkLeft_01` is `walk`, `left`.
fn words(name: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut low = false;
    for c in name.chars() {
        if !c.is_alphabetic() || (c.is_uppercase() && low) {
            out.push(String::new());
        }
        low = c.is_lowercase();
        if let Some(last) = out.last_mut().filter(|_| c.is_alphabetic()) {
            last.extend(c.to_lowercase());
        }
    }
    out.retain(|w| !w.is_empty());
    out
}

/// Where an animation goes by its name, with the speed ahead upwards and to the right across.
fn place_of(clip: &str) -> Option<Vec2> {
    let words = words(clip);
    let is = |starts: &[&str], letter: &str| {
        words
            .iter()
            .any(|w| w == letter || starts.iter().any(|s| w.starts_with(s)))
    };
    let side = |yes: bool| if yes { 1.0 } else { 0.0 };
    let x = side(is(&["right", "derech"], "r")) - side(is(&["left", "izquierd"], "l"));
    let back = is(&["back", "atras", "atrás"], "b");
    let ahead = is(&["forward", "fwd", "adelante", "front"], "f");
    let y = side(ahead) - side(back);
    let speed = match super::states::role(clip) {
        Some("stand") => return Some(Vec2::ZERO),
        Some("run") => RUN,
        Some("walk") => WALK,
        _ if is(&["strafe", "lateral"], "") => WALK,
        _ => return None,
    };
    let way = Vec2::new(x, if x == 0.0 && y == 0.0 { 1.0 } else { y });
    Some(way * (speed / way.length()))
}

/// The first map of a state that plays `clip`: the animations of the model whose names say where
/// they go, over the speed ahead and to the side.
pub(super) fn lay_out(clip: &str, clips: &[String]) -> MixSpace {
    let mut out = MixSpace {
        across: "side_speed".to_string(),
        up: "forward_speed".to_string(),
        home: place_of(clip).unwrap_or(Vec2::ZERO),
        points: Vec::new(),
    };
    for other in clips.iter().filter(|c| *c != clip) {
        let Some(at) = place_of(other) else { continue };
        if at != out.home && out.points.iter().all(|(_, there)| *there != at) {
            out.points.push((other.clone(), at));
        }
    }
    out
}

fn dot_at(space: &MixSpace, n: usize) -> Option<Vec2> {
    match n.checked_sub(1) {
        None => Some(space.home),
        Some(n) => space.points.get(n).map(|(_, at)| *at),
    }
}

fn dot_mut(space: &mut MixSpace, n: usize) -> Option<&mut Vec2> {
    match n.checked_sub(1) {
        None => Some(&mut space.home),
        Some(n) => space.points.get_mut(n).map(|(_, at)| at),
    }
}

/// The part of the plane that has every dot, with some room around them.
fn plane(space: &MixSpace) -> (Vec2, Vec2) {
    let all = (0..=space.points.len()).filter_map(|n| dot_at(space, n));
    let (mut low, mut high) = (Vec2::ZERO, Vec2::ZERO);
    for at in all {
        low = Vec2::new(low.x.min(at.x), low.y.min(at.y));
        high = Vec2::new(high.x.max(at.x), high.y.max(at.y));
    }
    let room = |low: f32, high: f32| ((high - low) * 0.18).max(0.5);
    let room = Vec2::new(room(low.x, high.x), room(low.y, high.y));
    // The names go under the dots, and that of a value under those.
    (low - Vec2::new(room.x, room.y * 2.0), high + room)
}

/// The same place in steps that read well over a plane this wide.
fn neat(at: Vec2, (low, high): (Vec2, Vec2)) -> Vec2 {
    let step = |wide: f32| 10.0_f32.powf((wide / 60.0).max(1.0e-6).log10().ceil());
    let neat = |v: f32, step: f32| {
        let v = (f64::from(v) / f64::from(step)).round() * f64::from(step);
        v as f32
    };
    Vec2::new(
        neat(at.x, step(high.x - low.x)),
        neat(at.y, step(high.y - low.y)),
    )
}

impl Studio {
    /// The map and what is picked in it. `own` is the animation of the state itself.
    pub(super) fn mix_side(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        id: Id,
        (own, space): (&mut String, &mut MixSpace),
        clips: &[String],
        did: &mut Did,
    ) {
        let at = row(ui, look, &tr("Across"));
        if let Some(v) = self.value_field(ui, look, id.with("across"), &space.across, at) {
            space.across = v;
            did.changed = true;
        }
        let at = row(ui, look, &tr("Upwards"));
        if let Some(v) = self.value_field(ui, look, id.with("up"), &space.up, at) {
            space.up = v;
            did.changed = true;
        }
        self.mix_map(ui, look, id, own, space, did);
        let n = self.states.pad.dot.min(space.points.len());
        self.states.pad.dot = n;
        let rows: Vec<(String, String)> = clips.iter().map(|c| (c.clone(), c.clone())).collect();
        let at = row(ui, look, &tr("Animation"));
        let there = match n.checked_sub(1) {
            None => own,
            Some(n) => match space.points.get_mut(n) {
                Some((clip, _)) => clip,
                None => return,
            },
        };
        if let Some(clip) = pick_one(ui, look, &rows, there, at, id.with("dot-clip")) {
            *there = clip;
            did.changed = true;
        }
        let at = row(ui, look, &tr("Place"));
        let half = vec2((at.width() - 6.0) / 2.0, at.height());
        let one = Rect::from_min_size(at.min, half);
        let two = Rect::from_min_size(at.min + vec2(half.x + 6.0, 0.0), half);
        if let Some(place) = dot_mut(space, n) {
            for (v, rect) in [(&mut place.x, one), (&mut place.y, two)] {
                let mut wide = f64::from(*v);
                let now = number(ui, look, &mut wide, rect, ((-1.0e6, 1.0e6), 0.05));
                if now.0 {
                    *v = wide as f32;
                }
                did.number(now);
            }
        }
        ui.horizontal(|ui| {
            let label = tr("Add animation");
            if glyph::button(ui, look, "plus", &label, "", !clips.is_empty(), false).clicked() {
                let used = |c: &&String| space.points.iter().all(|(other, _)| other != *c);
                let clip = clips.iter().find(used).or(clips.first());
                let (low, high) = plane(space);
                // Beside the one that is picked, on its freer side.
                let from = dot_at(space, n).unwrap_or(Vec2::ZERO);
                let way = if from.x * 2.0 > low.x + high.x {
                    -1.0
                } else {
                    1.0
                };
                let by = Vec2::new((high.x - low.x) * 0.25 * way, 0.0);
                let at = neat(from + by, (low, high));
                space.points.push((clip.cloned().unwrap_or_default(), at));
                self.states.pad.dot = space.points.len();
                did.changed = true;
            }
            let hint = tr("Take it off the map");
            if glyph::button(ui, look, "delete", "", &hint, n > 0, false).clicked() && n > 0 {
                space.points.remove(n - 1);
                self.states.pad.dot = 0;
                did.changed = true;
            }
        });
    }

    fn mix_map(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        id: Id,
        own: &str,
        space: &mut MixSpace,
        did: &mut Did,
    ) {
        let p = &look.palette;
        let playing = self.play.is_some();
        let pad = &mut self.states.pad;
        let size = vec2(ui.available_width(), HEIGHT);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Canvas, true, tr("Map of animations"))
        });
        let (low, high) = pad.held.unwrap_or_else(|| plane(space));
        let to_screen = |at: Vec2| {
            pos2(
                rect.left() + (at.x - low.x) / (high.x - low.x) * rect.width(),
                rect.bottom() - (at.y - low.y) / (high.y - low.y) * rect.height(),
            )
        };
        let from_screen = |at: Pos2| {
            Vec2::new(
                low.x + (at.x - rect.left()) / rect.width() * (high.x - low.x),
                low.y + (rect.bottom() - at.y) / rect.height() * (high.y - low.y),
            )
        };
        let pointer = response.interact_pointer_pos();
        let over = |at: Pos2, space: &MixSpace| {
            (0..=space.points.len())
                .filter_map(|n| Some((n, to_screen(dot_at(space, n)?).distance(at))))
                .filter(|(_, far)| *far <= REACH)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(n, _)| n)
        };
        let drag_id = id.with("dragged");
        if !playing {
            let pressed = ui.input(|i| i.pointer.press_origin()).or(pointer);
            if response.drag_started() || response.clicked() {
                let dot = pressed.and_then(|at| over(at, space));
                ui.data_mut(|d| d.insert_temp(drag_id, dot));
                pad.held = response.drag_started().then_some((low, high));
                if let Some(n) = dot {
                    pad.dot = n;
                }
            }
            let dot: Option<usize> = ui.data(|d| d.get_temp(drag_id)).flatten();
            if let Some(at) = pointer.filter(|_| response.dragged() || response.clicked()) {
                let at = from_screen(rect.clamp(at));
                match dot {
                    Some(n) if response.dragged() => {
                        if let Some(place) = dot_mut(space, n) {
                            let at = neat(at, (low, high));
                            did.changed |= *place != at;
                            did.dragging = true;
                            *place = at;
                        }
                    }
                    Some(_) => {}
                    None => pad.probe = Some(at),
                }
            }
            if response.drag_stopped() {
                pad.held = None;
                did.ended |= dot.is_some();
            }
        }
        let round = CornerRadius::same(layout::FIELD_RADIUS);
        // Not faded with the settings while playing: it shows where the character is.
        let mut paint = ui.painter().clone();
        paint.set_opacity(1.0);
        paint.rect_filled(rect, round, color(p.surface_sunken));
        paint.shrink_clip_rect(rect.shrink(1.0));
        let zero = to_screen(Vec2::ZERO);
        let line = Stroke::new(1.0, color(p.border_default));
        paint.hline(rect.x_range(), zero.y, line);
        paint.vline(zero.x, rect.y_range(), line);
        let small = FontId::new(10.5, look.medium.clone());
        let faint = color(p.text_tertiary);
        paint.text(
            rect.right_bottom() + vec2(-6.0, -4.0),
            Align2::RIGHT_BOTTOM,
            format!("{} →", value_name(&space.across)),
            small.clone(),
            faint,
        );
        paint.text(
            rect.left_top() + vec2(6.0, 4.0),
            Align2::LEFT_TOP,
            format!("↑ {}", value_name(&space.up)),
            small.clone(),
            faint,
        );
        let cross = if playing { pad.live } else { pad.probe };
        let cross = cross.unwrap_or(space.home);
        let shares = space.shares(cross);
        let hover = response.hover_pos().and_then(|at| over(at, space));
        for n in 0..=space.points.len() {
            let Some(at) = dot_at(space, n).map(to_screen) else {
                continue;
            };
            let share = shares.get(n).copied().unwrap_or(0.0);
            // What shows of each is the ring around it.
            if share > 0.01 {
                let ink = color(p.accent_default).gamma_multiply(0.28);
                paint.circle_filled(at, 5.0 + 11.0 * share.sqrt(), ink);
            }
            let picked = pad.dot == n;
            let ink = if picked || hover == Some(n) {
                color(p.accent_default)
            } else {
                color(p.text_secondary)
            };
            paint.circle_filled(at, if picked { 5.5 } else { 4.5 }, ink);
            let name = match n.checked_sub(1) {
                None => own,
                Some(n) => space.points.get(n).map_or("", |(clip, _)| clip.as_str()),
            };
            let ink = if picked {
                color(p.text_primary)
            } else {
                color(p.text_secondary)
            };
            let font = FontId::new(11.5, look.medium.clone());
            let words = paint.layout_no_wrap(name.to_string(), font, ink);
            // Under its dot, and whole beside an edge.
            let room = rect.shrink(4.0);
            let left = (at.x - words.size().x / 2.0)
                .min(room.right() - words.size().x)
                .max(room.left());
            let top = if at.y + 8.0 + words.size().y > room.bottom() {
                at.y - 8.0 - words.size().y
            } else {
                at.y + 8.0
            };
            paint.galley(pos2(left.round(), top.round()), words, ink);
        }
        let at = rect.shrink(4.0).clamp(to_screen(cross));
        let ink = Stroke::new(1.5, color(p.text_primary));
        paint.line_segment([at - vec2(6.0, 0.0), at + vec2(6.0, 0.0)], ink);
        paint.line_segment([at - vec2(0.0, 6.0), at + vec2(0.0, 6.0)], ink);
        if hover.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animations_are_laid_out_by_their_names() {
        let clips = [
            "Idle",
            "WalkForward",
            "Walk_L",
            "walk_right",
            "WalkBack",
            "correr",
            "Strafe_Left",
            "Wave",
            "bailar",
        ];
        let clips = clips.map(ToString::to_string);
        let space = lay_out("Idle", &clips);
        assert_eq!(space.home, Vec2::ZERO);
        let at = |clip: &str| {
            space
                .points
                .iter()
                .find(|(c, _)| c == clip)
                .map(|(_, a)| *a)
        };
        assert_eq!(at("WalkForward"), Some(Vec2::new(0.0, 1.5)));
        assert_eq!(at("Walk_L"), Some(Vec2::new(-1.5, 0.0)));
        assert_eq!(at("walk_right"), Some(Vec2::new(1.5, 0.0)));
        assert_eq!(at("WalkBack"), Some(Vec2::new(0.0, -1.5)));
        assert_eq!(at("correr"), Some(Vec2::new(0.0, 5.0)));
        // Where there is one already, and for what does not go anywhere, there is no dot.
        assert_eq!(space.points.len(), 5);
        let around = place_of("run_forward_right").unwrap();
        assert!((around.length() - 5.0).abs() < 1e-4 && around.x > 0.0 && around.y > 0.0);
    }

    #[test]
    fn the_plane_holds_every_dot_and_steps_read_well() {
        let space = lay_out("idle", &["walk".into(), "run_left".into()]);
        let (low, high) = plane(&space);
        assert!(low.x < -5.0 && high.x > 0.0 && low.y < 0.0 && high.y > 1.5);
        assert_eq!(
            neat(Vec2::new(1.234, -0.06), (Vec2::ZERO, Vec2::new(5.0, 5.0))),
            Vec2::new(1.2, -0.1)
        );
        let one = MixSpace::default();
        let (low, high) = plane(&one);
        assert!(high.x > low.x && high.y > low.y);
    }
}
