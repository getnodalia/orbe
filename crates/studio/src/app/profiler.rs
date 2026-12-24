// SPDX-License-Identifier: MIT
//! The performance card over a running game: how long the last frames took, how much of that the
//! game's step was, and which scripts take the most of it.

use super::Studio;
use crate::i18n::tr;
use egui::{vec2, Align2, Context, FontId, Rect, RichText, Sense, Shape, Stroke};
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;
use std::collections::{BTreeMap, VecDeque};

/// The frames the graph holds: two seconds at 60 a second.
const FRAMES: usize = 120;
/// The scripts listed.
const LISTED: usize = 5;

/// What the last frames of the running game cost.
#[derive(Default)]
pub(crate) struct Profiler {
    /// Each frame's whole time and the game step's, in milliseconds, oldest first.
    frames: VecDeque<(f32, f32)>,
    /// Each script's time a frame in milliseconds, by its node, evened out over the last frames.
    scripts: BTreeMap<String, f32>,
}

impl Profiler {
    /// Takes note of one frame: seconds for all of it, for the game step and for each script.
    pub(crate) fn record(&mut self, frame: f64, step: f64, scripts: &[(String, f64)]) {
        if self.frames.len() == FRAMES {
            self.frames.pop_front();
        }
        self.frames
            .push_back(((frame * 1000.0) as f32, (step * 1000.0) as f32));
        let now: BTreeMap<&str, f32> = scripts
            .iter()
            .map(|(node, took)| (node.as_str(), (*took * 1000.0) as f32))
            .collect();
        for (node, took) in &now {
            self.scripts.entry((*node).to_string()).or_insert(*took);
        }
        // A script that did not run this frame fades out and is dropped.
        self.scripts.retain(|node, took| {
            *took = *took * 0.95 + now.get(node.as_str()).copied().unwrap_or(0.0) * 0.05;
            *took > 0.0005
        });
    }

    /// The scripts that take longest, the longest first.
    fn top(&self) -> Vec<(&str, f32)> {
        let mut all: Vec<(&str, f32)> =
            self.scripts.iter().map(|(n, t)| (n.as_str(), *t)).collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        all.truncate(LISTED);
        all
    }
}

impl Studio {
    /// The card in the corner of the running view, while View, Performance is on.
    pub(super) fn performance_card(&self, ctx: &Context, look: &Look, view: Rect) {
        if !self.performance || self.profiler.frames.is_empty() {
            return;
        }
        let p = &look.palette;
        // The root's path is a lone dot, which says nothing: its name does.
        let tree = self.editor.tree();
        let root = tree.node(tree.root()).map(|n| n.name().to_string());
        egui::Area::new(egui::Id::unique("performance-card"))
            .order(egui::Order::Foreground)
            .pivot(Align2::LEFT_TOP)
            .fixed_pos(view.left_top() + vec2(12.0, 12.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(220.0);
                    ui.spacing_mut().interact_size.y = 18.0;
                    let strong = FontId::new(13.0, look.strong.clone());
                    ui.label(RichText::new(tr("Performance")).font(strong.clone()));
                    let (graph, _) = ui.allocate_exact_size(vec2(220.0, 56.0), Sense::hover());
                    let frames = &self.profiler.frames;
                    // The graph holds at least two frames at 60 a second, so a smooth game
                    // does not look like a mountain range.
                    let most = frames.iter().map(|f| f.0).fold(33.4_f32, f32::max);
                    let line = |pick: fn(&(f32, f32)) -> f32| {
                        frames
                            .iter()
                            .enumerate()
                            .map(|(i, f)| {
                                let x = graph.left() + graph.width() * i as f32 / FRAMES as f32;
                                let y = graph.bottom() - graph.height() * (pick(f) / most);
                                egui::pos2(x, y)
                            })
                            .collect::<Vec<_>>()
                    };
                    let painter = ui.painter_at(graph);
                    painter.rect_filled(graph, 4.0, color(p.surface_sunken));
                    painter.add(Shape::line(
                        line(|f| f.0),
                        Stroke::new(1.5, color(p.text_tertiary)),
                    ));
                    painter.add(Shape::line(
                        line(|f| f.1),
                        Stroke::new(1.5, color(p.accent_default)),
                    ));
                    for (node, took) in self.profiler.top() {
                        ui.horizontal(|ui| {
                            let node = match &root {
                                Some(name) if node == "." => name,
                                _ => node,
                            };
                            ui.add(egui::Label::new(node).truncate());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(format!("{took:.2} ms"))
                                            .color(color(p.text_tertiary)),
                                    );
                                },
                            );
                        });
                    }
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slowest_scripts_come_first_and_those_that_stop_fade_away() {
        let mut p = Profiler::default();
        for _ in 0..3 {
            p.record(
                0.016,
                0.004,
                &[("a".to_string(), 0.001), ("b".to_string(), 0.003)],
            );
        }
        let top = p.top();
        assert_eq!(top.iter().map(|t| t.0).collect::<Vec<_>>(), ["b", "a"]);
        assert!((top.first().map_or(0.0, |t| t.1) - 3.0).abs() < 0.01);
        for _ in 0..400 {
            p.record(0.016, 0.004, &[]);
        }
        assert!(p.top().is_empty());
        assert_eq!(p.frames.len(), FRAMES);
    }
}
