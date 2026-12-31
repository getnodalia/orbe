// SPDX-License-Identifier: MIT
//! The points of a path or a line and the handles that bend it beside them, as the views of the
//! editor change them: pulling a handle, adding a point without changing the curve, turning a
//! corner into a bend and back.

use orbe_collision::{flag, route};
use orbe_core::{Handle, Variant};
use orbe_math::{handles3, on_curve, stretch, Vec2, Vec3};
use orbe_scene::{Node, SceneTree};

/// Most points of one path that can be held.
pub const MAX_POINTS: usize = 512;
/// How opposite two handles are (the cosine) to go on moving together.
const FACING: f32 = -0.995;

/// One of the two handles of a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pole {
    /// The point it belongs to.
    pub point: usize,
    /// Whether the curve leaves by it; otherwise it comes in by it.
    pub leaves: bool,
    /// Whether it is moved without the one across from it.
    pub alone: bool,
}

impl Pole {
    fn index(self) -> usize {
        self.point * 2 + usize::from(self.leaves)
    }

    fn across(self) -> usize {
        self.point * 2 + usize::from(!self.leaves)
    }
}

/// What can be done to the bends of the picked path at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// A corner becomes a bend, a bend a corner.
    Turn(usize),
    /// A handle is taken away.
    Clear(Pole),
    /// Every point becomes a bend (`true`) or a corner.
    All(bool),
}

/// What happens to the other handle of a point while one is pulled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mate {
    /// It stays where it is.
    Stays,
    /// It turns to stay across, as long as it was.
    Turns(f32),
    /// It does the same the other way.
    Mirrors,
}

/// A path as it is being changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Bends {
    points: Vec<Vec3>,
    /// Two for each point.
    handles: Vec<Vec3>,
    smooth: bool,
    closed: bool,
    deep: bool,
}

/// Values for properties of the node, by name.
pub type Values = Vec<(&'static str, Variant)>;

impl Bends {
    /// The bends of `node`; `None` when it is no path, or has no points or too many to hold.
    pub fn of(tree: &SceneTree, node: Handle<Node>) -> Option<Bends> {
        let kind = tree.node(node)?.kind();
        let deep = kind == "Path3D";
        if !deep && !matches!(kind, "Path2D" | "Line2D") {
            return None;
        }
        let read = |key| {
            if deep {
                return route::places(tree, node, key);
            }
            let flat = orbe_collision::points(tree, node, key);
            flat.iter().map(|p| Vec3::new(p.x, p.y, 0.0)).collect()
        };
        let points: Vec<Vec3> = read("points");
        if points.is_empty() || points.len() > MAX_POINTS {
            return None;
        }
        let mut handles: Vec<Vec3> = read("handles");
        handles.resize(points.len() * 2, Vec3::ZERO);
        Some(Bends {
            points,
            handles,
            smooth: flag(tree, node, "smooth", false),
            closed: flag(tree, node, "closed", false),
            deep,
        })
    }

    /// Its points.
    pub fn points(&self) -> &[Vec3] {
        &self.points
    }

    /// Whether anything bends it by hand.
    pub fn bent(&self) -> bool {
        self.handles.iter().any(|v| *v != Vec3::ZERO)
    }

    /// The handles that are there and count, with where they are.
    pub fn poles(&self) -> Vec<(Pole, Vec3)> {
        let last = self.points.len().saturating_sub(1);
        let mut out = Vec::new();
        for (point, at) in self.points.iter().enumerate() {
            for leaves in [false, true] {
                let used = self.closed || if leaves { point < last } else { point > 0 };
                let pole = Pole {
                    point,
                    leaves,
                    alone: false,
                };
                match self.handles.get(pole.index()) {
                    Some(by) if used && *by != Vec3::ZERO => out.push((pole, *at + *by)),
                    _ => {}
                }
            }
        }
        out
    }

    /// The middle of the stretch after point `i`.
    pub fn middle(&self, i: usize) -> Vec3 {
        let handles = handles3(&self.points, &self.handles, self.smooth, self.closed);
        on_curve(stretch(&self.points, &handles, i), 0.5)
    }

    /// Adds a point in the middle of the stretch after point `i`, without changing its curve.
    pub fn insert(&mut self, i: usize) {
        if i >= self.points.len() || self.points.len() >= MAX_POINTS {
            return;
        }
        let at = self.middle(i);
        let next = if i + 1 < self.points.len() { i + 1 } else { 0 };
        let [from, leaving, coming, to] = stretch(&self.points, &self.handles, i);
        let straight = leaving == from && coming == to;
        let mut pair = [Vec3::ZERO; 2];
        if !straight && !self.smooth {
            let half = |a: Vec3, b: Vec3| (a + b) * 0.5;
            let top = half(leaving, coming);
            pair = [
                half(half(from, leaving), top) - at,
                half(top, half(coming, to)) - at,
            ];
            for j in [i * 2 + 1, next * 2] {
                if let Some(v) = self.handles.get_mut(j) {
                    *v = *v * 0.5;
                }
            }
        }
        self.points.insert(i + 1, at);
        let place = i * 2 + 2;
        self.handles.splice(place..place, pair);
    }

    /// Takes point `i` out. `false`, and nothing done, when it would be left with one.
    pub fn remove(&mut self, i: usize) -> bool {
        if self.points.len() <= 2 || i >= self.points.len() {
            return false;
        }
        self.points.remove(i);
        self.handles.drain(i * 2..i * 2 + 2);
        true
    }

    /// Moves point `i`, its handles with it.
    pub fn place(&mut self, i: usize, at: Vec3) {
        if let Some(p) = self.points.get_mut(i) {
            *p = at;
        }
    }

    /// The handle that is pulled out of point `i` of a path: the one that counts.
    pub fn out_of(&self, point: usize) -> Pole {
        Pole {
            point,
            leaves: self.closed || point + 1 < self.points.len(),
            alone: false,
        }
    }

    /// What the handle across from `pole` does while it is pulled.
    pub fn mate(&self, pole: Pole) -> Mate {
        let get = |i: usize| self.handles.get(i).copied().unwrap_or(Vec3::ZERO);
        let (own, other) = (get(pole.index()), get(pole.across()));
        if pole.alone {
            return Mate::Stays;
        }
        match (own.normalized(), other.normalized()) {
            (None, None) => Mate::Mirrors,
            (Some(a), Some(b)) if a.dot(b) < FACING => Mate::Turns(other.length()),
            _ => Mate::Stays,
        }
    }

    /// Puts the end of a handle at `to`.
    pub fn pull(&mut self, pole: Pole, to: Vec3, mate: Mate) {
        let Some(at) = self.points.get(pole.point) else {
            return;
        };
        let by = to - *at;
        let other = match mate {
            Mate::Stays => None,
            Mate::Turns(long) => by.normalized().map(|way| -way * long),
            Mate::Mirrors => Some(-by),
        };
        if let Some(v) = self.handles.get_mut(pole.index()) {
            *v = by;
        }
        if let (Some(other), Some(v)) = (other, self.handles.get_mut(pole.across())) {
            *v = other;
        }
    }

    /// Does `change`.
    pub fn change(&mut self, change: Change) {
        match change {
            Change::Clear(pole) => {
                if let Some(v) = self.handles.get_mut(pole.index()) {
                    *v = Vec3::ZERO;
                }
            }
            Change::Turn(i) => {
                let pair = self.handles.get(i * 2..i * 2 + 2);
                let bent = pair.is_some_and(|p| p.iter().any(|v| *v != Vec3::ZERO));
                self.bend(i, !bent);
            }
            Change::All(bent) => (0..self.points.len()).for_each(|i| self.bend(i, bent)),
        }
    }

    /// Gives point `i` the handles that make a round bend of it, or takes them away.
    fn bend(&mut self, i: usize, bent: bool) {
        let count = self.points.len();
        let at = |i: usize| self.points.get(i).copied().unwrap_or(Vec3::ZERO);
        let before = match i {
            0 if self.closed => count.saturating_sub(1),
            _ => i.saturating_sub(1),
        };
        let after = match i + 1 {
            next if next < count => next,
            _ if self.closed => 0,
            _ => i,
        };
        // An end has one neighbour: a third of the way to it.
        let share = if before == i || after == i { 3.0 } else { 6.0 };
        let way = if bent {
            (at(after) - at(before)) * (1.0 / share)
        } else {
            Vec3::ZERO
        };
        if let Some([coming, leaving]) = self.handles.get_mut(i * 2..i * 2 + 2) {
            (*coming, *leaving) = (-way, way);
        }
    }

    /// The values to give the node.
    pub fn values(&self) -> Values {
        let list = |all: &[Vec3]| {
            let place = |v: &Vec3| match self.deep {
                true => Variant::Vec3(*v),
                false => Variant::Vec2(Vec2::new(v.x, v.y)),
            };
            Variant::Array(all.iter().map(place).collect())
        };
        let handles: &[Vec3] = if self.bent() { &self.handles } else { &[] };
        vec![("points", list(&self.points)), ("handles", list(handles))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_math::curve3;

    fn v(x: f32, y: f32) -> Vec3 {
        Vec3::new(x, y, 0.0)
    }

    fn path(more: &str) -> Bends {
        let text = format!(
            "orbe_scene 1\nnode \"W\" \"Node2D\"\nnode \"P\" \"Path2D\" parent \".\"\n\
             points = [vec2(0, 0), vec2(30, 0), vec2(30, 30)]\n{more}\n"
        );
        let tree = SceneTree::from_text(&text).unwrap();
        Bends::of(&tree, tree.find(tree.root(), "P").unwrap()).unwrap()
    }

    #[test]
    fn a_new_point_leaves_the_curve_as_it_was() {
        let mut b = path("");
        // Straight: a corner is added, and no handles.
        b.insert(0);
        assert_eq!(b.points().get(1), Some(&v(15.0, 0.0)));
        assert!(!b.bent());
        let mut b = path("handles = [vec2(0, 0), vec2(0, 20), vec2(0, 20)]");
        let run = |b: &Bends| curve3(b.points(), &b.handles, false, false);
        let before = run(&b);
        let long = orbe_math::length3(&before);
        b.insert(0);
        assert_eq!(b.points().len(), 4);
        assert_eq!(b.points().get(1), before.get(8));
        let after = run(&b);
        // Twice the pieces follow the same curve a little closer.
        assert!((orbe_math::length3(&after) - long).abs() < long * 0.01);
        assert_eq!(after.get(8), before.get(4));
        // And out again: its neighbours keep their handles.
        assert!(b.remove(1));
        assert_eq!(b.handles.len(), 6);
        assert!(b.remove(0));
        assert!(!b.remove(0));
    }

    #[test]
    fn a_corner_becomes_a_bend_and_back() {
        let mut b = path("");
        assert!(b.poles().is_empty());
        b.change(Change::Turn(1));
        assert_eq!(
            b.handles.get(2..4),
            Some([v(-5.0, -5.0), v(5.0, 5.0)].as_slice())
        );
        assert_eq!(b.poles().len(), 2);
        b.change(Change::Turn(1));
        assert_eq!(
            b.values().get(1),
            Some(&("handles", Variant::Array(vec![])))
        );
        b.change(Change::All(true));
        // The ends of an open path have one that counts each.
        assert_eq!(b.poles().len(), 4);
        b.change(Change::All(false));
        assert!(!b.bent());
    }

    #[test]
    fn the_handles_of_a_point_go_together_until_one_is_pulled_alone() {
        let mut b = path("");
        let pole = b.out_of(1);
        assert_eq!(b.mate(pole), Mate::Mirrors);
        b.pull(pole, v(40.0, 0.0), Mate::Mirrors);
        assert_eq!(
            b.handles.get(2..4),
            Some([v(-10.0, 0.0), v(10.0, 0.0)].as_slice())
        );
        let mate = b.mate(pole);
        assert_eq!(mate, Mate::Turns(10.0));
        b.pull(pole, v(30.0, 20.0), mate);
        assert_eq!(b.handles.get(2), Some(&v(0.0, -10.0)));
        let alone = Pole {
            alone: true,
            ..pole
        };
        b.pull(alone, v(50.0, 0.0), b.mate(alone));
        assert_eq!(b.handles.get(2), Some(&v(0.0, -10.0)));
        // No longer across from each other, they stay apart.
        assert_eq!(b.mate(pole), Mate::Stays);
        assert!(!b.out_of(2).leaves);
    }
}
