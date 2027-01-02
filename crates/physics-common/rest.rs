// SPDX-License-Identifier: MIT
//! Bodies at rest: they fall asleep together with all they lean on, cost next to nothing, and wake
//! when something reaches them.

use crate::world::{Body, BodyId, BodyKind, World};
use orbe_core::Groups;
use std::collections::HashMap;

/// How long bodies have to be calm before they fall asleep, in seconds.
const CALM: f32 = 0.5;
/// How fast a calm body may still go, as the seconds gravity takes to give it that speed.
const SLOW: f32 = 0.005;
/// The same as a share of its size per second, where there is no gravity.
const CREEP: f32 = 0.005;
/// How fast a calm body may still turn, in radians per second.
const TURN: f32 = 0.05;

/// How near to sleep a body is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rest {
    /// For how long it has been calm.
    calm: f32,
    asleep: bool,
    /// Whether something that forces do not move was put where it is since the last step.
    stirred: bool,
}

impl Body {
    /// Whether it is at rest and left out of the simulation until something reaches it.
    pub fn asleep(&self) -> bool {
        self.rest.asleep
    }

    /// Whether forces move it now.
    pub(crate) fn awake(&self) -> bool {
        self.kind() == BodyKind::Dynamic && !self.rest.asleep
    }

    /// Whether it can change anything for others now.
    pub(crate) fn active(&self) -> bool {
        match self.kind() {
            BodyKind::Dynamic => !self.rest.asleep,
            BodyKind::Kinematic => self.rest.stirred || !self.stopped(),
            BodyKind::Static => self.rest.stirred,
        }
    }

    /// Lets it move again, or take part again when forces do not move it.
    pub(crate) fn rouse(&mut self) {
        self.rest = Rest {
            stirred: self.kind() != BodyKind::Dynamic,
            ..Rest::default()
        };
    }

    fn sleep(&mut self) {
        self.stop();
        self.rest = Rest {
            asleep: true,
            ..Rest::default()
        };
    }
}

impl World {
    /// Lets a sleeping body move again; whatever leans on it wakes with it at the next step.
    /// Whatever changes a body wakes it by itself.
    pub fn wake(&mut self, id: BodyId) {
        if let Some(b) = self.bodies.get_mut(id) {
            b.rouse();
        }
    }

    /// Stops a body that forces move and puts it to sleep, until something that moves touches it.
    /// Returns whether it was applied.
    pub fn sleep(&mut self, id: BodyId) -> bool {
        match self.bodies.get_mut(id) {
            Some(b) if b.kind() == BodyKind::Dynamic => {
                b.sleep();
                true
            }
            _ => false,
        }
    }

    /// Wakes a body and what touches it, because it is no longer what it was.
    pub(crate) fn disturb(&mut self, id: BodyId) {
        self.wake(id);
        for (a, b, _) in &self.contacts {
            let other = match (*a == id, *b == id) {
                (true, _) => *b,
                (_, true) => *a,
                _ => continue,
            };
            if let Some(b) = self.bodies.get_mut(other).filter(|b| b.asleep()) {
                b.rouse();
            }
        }
    }

    pub(crate) fn wake_all(&mut self) {
        let all: Vec<BodyId> = self.bodies.iter().map(|(h, _)| h).collect();
        for h in all {
            if let Some(b) = self.bodies.get_mut(h).filter(|b| b.asleep()) {
                b.rouse();
            }
        }
    }

    /// The bodies that touch or are tied, two by two.
    fn ties(&self) -> impl Iterator<Item = (BodyId, BodyId)> + '_ {
        let touching = self.contacts.iter().map(|(a, b, _)| (*a, *b));
        touching.chain(self.joints.iter().filter_map(|(_, j)| j.a.zip(j.b)))
    }

    /// Wakes the sleepers that something active touches or is tied to, and all that lean on them.
    /// Returns whether there were any.
    pub(crate) fn wake_reached(&mut self) -> bool {
        let is = |id: BodyId, what: fn(&Body) -> bool| self.bodies.get(id).is_some_and(what);
        let mut woken: Vec<BodyId> = Vec::new();
        for (a, b) in self.ties() {
            if is(a, Body::active) && is(b, Body::asleep) {
                woken.push(b);
            } else if is(b, Body::active) && is(a, Body::asleep) {
                woken.push(a);
            }
        }
        if woken.is_empty() {
            return false;
        }
        let mut beside: HashMap<BodyId, Vec<BodyId>> = HashMap::new();
        for (a, b) in self.ties() {
            if is(a, Body::asleep) && is(b, Body::asleep) {
                beside.entry(a).or_default().push(b);
                beside.entry(b).or_default().push(a);
            }
        }
        while let Some(id) = woken.pop() {
            if let Some(b) = self.bodies.get_mut(id).filter(|b| b.asleep()) {
                b.rouse();
                woken.extend(beside.remove(&id).into_iter().flatten());
            }
        }
        true
    }

    /// After a step of `dt` seconds, puts to sleep the bodies that have been calm for a while and
    /// lean on nothing that is not. `places` says where each of the `handles` is among them.
    pub(crate) fn settle(&mut self, handles: &[BodyId], places: &HashMap<BodyId, usize>, dt: f32) {
        let mut groups = Groups::new(handles.len());
        // Something in the air is never calm, however slow: it may be drifting on purpose.
        let mut held = vec![false; handles.len()];
        let mut restless = vec![false; handles.len()];
        let mark = |list: &mut Vec<bool>, at: usize| {
            if let Some(slot) = list.get_mut(at) {
                *slot = true;
            }
        };
        let state = |id: BodyId| {
            let body = self.bodies.get(id)?;
            Some((*places.get(&id)?, body.awake(), body.active()))
        };
        for (a, b) in self.ties() {
            let (Some((i, a_awake, a_active)), Some((j, b_awake, b_active))) = (state(a), state(b))
            else {
                continue;
            };
            mark(&mut held, i);
            mark(&mut held, j);
            match (a_awake, b_awake) {
                (true, true) => groups.join(i, j),
                (true, false) if b_active => mark(&mut restless, i),
                (false, true) if a_active => mark(&mut restless, j),
                _ => {}
            }
        }
        for (_, j) in self.joints.iter() {
            for at in [j.a, j.b]
                .into_iter()
                .flatten()
                .filter_map(|id| places.get(&id))
            {
                mark(&mut held, *at);
                if j.driven() {
                    mark(&mut restless, *at);
                }
            }
        }

        let pull = self.gravity().length();
        let mut calm = vec![f32::INFINITY; handles.len()];
        for (i, &h) in handles.iter().enumerate() {
            let Some(b) = self.bodies.get_mut(h) else {
                continue;
            };
            b.rest.stirred = false;
            if !b.awake() {
                continue;
            }
            let of = |list: &[bool]| list.get(i).copied().unwrap_or_default();
            let creep = if b.slim.is_finite() { b.slim } else { 0.0 } * CREEP;
            let (speed, turn) = b.pace();
            let slow = of(&held) && speed <= (pull * SLOW).max(creep) && turn <= TURN;
            b.rest.calm = if b.traits().sleeps && !of(&restless) && (slow || b.stopped()) {
                b.rest.calm + dt
            } else {
                0.0
            };
            if let Some(least) = calm.get_mut(groups.of(i)) {
                *least = least.min(b.rest.calm);
            }
        }
        for (i, &h) in handles.iter().enumerate() {
            let rests = calm.get(groups.of(i)).is_some_and(|c| *c >= CALM);
            if let Some(b) = self.bodies.get_mut(h).filter(|b| rests && b.awake()) {
                b.sleep();
            }
        }
    }
}
