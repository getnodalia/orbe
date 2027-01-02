// SPDX-License-Identifier: MIT
//! Going nearer, further and along the 2D view: where the screen of the game is in it, and how
//! large. Until a person moves it, all of the screen is shown, whatever the view's size.

use crate::glyph;
use crate::i18n::tr;
use egui::{pos2, vec2, Rect, Ui, Vec2};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::color;

/// Room left around what is looked at, in points.
const ROOM: f32 = 24.0;
/// The furthest and the nearest, in points for each pixel of the game.
const FURTHEST: f32 = 0.02;
const NEAREST: f32 = 64.0;
/// How much a notch of the wheel, or a press of a button, goes nearer.
const NOTCH: f32 = 1.15;

/// How the 2D view looks at the screen of the game.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sight {
    /// Points of the view for each pixel of the game.
    pub(crate) scale: f32,
    /// Where the screen of the game starts, from the corner of the view.
    pub(crate) corner: Vec2,
    /// Whether a person chose it: it stays then as it is when the view changes size.
    chosen: bool,
    /// Whether the drag that goes on moves the view and nothing in the scene.
    sliding: bool,
}

impl Default for Sight {
    fn default() -> Self {
        Sight {
            scale: 1.0,
            corner: Vec2::ZERO,
            chosen: false,
            sliding: false,
        }
    }
}

impl Sight {
    /// Shows all of a game of `screen` pixels in a view of `view` points, unless a person looks
    /// at something else.
    pub(crate) fn settle(&mut self, view: Vec2, screen: Vec2) {
        if !self.chosen {
            self.show(view, Rect::from_min_size(egui::Pos2::ZERO, screen));
        }
    }

    /// Shows all of `what`, in pixels of the game, in the middle of the view.
    fn show(&mut self, view: Vec2, what: Rect) {
        let room = |side: f32| (side - ROOM * 2.0).max(side * 0.5).max(1.0);
        let across = room(view.x) / what.width().max(1.0);
        let down = room(view.y) / what.height().max(1.0);
        let scale = across.min(down).clamp(FURTHEST, NEAREST);
        let corner = view / 2.0 - what.center().to_vec2() * scale;
        if scale.is_finite() && corner.is_finite() {
            self.scale = scale;
            // On whole points, so that what is drawn pixel by pixel stays sharp.
            self.corner = corner.round();
        }
    }

    /// Goes `by` times nearer to the point of the view at `at`, which stays where it is.
    fn nearer(&mut self, at: Vec2, by: f32) {
        let scale = (self.scale * by).clamp(FURTHEST, NEAREST);
        if !(scale.is_finite() && at.is_finite()) {
            return;
        }
        self.corner = at + (self.corner - at) * (scale / self.scale);
        self.scale = scale;
        self.chosen = true;
    }

    /// Moves what is seen along with the pointer.
    fn slide(&mut self, by: Vec2) {
        if by.is_finite() && by != Vec2::ZERO {
            self.corner += by;
            self.chosen = true;
        }
    }

    /// The wheel, the pinch and the drags that move the 2D view. Whether a drag that moves it
    /// goes on, so nothing in the scene follows the pointer.
    pub(crate) fn input(&mut self, ui: &Ui, view: &egui::Response) -> bool {
        let sight = self;
        if let Some(at) = view.hover_pos().map(|at| at - view.rect.min) {
            let (pinch, held) = ui.input(|i| (i.zoom_delta(), i.modifiers));
            if pinch != 1.0 {
                sight.nearer(at, pinch);
            } else if !held.any() {
                let turns = ui.input(|i| {
                    let wheel = |event: &egui::Event| match event {
                        egui::Event::MouseWheel { unit, delta, .. } => Some((*unit, *delta)),
                        _ => None,
                    };
                    i.events.iter().filter_map(wheel).collect::<Vec<_>>()
                });
                for (unit, by) in turns {
                    match unit {
                        // Fingers on a pad move the picture, the notches of a wheel go nearer.
                        egui::MouseWheelUnit::Point => sight.slide(by),
                        _ => sight.nearer(at, NOTCH.powf(by.y.clamp(-10.0, 10.0))),
                    }
                }
            }
        }
        let typing = ui.ctx().text_edit_focused();
        let space = !typing && ui.input(|i| i.key_down(egui::Key::Space));
        if view.drag_started() {
            sight.sliding = space || view.dragged_by(egui::PointerButton::Middle);
        }
        let sliding = sight.sliding;
        if sliding && view.dragged() {
            sight.slide(view.drag_delta());
        }
        if !view.dragged() {
            sight.sliding = false;
        }
        if sliding || space && view.hovered() {
            ui.ctx().set_cursor_icon(match sliding {
                true => egui::CursorIcon::Grabbing,
                false => egui::CursorIcon::Grab,
            });
        }
        sliding
    }

    /// Looks at `points`, in pixels of the game, or at all of its screen when there are none.
    pub(crate) fn look_over(&mut self, view: Vec2, points: &[orbe_math::Vec2]) {
        let around = Rect::from_points(
            &points
                .iter()
                .map(|p| pos2(p.x, p.y))
                .collect::<Vec<egui::Pos2>>(),
        );
        if points.is_empty() || !around.is_finite() {
            self.chosen = false;
            return;
        }
        // Something small is seen with a little of what is around it.
        self.show(view, around.expand(16.0));
        self.chosen = true;
    }

    /// The buttons in the bottom corner of the 2D view: further, how near, nearer, all of it.
    pub(crate) fn buttons(&mut self, ui: &mut Ui, look: &Look, view: Rect) {
        const SIDE: f32 = 30.0;
        const WORD: f32 = 56.0;
        let whole = vec2(SIDE * 3.0 + WORD, SIDE);
        if view.width() < whole.x + 20.0 || view.height() < SIDE * 3.0 {
            return;
        }
        let p = &look.palette;
        let bar = Rect::from_min_size(view.max - whole - vec2(10.0, 10.0), whole);
        let rounding = egui::CornerRadius::same(layout::CONTROL_RADIUS);
        ui.painter()
            .rect_filled(bar, rounding, color(p.surface_panel));
        let middle = view.size() / 2.0;
        let mut left = bar.min.x;
        for (icon, hint, width) in [
            ("zoom-out", "Further", SIDE),
            ("", "Its real size", WORD),
            ("zoom", "Nearer", SIDE),
            ("fit", "The whole screen", SIDE),
        ] {
            let rect = Rect::from_min_size(pos2(left, bar.min.y), vec2(width, SIDE));
            left += width;
            let id = ui.make_persistent_id(("sight", hint));
            let response = ui.interact(rect, id, egui::Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(hint)));
            if response.hovered() {
                ui.painter()
                    .rect_filled(rect, rounding, color(p.control_bg_hover));
            }
            let ink = color(p.text_primary);
            if icon.is_empty() {
                let percent = self.scale * 100.0;
                let text = match percent < 9.95 {
                    true => format!("{percent:.1} %"),
                    false => format!("{percent:.0} %"),
                };
                let font = egui::FontId::proportional(12.0);
                ui.painter()
                    .text(rect.center(), egui::Align2::CENTER_CENTER, text, font, ink);
            } else {
                let side = Vec2::splat(glyph::SIZE);
                glyph::paint(ui, Rect::from_center_size(rect.center(), side), icon, ink);
            }
            if response.on_hover_text(tr(hint)).clicked() {
                match icon {
                    "zoom-out" => self.nearer(middle, 1.0 / (NOTCH * NOTCH)),
                    "zoom" => self.nearer(middle, NOTCH * NOTCH),
                    "fit" => self.chosen = false,
                    _ => {
                        let back = 1.0 / self.scale;
                        self.nearer(middle, back);
                        self.corner = self.corner.round();
                    }
                }
                ui.ctx().request_repaint();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_of_the_screen_is_shown_until_a_person_moves_it() {
        let mut sight = Sight::default();
        let screen = vec2(1152.0, 648.0);
        for view in [vec2(700.0, 600.0), vec2(300.0, 900.0), vec2(2000.0, 900.0)] {
            sight.settle(view, screen);
            let end = sight.corner + screen * sight.scale;
            assert!(sight.corner.min_elem() >= 0.0, "{sight:?}");
            assert!(end.x <= view.x && end.y <= view.y, "{sight:?}");
        }
        sight.slide(vec2(5.0, 0.0));
        let mine = sight;
        sight.settle(vec2(400.0, 400.0), screen);
        assert_eq!(sight, mine);
    }

    #[test]
    fn what_is_under_the_pointer_stays_there() {
        let mut sight = Sight::default();
        sight.settle(vec2(700.0, 600.0), vec2(1152.0, 648.0));
        let at = vec2(120.0, 333.0);
        let under = |s: &Sight| (at - s.corner) / s.scale;
        let before = under(&sight);
        for by in [1.3, 2.0, 0.2, 5.0] {
            sight.nearer(at, by);
            assert!((under(&sight) - before).length() < 0.05, "{sight:?}");
        }
        for by in [f32::NAN, 0.0, f32::INFINITY, -3.0] {
            sight.nearer(at, by);
            assert!((FURTHEST..=NEAREST).contains(&sight.scale), "{sight:?}");
        }
    }
}
