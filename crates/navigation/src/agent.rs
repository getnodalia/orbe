// SPDX-License-Identifier: MIT
//! Something that follows a way across a map.

use crate::map::{off_line, Map, Shape};
use orbe_math::Vec3;

/// Where an agent goes and how.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Goal {
    /// Where to.
    pub target: Vec3,
    /// How near a point of the way counts as having passed it.
    pub near_point: f32,
    /// How near the target counts as being there.
    pub near_target: f32,
    /// How far off its way the agent may be before it looks for another.
    pub astray: f32,
    /// How far over the ground the agent's own point is: the way is this much lower.
    pub lift: f32,
    /// The layers it may walk on.
    pub layers: u32,
    /// How the points of the way are chosen.
    pub shape: Shape,
}

/// Something that happened on the way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// There is a new way.
    Changed,
    /// A point of the way was passed.
    Passed(Vec3),
    /// The target was reached.
    Reached,
    /// There is nowhere further to go: at the target, or at the nearest point to it.
    Finished,
}

/// A way being followed.
#[derive(Clone, Debug, Default)]
pub struct Agent {
    goal: Option<Goal>,
    map: u64,
    way: Vec<Vec3>,
    at: usize,
    passed_last: bool,
    reached: bool,
    finished: bool,
}

impl Agent {
    /// Follows the way to `goal` from where the agent now stands. `version` tells one state of the
    /// map from another. Returns what happened, in order.
    pub fn step(&mut self, map: &Map, version: u64, stands: Vec3, goal: Goal) -> Vec<Event> {
        let mut said = Vec::new();
        if !stands.is_finite() || !goal.target.is_finite() {
            return said;
        }
        let new = |g: &Goal| (g.target, g.layers, g.shape);
        let same = self.map == version && self.goal.as_ref().map(new) == Some(new(&goal));
        let lift = Vec3::new(0.0, goal.lift, 0.0);
        if !same || self.astray(stands, &goal) {
            let way = map.way(stands, goal.target, goal.layers, goal.shape);
            *self = Agent {
                map: version,
                way,
                ..Agent::default()
            };
            if !self.way.is_empty() {
                said.push(Event::Changed);
            }
        }
        self.goal = Some(goal);
        while !self.passed_last && !self.finished {
            let Some(&p) = self.way.get(self.at) else {
                break;
            };
            if (p - lift - stands).length() >= goal.near_point {
                break;
            }
            said.push(Event::Passed(p));
            if self.at + 1 < self.way.len() {
                self.at += 1;
            } else {
                self.passed_last = true;
            }
        }
        let there = (goal.target - stands).length() < goal.near_target;
        if self.finished || self.way.is_empty() {
            return said;
        }
        // Being near the target is enough, whatever corners the way still had.
        if there {
            self.reached = true;
            said.push(Event::Reached);
        }
        if there || (self.passed_last && !self.can_reach()) {
            self.finished = true;
            said.push(Event::Finished);
        }
        said
    }

    fn astray(&self, stands: Vec3, goal: &Goal) -> bool {
        let lift = Vec3::new(0.0, goal.lift, 0.0);
        let Some(&next) = self.way.get(self.at).filter(|_| !self.finished) else {
            return false;
        };
        let before = self.at.checked_sub(1).and_then(|i| self.way.get(i));
        off_line(stands, before.copied().unwrap_or(next) - lift, next - lift) >= goal.astray
    }

    /// The point to head for now.
    pub fn next(&self) -> Option<Vec3> {
        let lift = self.goal.map_or(0.0, |g| g.lift);
        self.way
            .get(self.at)
            .map(|p| *p - Vec3::new(0.0, lift, 0.0))
    }

    /// Whether there is nowhere further to go.
    pub fn is_finished(&self) -> bool {
        self.finished || self.way.is_empty()
    }

    /// Whether the target was reached.
    pub fn is_there(&self) -> bool {
        self.reached
    }

    /// Whether the way ends near enough to the target.
    pub fn can_reach(&self) -> bool {
        self.goal.zip(self.way.last()).is_some_and(|(g, end)| {
            (*end - Vec3::new(0.0, g.lift, 0.0) - g.target).length() < g.near_target
        })
    }

    /// The points of the way, from where it was found.
    pub fn way(&self) -> &[Vec3] {
        &self.way
    }
}
